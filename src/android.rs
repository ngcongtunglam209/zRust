use crate::{
    backup,
    history::{self, History},
    media::{self, Kind, SendAs},
    mobile::{
        self, ChatMessage, ChatPreview, Choice, GroupMembers, MobileClient, MobileDevice, Question,
        Sticker,
    },
    socket::{self, ChatSocket, Event, Frame, OutgoingBody, Recipient, SocketConfig, SocketError},
    store::{read_text, write_private},
    times,
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use slint::{
    ComponentHandle, FilterModel, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    VecModel,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock},
    time::Duration,
};
use tokio::{
    runtime::Runtime,
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep, sleep_until, timeout},
};

slint::include_modules!();

const INTERRUPTED: &str = "This sign-in was interrupted. Start over.";
const SESSION_FILE: &str = "zalo-session.json";
const DEVICE_ID_FILE: &str = "mobile-advertising-id";
const HISTORY_FILE: &str = "messages.json";

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static LIVE: LazyLock<watch::Sender<Live>> = LazyLock::new(Default::default);
/// The account's messages, also saved in `HISTORY_FILE`.
static HISTORY: LazyLock<Mutex<History>> = LazyLock::new(Default::default);

/// Messages and requests for the open chat socket. Sending fails once that socket is closed.
static OUTBOX: Mutex<Option<mpsc::UnboundedSender<ToSocket>>> = Mutex::new(None);

thread_local! {
    /// Unsent text of the conversations that are not open, by thread ID.
    static DRAFTS: RefCell<HashMap<SharedString, SharedString>> = RefCell::default();
    /// Thread ID and text of the message being sent, so a reload does not drop its bubble.
    static SENDING: RefCell<Option<(SharedString, SharedString)>> = const { RefCell::new(None) };
}

/// Shown in place of the time, and how the bubble of the message being sent is found again.
const SENDING_LABEL: &str = "Sending...";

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

/// Builds what goes over the socket, from the session's `CrypKey`.
type BuildBody = Box<dyn FnOnce(&[u8]) -> Result<OutgoingBody, String> + Send>;

enum ToSocket {
    Message(Outgoing),
    Request(OutgoingBody, oneshot::Sender<Frame>),
}

struct Outgoing {
    /// Saved once Zalo confirms it. Its client ID and time are set when it is sent.
    message: ChatMessage,
    body: BuildBody,
    reply: oneshot::Sender<Result<(), String>>,
}

/// The chat socket is open only while both are true.
#[derive(Default)]
struct Live {
    visible: bool,
    signed_in: bool,
}

#[derive(Clone)]
struct Env {
    data_dir: PathBuf,
    advertising_id: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct SavedSession {
    #[serde(default)]
    uid: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    phone_num: String,
    #[serde(default)]
    session_key: String,
    #[serde(default)]
    zcid: String,
    #[serde(default)]
    data: Value,
}

impl SavedSession {
    /// The name for "Signed in as", or the phone number the user typed if Zalo sent no name.
    fn account_name(&self) -> &str {
        match self.display_name.trim() {
            "" => &self.phone_num,
            name => name,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Password,
    Question,
    H5,
    VerifyAccount,
}

#[derive(Clone)]
struct H5State {
    secure_url: String,
    session_token: String,
}

#[derive(Clone, Default)]
struct Attempt {
    mode: Mode,
    device: Option<MobileDevice>,
    question: Option<Question>,
    selected: Vec<bool>,
    captcha_token: String,
    captcha_answer: String,
    pwd_token: String,
    verification_token: String,
    h5: Option<H5State>,
}

impl Attempt {
    fn clear(&mut self) {
        *self = Self::default();
    }

    fn selected_count(&self) -> usize {
        self.selected.iter().filter(|selected| **selected).count()
    }

    fn selected_ids(&self) -> Vec<String> {
        let Some(question) = self.question.as_ref() else {
            return Vec::new();
        };
        question
            .choices
            .iter()
            .enumerate()
            .filter(|(index, _)| self.selected.get(*index).copied().unwrap_or(false))
            .map(|(_, choice)| choice.id.clone())
            .collect()
    }

    fn answer_value(&self) -> String {
        self.selected_ids().join(",")
    }

}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Fresh,
    Question,
    Captcha,
}

enum UiEvent {
    AskQuestion {
        title: String,
        message: String,
        choices: Vec<Choice>,
        required: usize,
        rejection: Option<String>,
    },
    AskCaptcha {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    SignedIn {
        account: String,
    },
    Messages {
        items: Vec<ChatPreview>,
        note: String,
        complete: bool,
    },
    MessagesFailed {
        message: String,
    },
    Members(Result<GroupMembers, String>),
    Failed {
        message: String,
    },
}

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

fn prepare_env(data_dir: &Path) -> Result<Env, String> {
    let device_path = data_dir.join(DEVICE_ID_FILE);
    let advertising_id = match read_text(&device_path).map_err(|e| e.to_string())? {
        Some(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => {
            let value = uuid::Uuid::new_v4().to_string().to_uppercase();
            write_private(&device_path, value.as_bytes()).map_err(|e| e.to_string())?;
            value
        }
    };
    Ok(Env {
        data_dir: data_dir.to_path_buf(),
        advertising_id,
    })
}

fn restore_session(ui: &AppWindow, data_dir: &Path) {
    ui.set_status("Sign in with your Zalo phone number and password.".into());
    let Ok(Some(text)) = read_text(&data_dir.join(SESSION_FILE)) else {
        return;
    };
    let Ok(session) = serde_json::from_str::<SavedSession>(&text) else {
        return;
    };
    if session.session_key.is_empty() {
        return;
    }
    if let Some(object) = session.data.as_object() {
        let fields: Vec<_> = object.iter().map(|(k, v)| describe_field(k, v)).collect();
        // logcat cuts a long line, and this list is too long for one.
        for part in fields.chunks(20) {
            log::info!("Restored session fields: {}", part.join(", "));
        }
        log::info!(
            "Restored session has zcid={} user_id={} send2me_id={}",
            !session.zcid.trim().is_empty(),
            object.contains_key("user_id"),
            object.contains_key("send2me_id")
        );
    }
    if let Some(key_set) = session.data.get("keySet") {
        log::info!("Restored session keySet: {}", describe_object(key_set));
    }
    if let Some(servers) = session.data.get("socketServers") {
        log::info!(
            "Restored session socketServers: {}",
            describe_object(servers)
        );
    }
    ui.set_signed_in(true);
    ui.set_account_id(session.account_name().into());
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

/// Asks Zalo to end the session, then signs out on this phone whatever it answers.
fn log_out(ui: &AppWindow, env: Env, attempt: Arc<Mutex<Attempt>>, delete_messages: bool) {
    if ui.get_logging_out() || !ui.get_signed_in() {
        return;
    }
    LIVE.send_modify(|live| live.signed_in = false);
    ui.set_logging_out(true);
    let weak = ui.as_weak();
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let request = tokio::spawn(end_session(env.clone()));
            let ended = match timeout(Duration::from_secs(15), request).await {
                Ok(Ok(Ok(()))) => true,
                Ok(Ok(Err(error))) => {
                    log::warn!("Zalo did not end the session: {error}");
                    false
                }
                _ => {
                    log::warn!("Zalo did not answer the log-out request");
                    false
                }
            };
            let _ = weak.upgrade_in_event_loop(move |ui| {
                finish_log_out(&ui, &env, &attempt, delete_messages, ended);
            });
        });
}

async fn end_session(env: Env) -> Result<(), String> {
    let mut saved = read_saved_session(&env)?;
    let (chat, _) = build_chat_session(&mut saved, &env)?;
    let token = mobile::extract_text(&saved.data, &["token"])
        .ok_or("The saved session has no log-out token.")?;
    let sign = mobile::extract_text(&saved.data, &["sign"]).unwrap_or_default();
    let response = MobileClient::new()?
        .log_out(&chat, &saved.phone_num, &token, &sign)
        .await?;
    if response.code != 0 {
        let data = response.data.as_ref().map_or("none".to_string(), describe_object);
        log::warn!("Log-out response: code {}, data: {data}", response.code);
        return Err(response.error_text());
    }
    Ok(())
}

fn finish_log_out(
    ui: &AppWindow,
    env: &Env,
    attempt: &Mutex<Attempt>,
    delete_messages: bool,
    ended: bool,
) {
    ui.set_logging_out(false);
    if let Err(error) = std::fs::remove_file(env.data_dir.join(SESSION_FILE))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::error!("Could not remove the saved session: {error}");
        ui.set_status("You are still signed in, because the saved session could not be removed. Try again.".into());
        ui.set_error(true);
        return;
    }
    lock(attempt).clear();
    ui.set_busy(false);
    ui.set_signed_in(false);
    ui.set_account_id(SharedString::default());
    ui.set_password(SharedString::default());
    ui.set_messages(ModelRc::default());
    ui.set_open_thread(MessageItem::default());
    PICTURES.with_borrow_mut(VecDeque::clear);
    DRAFTS.with_borrow_mut(HashMap::clear);
    SENDING.set(None);
    ui.set_draft(SharedString::default());
    ui.set_send_note(SharedString::default());
    let mut note = if ended {
        "Logged out.".to_string()
    } else {
        "Logged out on this phone, but Zalo did not confirm it. The session may still be active on Zalo's side.".to_string()
    };
    ui.set_error(!ended);
    // After the session is gone, so a load that is still running cannot save them again.
    if delete_messages && let Err(error) = clear_history(&env.data_dir) {
        log::error!("Could not delete saved messages: {error}");
        note.push_str(" Saved messages could not be deleted. To remove them, clear zrust's storage in Android settings.");
        ui.set_error(true);
    }
    ui.set_status(note.into());
}

fn start_attempt(ui: AppWindow, env: Env, attempt: Arc<Mutex<Attempt>>, step: Step) {
    if ui.get_busy() {
        return;
    }
    if step == Step::Fresh {
        lock(&attempt).clear();
    }
    if let Err(message) = validate_input(&ui, &attempt, step) {
        log::warn!("Sign-in input rejected: {message}");
        ui.set_status(message.into());
        ui.set_error(true);
        return;
    }
    let phone = ui.get_phone().trim().to_string();
    let password = ui.get_password().to_string();
    ui.set_busy(true);
    ui.set_error(false);
    ui.set_status(
        match step {
            Step::Fresh => "Signing in with your phone and password...",
            Step::Question => "Checking the security answer...",
            Step::Captcha => "Checking the captcha...",
        }
        .into(),
    );

    let weak = ui.as_weak();
    let env_for_ui = env.clone();
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let event = match tokio::spawn(finish_attempt(
                step,
                phone,
                password,
                attempt.clone(),
                env,
            ))
            .await
            {
                Ok(event) => event,
                Err(error) => UiEvent::Failed { message: crashed("Sign-in", &error) },
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    apply_event(&ui, event);
                    if ui.get_signed_in() {
                        load_messages(ui.as_weak(), env_for_ui, None);
                    }
                }
            });
        });
}

/// The panic text can quote a message, so it stays out of the log.
fn crashed(task: &str, error: &tokio::task::JoinError) -> String {
    log::error!("{task} task failed, panicked={}", error.is_panic());
    "Something went wrong in zrust. Try again.".to_string()
}

/// Restores the official app's backup first when there is a `backup_code`.
fn load_messages(weak: slint::Weak<AppWindow>, env: Env, backup_code: Option<String>) {
    let Some(ui) = weak.upgrade() else {
        return;
    };
    if ui.get_busy() || !ui.get_signed_in() {
        return;
    }
    ui.set_busy(true);
    ui.set_error(false);
    let restoring = backup_code.is_some();
    ui.set_status(if restoring { "Restoring the backup..." } else { "Loading messages..." }.into());
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let task = tokio::spawn(async move {
                let restored = match backup_code {
                    Some(code) => finish_restore(&env, &code).await?,
                    None => String::new(),
                };
                match finish_load_messages(env).await {
                    Ok((items, note, complete)) => Ok((items, format!("{restored}{note}"), complete)),
                    Err(error) => Err(format!("{restored}{error}")),
                }
            });
            let event = match task.await {
                Ok(Ok((items, note, complete))) => UiEvent::Messages { items, note, complete },
                Ok(Err(message)) => UiEvent::MessagesFailed { message },
                Err(error) => UiEvent::MessagesFailed { message: crashed("Inbox", &error) },
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    apply_event(&ui, event);
                }
            });
        });
}

/// Keeps the chat socket open while the app is on screen, reconnecting with growing delays.
async fn keep_live(weak: slint::Weak<AppWindow>, env: Env) {
    let mut live = LIVE.subscribe();
    let mut failures = 0;
    loop {
        wait_live(&mut live, true).await;
        if failures == 0 {
            // Closing the socket with the screen is not a failure, so hide Refresh until one happens.
            let _ = weak.upgrade_in_event_loop(|ui| ui.set_live_down(false));
        }
        let started = Instant::now();
        let error = tokio::select! {
            Err(error) = run_live(&weak, &env, failures) => error,
            _ = wait_live(&mut live, false) => {
                failures = 0;
                continue;
            }
        };
        log::warn!("Live updates stopped: {error:?}");
        if started.elapsed() > Duration::from_secs(60) {
            failures = 0;
        }
        failures += 1;
        let (note, delay) = match error {
            SocketError::Rejected(_) => (
                "Live updates are off for this session. Sign in again to turn them on, or use Refresh.",
                300,
            ),
            SocketError::Lost(_) => (
                "Reconnecting for live updates. You can still use Refresh.",
                (1 << failures.min(6)).min(60),
            ),
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_live_down(true);
            if ui.get_signed_in() && !ui.get_busy() {
                ui.set_status(note.into());
                ui.set_error(false);
            }
        });
        tokio::select! {
            _ = sleep(Duration::from_secs(delay)) => {}
            _ = wait_live(&mut live, false) => failures = 0,
        }
    }
}

async fn wait_live(live: &mut watch::Receiver<Live>, wanted: bool) {
    let _ = live
        .wait_for(|live| (live.visible && live.signed_in) == wanted)
        .await;
}

async fn run_live(
    weak: &slint::Weak<AppWindow>,
    env: &Env,
    attempt: usize,
) -> Result<std::convert::Infallible, SocketError> {
    let chat = read_chat_session(env).map_err(SocketError::Lost)?;
    let config = chat.socket.as_ref().ok_or(SocketError::Rejected(0))?;
    let mut socket = ChatSocket::connect(
        config,
        chat.uid,
        &chat.session_key,
        &env.advertising_id,
        attempt,
    )
    .await?;
    log::info!("Live updates connected");
    let _ = weak.upgrade_in_event_loop(|ui| {
        ui.set_live_down(false);
        retry_pictures(&ui);
    });
    let newest_saved = keep_pushed(env, &chat, Vec::new()).map_err(SocketError::Lost)?;
    socket.request_missed(newest_saved, true).await?;
    // Zalo resends every message we never confirmed, even saved ones, so page by its answers.
    let mut missed_after = 0;
    // The first reload catches anything that arrived while disconnected.
    let mut reload_at = Some(Instant::now());
    let (sender, mut outbox) = mpsc::unbounded_channel();
    *lock(&OUTBOX) = Some(sender);
    let mut unconfirmed = HashMap::new();
    let mut unanswered = HashMap::new();
    loop {
        let wake = async {
            tokio::select! {
                Some(outgoing) = outbox.recv() => Some(outgoing),
                _ = sleep_until(reload_at.unwrap_or_else(Instant::now)), if reload_at.is_some() => None,
            }
        };
        let event = socket.next(wake).await?;
        if let Event::Woken(Some(ToSocket::Request(request, reply))) = event {
            unanswered.insert(socket.request(&request).await?, reply);
            continue;
        }
        if let Event::Woken(Some(ToSocket::Message(outgoing))) = event {
            // The user was already told this one is unconfirmed, and may have sent it again.
            if outgoing.reply.is_closed() {
                continue;
            }
            let mut message = outgoing.message;
            let body = (outgoing.body)(&chat.crypt_key);
            let id = u32::try_from(message.thread_id).map_err(|_| "Unknown recipient.".to_string());
            match body.and_then(|body| Ok((id?, body))) {
                Ok((id, body)) => {
                    let sent_at = mobile::unix_ms() as i64;
                    let to = Recipient { id, is_group: message.is_group, message_id: sent_at };
                    let seq = socket.send_message(to, &body).await?;
                    message.cli_id = sent_at;
                    message.ts_ms = sent_at;
                    unconfirmed.insert(seq, (message, outgoing.reply));
                }
                Err(error) => {
                    let _ = outgoing.reply.send(Err(error));
                }
            }
            continue;
        }
        if let Event::Frame(frame) = event {
            if frame.is_answer && let Some(reply) = unanswered.remove(&frame.seq) {
                log::info!(
                    "Request answer: command={}, code={}, body={}",
                    frame.cmd,
                    frame.code,
                    describe_object(&frame.body)
                );
                let _ = reply.send(frame);
                continue;
            }
            if frame.is_answer && unconfirmed.contains_key(&frame.seq) {
                let code = match frame.code {
                    0 => frame.body["error_code"].as_i64().unwrap_or(0),
                    code => code as i64,
                };
                log::info!(
                    "Send answer: command={}, receipt={}, code={code}, body={}",
                    frame.cmd,
                    frame.is_receipt,
                    describe_object(&frame.body)
                );
                if (frame.is_receipt || code != 0)
                    && let Some((message, reply)) = unconfirmed.remove(&frame.seq)
                {
                    if code == 0 {
                        let _ = reply.send(Ok(()));
                        keep_pushed(env, &chat, vec![message]).map_err(SocketError::Lost)?;
                        reload_at = Some(Instant::now());
                    } else {
                        let _ = reply.send(Err("Zalo refused this message, so it was not sent. Try again later.".to_string()));
                    }
                }
                continue;
            }
            if frame.is_receipt {
                continue;
            }
            let mut is_message = socket::is_message_command(frame.cmd);
            log::info!("Pushed command {}, message={is_message}", frame.cmd);
            if socket::is_one_to_one_command(frame.cmd) {
                let messages = mobile::parse_pushed_messages(&frame, chat.uid, &chat.crypt_key);
                log::info!(
                    "Pushed messages: {}, code={}, body={}",
                    messages.len(),
                    frame.code,
                    describe_object(&frame.body)
                );
                is_message |= !messages.is_empty();
                let newest = messages.iter().map(|message| message.id).max().unwrap_or(0);
                let more = json_flag(&frame.body, "more")
                    || json_flag(&frame.body, "hasMore")
                    || messages.len() >= socket::MISSED_PAGE;
                keep_pushed(env, &chat, messages).map_err(SocketError::Lost)?;
                if frame.cmd == socket::CMD_MISSED && more && newest > missed_after {
                    missed_after = newest;
                    socket.request_missed(missed_after, false).await?;
                }
            }
            if is_message {
                reload_at.get_or_insert(Instant::now() + Duration::from_millis(300));
            }
            continue;
        }
        // shortcut: every push reloads the whole inbox; show pushed messages directly if busy groups make this slow.
        reload_at = match finish_load_messages(env.clone()).await {
            Ok((items, note, true)) => {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    if ui.get_signed_in() {
                        ui.set_load_failed(false);
                        show_messages(&ui, items, note);
                    }
                });
                None
            }
            Ok((_, note, false)) | Err(note) => {
                log::warn!("Live reload failed: {note}");
                let _ = weak.upgrade_in_event_loop(|ui| {
                    ui.set_load_failed(true);
                    if ui.get_signed_in() && !ui.get_busy() {
                        ui.set_status("New messages could not be loaded. Trying again soon.".into());
                        ui.set_error(false);
                    }
                });
                Some(Instant::now() + Duration::from_secs(10))
            }
        };
    }
}

/// Sends one message over the open chat socket. `Ok` only when Zalo confirmed it.
async fn deliver(message: ChatMessage, body: BuildBody) -> Result<(), String> {
    let (reply, answer) = oneshot::channel();
    let outbox = lock(&OUTBOX).clone();
    let message = ToSocket::Message(Outgoing { message, body, reply });
    if !outbox.is_some_and(|outbox| outbox.send(message).is_ok()) {
        return Err("Not connected to Zalo, so nothing was sent. Try again in a moment.".to_string());
    }
    match timeout(Duration::from_secs(20), answer).await {
        Ok(Ok(result)) => result,
        _ => Err("Zalo did not confirm this message. Check the chat before sending it again.".to_string()),
    }
}

/// Asks Zalo something over the open chat socket.
async fn ask(request: OutgoingBody) -> Result<Frame, String> {
    let (reply, answer) = oneshot::channel();
    let outbox = lock(&OUTBOX).clone();
    if !outbox.is_some_and(|outbox| outbox.send(ToSocket::Request(request, reply)).is_ok()) {
        return Err("Not connected to Zalo. Try again in a moment.".to_string());
    }
    match timeout(Duration::from_secs(20), answer).await {
        Ok(Ok(frame)) => Ok(frame),
        _ => Err("Zalo did not answer. Try again in a moment.".to_string()),
    }
}

/// The IDs of the user's sticker packs, in their order.
pub async fn sticker_packs() -> Result<Vec<i32>, String> {
    mobile::parse_sticker_packs(&ask(mobile::sticker_packs_request()).await?)
}

/// The name and stickers of one of the packs from `sticker_packs`; do not ask for any other pack.
pub async fn sticker_pack(pack: i32) -> Result<(String, Vec<Sticker>), String> {
    if pack == 0 {
        return Ok(("Built-in stickers".to_string(), mobile::built_in_stickers()));
    }
    let (name, stickers) = tokio::join!(
        ask(mobile::sticker_pack_request(pack)),
        ask(mobile::stickers_request(pack)),
    );
    let stickers = mobile::parse_stickers(&stickers?, pack)?;
    // The stickers can be used without the pack's name.
    let name = name.and_then(|answer| mobile::parse_sticker_pack_name(&answer));
    Ok((name.unwrap_or_else(|_| "Stickers".to_string()), stickers))
}

/// Sends a sticker once. `Ok` only when Zalo confirmed it.
pub async fn send_sticker(thread_id: i64, is_group: bool, sticker: Sticker) -> Result<(), String> {
    let message = ChatMessage {
        id: 0,
        cli_id: 0,
        thread_id,
        is_group,
        is_self: true,
        ts_ms: 0,
        sender_name: String::new(),
        text: "[Sticker]".to_string(),
        kind: "chat.sticker".to_string(),
        picture: sticker.picture_url(),
    };
    deliver(message, Box::new(move |_| Ok(mobile::outgoing_sticker(&sticker, is_group)))).await
}

/// Uploads a photo or file from the phone, then sends its message to the chat. A file goes
/// unchanged, so the caller must show `media::FILE_NOTE` and the name before calling this.
/// `progress` gets the bytes uploaded so far and the total; at the total only Zalo's confirmation is
/// missing. To cancel, drop the future before that. `Ok` only when Zalo confirmed the message; an
/// error is for the user, and nothing is sent again by itself.
#[expect(dead_code, reason = "the app has no file picker yet")]
async fn send_media(
    env: &Env,
    path: PathBuf,
    send_as: SendAs,
    thread_id: i64,
    is_group: bool,
    progress: impl Fn(u64, u64),
) -> Result<(), String> {
    let chat = read_chat_session(env)?;
    let mut media = tokio::task::spawn_blocking(move || media::read(&path, send_as))
        .await
        .map_err(|error| crashed("File", &error))??;
    let uploaded =
        MobileClient::new()?.upload(&chat, thread_id, is_group, &mut media, progress).await?;
    let body = media::outgoing_media(&media, &uploaded, is_group)?;
    let (kind, picture) = match media.kind {
        Kind::Photo { .. } => ("chat.photo", uploaded.url),
        Kind::File { .. } => ("chat.file", String::new()),
    };
    if !is_current_session(env, &chat) {
        return Err("The account changed, so nothing was sent.".to_string());
    }
    let message = ChatMessage {
        id: 0,
        cli_id: 0,
        thread_id,
        is_group,
        is_self: true,
        ts_ms: 0,
        sender_name: String::new(),
        text: String::new(),
        kind: kind.to_string(),
        picture,
    };
    deliver(message, Box::new(move |_| Ok(body))).await
}

fn send_message(ui: &AppWindow, thread_id: SharedString, is_group: bool, text: &str) {
    let (Ok(id), text) = (thread_id.parse::<i64>(), text.trim().to_string()) else {
        return;
    };
    if text.is_empty() || ui.get_sending() || !ui.get_signed_in() {
        return;
    }
    ui.set_sending(true);
    ui.set_draft(SharedString::default());
    ui.set_send_note(SharedString::default());
    let open = ui.get_open_thread();
    let title = open.title;
    if let Some(rows) = open.messages.as_any().downcast_ref::<VecModel<ThreadMessage>>() {
        push_sending(rows, text.as_str().into());
    }
    SENDING.set(Some((thread_id.clone(), text.as_str().into())));
    let weak = ui.as_weak();
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let message = ChatMessage {
                id: 0,
                cli_id: 0,
                thread_id: id,
                is_group,
                is_self: true,
                ts_ms: 0,
                sender_name: String::new(),
                text: text.clone(),
                kind: "webchat".to_string(),
                picture: String::new(),
            };
            let body = text.clone();
            let result = deliver(
                message,
                Box::new(move |crypt_key| mobile::outgoing_text(&body, is_group, crypt_key)),
            )
            .await;
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_sending(false);
                if SENDING.take().is_none() {
                    return; // logged out meanwhile
                }
                let open = ui.get_open_thread();
                let still_open = open.thread_id == thread_id;
                let item = if still_open {
                    Some(open)
                } else {
                    ui.get_messages().iter().find(|item| item.thread_id == thread_id)
                };
                if let Some(item) = item {
                    // The reload that follows a sent message replaces the whole list.
                    finish_sending(&item.messages, result.is_ok());
                }
                if let Err(error) = result {
                    log::warn!("Message not sent: {error}");
                    // Put it back in front of anything typed meanwhile.
                    let put_back = |draft: SharedString| -> SharedString {
                        format!("{text} {draft}").trim_end().into()
                    };
                    let named = format!("Message to {title}: {error}");
                    if still_open {
                        ui.set_draft(put_back(ui.get_draft()));
                        ui.set_send_note(error.into());
                    } else {
                        DRAFTS.with_borrow_mut(|drafts| {
                            let draft = drafts.remove(&thread_id).unwrap_or_default();
                            drafts.insert(thread_id, put_back(draft));
                        });
                        ui.set_send_note(named.as_str().into());
                    }
                    ui.set_status(named.into());
                    ui.set_error(true);
                }
            });
        });
}

/// Remembers on this phone that the open conversation was read. Zalo is not told.
fn mark_opened(ui: &AppWindow, env: Env) {
    let open = ui.get_open_thread();
    let (true, Ok(id)) = (open.unread, open.thread_id.parse::<i64>()) else {
        return;
    };
    let rows = ui.get_messages();
    if let Some((row, mut item)) =
        rows.iter().enumerate().find(|(_, item)| item.thread_id == open.thread_id)
    {
        item.unread = false;
        rows.set_row_data(row, item);
    }
    RUNTIME.get().expect("runtime is initialized").spawn_blocking(move || {
        let mut history = lock(&HISTORY);
        if history.mark_opened(id) {
            save_history(&env, &history);
        }
    });
}

fn load_members(weak: slint::Weak<AppWindow>, env: Env, group_id: &str) {
    let (Some(ui), Ok(group_id)) = (weak.upgrade(), group_id.parse::<i64>()) else {
        return;
    };
    if ui.get_busy() || !ui.get_signed_in() {
        return;
    }
    ui.set_busy(true);
    ui.set_members(ModelRc::default());
    ui.set_members_error(false);
    ui.set_members_note("Loading members...".into());
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let result = tokio::spawn(async move {
                let chat = read_chat_session(&env)?;
                MobileClient::new()?.chat_group_members(&chat, group_id).await
            })
            .await
            .unwrap_or_else(|error| Err(crashed("Member", &error)));
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    apply_event(&ui, UiEvent::Members(result));
                }
            });
        });
}

/// Loads the next older page of a group or My Cloud when the user nears the top of the thread.
fn load_older(ui: &AppWindow, env: Env, thread_id: SharedString, is_group: bool) {
    let Ok(id) = thread_id.parse::<i64>() else {
        return;
    };
    if ui.get_older_loading() || !ui.get_signed_in() {
        return;
    }
    ui.set_older_loading(true);
    ui.set_older_failed(false);
    let weak = ui.as_weak();
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let result = tokio::spawn(finish_load_older(env.clone(), id, is_group))
                .await
                .unwrap_or_else(|error| Err(crashed("Older-message", &error)));
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_older_loading(false);
                let mut open = ui.get_open_thread();
                let still_open = open.thread_id == thread_id;
                match result {
                    Ok((messages, more)) => {
                        let messages = thread_messages(&thread_id, &messages);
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
                    Err(error) => {
                        log::warn!("Could not load older messages: {error}");
                        ui.set_older_failed(still_open);
                    }
                }
                // Another conversation was opened meanwhile and its own request was skipped.
                let open = ui.get_open_thread();
                if !still_open && open.loads_older {
                    load_older(&ui, env, open.thread_id, !open.group_id.is_empty());
                }
            });
        });
}

/// The conversation with its new messages, and whether Zalo may have even older ones.
async fn finish_load_older(
    env: Env,
    thread_id: i64,
    is_group: bool,
) -> Result<(Vec<ChatMessage>, bool), String> {
    let chat = read_chat_session(&env)?;
    let client = MobileClient::new()?;
    // A page can hold only reactions, which are not shown, so look a little further.
    for page in 0..10 {
        if page > 0 {
            sleep(Duration::from_millis(400)).await;
        }
        let (cli_id, id) = {
            let history = lock(&HISTORY);
            (history.uid == chat.uid).then(|| history.cursor(thread_id)).flatten()
        }
        .ok_or("the conversation is not saved yet; refresh first")?;
        let data = if is_group {
            client.chat_mfetch(&chat, thread_id, cli_id, id).await?
        } else {
            client.chat_femc(&chat, cli_id, id).await?
        };
        let older =
            mobile::parse_older_page(&data, thread_id, is_group, chat.uid, &chat.crypt_key)?;
        let oldest_id = older.oldest_id.unwrap_or(id);
        let finished = !older.has_more || oldest_id >= id;
        log::info!(
            "Older page: {} messages, group={is_group}, finished={finished}, reply={}",
            older.messages.len(),
            describe_object(&data)
        );
        let mut history = lock(&HISTORY);
        if history.uid != chat.uid || !is_current_session(&env, &chat) {
            return Err("the account changed".to_string());
        }
        let added = history.add_older(thread_id, id, older.messages, oldest_id, finished);
        save_history(&env, &history);
        if added || finished {
            return Ok((history.thread(thread_id), !finished));
        }
    }
    Ok((lock(&HISTORY).thread(thread_id), true))
}

/// Saves one-to-one messages from the socket and returns the newest saved ID.
fn keep_pushed(
    env: &Env,
    chat: &mobile::ChatSession,
    messages: Vec<ChatMessage>,
) -> Result<i64, String> {
    let mut history = lock(&HISTORY);
    if !is_current_session(env, chat) {
        return Err("the account changed".to_string());
    }
    open_history(&mut history, env, chat.uid)?;
    let held = history.messages.clone();
    history.add_pushed(messages);
    if history.messages != held {
        save_history(env, &history);
    }
    Ok(history.newest_pushed())
}

/// How the account protects its backup, as Zalo said at sign-in.
fn backup_lock(env: &Env) -> Option<i64> {
    let text = read_text(&env.data_dir.join(SESSION_FILE)).ok()??;
    let saved: SavedSession = serde_json::from_str(&text).ok()?;
    mobile::value_to_i64(&saved.data["user_data_protection"]["encryption_type"])
}

/// Adds the one-to-one messages of the official app's last backup to the saved messages.
async fn finish_restore(env: &Env, code: &str) -> Result<String, String> {
    let chat = read_chat_session(env)?;
    let (encrypt_type, code) = backup::access_code(code, backup_lock(env), chat.uid)?;
    let client = MobileClient::new()?;
    let info = client.chat_backup_info(&chat).await?["cross"].take();
    let url = info["url"].as_str().filter(|url| !url.is_empty()).ok_or("Zalo has no backup.")?;
    if mobile::value_to_i64(&info["uid"]) != Some(chat.uid) {
        return Err("The backup belongs to another account.".to_string());
    }
    if mobile::value_to_i64(&info["encrypted_version"]) != Some(1) {
        return Err("This kind of backup is not supported. Make a new one in Zalo.".to_string());
    }
    let details = match &info["db_info"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        details => details.clone(),
    };
    // Without this list, chats the user hid would be restored in plain sight.
    let hidden = details["hidden_chat"]
        .as_str()
        .ok_or("The backup does not say which chats are hidden.")?;
    let protection_key = backup::protection_key(&code, chat.uid);
    let answer = client
        .chat_backup_key(&chat, &backup::sha256_hex(&protection_key), encrypt_type)
        .await?;
    let key = backup::unlock_key(&answer, &protection_key)
        .ok_or("The backup key from Zalo could not be opened.")?;
    let unreadable = |reason| format!("Could not restore: {reason}.");
    let hidden = backup::hidden_chats(hidden, &key).map_err(unreadable)?;
    let file = client.chat_backup_file(&chat, url).await?;
    let restored = backup::read_messages(file, &key, chat.uid, &hidden).map_err(unreadable)?;

    let mut history = lock(&HISTORY);
    if !is_current_session(env, &chat) {
        return Err("the account changed".to_string());
    }
    open_history(&mut history, env, chat.uid)?;
    let found = restored.len();
    let added = history.add_restored(restored);
    log::info!("Backup: {found} one-to-one messages, {added} new, {} hidden chats", hidden.len());
    save_history(env, &history);
    Ok(format!("Restored {added} messages from the backup. "))
}

fn is_current_session(env: &Env, chat: &mobile::ChatSession) -> bool {
    read_chat_session(env)
        .is_ok_and(|now| now.uid == chat.uid && now.session_key == chat.session_key)
}

/// Makes `history` this account's saved messages. An error means the file could not be read, so do not replace it.
fn open_history(history: &mut History, env: &Env, uid: i64) -> Result<(), String> {
    if history.uid == uid {
        return Ok(());
    }
    *history = History::read(&env.data_dir.join(HISTORY_FILE), uid)
        .map_err(|error| {
            log::error!("Could not read saved messages: {error}");
            "The messages saved on this phone could not be read. Close zrust, then open it again."
        })?;
    log::info!("Opened {} saved messages", history.messages.len());
    Ok(())
}

// shortcut: every change rewrites the whole file; use a database when it reaches several megabytes.
fn save_history(env: &Env, history: &History) {
    let path = env.data_dir.join(HISTORY_FILE);
    let draft = path.with_extension("tmp");
    // Renamed into place so being killed mid-write cannot lose messages Zalo no longer has.
    let saved = serde_json::to_vec(history)
        .map_err(std::io::Error::from)
        .and_then(|bytes| write_private(&draft, &bytes))
        .and_then(|()| std::fs::rename(&draft, &path));
    if let Err(error) = saved {
        log::error!("Could not save messages: {error}");
    }
}

fn clear_history(data_dir: &Path) -> std::io::Result<()> {
    let mut history = lock(&HISTORY);
    *history = History::default();
    let path = data_dir.join(HISTORY_FILE);
    for path in [path.with_extension("tmp"), path.with_extension("bad"), path] {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

fn read_saved_session(env: &Env) -> Result<SavedSession, String> {
    let unreadable = |error: String| {
        log::error!("Could not read the saved session: {error}");
        "The saved session could not be read. Log out, then sign in again.".to_string()
    };
    let text = read_text(&env.data_dir.join(SESSION_FILE))
        .map_err(|error| unreadable(error.to_string()))?
        .ok_or_else(|| "There is no saved session. Log out, then sign in again.".to_string())?;
    // The full error can quote a value from the file.
    serde_json::from_str(&text).map_err(|error| unreadable(format!("{:?}", error.classify())))
}

fn save_session(env: &Env, saved: &SavedSession) -> std::io::Result<()> {
    write_private(&env.data_dir.join(SESSION_FILE), &serde_json::to_vec_pretty(saved)?)
}

fn read_chat_session(env: &Env) -> Result<mobile::ChatSession, String> {
    let mut saved = read_saved_session(env)?;
    let (chat, zcid_changed) = build_chat_session(&mut saved, env)?;
    if zcid_changed {
        save_session(env, &saved).map_err(|error| {
            log::error!("Could not update the saved session: {error}");
            "zrust could not save to this phone. Free some space, then try again."
        })?;
    }
    Ok(chat)
}

/// The conversations, a note for the status line, and whether every request succeeded.
async fn finish_load_messages(env: Env) -> Result<(Vec<ChatPreview>, String, bool), String> {
    let chat = read_chat_session(&env)?;
    let client = MobileClient::new()?;
    let mut errors = Vec::new();
    let groups = match client.chat_groups(&chat).await {
        Ok(groups) => {
            log::info!("Loaded {} mobile groups", groups.len());
            groups
        }
        Err(error) => {
            errors.push(error);
            Vec::new()
        }
    };
    let group_ids: HashSet<i64> = groups.iter().map(|group| group.id).collect();
    let mut messages = Vec::new();
    let mut cursor_cli = 0i64;
    let mut cursor_glb = 0i64;
    for _ in 0..3 {
        match client.chat_femc(&chat, cursor_cli, cursor_glb).await {
            Ok(data) => {
                let page =
                    mobile::parse_chat_messages(&data, chat.uid, &group_ids, &chat.crypt_key);
                let has_more = json_flag(&data, "hasMore");
                log::info!(
                    "FEMC page: {} messages, hasMore={}",
                    page.len(),
                    has_more
                );
                let mut next_cli = cursor_cli;
                let mut next_glb = cursor_glb;
                for message in &page {
                    next_cli = next_cli.max(message.cli_id);
                    next_glb = next_glb.max(message.id);
                }
                messages.extend(page);
                let progressed = next_cli > cursor_cli || next_glb > cursor_glb;
                cursor_cli = next_cli;
                cursor_glb = next_glb;
                if !has_more || !progressed {
                    break;
                }
            }
            Err(error) => {
                errors.push(error);
                break;
            }
        }
    }
    // Only the newest messages of each thread: `lastSeenMsgs` in the preload can sit before a hole.
    let mut latest = Vec::new();
    let from_femc = messages.clone();
    let group_params: Vec<(i64, i64, i64)> =
        groups.iter().map(|group| (group.id, 1, 1)).collect();
    let single_threads: HashSet<i64> = messages
        .iter()
        .filter(|message| !message.is_group)
        .map(|message| message.thread_id)
        .collect();
    let single_params: Vec<(i64, i64)> =
        single_threads.iter().map(|uid| (*uid, 1)).collect();
    if !group_params.is_empty() || !single_params.is_empty() {
        match client
            .chat_preload(&chat, &group_params, &single_params)
            .await
        {
            Ok(data) => {
                let page =
                    mobile::parse_chat_messages(&data, chat.uid, &group_ids, &chat.crypt_key);
                log::info!("Preload page: {} messages", page.len());
                messages.extend(page);
                if let Some(last) = data.get("lastMsgs") {
                    latest =
                        mobile::parse_chat_messages(last, chat.uid, &group_ids, &chat.crypt_key);
                }
            }
            Err(error) => errors.push(error),
        }
    }
    let thread_count: HashSet<i64> = messages.iter().map(|message| message.thread_id).collect();
    log::info!(
        "Parsed {} messages across {} threads",
        messages.len(),
        thread_count.len()
    );
    latest.extend(from_femc);
    let mut items;
    {
        // Locked throughout so an older page that arrives meanwhile is not overwritten.
        let mut history = lock(&HISTORY);
        if let Err(error) = open_history(&mut history, &env, chat.uid) {
            errors.push(error);
        }
        messages.extend(history.messages.iter().cloned());
        items = mobile::build_chat_previews(messages, &groups, usize::MAX);
        // Without the group list, group messages can be filed under their sender, so do not keep them.
        if errors.is_empty() && is_current_session(&env, &chat) {
            let mut next = history.clone();
            next.note_latest(&latest);
            next.messages = items.iter().flat_map(|item| item.messages.clone()).collect();
            next.start_unread();
            if next != *history {
                *history = next;
                save_history(&env, &history);
            }
        }
        for item in &mut items {
            item.messages.retain(|message| history.shows(message));
            let id = item.thread_id;
            if let Some(name) = history.names.get(&id).filter(|_| is_unnamed(item)) {
                item.title.clone_from(name);
            }
        }
    }
    let (with, without): (Vec<_>, Vec<_>) = items
        .iter()
        .flat_map(|item| &item.messages)
        .filter(|message| matches!(message.kind.as_str(), "chat.photo" | "chat.sticker"))
        .partition(|message| !message.picture.is_empty());
    log::info!("Photos and stickers: {} with an address, {} without", with.len(), without.len());
    items.truncate(50);
    let mut names = HashMap::new();
    let mut missed = 0;
    for preview in items.iter_mut().filter(|item| is_unnamed(item)) {
        if missed >= 10 {
            break;
        }
        match client.chat_profile_name(&chat, preview.thread_id).await {
            Ok(name) if !name.trim().is_empty() => {
                preview.title = name.trim().to_string();
                names.insert(preview.thread_id, preview.title.clone());
            }
            Ok(_) => missed += 1,
            Err(error) => {
                missed += 1;
                log::warn!("Could not resolve a conversation title: {error}");
            }
        }
    }
    if !names.is_empty() {
        log::info!("Names looked up: {} found, {missed} missing", names.len());
        let mut history = lock(&HISTORY);
        if history.uid == chat.uid && is_current_session(&env, &chat) {
            history.names.extend(names);
            save_history(&env, &history);
        }
    }
    if items.is_empty() && !errors.is_empty() {
        return Err(errors.swap_remove(0));
    }
    let note = match errors.first() {
        Some(error) => format!("Some messages could not be loaded. {error}"),
        None if items.is_empty() => "No recent conversations.".to_string(),
        None => String::new(),
    };
    Ok((items, note, errors.is_empty()))
}

fn is_unnamed(item: &ChatPreview) -> bool {
    !item.is_group && item.title == mobile::UNKNOWN_CONTACT
}

fn build_chat_session(
    saved: &mut SavedSession,
    env: &Env,
) -> Result<(mobile::ChatSession, bool), String> {
    let mut device = MobileDevice::new(&env.advertising_id, "")?;
    let mut zcid_changed = false;
    if saved.zcid.trim().is_empty() {
        saved.zcid = device.zcid.clone();
        zcid_changed = true;
        log::warn!("Saved session had no zcid; using a generated one for chat.");
    } else {
        device.zcid = saved.zcid.trim().to_string();
    }
    let uid = mobile::extract_text(&saved.data, &["user_id", "userId", "uid"])
        .and_then(|value| value.trim().parse::<i64>().ok())
        .or_else(|| saved.uid.trim().parse::<i64>().ok())
        .ok_or_else(|| "The saved session is incomplete. Log out, then sign in again.".to_string())?;
    let session_key = if saved.session_key.trim().is_empty() {
        mobile::extract_text(&saved.data, &["session_key", "sessionKey"]).unwrap_or_default()
    } else {
        saved.session_key.clone()
    };
    if session_key.is_empty() {
        return Err("The saved session is incomplete. Log out, then sign in again.".to_string());
    }
    let crypt_key = saved
        .data
        .get("CrypKey")
        .and_then(Value::as_str)
        .and_then(|value| {
            base64::engine::general_purpose::STANDARD
                .decode(value.trim())
                .ok()
                .or_else(|| {
                    base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode(value.trim())
                        .ok()
                })
        })
        .filter(|key| key.len() == 16)
        .unwrap_or_default();
    if crypt_key.is_empty() {
        log::warn!("Saved session has no usable CrypKey; message text may be unreadable.");
    }
    Ok((
        mobile::ChatSession {
            uid,
            session_key,
            zcid: device.zcid,
            crypt_key,
            user_agent: device.user_agent,
            socket: SocketConfig::from_session(&saved.data),
        },
        zcid_changed,
    ))
}

fn json_flag(value: &Value, key: &str) -> bool {
    value
        .get(key)
        .map(|value| {
            value.as_bool().unwrap_or_else(|| {
                value.as_i64().unwrap_or(0) != 0
                    || value
                        .as_str()
                        .map(|text| text == "1" || text.eq_ignore_ascii_case("true"))
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn validate_input(
    ui: &AppWindow,
    attempt: &Arc<Mutex<Attempt>>,
    step: Step,
) -> Result<(), String> {
    let phone = ui.get_phone().trim().to_string();
    let password = ui.get_password().to_string();
    if phone.is_empty() || password.is_empty() {
        return Err("Enter your phone number and password.".into());
    }
    match step {
        Step::Fresh => Ok(()),
        Step::Question => {
            let state = lock(attempt);
            let question = state
                .question
                .as_ref()
                .ok_or_else(|| INTERRUPTED.to_string())?;
            let required = question.answer_type.max(1);
            if state.selected_count() < required {
                return Err(if required == 1 {
                    "Select an answer.".into()
                } else {
                    format!("Select {required} answers.")
                });
            }
            Ok(())
        }
        Step::Captcha => {
            if lock(attempt).captcha_answer.trim().is_empty() {
                return Err("Enter the characters in the image.".into());
            }
            Ok(())
        }
    }
}

async fn finish_attempt(
    step: Step,
    phone: String,
    password: String,
    attempt: Arc<Mutex<Attempt>>,
    env: Env,
) -> UiEvent {
    let mut state = lock(&attempt).clone();
    let api = match MobileClient::new() {
        Ok(api) => api,
        Err(error) => {
            return UiEvent::Failed { message: error };
        }
    };

    if step == Step::Fresh {
        let device_id = match api.register_device(&env.advertising_id).await {
            Ok(device_id) => device_id,
            Err(error) => return UiEvent::Failed { message: error },
        };
        log::info!("Registered mobile device identity");
        let device = match MobileDevice::new(&env.advertising_id, &device_id) {
            Ok(device) => device,
            Err(error) => return UiEvent::Failed { message: error },
        };
        state.device = Some(device);
        state.mode = Mode::Password;
    } else if state.device.is_none() {
        return UiEvent::Failed {
            message: INTERRUPTED.to_string(),
        };
    }

    let device = state
        .device
        .as_ref()
        .expect("device was checked above")
        .clone();
    let phone_e164 = mobile::normalize_phone(&phone);
    let captcha_value = if step == Step::Captcha {
        state.captcha_answer.trim().to_string()
    } else {
        String::new()
    };

    let response = match state.mode {
        Mode::Password => {
            api.login_password(
                &device,
                &phone_e164,
                &password,
                state.question.as_ref(),
                &state.answer_value(),
                &captcha_value,
                &state.captcha_token,
            )
            .await
        }
        Mode::Question => {
            let Some(question) = state.question.as_ref() else {
                return UiEvent::Failed {
                    message: INTERRUPTED.to_string(),
                };
            };
            api.active_password_with_question(
                &device,
                &phone_e164,
                &password,
                question,
                &state.answer_value(),
                &state.pwd_token,
                &captcha_value,
                &state.captcha_token,
            )
            .await
        }
        Mode::VerifyAccount => {
            api.verify_account(
                &device,
                &phone_e164,
                &password,
                &state.verification_token,
                &state.pwd_token,
                &captcha_value,
                &state.captcha_token,
            )
            .await
        }
        Mode::H5 => {
            let Some(h5) = state.h5.as_ref() else {
                return UiEvent::Failed {
                    message: INTERRUPTED.to_string(),
                };
            };
            let Some(question) = state.question.as_ref() else {
                return UiEvent::Failed {
                    message: INTERRUPTED.to_string(),
                };
            };
            let answers = state.selected_ids();
            let h5_response = match api
                .h5_answer(
                    &device.user_agent,
                    &h5.secure_url,
                    &h5.session_token,
                    &question.question_type,
                    &answers,
                )
                .await
            {
                Ok(response) => response,
                Err(error) => return UiEvent::Failed { message: error },
            };
            log_question_shape("H5 answer", &h5_response);
            let token = mobile::extract_text(
                &h5_response,
                &[
                    "access_token",
                    "accessToken",
                    "verificationToken",
                    "verification_token",
                ],
            )
            .unwrap_or_default();
            if token.is_empty() {
                let rejection = mobile::h5_rejection(&h5_response);
                let h5 = h5.clone();
                return match ask_h5_question(&api, &device, &mut state, h5, rejection.clone()).await
                {
                    Ok(event) => {
                        *lock(&attempt) = state;
                        event
                    }
                    Err(error) => UiEvent::Failed {
                        message: format!(
                            "{} Another question could not be loaded. {error}",
                            rejection.unwrap_or_default()
                        )
                        .trim_start()
                        .to_string(),
                    },
                };
            }
            state.verification_token = token;
            state.mode = Mode::VerifyAccount;
            // Keep the accepted answer now so a network error below does not lose it.
            *lock(&attempt) = state.clone();
            api.verify_account(
                &device,
                &phone_e164,
                &password,
                &state.verification_token,
                &state.pwd_token,
                &captcha_value,
                &state.captcha_token,
            )
            .await
        }
    };

    match response {
        Ok(response) => {
            log::info!("Zalo mobile login response code: {}", response.code);
            let event = handle_response(
                response,
                &mut state,
                api,
                device,
                phone_e164,
                env,
            )
            .await;
            if matches!(event, UiEvent::SignedIn { .. }) {
                *lock(&attempt) = Attempt::default();
            } else {
                *lock(&attempt) = state;
            }
            event
        }
        Err(error) => UiEvent::Failed { message: error },
    }
}

async fn handle_response(
    response: mobile::MobileResponse,
    state: &mut Attempt,
    api: MobileClient,
    device: MobileDevice,
    phone_e164: String,
    env: Env,
) -> UiEvent {
    if response.code == 0 {
        if let Some(data) = response.data.as_ref() {
            let session_key = mobile::extract_text(data, &["session_key", "sessionKey"])
                .unwrap_or_default();
            if !session_key.is_empty() {
                return save_signed_in(data, &phone_e164, &env, &device.zcid);
            }
        }
    }

    if let Some(data) = response.data.as_ref() {
        if let Some((secure_url, session_token)) = mobile::h5_challenge(data) {
            if let Some(token) = mobile::extract_text(data, &["pwd_token", "password_token", "token"])
            {
                if !token.is_empty() {
                    state.pwd_token = token;
                }
            }
            let h5 = H5State {
                secure_url,
                session_token,
            };
            return ask_h5_question(&api, &device, state, h5, None)
                .await
                .unwrap_or_else(|message| UiEvent::Failed { message });
        }

        if let Some(question) = mobile::parse_native_question(data) {
            log::info!(
                "Native security question requested ({} choices, answer_type={})",
                question.choices.len(),
                question.answer_type
            );
            if let Some(token) = mobile::extract_text(data, &["pwd_token", "password_token", "token"])
            {
                if !token.is_empty() {
                    state.pwd_token = token;
                }
            }
            let title = question.content.clone();
            let message = question_hint(&question);
            let choices = question.choices.clone();
            let required = question.answer_type;
            state.mode = Mode::Question;
            state.h5 = None;
            state.selected = vec![false; choices.len()];
            state.question = Some(question);
            return UiEvent::AskQuestion {
                title,
                message,
                choices,
                required,
                rejection: None,
            };
        }

        if let Some((bitmap, token)) = mobile::captcha_from_data(data) {
            let bytes = match base64::engine::general_purpose::STANDARD.decode(bitmap) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return UiEvent::Failed {
                        message: unreadable_captcha(&error),
                    };
                }
            };
            match image::load_from_memory(&bytes) {
                Ok(image) => {
                    let rgba = image.to_rgba8();
                    let (width, height) = rgba.dimensions();
                    state.captcha_token = token;
                    state.captcha_answer.clear();
                    return UiEvent::AskCaptcha {
                        width,
                        height,
                        rgba: rgba.into_raw(),
                    };
                }
                Err(error) => {
                    return UiEvent::Failed {
                        message: unreadable_captcha(&error),
                    };
                }
            }
        }
    }

    if response.code == 0 {
        return UiEvent::Failed {
            message: "Zalo accepted the password but did not finish the sign-in. Try again."
                .to_string(),
        };
    }
    UiEvent::Failed {
        message: response.error_text(),
    }
}

fn unreadable_captcha(error: &dyn std::fmt::Display) -> String {
    log::error!("Could not read the captcha: {error}");
    "zrust could not show Zalo's captcha. Try again.".to_string()
}

/// Loads the current H5 question, which also replaces the list after a rejected answer.
async fn ask_h5_question(
    api: &MobileClient,
    device: &MobileDevice,
    state: &mut Attempt,
    h5: H5State,
    rejection: Option<String>,
) -> Result<UiEvent, String> {
    let response = api
        .h5_question(&device.user_agent, &h5.secure_url, &h5.session_token)
        .await?;
    log_question_shape("H5", &response);
    let question = mobile::parse_h5_question(&response)
        .ok_or("Zalo asked for a security check that zrust does not support. Try signing in again.")?;
    let title = question.content.clone();
    let message = question_hint(&question);
    let choices = question.choices.clone();
    let required = question.answer_type;
    state.mode = Mode::H5;
    state.h5 = Some(h5);
    state.selected = vec![false; choices.len()];
    state.question = Some(question);
    Ok(UiEvent::AskQuestion {
        title,
        message,
        choices,
        required,
        rejection,
    })
}

fn save_signed_in(data: &Value, phone_num: &str, env: &Env, zcid: &str) -> UiEvent {
    let session_key =
        mobile::extract_text(data, &["session_key", "sessionKey"]).unwrap_or_default();
    let uid = mobile::extract_text(data, &["user_id", "userId", "uid"]).unwrap_or_default();
    let display_name =
        mobile::extract_text(data, &["display_name", "displayName", "zaloName"]).unwrap_or_default();
    let saved = SavedSession {
        uid: if uid.is_empty() { phone_num.to_string() } else { uid },
        display_name,
        phone_num: phone_num.to_string(),
        session_key,
        zcid: zcid.to_string(),
        data: data.clone(),
    };
    // Every later request reads the saved session, so without it nothing would load.
    if let Err(error) = save_session(env, &saved) {
        log::error!("Could not save the session: {error}");
        return UiEvent::Failed {
            message: "zrust could not save the sign-in on this phone. Free some space, then try again."
                .to_string(),
        };
    }
    log::info!("Mobile sign-in succeeded");
    UiEvent::SignedIn { account: saved.account_name().to_string() }
}

fn apply_event(ui: &AppWindow, event: UiEvent) {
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
fn push_sending(rows: &VecModel<ThreadMessage>, text: SharedString) {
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

// shortcut: a sent one-to-one message can show twice until the next reload, if one finishes just before
// `SENDING` is cleared; match them by client ID if it is noticed.
fn thread_messages(thread_id: &str, messages: &[ChatMessage]) -> ModelRc<ThreadMessage> {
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

fn show_messages(ui: &AppWindow, items: Vec<ChatPreview>, note: String) {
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
fn retry_pictures(ui: &AppWindow) {
    PICTURES.with_borrow_mut(|pictures| pictures.retain(|(_, picture)| !matches!(picture, Picture::Failed)));
    ui.set_picture_version(ui.get_picture_version() + 1);
}

fn question_hint(question: &Question) -> String {
    let mut lines = Vec::new();
    if !question.note.trim().is_empty() {
        lines.push(question.note.trim().to_string());
    }
    match question.answer_type {
        0 => {}
        1 => lines.push("Select 1 answer.".to_string()),
        count => lines.push(format!("Select {count} answers.")),
    }
    lines.join("\n")
}

fn log_question_shape(label: &str, value: &Value) {
    log::info!("{label} response: {}", describe_object(value));
    if let Some(data) = value.get("data") {
        log::info!("{label} data: {}", describe_object(data));
        if let Some(question) = data.get("question") {
            log::info!("{label} data.question: {}", describe_object(question));
        }
    }
    if let Some(question) = value.get("question") {
        log::info!("{label} question: {}", describe_object(question));
    }
}

fn describe_object(value: &Value) -> String {
    let Some(object) = value.as_object() else {
        return type_description(value);
    };
    object
        .iter()
        .map(|(key, value)| describe_field(key, value))
        .collect::<Vec<_>>()
        .join(", ")
}

fn describe_field(key: &str, value: &Value) -> String {
    match value {
        Value::Array(items) => match items.first() {
            Some(Value::Object(first)) => format!(
                "{key}[{}]{{{}}}",
                items.len(),
                first.keys().cloned().collect::<Vec<_>>().join(",")
            ),
            _ => format!("{key}[{}]", items.len()),
        },
        Value::Object(object) => format!(
            "{key}{{{}}}",
            object.keys().cloned().collect::<Vec<_>>().join(",")
        ),
        Value::String(text) if question_metadata_key(key) => {
            let text: String = text.chars().take(120).collect();
            format!("{key}={text:?}")
        }
        Value::String(text) => format!("{key}:str({})", text.chars().count()),
        // Session data holds numeric secrets such as ssPriKey, so only known-safe keys show a value.
        Value::Number(number) if question_metadata_key(key) => format!("{key}={number}"),
        Value::Number(_) => format!("{key}:number"),
        Value::Bool(flag) => format!("{key}={flag}"),
        Value::Null => format!("{key}=null"),
    }
}

fn type_description(value: &Value) -> String {
    match value {
        Value::Array(items) => format!("array({})", items.len()),
        Value::Object(object) => format!(
            "object{{{}}}",
            object.keys().cloned().collect::<Vec<_>>().join(",")
        ),
        Value::String(text) => format!("str({})", text.chars().count()),
        Value::Number(number) => format!("number({number})"),
        Value::Bool(flag) => format!("bool({flag})"),
        Value::Null => "null".to_string(),
    }
}

fn question_metadata_key(key: &str) -> bool {
    matches!(
        key,
        "message"
            | "content"
            | "title"
            | "text"
            | "note"
            | "description"
            | "hint"
            | "question"
            | "question_text"
            | "questionText"
            | "prompt"
            | "question_type"
            | "questionType"
            | "answer_type"
            | "answerType"
            | "choice"
            | "num_choice"
            | "numChoice"
            | "quantity"
            | "layout_type"
            | "layoutType"
            | "type"
            | "error_code"
            | "errorCode"
            | "error_message"
            | "errorMessage"
            | "error"
            | "step"
            | "help"
            | "subtitle"
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
