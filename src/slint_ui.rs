//! The Slint window on top of `app_core`: callbacks in, events out.

use super::*;
use slint::{FilterModel, Rgba8Pixel, SharedPixelBuffer};

pub fn run(app: slint::android::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    let data_dir = app.internal_data_path();
    slint::android::init_with_event_listener(app, |event| {
        use slint::android::android_activity::{MainEvent, PollEvent};
        match event {
            PollEvent::Main(MainEvent::Start) => LIVE.send_modify(|live| live.visible = true),
            PollEvent::Main(MainEvent::Stop) => LIVE.send_modify(|live| live.visible = false),
            _ => {}
        }
    })
    .expect("initialize Slint Android backend");
    RUNTIME
        .set(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("create Tokio runtime"),
        )
        .ok();

    let ui = AppWindow::new().expect("create Slint window");
    let env = match data_dir
        .ok_or_else(|| "app private storage is unavailable".to_string())
        .and_then(|dir| prepare_env(&dir))
    {
        Ok(env) => env,
        Err(error) => {
            log::error!("Could not prepare app storage: {error}");
            ui.set_status(
                "zrust cannot use its storage on this phone. Free some space, then open the app again."
                    .into(),
            );
            ui.set_error(true);
            let _ = ui.run();
            return;
        }
    };
    restore_session(&ui, &env.data_dir);

    let attempt = Arc::new(Mutex::new(Attempt::default()));
    wire_callbacks(&ui, &env, &attempt);
    if ui.get_signed_in() {
        load_messages(ui.as_weak(), env.clone(), None);
        LIVE.send_modify(|live| live.signed_in = true);
    }
    let live = RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(keep_live(ui.as_weak(), env));
    let result = ui.run();
    // Android can reopen the activity in this process; a second socket would get the first one kicked.
    live.abort();
    result.expect("run Slint event loop");
}

fn wire_callbacks(ui: &AppWindow, env: &Env, attempt: &Arc<Mutex<Attempt>>) {
    {
        let weak = ui.as_weak();
        let env = env.clone();
        let attempt = attempt.clone();
        ui.on_login(move || {
            if let Some(ui) = weak.upgrade() {
                start_attempt(ui, env.clone(), attempt.clone(), Step::Fresh);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        let attempt = attempt.clone();
        ui.on_submit_question(move || {
            if let Some(ui) = weak.upgrade() {
                start_attempt(ui, env.clone(), attempt.clone(), Step::Question);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        let attempt = attempt.clone();
        ui.on_submit_captcha(move |answer| {
            if let Some(ui) = weak.upgrade() {
                log::info!("Captcha answer received ({} characters)", answer.chars().count());
                lock(&attempt).captcha_answer = answer.to_string();
                start_attempt(ui, env.clone(), attempt.clone(), Step::Captcha);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let attempt = attempt.clone();
        ui.on_toggle_choice(move |index| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_busy() {
                return;
            }
            let selected = {
                let mut state = lock(&attempt);
                let Some(question) = state.question.clone() else {
                    return;
                };
                let index = usize::try_from(index).unwrap_or(usize::MAX);
                if index >= question.choices.len() || index >= state.selected.len() {
                    return;
                }
                if question.answer_type == 1 {
                    let was_selected = state.selected[index];
                    state.selected.fill(false);
                    state.selected[index] = !was_selected;
                } else {
                    state.selected[index] = !state.selected[index];
                }
                // A changed answer has to be sent again instead of reusing the old answer's token.
                if state.mode == Mode::VerifyAccount {
                    state.mode = Mode::H5;
                    state.verification_token.clear();
                }
                state.selected.clone()
            };
            // Rows are updated in place so pictures that already loaded stay visible.
            let choices = ui.get_choices();
            for (row, selected) in selected.iter().enumerate() {
                if let Some(mut item) = choices.row_data(row)
                    && item.selected != *selected
                {
                    item.selected = *selected;
                    choices.set_row_data(row, item);
                }
            }
            ui.set_selected_count(selected.iter().filter(|selected| **selected).count() as i32);
        });
    }
    {
        let weak = ui.as_weak();
        let attempt = attempt.clone();
        ui.on_cancel_challenge(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_busy() {
                return;
            }
            lock(&attempt).clear();
            clear_challenges(&ui);
            ui.set_password(SharedString::default());
            ui.set_captcha_answer(SharedString::default());
            ui.set_status("Sign-in cancelled. Enter your phone number and password.".into());
            ui.set_error(false);
        });
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        ui.on_refresh_messages(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_busy() || !ui.get_signed_in() {
                return;
            }
            load_messages(ui.as_weak(), env.clone(), None);
        });
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        let env_for_lock = env.clone();
        ui.on_backup_needs_code(move || backup_lock(&env_for_lock) != Some(4));
        ui.on_restore_backup(move |code| {
            load_messages(weak.clone(), env.clone(), Some(code.split_whitespace().collect()));
        });
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        ui.on_load_members(move |group_id| load_members(weak.clone(), env.clone(), &group_id));
    }
    {
        let weak = ui.as_weak();
        ui.on_send_message(move |thread_id, is_group, text| {
            if let Some(ui) = weak.upgrade() {
                send_message(&ui, thread_id, is_group, &text);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_switch_draft(move |from, to| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let draft = DRAFTS.with_borrow_mut(|drafts| {
                drafts.insert(from, ui.get_draft());
                drafts.remove(&to).unwrap_or_default()
            });
            ui.set_draft(draft);
            ui.set_send_note(SharedString::default());
        });
    }
    // A FilterModel, not a copy, so older messages added to a row reach the filtered list.
    ui.on_filtered(|messages, search| {
        ModelRc::new(FilterModel::new(messages, move |item: &MessageItem| {
            mobile::title_matches(&item.title, &search)
        }))
    });
    {
        let weak = ui.as_weak();
        let env = env.clone();
        ui.on_thread_opened(move || {
            if let Some(ui) = weak.upgrade() {
                mark_opened(&ui, env.clone());
            }
        });
    }
    match MobileClient::new() {
        Ok(client) => {
            let weak = ui.as_weak();
            let client = Arc::new(client);
            {
                let weak = weak.clone();
                let client = client.clone();
                ui.on_open_photo(move |url| open_photo(&weak, &client, url));
            }
            ui.on_picture(move |url, _version| picture(&weak, &client, url));
            ui.on_picture_failed(|url, _version| picture_failed(&url));
            let weak = ui.as_weak();
            ui.on_retry_pictures(move || {
                if let Some(ui) = weak.upgrade() {
                    retry_pictures(&ui);
                }
            });
        }
        Err(error) => log::warn!("Could not start the picture client: {error}"),
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        ui.on_load_older(move |thread_id, is_group| {
            if let Some(ui) = weak.upgrade() {
                load_older(&ui, env.clone(), thread_id, is_group);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let env = env.clone();
        let attempt = attempt.clone();
        ui.on_log_out(move |delete_messages| {
            if let Some(ui) = weak.upgrade() {
                log_out(&ui, env.clone(), attempt.clone(), delete_messages);
            }
        });
    }
}

pub fn apply_event(ui: &AppWindow, event: UiEvent) {
    ui.set_busy(false);
    match event {
        // A load that outlived the log-out must not replace its note.
        UiEvent::Messages { .. } | UiEvent::MessagesFailed { .. } if !ui.get_signed_in() => {}
        UiEvent::AskQuestion {
            title,
            message,
            choices,
            required,
            rejection,
        } => {
            ui.set_show_question(true);
            ui.set_show_captcha(false);
            ui.set_question_title(title.into());
            ui.set_question_message(message.into());
            set_choices(ui, &choices);
            ui.set_required_count(required as i32);
            load_avatars(ui, &choices);
            ui.set_error(rejection.is_some());
            ui.set_status(
                match rejection {
                    Some(reason) => format!("{reason} The list was reloaded, please choose again."),
                    None => "Zalo needs a security answer before this sign-in can continue.".to_string(),
                }
                .into(),
            );
        }
        UiEvent::AskCaptcha {
            width,
            height,
            rgba,
        } => {
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, width, height);
            ui.set_captcha_image(Image::from_rgba8(buffer));
            ui.set_show_question(false);
            ui.set_show_captcha(true);
            ui.set_captcha_answer(SharedString::default());
            ui.set_error(false);
            ui.set_status("Zalo needs a captcha before this sign-in can continue.".into());
        }
        UiEvent::SignedIn { account } => {
            clear_challenges(ui);
            ui.set_messages(ModelRc::new(VecModel::from(Vec::<MessageItem>::new())));
            ui.set_signed_in(true);
            ui.set_load_failed(false);
            ui.set_account_id(account.into());
            ui.set_error(false);
            ui.set_phone(SharedString::default());
            ui.set_password(SharedString::default());
            ui.set_captcha_answer(SharedString::default());
            LIVE.send_modify(|live| live.signed_in = true);
            log::info!("Phone sign-in succeeded");
        }
        UiEvent::Messages { items, note, complete } => {
            ui.set_load_failed(!complete);
            show_messages(ui, items, note);
        }
        UiEvent::MessagesFailed { message } => {
            ui.set_load_failed(true);
            log::error!("Could not load messages: {message}");
            ui.set_status(message.into());
            ui.set_error(true);
        }
        UiEvent::Members(Ok(list)) => {
            log::info!(
                "Group members: received={} admins={} total={} hidden={} shown={}",
                list.received,
                list.members.iter().filter(|member| !member.role.is_empty()).count(),
                list.total,
                list.hidden,
                list.members.len()
            );
            ui.set_members_note(
                if list.hidden {
                    format!(
                        "{} members. This group hides its member list, so only the owner, admins and you are shown.",
                        list.total
                    )
                } else if list.received < list.total {
                    format!("Zalo returned {} of {} members.", list.received, list.total)
                } else {
                    format!("{} members", list.total)
                }
                .into(),
            );
            let members: Vec<MemberItem> = list
                .members
                .into_iter()
                .map(|member| MemberItem {
                    name: member.name.into(),
                    role: member.role.into(),
                })
                .collect();
            ui.set_members(ModelRc::new(VecModel::from(members)));
        }
        UiEvent::Members(Err(message)) => {
            log::error!("Could not load group members: {message}");
            ui.set_members_note(message.into());
            ui.set_members_error(true);
        }
        UiEvent::Failed { message } => {
            log::error!("Sign-in failed: {message}");
            ui.set_status(message.into());
            ui.set_error(true);
        }
    }
}

/// Adds the bubble of the message being sent.
pub fn push_sending(rows: &VecModel<ThreadMessage>, text: SharedString) {
    let now = chrono::Local::now();
    let day = times::day(now.timestamp_millis(), &now);
    let last_day = rows.iter().map(|row| row.day).filter(|day| !day.is_empty()).last();
    rows.push(ThreadMessage {
        time: SENDING_LABEL.into(),
        day: if last_day.is_some_and(|last| last == day) {
            SharedString::default()
        } else {
            day.into()
        },
        sender: SharedString::default(),
        link: mobile::first_link(&text).into(),
        text,
        from_me: true,
        picture: SharedString::default(),
    });
}

/// Replaces the label with the time, or removes the bubble if the message was not confirmed.
pub fn finish_sending(messages: &ModelRc<ThreadMessage>, sent: bool) {
    let Some(rows) = messages.as_any().downcast_ref::<VecModel<ThreadMessage>>() else {
        return;
    };
    let Some(row) = rows.iter().position(|row| row.from_me && row.time == SENDING_LABEL) else {
        return;
    };
    if let (true, Some(mut message)) = (sent, rows.row_data(row)) {
        let now = chrono::Local::now();
        message.time = times::clock(now.timestamp_millis(), &now).into();
        rows.set_row_data(row, message);
    } else {
        rows.remove(row);
    }
}

// shortcut: a sent one-to-one message can show twice until the next reload, if one finishes just before
// `SENDING` is cleared; match them by client ID if it is noticed.
pub fn thread_messages(thread_id: &str, messages: &[ChatMessage]) -> ModelRc<ThreadMessage> {
    let now = chrono::Local::now();
    let mut last_day = String::new();
    let messages: Vec<ThreadMessage> = messages
        .iter()
        .map(|message| ThreadMessage {
            link: mobile::message_link(message).into(),
            time: times::clock(message.ts_ms, &now).into(),
            day: {
                let day = times::day(message.ts_ms, &now);
                if day == last_day {
                    SharedString::default()
                } else {
                    last_day.clone_from(&day);
                    day.into()
                }
            },
            sender: if message.is_group && !message.is_self {
                message.sender_name.trim().into()
            } else {
                SharedString::default()
            },
            text: mobile::chat_message_text(message).into(),
            from_me: message.is_self,
            picture: message.picture.as_str().into(),
        })
        .collect();
    let rows = VecModel::from(messages);
    SENDING.with_borrow(|sending| {
        if let Some((_, text)) = sending.as_ref().filter(|(id, _)| id == thread_id) {
            push_sending(&rows, text.clone());
        }
    });
    ModelRc::new(rows)
}

pub fn show_messages(ui: &AppWindow, items: Vec<ChatPreview>, note: String) {
    let now = chrono::Local::now();
    let history = lock(&HISTORY);
    let items: Vec<MessageItem> = items
        .into_iter()
        .map(|item| {
            MessageItem {
                loads_older: history::loads_older(item.thread_id, item.is_group),
                unread: item.messages.last().is_some_and(|last| history.is_unread(last)),
                thread_id: item.thread_id.to_string().into(),
                group_id: if item.is_group {
                    item.thread_id.to_string().into()
                } else {
                    SharedString::default()
                },
                initial: initial(&item.title),
                title: item.title.into(),
                time: times::inbox(item.last_ts_ms, &now).into(),
                preview: item.preview.into(),
                messages: thread_messages(&item.thread_id.to_string(), &item.messages),
            }
        })
        .collect();
    drop(history);
    let open = ui.get_open_thread().thread_id;
    if let Some(item) = items.iter().find(|item| item.thread_id == open) {
        ui.set_open_thread(item.clone());
    }
    ui.set_messages(ModelRc::new(VecModel::from(items)));
    if ui.get_thread_open() {
        ui.invoke_thread_opened();
    }
    ui.set_status(note.into());
    ui.set_error(false);
}

fn clear_challenges(ui: &AppWindow) {
    ui.set_show_question(false);
    ui.set_show_captcha(false);
    ui.set_question_title(SharedString::default());
    ui.set_question_message(SharedString::default());
    set_choices(ui, &[]);
    ui.set_captcha_answer(SharedString::default());
}

fn initial(name: &str) -> SharedString {
    if name == mobile::UNKNOWN_CONTACT {
        return SharedString::default();
    }
    name.trim().chars().take(1).flat_map(char::to_uppercase).collect::<String>().into()
}

fn set_choices(ui: &AppWindow, choices: &[Choice]) {
    let items: Vec<ChoiceItem> = choices
        .iter()
        .map(|choice| ChoiceItem {
            label: choice.label.as_str().into(),
            initial: initial(&choice.label),
            avatar: Image::default(),
            avatar_url: choice.avatar_url.as_str().into(),
            selected: false,
        })
        .collect();
    ui.set_choices(ModelRc::new(VecModel::from(items)));
    ui.set_selected_count(0);
}

/// Pictures are optional: a failure leaves the initial in place and never blocks the sign-in.
fn load_avatars(ui: &AppWindow, choices: &[Choice]) {
    let urls: HashSet<String> = choices
        .iter()
        .map(|choice| choice.avatar_url.clone())
        .filter(|url| !url.is_empty())
        .collect();
    log::info!("Loading {} pictures for {} choices", urls.len(), choices.len());
    if urls.is_empty() {
        return;
    }
    let client = match MobileClient::new() {
        Ok(client) => Arc::new(client),
        Err(error) => {
            log::warn!("Could not start the picture client: {error}");
            return;
        }
    };
    for url in urls {
        let weak = ui.as_weak();
        let client = client.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let picture = match client.fetch_picture(&url, 160).await {
                    Ok(picture) => picture,
                    Err(error) => {
                        log::warn!("Could not load a choice picture: {error}");
                        return;
                    }
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let image = to_image(&picture);
                    // Matched by URL because a newer question may have replaced the rows.
                    let choices = ui.get_choices();
                    for row in 0..choices.row_count() {
                        if let Some(mut item) = choices.row_data(row)
                            && item.avatar_url.as_str() == url
                        {
                            item.avatar = image.clone();
                            choices.set_row_data(row, item);
                        }
                    }
                });
            });
    }
}

fn to_image(picture: &image::RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        picture.as_raw(),
        picture.width(),
        picture.height(),
    ))
}

/// The picture if it is loaded. Otherwise empty, and `picture-version` changes once it is.
// shortcut: kept in memory only, save them as files if loading them again uses too much data.
fn picture(weak: &slint::Weak<AppWindow>, client: &Arc<MobileClient>, url: SharedString) -> Image {
    let held = PICTURES.with_borrow_mut(|pictures| {
        let held = pictures.iter().find(|(held, _)| *held == url).map(|(_, image)| image.clone());
        if held.is_none() {
            if pictures.len() >= HELD_PICTURES {
                pictures.pop_front();
            }
            pictures.push_back((url.clone(), Picture::Loading));
        }
        held
    });
    match held {
        Some(Picture::Loaded(image)) => return image,
        Some(_) => return Image::default(),
        None => {}
    }
    let weak = weak.clone();
    let client = client.clone();
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let result = client.fetch_picture(&url, 640).await;
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let picture = match result {
                    Ok(picture) => {
                        log::info!("Loaded a chat picture, {}x{}", picture.width(), picture.height());
                        Picture::Loaded(to_image(&picture))
                    }
                    Err(error) => {
                        log::warn!("Could not load a chat picture: {error}");
                        Picture::Failed
                    }
                };
                PICTURES.with_borrow_mut(|pictures| {
                    if let Some(held) = pictures.iter_mut().find(|(held, _)| *held == url) {
                        held.1 = picture;
                    }
                });
                ui.set_picture_version(ui.get_picture_version() + 1);
            });
        });
    Image::default()
}

/// Shows the picture as large as it fits, at once in the size held and then sharper.
fn open_photo(weak: &slint::Weak<AppWindow>, client: &Arc<MobileClient>, url: SharedString) {
    let Some(ui) = weak.upgrade() else {
        return;
    };
    ui.set_photo(picture(weak, client, url.clone()));
    ui.set_photo_address(url.clone());
    let weak = weak.clone();
    let client = client.clone();
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            match client.fetch_picture(&url, 2048).await {
                Ok(picture) => {
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        if ui.get_photo_address() == url {
                            ui.set_photo(to_image(&picture));
                        }
                    });
                }
                Err(error) => log::warn!("Could not load a sharper picture: {error}"),
            }
        });
}

fn picture_failed(url: &str) -> bool {
    PICTURES.with_borrow(|pictures| {
        pictures.iter().any(|(held, picture)| held == url && matches!(picture, Picture::Failed))
    })
}

/// Forgets the failed pictures, so that those on screen are asked for again.
pub fn retry_pictures(ui: &AppWindow) {
    PICTURES.with_borrow_mut(|pictures| pictures.retain(|(_, picture)| !matches!(picture, Picture::Failed)));
    ui.set_picture_version(ui.get_picture_version() + 1);
}
