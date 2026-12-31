//! The Slint window on top of `app_core`: callbacks in, events out.

use crate::{
    app_core::{Conversation, Core, Message, UiEvent, set_visible},
    mobile::{self, Choice},
    times,
};
use slint::{
    platform::WindowEvent,
    ComponentHandle, FilterModel, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    VecModel,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

slint::include_modules!();

/// Shown in place of the time, and how the bubble of the message being sent is found again.
const SENDING_LABEL: &str = "Sending...";

thread_local! {
    /// Unsent text of the conversations that are not open, by thread ID.
    static DRAFTS: RefCell<HashMap<SharedString, SharedString>> = RefCell::default();
}

// Longest side in pixels, which also tells the answers to `load_picture` apart.
const AVATAR_SIZE: u32 = 160;
const PICTURE_SIZE: u32 = 640;
const PHOTO_SIZE: u32 = 2048;

/// Pictures kept in memory; about 50 MB of photos at most.
const HELD_PICTURES: usize = 40;

thread_local! {
    /// By address, oldest first.
    static PICTURES: RefCell<VecDeque<(SharedString, Picture)>> = const { RefCell::new(VecDeque::new()) };
}

#[derive(Clone)]
enum Picture {
    Loading,
    Loaded(Image),
    Failed,
}

pub fn run(app: slint::android::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    let data_dir = app.internal_data_path();
    slint::android::init_with_event_listener(app, |event| {
        use slint::android::android_activity::{MainEvent, PollEvent};
        match event {
            PollEvent::Main(MainEvent::Start) => set_visible(true),
            PollEvent::Main(MainEvent::Stop) => set_visible(false),
            _ => {}
        }
    })
    .expect("initialize Slint Android backend");

    let ui = AppWindow::new().expect("create Slint window");
    let weak = ui.as_weak();
    let on_event = move |core: &Arc<Core>, event| {
        let core = core.clone();
        let _ = weak.upgrade_in_event_loop(move |ui| apply_event(&ui, &core, event));
    };
    let core = match data_dir
        .ok_or_else(|| "app private storage is unavailable".to_string())
        .and_then(|dir| Core::start(&dir, on_event))
    {
        Ok(core) => core,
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
    wire_callbacks(&ui, &core);
    ui.set_status("Sign in with your Zalo phone number and password.".into());
    if let Some(account) = core.restore_session() {
        ui.set_signed_in(true);
        ui.set_account_id(account.into());
    }
    let result = ui.run();
    core.stop();
    result.expect("run Slint event loop");
}

fn wire_callbacks(ui: &AppWindow, core: &Arc<Core>) {
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_login(move || {
            if let Some(ui) = weak.upgrade() {
                core.sign_in(&ui.get_phone(), &ui.get_password());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_submit_question(move || {
            if let Some(ui) = weak.upgrade() {
                core.answer_question(&ui.get_phone(), &ui.get_password());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_submit_captcha(move |answer| {
            if let Some(ui) = weak.upgrade() {
                core.answer_captcha(&ui.get_phone(), &ui.get_password(), &answer);
            }
        });
    }
    {
        let core = core.clone();
        ui.on_toggle_choice(move |index| {
            if let Ok(index) = usize::try_from(index) {
                core.toggle_choice(index);
            }
        });
    }
    {
        let core = core.clone();
        ui.on_cancel_challenge(move || core.cancel_sign_in());
    }
    {
        let core = core.clone();
        ui.on_refresh_messages(move || core.load_messages());
    }
    {
        let core = core.clone();
        ui.on_backup_needs_code(move || core.backup_needs_code());
    }
    {
        let core = core.clone();
        ui.on_restore_backup(move |code| core.restore_backup(&code));
    }
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_load_members(move |group_id| {
            if let (Some(ui), Ok(group_id)) = (weak.upgrade(), group_id.parse())
                && core.load_members(group_id)
            {
                ui.set_members(ModelRc::default());
                ui.set_members_error(false);
                ui.set_members_note("Loading members...".into());
            }
        });
    }
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_send_message(move |thread_id, is_group, text| {
            if let (Some(ui), Ok(id)) = (weak.upgrade(), thread_id.parse())
                && core.send_text(id, is_group, &text)
            {
                ui.set_draft(SharedString::default());
                ui.set_send_note(SharedString::default());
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
        let core = core.clone();
        ui.on_thread_opened(move || {
            if let Some(ui) = weak.upgrade() {
                mark_opened(&ui, &core);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_open_photo(move |url| {
            if let Some(ui) = weak.upgrade() {
                open_photo(&ui, &core, url);
            }
        });
    }
    {
        let core = core.clone();
        ui.on_picture(move |url, _version| picture(&core, url));
    }
    ui.on_picture_failed(|url, _version| picture_failed(&url));
    {
        let weak = ui.as_weak();
        ui.on_retry_pictures(move || {
            if let Some(ui) = weak.upgrade() {
                retry_pictures(&ui);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let core = core.clone();
        ui.on_load_older(move |thread_id, is_group| {
            if let Some(ui) = weak.upgrade() {
                load_older(&ui, &core, &thread_id, is_group);
            }
        });
    }
    {
        let core = core.clone();
        ui.on_log_out(move |delete_messages| core.log_out(delete_messages));
    }
}

fn apply_event(ui: &AppWindow, core: &Arc<Core>, event: UiEvent) {
    match event {
        UiEvent::Busy(busy) => ui.set_busy(busy),
        UiEvent::Status { text, error } => {
            ui.set_status(text.into());
            ui.set_error(error);
        }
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
            load_avatars(core, &choices);
            ui.set_error(rejection.is_some());
            ui.set_status(
                match rejection {
                    Some(reason) => format!("{reason} The list was reloaded, please choose again."),
                    None => "Zalo needs a security answer before this sign-in can continue.".to_string(),
                }
                .into(),
            );
        }
        UiEvent::ChoicesSelected(selected) => {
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
        }
        UiEvent::SignInCancelled => {
            clear_challenges(ui);
            ui.set_password(SharedString::default());
        }
        UiEvent::LoggingOut(logging_out) => ui.set_logging_out(logging_out),
        UiEvent::SignedOut => {
            ui.set_signed_in(false);
            ui.set_account_id(SharedString::default());
            ui.set_password(SharedString::default());
            ui.set_messages(ModelRc::default());
            ui.set_open_thread(MessageItem::default());
            PICTURES.with_borrow_mut(VecDeque::clear);
            DRAFTS.with_borrow_mut(HashMap::clear);
            ui.set_sending(false);
            ui.set_draft(SharedString::default());
            ui.set_send_note(SharedString::default());
        }
        UiEvent::Inbox(items) => show_messages(ui, items),
        UiEvent::LoadFailed(failed) => ui.set_load_failed(failed),
        UiEvent::Connected => {
            ui.set_live_down(false);
            retry_pictures(ui);
        }
        UiEvent::LiveDown(down) => ui.set_live_down(down),
        UiEvent::Sending { thread_id, message } => {
            ui.set_sending(true);
            if let Some(item) = conversation(ui, &thread_id.to_string())
                && let Some(rows) = item.messages.as_any().downcast_ref::<VecModel<ThreadMessage>>()
            {
                let last = rows.iter().map(|row| row.day).filter(|day| !day.is_empty()).last();
                let mut last_day = last.unwrap_or_default().to_string();
                rows.push(thread_message(message, &chrono::Local::now(), &mut last_day));
            }
        }
        UiEvent::SendDone { thread_id, text, error } => show_sent(ui, thread_id, &text, error),
        UiEvent::Older { thread_id, result } => show_older(ui, core, thread_id, result),
        UiEvent::Picture { url, max_size, picture } => {
            show_picture(ui, &url, max_size, picture.as_ref().map(to_image));
        }
        // Only the Kotlin interface can send these.
        UiEvent::UploadProgress { .. }
        | UiEvent::Profile { .. }
        | UiEvent::SessionOver // its status says it
        | UiEvent::StickerPacks { .. }
        | UiEvent::StickerPack { .. } => {}
        UiEvent::Members(Ok(list)) => {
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
            ui.set_members_note(message.into());
            ui.set_members_error(true);
        }
        UiEvent::Failed { message } => {
            ui.set_status(message.into());
            ui.set_error(true);
        }
    }
}

/// Marks the open conversation as read.
fn mark_opened(ui: &AppWindow, core: &Arc<Core>) {
    let open = ui.get_open_thread();
    let (true, Ok(id)) = (open.unread, open.thread_id.parse()) else {
        return;
    };
    let rows = ui.get_messages();
    if let Some((row, mut item)) =
        rows.iter().enumerate().find(|(_, item)| item.thread_id == open.thread_id)
    {
        item.unread = false;
        rows.set_row_data(row, item);
    }
    core.mark_opened(id);
}

/// Loads older messages when the user nears the top of the thread.
fn load_older(ui: &AppWindow, core: &Arc<Core>, thread_id: &str, is_group: bool) {
    if thread_id.parse().is_ok_and(|id| core.load_older(id, is_group)) {
        ui.set_older_loading(true);
        ui.set_older_failed(false);
    }
}

fn show_older(
    ui: &AppWindow,
    core: &Arc<Core>,
    thread_id: i64,
    result: Result<(Vec<Message>, bool), String>,
) {
    ui.set_older_loading(false);
    let thread_id = thread_id.to_string();
    let mut open = ui.get_open_thread();
    let still_open = open.thread_id == thread_id;
    match result {
        Ok((messages, more)) => {
            let messages = thread_messages(messages);
            let rows = ui.get_messages();
            for (row, mut item) in rows.iter().enumerate() {
                if item.thread_id == thread_id {
                    item.messages = messages.clone();
                    rows.set_row_data(row, item);
                    break;
                }
            }
            if still_open {
                ui.set_older_done(!more);
                ui.set_older_arrived(messages.row_count() > open.messages.row_count());
                open.messages = messages;
                ui.set_open_thread(open);
            }
        }
        Err(_) => ui.set_older_failed(still_open),
    }
    // Another conversation was opened meanwhile and its own request was skipped.
    let open = ui.get_open_thread();
    if !still_open && open.loads_older {
        load_older(ui, core, &open.thread_id, !open.group_id.is_empty());
    }
}

/// The open conversation or one from the list. Its rows are shared with what is on screen.
fn conversation(ui: &AppWindow, thread_id: &str) -> Option<MessageItem> {
    let open = ui.get_open_thread();
    if open.thread_id == thread_id {
        return Some(open);
    }
    ui.get_messages().iter().find(|item| item.thread_id == thread_id)
}

fn show_sent(ui: &AppWindow, thread_id: i64, text: &str, error: Option<String>) {
    ui.set_sending(false);
    let thread_id = SharedString::from(thread_id.to_string());
    let item = conversation(ui, &thread_id).unwrap_or_default();
    // The reload that follows a sent message replaces the whole list.
    finish_sending(&item.messages, error.is_none());
    let Some(error) = error else {
        return;
    };
    // Put it back in front of anything typed meanwhile.
    let put_back =
        |draft: SharedString| -> SharedString { format!("{text} {draft}").trim_end().into() };
    let named = SharedString::from(format!("Message to {}: {error}", item.title));
    if ui.get_open_thread().thread_id == thread_id {
        // Slint would put the word being composed at the old cursor, in the middle of the new text.
        // Without the focus that word is part of the draft.
        let focus = |on| ui.window().dispatch_event(WindowEvent::WindowActiveChanged(on));
        focus(false);
        ui.set_draft(put_back(ui.get_draft()));
        focus(true);
        ui.set_draft_returns(ui.get_draft_returns() + 1);
        ui.set_send_note(error.into());
    } else {
        DRAFTS.with_borrow_mut(|drafts| {
            let draft = drafts.remove(&thread_id).unwrap_or_default();
            drafts.insert(thread_id, put_back(draft));
        });
        ui.set_send_note(named.clone());
    }
    ui.set_status(named);
    ui.set_error(true);
}

/// Replaces the label with the time, or removes the bubble if the message was not confirmed.
fn finish_sending(messages: &ModelRc<ThreadMessage>, sent: bool) {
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

fn thread_messages(messages: Vec<Message>) -> ModelRc<ThreadMessage> {
    let now = chrono::Local::now();
    let mut last_day = String::new();
    let rows: Vec<_> =
        messages.into_iter().map(|message| thread_message(message, &now, &mut last_day)).collect();
    ModelRc::new(VecModel::from(rows))
}

fn thread_message(
    message: Message,
    now: &chrono::DateTime<chrono::Local>,
    last_day: &mut String,
) -> ThreadMessage {
    ThreadMessage {
        link: message.link.into(),
        time: if message.sending {
            SENDING_LABEL.into()
        } else {
            times::clock(message.ts_ms, now).into()
        },
        day: {
            let day = times::day(message.ts_ms, now);
            if day == *last_day {
                SharedString::default()
            } else {
                last_day.clone_from(&day);
                day.into()
            }
        },
        sender: message.sender.into(),
        text: message.text.into(),
        from_me: message.from_me,
        picture: message.picture.into(),
    }
}

fn show_messages(ui: &AppWindow, items: Vec<Conversation>) {
    let now = chrono::Local::now();
    let items: Vec<MessageItem> = items
        .into_iter()
        .map(|item| {
            let id = item.id.to_string();
            MessageItem {
                loads_older: item.loads_older,
                unread: item.unread,
                thread_id: id.as_str().into(),
                group_id: if item.is_group {
                    id.as_str().into()
                } else {
                    SharedString::default()
                },
                initial: initial(&item.title),
                title: item.title.into(),
                time: times::inbox(item.last_ts_ms, &now).into(),
                preview: item.preview.into(),
                messages: thread_messages(item.messages),
            }
        })
        .collect();
    let open = ui.get_open_thread().thread_id;
    if let Some(item) = items.iter().find(|item| item.thread_id == open) {
        ui.set_open_thread(item.clone());
    }
    ui.set_messages(ModelRc::new(VecModel::from(items)));
    if ui.get_thread_open() {
        ui.invoke_thread_opened();
    }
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
fn load_avatars(core: &Arc<Core>, choices: &[Choice]) {
    let urls: HashSet<String> = choices
        .iter()
        .map(|choice| choice.avatar_url.clone())
        .filter(|url| !url.is_empty())
        .collect();
    log::info!("Loading {} pictures for {} choices", urls.len(), choices.len());
    for url in urls {
        core.load_picture(url, AVATAR_SIZE);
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
fn picture(core: &Arc<Core>, url: SharedString) -> Image {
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
        Some(_) => {}
        None => core.load_picture(url.into(), PICTURE_SIZE),
    }
    Image::default()
}

fn show_picture(ui: &AppWindow, url: &str, max_size: u32, image: Option<Image>) {
    match (max_size, image) {
        (AVATAR_SIZE, Some(image)) => {
            // Matched by URL because a newer question may have replaced the rows.
            let choices = ui.get_choices();
            for row in 0..choices.row_count() {
                if let Some(mut item) = choices.row_data(row)
                    && item.avatar_url == url
                {
                    item.avatar = image.clone();
                    choices.set_row_data(row, item);
                }
            }
        }
        (PICTURE_SIZE, image) => {
            PICTURES.with_borrow_mut(|pictures| {
                if let Some(held) = pictures.iter_mut().find(|(held, _)| held == url) {
                    held.1 = image.map_or(Picture::Failed, Picture::Loaded);
                }
            });
            ui.set_picture_version(ui.get_picture_version() + 1);
        }
        (PHOTO_SIZE, Some(image)) if ui.get_photo_address() == url => ui.set_photo(image),
        _ => {}
    }
}

/// Shows the picture as large as it fits, at once in the size held and then sharper.
fn open_photo(ui: &AppWindow, core: &Arc<Core>, url: SharedString) {
    ui.set_photo(picture(core, url.clone()));
    ui.set_photo_address(url.clone());
    core.load_picture(url.into(), PHOTO_SIZE);
}

fn picture_failed(url: &str) -> bool {
    PICTURES.with_borrow(|pictures| {
        pictures.iter().any(|(held, picture)| held == url && matches!(picture, Picture::Failed))
    })
}

/// Forgets the failed pictures, so that those on screen are asked for again.
fn retry_pictures(ui: &AppWindow) {
    PICTURES.with_borrow_mut(|pictures| pictures.retain(|(_, picture)| !matches!(picture, Picture::Failed)));
    ui.set_picture_version(ui.get_picture_version() + 1);
}
