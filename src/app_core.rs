use crate::{
    backup,
    call::{self, Call},
    history::{self, History},
    media::{self, Kind, SendAs},
    mobile::{
        self, Card, ChatMessage, ChatPreview, Choice, Friend, GroupMembers, MobileClient, MobileDevice, Profile,
        Question, Reaction, Recall, Sticker,
    },
    relay,
    socket::{self, ChatSocket, Event, Frame, OutgoingBody, Recipient, SocketConfig, SocketError},
    sound::{self, FRAME, Media, Sound},
    store::{read_text, write_private},
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock},
    time::{Duration, SystemTime},
};
use tokio::{
    runtime::Runtime,
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep, sleep_until, timeout},
};


const INTERRUPTED: &str = "This sign-in was interrupted. Start over.";
const SESSION_FILE: &str = "zalo-session.json";
const DEVICE_ID_FILE: &str = "mobile-advertising-id";
const HISTORY_FILE: &str = "messages.json";
const FRIENDS_FILE: &str = "friends.json";
/// Zalo's app also asks for the friends at most once a day.
const FRIENDS_AGE_MS: i64 = 24 * 3_600_000;

static RUNTIME: OnceLock<Runtime> = OnceLock::new();
static LIVE: LazyLock<watch::Sender<Live>> = LazyLock::new(Default::default);
/// The account's messages, also saved in `HISTORY_FILE`.
static HISTORY: LazyLock<Mutex<History>> = LazyLock::new(Default::default);

/// Messages and requests for the open chat socket. Sending fails once that socket is closed.
static OUTBOX: Mutex<Option<mpsc::UnboundedSender<ToSocket>>> = Mutex::new(None);

const NOT_CONNECTED: &str = "Not connected to Zalo, so nothing was sent. Try again in a moment.";

/// Builds what goes over the socket, from the session's `CrypKey`.
type BuildBody = Box<dyn FnOnce(&[u8]) -> Result<OutgoingBody, String> + Send>;

enum ToSocket {
    Message(Outgoing),
    Request(Option<Recipient>, OutgoingBody, oneshot::Sender<Frame>),
    Call(CallCommand),
    /// Came through Firebase, and is handled as if this socket had brought it.
    Pushed(Frame),
}

/// What the user does with a call.
enum CallCommand {
    Start(i64),
    Accept,
    HangUp,
}

/// What is in `FRIENDS_FILE`.
#[derive(Serialize, Deserialize)]
struct SavedFriends {
    /// The account whose friends these are.
    uid: i64,
    loaded_ms: i64,
    friends: Vec<Friend>,
    /// As in `Flags`, but only those with a picture. Older files have none.
    #[serde(default)]
    strangers: HashMap<i64, String>,
}

/// Most people whose profile is asked for after one load of the inbox.
const STRANGERS_AT_ONCE: usize = 20;

struct Outgoing {
    /// Saved once Zalo confirms it. Its client ID and time are set when it is sent.
    message: ChatMessage,
    body: BuildBody,
    reply: oneshot::Sender<Result<(), String>>,
}

/// Most often that the inbox reloads while the app is not on screen, to spare the battery. Far less than
/// the ten seconds after a push: the new message can come after the first load.
const HIDDEN_RELOAD_GAP: Duration = Duration::from_secs(2);
/// The app was away for so long that the chat socket may be dead without a sign of it.
const LONG_AWAY: Duration = Duration::from_secs(60);

/// Decides whether the chat socket is open.
#[derive(Default)]
struct Live {
    visible: bool,
    /// Also while the app is not on screen, for notifications.
    stay_connected: bool,
    /// The same for a call. Set only by Android's service.
    in_call: bool,
    signed_in: bool,
}

impl Live {
    fn wanted(&self) -> bool {
        self.signed_in && (self.visible || self.stay_connected || self.in_call)
    }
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
    /// The choices of `question` are the ways to receive a code.
    TwoStep,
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
    two_step: Option<reqwest::Url>,
    code: String,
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

    /// The new selection, or `None` if there is no such choice.
    fn toggle(&mut self, index: usize) -> Option<Vec<bool>> {
        let selected = *self.selected.get(index)?;
        if self.question.as_ref()?.answer_type == 1 {
            self.selected.fill(false);
        }
        self.selected[index] = !selected;
        // A changed answer has to be sent again instead of reusing the old answer's token.
        if self.mode == Mode::VerifyAccount {
            self.mode = if self.two_step.is_some() { Mode::TwoStep } else { Mode::H5 };
            self.verification_token.clear();
        }
        Some(self.selected.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Fresh,
    Question,
    Code,
    Captcha,
}

/// What the interface is told, in order, from Rust threads. Texts are for the user.
pub enum UiEvent {
    Busy(bool),
    Status {
        text: String,
        error: bool,
    },
    AskQuestion {
        title: String,
        message: String,
        choices: Vec<Choice>,
        required: usize,
        rejection: Option<String>,
    },
    /// Which choices are selected now, in the order of the question.
    ChoicesSelected(Vec<bool>),
    /// Zalo sent a code the way the user chose. Submitting the same choice again sends another one.
    AskCode {
        /// The choice, in Zalo's words.
        way: String,
        /// How long Zalo's own page waits before it offers another code.
        wait_minutes: u32,
    },
    AskCaptcha {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    SignedIn {
        account: String,
    },
    /// The sign-in is back at the phone number and password.
    SignInCancelled,
    LoggingOut(bool),
    /// Everything of the account must leave the screen.
    SignedOut,
    /// Follows `SignedOut` when Zalo ended the session, not the user.
    SessionOver,
    /// Replaces the whole list, latest conversation first.
    Inbox(Vec<Conversation>),
    /// Whether the last load missed something, so the list can be out of date.
    LoadFailed(bool),
    /// The chat socket is open, so pictures that failed can be tried again.
    Connected,
    /// Whether new messages do not arrive by themselves.
    LiveDown(bool),
    /// The message is on its way, and `SendDone` follows. Until then `Inbox` and `Older` have it too.
    Sending {
        thread_id: i64,
        message: Message,
    },
    /// How much of a photo, video or file Zalo has. At the total only its confirmation is missing.
    UploadProgress {
        sent: u64,
        total: u64,
    },
    /// Without an error Zalo confirmed the message. With one, the text belongs back in the draft; it
    /// is empty if the message was not text.
    SendDone {
        thread_id: i64,
        text: String,
        error: Option<String>,
    },
    /// Bytes of the file or video so far. `total` is 0 if unknown.
    DownloadProgress {
        thread_id: i64,
        id: i64,
        ts_ms: i64,
        received: u64,
        total: u64,
    },
    /// Where the file or video of this message is, and a name to save it under. The sender chose what
    /// is in it. Not sent after `cancel_download` or signing out.
    DownloadDone {
        thread_id: i64,
        id: i64,
        ts_ms: i64,
        result: Result<(PathBuf, String), String>,
    },
    /// The answer to `recall` or `react`. Without an error Zalo confirmed it, and `Inbox` follows with the change.
    ChangeDone {
        thread_id: i64,
        error: Option<String>,
    },
    /// All messages of the conversation, and whether Zalo may have even older ones.
    Older {
        thread_id: i64,
        result: Result<(Vec<Message>, bool), String>,
    },
    Members(Result<GroupMembers, String>),
    /// The answer to `load_profile` with the same `id`.
    Profile {
        id: i64,
        result: Result<Profile, String>,
    },
    /// The answer to `load_friends`. With an error, the list from before, if there was one.
    Friends {
        friends: Vec<Friend>,
        error: Option<String>,
    },
    /// The voice call changed. There is one at a time, and none after `call::State::Ended`.
    Call(CallInfo),
    /// The user's packs. With an error only the built-in one, which needs nothing from Zalo.
    StickerPacks {
        packs: Vec<i32>,
        error: Option<String>,
    },
    /// The pack's name and stickers.
    StickerPack {
        pack: i32,
        result: Result<(String, Vec<Sticker>), String>,
    },
    /// The answer to `load_picture`; `None` if it failed.
    Picture {
        url: String,
        max_size: u32,
        picture: Option<image::RgbaImage>,
    },
    /// The sign-in step failed, but its question or captcha stays for another try.
    Failed {
        message: String,
    },
}

#[derive(Serialize)]
pub struct Conversation {
    pub id: i64,
    pub is_group: bool,
    pub title: String,
    /// Address of the picture of the group or person, or empty.
    pub avatar: String,
    pub preview: String,
    pub last_ts_ms: i64,
    pub unread: bool,
    pub loads_older: bool,
    /// Muted in Zalo at the moment.
    pub muted: bool,
    /// Oldest first.
    pub messages: Vec<Message>,
}

#[derive(Clone, Serialize)]
pub struct Message {
    /// 0 until Zalo gives the message one.
    pub id: i64,
    pub ts_ms: i64,
    /// Only set for other people's messages in a group.
    pub sender: String,
    /// Address of the sender's picture, if they are in the friends list the core holds.
    pub avatar: String,
    pub text: String,
    /// The first web address in it.
    pub link: String,
    /// Address of the photo or sticker.
    pub picture: String,
    /// What `download` can get.
    pub file: Option<FileInfo>,
    /// If it has parts, they hold all of `text`.
    pub card: Card,
    pub from_me: bool,
    /// Zalo has not confirmed it yet.
    pub sending: bool,
    /// Whether `recall` takes it.
    pub can_recall: bool,
    /// Whether `send_text` takes it as the message to reply to, and `react` takes it.
    pub can_reply: bool,
    /// What this message replies to.
    pub quote: Option<QuoteInfo>,
    /// The most frequent first.
    pub reactions: Vec<ReactionCount>,
}

#[derive(Clone, PartialEq)]
pub struct CallInfo {
    /// The other person.
    pub peer: i64,
    pub outgoing: bool,
    pub state: call::State,
    /// Zalo's own words when it refused the call, or empty.
    pub refusal: String,
}

#[derive(Clone, Serialize)]
pub struct ReactionCount {
    pub emoji: String,
    /// How many people.
    pub count: usize,
    /// Whether the user is one of them.
    pub mine: bool,
}

#[derive(Clone, Serialize)]
pub struct QuoteInfo {
    /// Can be empty.
    pub sender: String,
    /// Short, and for anything but text only its kind.
    pub text: String,
    pub from_me: bool,
}

/// The sender chose all of it.
#[derive(Clone, Serialize)]
pub struct FileInfo {
    pub name: String,
    /// In bytes, 0 if unknown.
    pub size: u64,
    pub video: bool,
}

/// Everything behind the interface. Its commands return at once and answer with `UiEvent`s.
pub struct Core {
    env: Env,
    flags: Mutex<Flags>,
    attempt: Mutex<Attempt>,
    pictures: Result<MobileClient, String>,
    /// Of the call that is active.
    sound: Mutex<Option<Arc<Sound>>>,
    /// Called with `flags` locked, so it must only hand the event to the interface's own thread.
    on_event: Box<dyn Fn(&Arc<Core>, UiEvent) + Send + Sync>,
}

/// What is going on, so that a command can be refused.
#[derive(Default)]
struct Flags {
    /// Signing in, loading messages, restoring a backup or loading members.
    busy: bool,
    signed_in: bool,
    logging_out: bool,
    /// With its thread ID, so a reload does not drop the message.
    sending: Option<(i64, Message)>,
    /// Nothing is sent meanwhile.
    changing: bool,
    older_loading: bool,
    /// Dropping it cancels the download.
    download: Option<oneshot::Sender<()>>,
    /// Set while the friends list loads.
    friends_task: Option<tokio::task::AbortHandle>,
    /// From Zalo's last answer, or from `FRIENDS_FILE`.
    friends: Vec<Friend>,
    /// Picture addresses of people who are not friends, empty for those who have none or could not be looked up.
    strangers: HashMap<i64, String>,
    /// The user wants no pictures of them, so Zalo is not asked either.
    hides_strangers: bool,
    finding_strangers: bool,
    /// From Zalo's last answer. No other pack may be asked for.
    sticker_packs: Vec<i32>,
    /// As the interface shows it. No other call starts meanwhile.
    call: Option<CallInfo>,
    /// Off until the interface turns it on: a phone that takes a call rings for the caller.
    takes_calls: bool,
    /// Zalo was told where to push, so it has to be told to stop before the session ends.
    takes_pushes: bool,
    /// The person and the call ID of every call that was pushed while `takes_calls` was on.
    seen_calls: HashSet<(i64, i32)>,
    /// From `mobile::parse_mutes`. A failed request keeps the last list, and at first there is none.
    mutes: HashMap<(bool, i64), i64>,
}

impl Flags {
    // shortcut: a sent one-to-one message can show twice until the next reload, if one finishes just
    // before `sending` is cleared; match them by client ID if it is noticed.
    fn sending_in(&self, thread_id: i64) -> Option<Message> {
        self.sending.as_ref().filter(|(id, _)| *id == thread_id).map(|(_, message)| message.clone())
    }

    /// The address, which can be empty. `None` for someone who was not looked up.
    fn picture_of(&self, id: i64) -> Option<&String> {
        let friend = self.friends.iter().find(|friend| friend.id == id).map(|friend| &friend.avatar);
        friend.or_else(|| self.strangers.get(&id))
    }

    /// Those of `ids` whose picture Zalo may be asked for now.
    fn not_looked_up(&self, ids: impl IntoIterator<Item = i64>) -> Vec<i64> {
        // Without the friends list everyone would look like a stranger.
        if self.hides_strangers || self.finding_strangers || self.friends.is_empty() || !self.signed_in {
            return Vec::new();
        }
        ids.into_iter().filter(|id| self.picture_of(*id).is_none()).collect()
    }

    fn found_strangers(&self) -> HashMap<i64, String> {
        self.strangers.iter().filter(|(_, link)| !link.is_empty()).map(|(id, link)| (*id, link.clone())).collect()
    }
}

impl Core {
    pub fn start(
        data_dir: &Path,
        on_event: impl Fn(&Arc<Core>, UiEvent) + Send + Sync + 'static,
    ) -> Result<Arc<Self>, String> {
        let runtime = RUNTIME.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("create Tokio runtime")
        });
        let core = Arc::new(Self {
            env: prepare_env(data_dir)?,
            flags: Mutex::default(),
            attempt: Mutex::default(),
            pictures: MobileClient::new(),
            sound: Mutex::default(),
            on_event: Box::new(on_event),
        });
        if let Err(error) = clear_downloads(&core.env) {
            log::warn!("Could not delete old downloads: {:?}", error.kind());
        }
        runtime.spawn(keep_live(core.clone()));
        Ok(core)
    }

    fn emit(self: &Arc<Self>, event: UiEvent) {
        (self.on_event)(self, event);
    }

    fn set_busy(self: &Arc<Self>, flags: &mut Flags, busy: bool) {
        flags.busy = busy;
        self.emit(UiEvent::Busy(busy));
    }

    fn emit_inbox(self: &Arc<Self>, flags: &Flags, mut items: Vec<Conversation>) {
        let now = mobile::unix_ms() as i64;
        for item in &mut items {
            item.messages.extend(flags.sending_in(item.id));
            item.muted = flags.mutes.get(&(item.is_group, item.id)).is_some_and(|until| now < *until);
        }
        let people = items.iter().filter(|item| !item.is_group && item.id != history::MY_CLOUD).map(|item| item.id);
        let mut strangers = flags.not_looked_up(people);
        self.emit(UiEvent::Inbox(items));
        if !strangers.is_empty() {
            strangers.truncate(STRANGERS_AT_ONCE);
            let core = self.clone();
            RUNTIME.get().expect("runtime is initialized").spawn(async move { core.find_strangers(None, strangers).await });
        }
    }

    /// Returns whether the list changed, so that the inbox must be shown again.
    fn keep_mutes(&self, answer: &Frame) -> bool {
        match mobile::parse_mutes(answer) {
            Ok(mutes) => {
                log::info!("Muted conversations: {}", mutes.len());
                let held = &mut lock(&self.flags).mutes;
                let changed = *held != mutes;
                *held = mutes;
                changed
            }
            Err(error) => {
                log::warn!("{error}");
                false
            }
        }
    }

    /// Says something that nobody asked for, unless it would replace the text of a running task.
    fn note(self: &Arc<Self>, text: &str) {
        let flags = lock(&self.flags);
        if flags.signed_in && !flags.busy {
            self.emit(UiEvent::Status { text: text.to_string(), error: false });
        }
    }

    /// Signs in with the saved session and starts loading. `None` if there is no usable one,
    /// otherwise the account's name.
    pub fn restore_session(self: &Arc<Self>) -> Option<String> {
        let Ok(Some(text)) = read_text(&self.env.data_dir.join(SESSION_FILE)) else {
            return None;
        };
        let Ok(session) = serde_json::from_str::<SavedSession>(&text) else {
            return None;
        };
        if session.session_key.is_empty() {
            return None;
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
        lock(&self.flags).signed_in = true;
        self.open_friends();
        self.load_messages();
        LIVE.send_modify(|live| live.signed_in = true);
        Some(session.account_name().to_string())
    }

    pub fn sign_in(self: &Arc<Self>, phone: &str, password: &str) {
        self.start_attempt(Step::Fresh, phone, password, None);
    }

    /// Submits the selected choices.
    pub fn answer_question(self: &Arc<Self>, phone: &str, password: &str) {
        self.start_attempt(Step::Question, phone, password, None);
    }

    /// Submits the code of the two-step check.
    pub fn answer_code(self: &Arc<Self>, phone: &str, password: &str, code: &str) {
        self.start_attempt(Step::Code, phone, password, Some(code));
    }

    pub fn answer_captcha(self: &Arc<Self>, phone: &str, password: &str, answer: &str) {
        log::info!("Captcha answer received ({} characters)", answer.chars().count());
        self.start_attempt(Step::Captcha, phone, password, Some(answer));
    }

    fn start_attempt(
        self: &Arc<Self>,
        step: Step,
        phone: &str,
        password: &str,
        answer: Option<&str>,
    ) {
        let phone = phone.trim().to_string();
        let password = password.to_string();
        {
            let mut flags = lock(&self.flags);
            if flags.busy {
                return;
            }
            let mut attempt = lock(&self.attempt);
            if step == Step::Fresh {
                attempt.clear();
            }
            if let Some(answer) = answer {
                let answer = answer.trim().to_string();
                if step == Step::Code {
                    attempt.code = answer;
                } else {
                    attempt.captcha_answer = answer;
                }
            }
            if let Err(message) = validate_input(&phone, &password, &attempt, step) {
                log::warn!("Sign-in input rejected: {message}");
                self.emit(UiEvent::Status { text: message, error: true });
                return;
            }
            self.set_busy(&mut flags, true);
            let text = match step {
                Step::Fresh => "Signing in with your phone and password...",
                Step::Question if attempt.mode == Mode::TwoStep => "Asking Zalo to send a code...",
                Step::Question => "Checking the security answer...",
                Step::Code => "Checking the code...",
                Step::Captcha => "Checking the captcha...",
            };
            self.emit(UiEvent::Status { text: text.to_string(), error: false });
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let event = match tokio::spawn(finish_attempt(step, phone, password, core.clone())).await
                {
                    Ok(event) => event,
                    Err(error) => UiEvent::Failed { message: crashed("Sign-in", &error) },
                };
                if let UiEvent::Failed { message } = &event {
                    log::error!("Sign-in failed: {message}");
                }
                let signed_in = matches!(event, UiEvent::SignedIn { .. });
                {
                    let mut flags = lock(&core.flags);
                    core.set_busy(&mut flags, false);
                    flags.signed_in |= signed_in;
                    core.emit(event);
                }
                if signed_in {
                    log::info!("Phone sign-in succeeded");
                    LIVE.send_modify(|live| live.signed_in = true);
                    core.open_friends();
                    core.load_messages();
                }
            });
    }

    /// Selects a choice of the question, or clears it.
    pub fn toggle_choice(self: &Arc<Self>, index: usize) {
        let flags = lock(&self.flags);
        if !flags.busy && let Some(selected) = lock(&self.attempt).toggle(index) {
            self.emit(UiEvent::ChoicesSelected(selected));
        }
    }

    pub fn cancel_sign_in(self: &Arc<Self>) {
        let flags = lock(&self.flags);
        if flags.busy {
            return;
        }
        lock(&self.attempt).clear();
        self.emit(UiEvent::SignInCancelled);
        self.emit(UiEvent::Status {
            text: "Sign-in cancelled. Enter your phone number and password.".to_string(),
            error: false,
        });
    }

    /// Asks Zalo to end the session, then signs out on this phone whatever it answers.
    pub fn log_out(self: &Arc<Self>, delete_messages: bool) {
        {
            let mut flags = lock(&self.flags);
            if flags.logging_out || !flags.signed_in {
                return;
            }
            flags.logging_out = true;
            self.emit(UiEvent::LoggingOut(true));
        }
        LIVE.send_modify(|live| live.signed_in = false);
        let core = self.clone();
        let takes_pushes = std::mem::take(&mut lock(&self.flags).takes_pushes);
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                // Of its own time, so it cannot keep the session from being ended.
                if takes_pushes && timeout(Duration::from_secs(5), submit_push_token(&core.env, None)).await.is_err() {
                    log::warn!("Zalo did not answer the request to stop pushing");
                }
                let request = tokio::spawn(end_session(core.env.clone()));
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
                core.finish_log_out(delete_messages, ended);
            });
    }

    fn finish_log_out(self: &Arc<Self>, delete_messages: bool, ended: bool) {
        let removed = std::fs::remove_file(self.env.data_dir.join(SESSION_FILE));
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
        {
            log::error!("Could not remove the saved session: {error}");
            lock(&self.flags).logging_out = false;
            self.emit(UiEvent::LoggingOut(false));
            self.emit(UiEvent::Status {
                text: "You are still signed in, because the saved session could not be removed. Try again.".to_string(),
                error: true,
            });
            return;
        }
        let mut note = if ended {
            "Logged out.".to_string()
        } else {
            "Logged out on this phone, but Zalo did not confirm it. The session may still be active on Zalo's side.".to_string()
        };
        let mut error = !ended;
        // After the session is gone, so a load that is still running cannot save them again.
        if delete_messages && let Err(reason) = clear_history(&self.env.data_dir) {
            log::error!("Could not delete saved messages: {reason}");
            note.push_str(" Saved messages could not be deleted. To remove them, clear zrust's storage in Android settings.");
            error = true;
        }
        self.leave_account(note, error);
    }

    /// Signs out on this phone only, once `session_is_over`. The saved messages stay.
    fn end_dead_session(self: &Arc<Self>) {
        {
            let mut flags = lock(&self.flags);
            if flags.logging_out || !flags.signed_in {
                return;
            }
            flags.logging_out = true;
        }
        log::warn!("Zalo ended this session");
        LIVE.send_modify(|live| live.signed_in = false);
        if let Err(error) = std::fs::remove_file(self.env.data_dir.join(SESSION_FILE)) {
            // The next start asks Zalo again and comes back here.
            log::error!("Could not remove the saved session: {error}");
        }
        self.leave_account(mobile::SESSION_OVER.to_string(), true);
        self.emit(UiEvent::SessionOver);
    }

    fn leave_account(self: &Arc<Self>, mut note: String, mut error: bool) {
        let mut flags = lock(&self.flags);
        lock(&self.attempt).clear();
        flags.logging_out = false;
        self.emit(UiEvent::LoggingOut(false));
        self.set_busy(&mut flags, false);
        flags.signed_in = false;
        flags.sending = None;
        flags.download = None;
        if let Err(reason) = clear_downloads(&self.env) {
            log::error!("Could not delete downloads: {:?}", reason.kind());
            note.push_str(" Downloaded files could not be deleted. To remove them, clear zrust's cache in Android settings.");
            error = true;
        }
        flags.changing = false;
        if let Some(task) = flags.friends_task.take() {
            task.abort(); // the next account must not get this list
        }
        flags.friends.clear();
        flags.strangers.clear();
        if let Err(reason) = std::fs::remove_file(self.env.data_dir.join(FRIENDS_FILE))
            && reason.kind() != std::io::ErrorKind::NotFound
        {
            log::error!("Could not delete the friends: {:?}", reason.kind());
            note.push_str(" The saved friends list could not be deleted. To remove it, clear zrust's storage in Android settings.");
            error = true;
        }
        self.set_call(&mut flags, None);
        flags.takes_calls = false;
        flags.takes_pushes = false;
        flags.sticker_packs.clear();
        flags.mutes.clear();
        self.emit(UiEvent::SignedOut);
        self.emit(UiEvent::Status { text: note, error });
    }

    pub fn load_messages(self: &Arc<Self>) {
        self.load(None);
    }

    /// Restores the official app's last backup with the data access code, empty if none is needed.
    pub fn restore_backup(self: &Arc<Self>, code: &str) {
        self.load(Some(code.split_whitespace().collect()));
    }

    pub fn backup_needs_code(&self) -> bool {
        backup_lock(&self.env) != Some(4)
    }

    /// Restores the official app's backup first when there is a `backup_code`.
    fn load(self: &Arc<Self>, backup_code: Option<String>) {
        {
            let mut flags = lock(&self.flags);
            if flags.busy || !flags.signed_in {
                return;
            }
            self.set_busy(&mut flags, true);
            let text = if backup_code.is_some() { "Restoring the backup..." } else { "Loading messages..." };
            self.emit(UiEvent::Status { text: text.to_string(), error: false });
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let env = core.env.clone();
                let task = tokio::spawn(async move {
                    let restored = match backup_code {
                        Some(code) => finish_restore(&env, &code).await?,
                        None => String::new(),
                    };
                    match finish_load_messages(env).await {
                        Ok((items, note, complete)) => {
                            Ok((items, format!("{restored}{note}"), complete))
                        }
                        Err(error) => Err(format!("{restored}{error}")),
                    }
                });
                let result = task.await.unwrap_or_else(|error| Err(crashed("Inbox", &error)));
                if matches!(&result, Err(error) if error == mobile::SESSION_OVER)
                    && session_is_over(&core.env).await
                {
                    core.end_dead_session();
                    return;
                }
                let mut flags = lock(&core.flags);
                core.set_busy(&mut flags, false);
                // A load that outlived the log-out must not replace its note.
                if !flags.signed_in {
                    return;
                }
                match result {
                    Ok((items, note, complete)) => {
                        core.emit(UiEvent::LoadFailed(!complete));
                        core.emit_inbox(&flags, conversations(items, &flags));
                        core.emit(UiEvent::Status { text: note, error: false });
                    }
                    Err(message) => {
                        log::error!("Could not load messages: {message}");
                        core.emit(UiEvent::LoadFailed(true));
                        core.emit(UiEvent::Status { text: message, error: true });
                    }
                }
            });
    }

    /// Remembers on this phone that a conversation was read. Zalo is not told.
    pub fn mark_opened(self: &Arc<Self>, thread_id: i64) {
        let core = self.clone();
        RUNTIME.get().expect("runtime is initialized").spawn_blocking(move || {
            let mut history = lock(&HISTORY);
            if history.mark_opened(thread_id) {
                save_history(&core.env, &history);
            }
        });
    }

    /// `false` if it was refused, and then no `Members` event follows.
    pub fn load_members(self: &Arc<Self>, group_id: i64) -> bool {
        {
            let mut flags = lock(&self.flags);
            if flags.busy || !flags.signed_in {
                return false;
            }
            self.set_busy(&mut flags, true);
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let env = core.env.clone();
                let result = tokio::spawn(async move {
                    let chat = read_chat_session(&env)?;
                    MobileClient::new()?.chat_group_members(&chat, group_id).await
                })
                .await
                .unwrap_or_else(|error| Err(crashed("Member", &error)));
                match &result {
                    Ok(list) => log::info!(
                        "Group members: received={} pictures={} admins={} total={} hidden={} shown={}",
                        list.received,
                        list.pictures.len(),
                        list.members.iter().filter(|member| !member.role.is_empty()).count(),
                        list.total,
                        list.hidden,
                        list.members.len()
                    ),
                    Err(message) => log::error!("Could not load group members: {message}"),
                }
                core.finish_load_members(result);
            });
        true
    }

    fn finish_load_members(self: &Arc<Self>, mut result: Result<GroupMembers, String>) {
        let mut flags = lock(&self.flags);
        if let Ok(list) = &mut result
            && flags.hides_strangers
        {
            list.pictures.retain(|id, _| flags.friends.iter().any(|friend| friend.id == *id));
        }
        // The event does not name the group, so it must come before another request can start.
        if flags.signed_in {
            self.emit(UiEvent::Members(result));
        }
        self.set_busy(&mut flags, false);
    }

    /// Loads a person's profile, or with the `id` 0 the user's own. Answered by `UiEvent::Profile`.
    pub fn load_profile(self: &Arc<Self>, id: i64) {
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let env = core.env.clone();
                let result = tokio::spawn(async move {
                    let chat = read_chat_session(&env)?;
                    let profile = MobileClient::new()?.chat_profile(&chat, if id == 0 { chat.uid } else { id }).await?;
                    Ok((chat, profile))
                })
                .await
                .unwrap_or_else(|error| Err(crashed("Profile", &error)));
                if let Err(error) = &result {
                    log::warn!("Could not load a profile: {error}");
                }
                let flags = lock(&core.flags);
                if !flags.signed_in {
                    return;
                }
                if id == 0 && let Ok((chat, profile)) = &result {
                    if !is_current_session(&core.env, chat) {
                        return; // the name of the account before
                    }
                    if !flags.logging_out {
                        keep_own_name(&core.env, &profile.name);
                    }
                }
                core.emit(UiEvent::Profile { id, result: result.map(|(_, profile)| profile) });
            });
    }

    /// Answered by `UiEvent::Friends`, once if it is called again meanwhile. Call it only when the user
    /// asks for the list.
    pub fn load_friends(self: &Arc<Self>) {
        let mut flags = lock(&self.flags);
        if flags.friends_task.is_some() || !flags.signed_in {
            return;
        }
        let core = self.clone();
        let task = RUNTIME.get().expect("runtime is initialized").spawn(async move {
            let env = core.env.clone();
            let result = tokio::spawn(async move {
                let chat = read_chat_session(&env)?;
                Ok((chat.uid, MobileClient::new()?.chat_friends(&chat).await?))
            })
            .await
            .unwrap_or_else(|error| Err(crashed("Friends", &error)));
            let mut flags = lock(&core.flags);
            if !flags.signed_in {
                return;
            }
            flags.friends_task = None;
            let mut changed = false;
            let error = match result {
                Ok((uid, friends)) => {
                    changed = flags.friends != friends;
                    flags.friends = friends.clone();
                    // While `flags` is locked, so that signing out deletes it afterwards.
                    let strangers = flags.found_strangers();
                    save_friends(&core.env, &SavedFriends { uid, loaded_ms: mobile::unix_ms() as i64, friends, strangers });
                    None
                }
                Err(error) => {
                    log::warn!("Could not load the friends: {error}");
                    Some(error)
                }
            };
            core.emit(UiEvent::Friends { friends: flags.friends.clone(), error });
            drop(flags);
            if changed {
                core.load_messages(); // the messages on screen have no pictures of their senders yet
            }
        });
        flags.friends_task = Some(task.abort_handle());
    }

    /// Shows the saved friends, and asks Zalo for them if they are a day old or there are none.
    fn open_friends(self: &Arc<Self>) {
        let saved = read_friends(&self.env);
        let age = saved.as_ref().map(|saved| mobile::unix_ms() as i64 - saved.loaded_ms);
        let is_new = age.is_some_and(|age| (0..FRIENDS_AGE_MS).contains(&age));
        if let Some(SavedFriends { friends, strangers, .. }) = saved {
            let mut flags = lock(&self.flags);
            flags.friends = friends.clone();
            if is_new {
                flags.strangers = strangers; // older ones are looked up again, because people change their picture
            }
            self.emit(UiEvent::Friends { friends, error: None });
        }
        if !is_new {
            self.load_friends();
        }
    }

    /// Call it before `restore_session`. While `on`, only friends have a picture beside their name.
    pub fn set_hides_strangers(self: &Arc<Self>, on: bool) {
        let mut flags = lock(&self.flags);
        if flags.hides_strangers == on {
            return;
        }
        flags.hides_strangers = on;
        if flags.signed_in {
            flags.strangers.clear();
            save_strangers(&self.env, &flags);
            drop(flags);
            self.load_messages();
        }
    }

    /// Looks up the pictures of those who wrote in an open group and are not friends. Does nothing once they are known.
    pub fn load_sender_pictures(self: &Arc<Self>, group_id: i64) {
        let core = self.clone();
        RUNTIME.get().expect("runtime is initialized").spawn(async move {
            let senders = lock(&HISTORY)
                .messages
                .iter()
                .filter(|message| message.is_group && message.thread_id == group_id)
                .filter(|message| !message.is_self && message.sender_id > 0)
                .map(|message| message.sender_id)
                .collect();
            core.find_strangers(Some(group_id), senders).await;
        });
    }

    /// Asks Zalo once for each: for the members of `group_id` in one request, or for a profile per person.
    async fn find_strangers(self: &Arc<Self>, group_id: Option<i64>, ids: Vec<i64>) {
        let ids = {
            let mut flags = lock(&self.flags);
            let ids = flags.not_looked_up(ids);
            if ids.is_empty() {
                return;
            }
            flags.finding_strangers = true;
            ids
        };
        let result = tokio::spawn(stranger_pictures(self.env.clone(), group_id, ids))
            .await
            .unwrap_or_else(|error| Err(crashed("Stranger", &error)));
        let mut flags = lock(&self.flags);
        flags.finding_strangers = false;
        let (chat, found) = match result {
            Ok(found) => found,
            Err(error) => {
                log::warn!("Could not look up pictures: {error}");
                return;
            }
        };
        if flags.hides_strangers || !flags.signed_in || !is_current_session(&self.env, &chat) {
            return;
        }
        let with_picture = found.values().filter(|link| !link.is_empty()).count();
        log::info!("Pictures of people who are not friends: {with_picture} of {}", found.len());
        flags.strangers.extend(found);
        if with_picture > 0 {
            save_strangers(&self.env, &flags);
            drop(flags);
            self.load_messages(); // what is on screen has no pictures of them yet
        }
    }

    /// Keeps the friend's name for the title of their conversation, and sends nothing. `false` if they
    /// are not in the last `UiEvent::Friends`.
    pub fn start_chat(self: &Arc<Self>, id: i64) -> bool {
        let Some(friend) = lock(&self.flags).friends.iter().find(|friend| friend.id == id).cloned() else {
            return false;
        };
        let core = self.clone();
        RUNTIME.get().expect("runtime is initialized").spawn_blocking(move || {
            let mut history = lock(&HISTORY);
            // Read under the lock, so that nothing is saved after a log-out has deleted the file.
            let opened = read_chat_session(&core.env)
                .and_then(|chat| open_history(&mut history, &core.env, chat.uid));
            match opened {
                Ok(()) if history.keep_name(&friend) => save_history(&core.env, &history),
                Ok(()) => {}
                Err(error) => log::warn!("Could not keep the name of a friend: {error}"),
            }
        });
        true
    }

    /// Calls one person. `false` if it was refused, and then no `Call` event follows.
    pub fn start_call(self: &Arc<Self>, peer: i64, is_group: bool) -> bool {
        let mut flags = lock(&self.flags);
        if !can_be_called(peer, is_group) || !flags.signed_in || flags.logging_out || flags.call.is_some() {
            return false;
        }
        if !send_call_command(CallCommand::Start(peer)) {
            return false;
        }
        self.set_call(&mut flags, Some(CallInfo { peer, outgoing: true, state: call::State::Requested, refusal: String::new() }));
        true
    }

    pub fn accept_call(&self) {
        send_call_command(CallCommand::Accept);
    }

    /// Declines, cancels or ends the call.
    pub fn hang_up(&self) {
        send_call_command(CallCommand::HangUp);
    }

    /// Takes 20 ms from the microphone. `false` while no call is active.
    pub fn speak(&self, frame: &[i16; FRAME]) -> bool {
        let sound = lock(&self.sound).clone();
        sound.is_some_and(|sound| {
            sound.speak(frame);
            true
        })
    }

    /// Fills the next 20 ms for the loudspeaker. `false` while no call is active.
    pub fn listen(&self, frame: &mut [i16; FRAME]) -> bool {
        let sound = lock(&self.sound).clone();
        sound.is_some_and(|sound| {
            sound.listen(frame);
            true
        })
    }

    /// Tells Zalo where Firebase reaches this phone.
    pub fn register_push(self: &Arc<Self>, token: &str) {
        self.set_push_token(Some(token.to_string()));
    }

    /// Tells Zalo to stop pushing. After a sign-out there is nothing to tell it with.
    pub fn unregister_push(self: &Arc<Self>) {
        self.set_push_token(None);
    }

    fn set_push_token(self: &Arc<Self>, token: Option<String>) {
        {
            let mut flags = lock(&self.flags);
            if !flags.signed_in || flags.logging_out {
                return;
            }
            flags.takes_pushes = token.is_some();
        }
        let env = self.env.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move { submit_push_token(&env, token.as_deref()).await });
    }

    /// What Zalo pushed through Firebase. Only a new call is read: messages come with the chat socket,
    /// which Android's side opens for every push.
    pub fn take_push(self: &Arc<Self>, content: &str) {
        let frame = read_chat_session(&self.env).ok().and_then(|chat| socket::frame_from_push(content, chat.uid));
        log::info!("Firebase push: command={:?}", frame.as_ref().map(|frame| frame.cmd));
        let Some(frame) = frame.filter(|frame| call::new_call_id(frame).is_some()) else { return };
        RUNTIME.get().expect("runtime is initialized").spawn(async move {
            if wait_connected().await.is_ok()
                && let Some(outbox) = lock(&OUTBOX).as_ref()
            {
                let _ = outbox.send(ToSocket::Pushed(frame));
            }
        });
    }

    pub fn set_takes_calls(&self, on: bool) {
        lock(&self.flags).takes_calls = on;
    }

    /// `None` leaves the interface as it is.
    fn set_call(self: &Arc<Self>, flags: &mut Flags, call: Option<CallInfo>) {
        flags.call = call.clone().filter(|call| !matches!(call.state, call::State::Ended(_)));
        if let Some(call) = call {
            log::info!("Call: outgoing={}, state={:?}", call.outgoing, call.state);
            self.emit(UiEvent::Call(call));
        }
    }

    /// Shows what became of the call, unless signing out has taken it away.
    fn change_call(self: &Arc<Self>, call: CallInfo) {
        let mut flags = lock(&self.flags);
        if flags.call.as_ref().is_some_and(|shown| *shown != call) {
            self.set_call(&mut flags, Some(call));
        }
    }

    /// Loads the next older page of a group or My Cloud. `false` if it was refused, and then no
    /// `Older` event follows.
    pub fn load_older(self: &Arc<Self>, thread_id: i64, is_group: bool) -> bool {
        {
            let mut flags = lock(&self.flags);
            if flags.older_loading || !flags.signed_in {
                return false;
            }
            flags.older_loading = true;
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let result = tokio::spawn(finish_load_older(core.env.clone(), thread_id, is_group))
                    .await
                    .unwrap_or_else(|error| Err(crashed("Older-message", &error)));
                if let Err(error) = &result {
                    log::warn!("Could not load older messages: {error}");
                }
                let mut flags = lock(&core.flags);
                flags.older_loading = false;
                let result = result.map(|(messages, more)| {
                    let mut messages = message_rows(&lock(&HISTORY), &messages, &flags);
                    messages.extend(flags.sending_in(thread_id));
                    (messages, more)
                });
                core.emit(UiEvent::Older { thread_id, result });
            });
        true
    }

    /// Downloads the file or video of a message to the cache; one at a time, and nothing is opened.
    /// `false` if it was refused, and then no event follows.
    pub fn download(self: &Arc<Self>, thread_id: i64, id: i64, ts_ms: i64) -> bool {
        let Some(file) = lock(&HISTORY).file(thread_id, id, ts_ms) else {
            return false;
        };
        let path = downloads_dir(&self.env).join(uuid::Uuid::new_v4().to_string());
        let core = self.clone();
        let progress = move |received, total| {
            let flags = lock(&core.flags);
            if flags.download.is_some() {
                core.emit(UiEvent::DownloadProgress { thread_id, id, ts_ms, received, total });
            }
        };
        let name = file.name.clone();
        let run = {
            let path = path.clone();
            async move { media::download(&file, &path, progress).await }
        };
        self.start_download(path, run, move |result| UiEvent::DownloadDone {
            thread_id,
            id,
            ts_ms,
            result: result.map(|path| (path, name)),
        })
    }

    /// Runs `run`, which saves at `path`, and deletes that file unless all went well.
    fn start_download(
        self: &Arc<Self>,
        path: PathBuf,
        run: impl Future<Output = Result<(), String>> + Send + 'static,
        done: impl FnOnce(Result<PathBuf, String>) -> UiEvent + Send + 'static,
    ) -> bool {
        let (cancel, mut cancelled) = oneshot::channel();
        {
            let mut flags = lock(&self.flags);
            if flags.download.is_some() || !flags.signed_in {
                return false;
            }
            flags.download = Some(cancel);
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let result = tokio::select! {
                    result = run => result,
                    _ = &mut cancelled => Err("cancelled".to_string()),
                };
                let mut flags = lock(&core.flags);
                // It can also be cancelled just after it ended.
                let is_cancelled = cancelled.try_recv() == Err(oneshot::error::TryRecvError::Closed);
                if (is_cancelled || result.is_err())
                    && let Err(error) = std::fs::remove_file(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    log::error!("Could not delete an unfinished download: {:?}", error.kind());
                }
                if let Err(error) = &result {
                    log::warn!("Download ended: {error}");
                }
                if !is_cancelled {
                    flags.download = None;
                    core.emit(done(result.map(|()| path)));
                }
            });
        true
    }

    /// No `DownloadDone` follows.
    pub fn cancel_download(&self) {
        lock(&self.flags).download = None;
    }

    /// Sends a text once, as a reply if `reply_to` is the ID of a message and not 0. `false` if it was
    /// refused, and then the draft must stay as it is.
    pub fn send_text(self: &Arc<Self>, thread_id: i64, is_group: bool, text: &str, reply_to: i64) -> bool {
        let text = text.trim().to_string();
        if text.is_empty() {
            return false;
        }
        let mut message = outgoing(thread_id, is_group, "webchat", text.clone(), String::new());
        let mut quote = None;
        if reply_to != 0 {
            let (uid, original) = held_message(thread_id, reply_to);
            quote = original.as_ref().and_then(|original| mobile::quote_property(original, uid));
            if quote.is_none() {
                return false; // recalled meanwhile
            }
            message.quote = original.as_ref().and_then(mobile::quote_of);
        }
        let body = text.clone();
        let build = move |crypt_key: &[u8]| mobile::outgoing_text(&body, is_group, quote.as_deref(), crypt_key);
        self.start_sending(&message, text, deliver(message.clone(), Box::new(build)))
    }

    /// Sends one of the stickers from `UiEvent::StickerPack`.
    pub fn send_sticker(self: &Arc<Self>, thread_id: i64, is_group: bool, sticker: Sticker) -> bool {
        let text = "[Sticker]".to_string();
        let message = outgoing(thread_id, is_group, "chat.sticker", text, sticker.picture_url());
        let build = move |_: &[u8]| Ok(mobile::outgoing_sticker(&sticker, is_group));
        self.start_sending(&message, String::new(), deliver(message.clone(), Box::new(build)))
    }

    /// Uploads a photo, video or file and sends its message. Videos and files go unchanged, so the
    /// interface must show `media::VIDEO_NOTE`, or `media::FILE_NOTE` and the name, before this. The
    /// file at `path` must stay until `UiEvent::SendDone`.
    pub fn send_media(
        self: &Arc<Self>,
        thread_id: i64,
        is_group: bool,
        path: PathBuf,
        send_as: SendAs,
    ) -> bool {
        let kind = match send_as {
            SendAs::Photo => "chat.photo",
            SendAs::File { .. } => "chat.file",
            SendAs::Video { .. } => "chat.video",
        };
        let message = outgoing(thread_id, is_group, kind, String::new(), String::new());
        let core = self.clone();
        let progress = move |sent, total| {
            let flags = lock(&core.flags);
            if flags.sending.is_some() {
                core.emit(UiEvent::UploadProgress { sent, total });
            }
        };
        let send = upload_and_deliver(self.env.clone(), message.clone(), path, send_as, progress);
        self.start_sending(&message, String::new(), send)
    }

    /// Shows the message as being sent, runs `send` once, and reports how it ended. `draft` is what
    /// comes back if it fails. Returns `false`, without running it, if nothing can be sent now.
    fn start_sending(
        self: &Arc<Self>,
        message: &ChatMessage,
        draft: String,
        send: impl Future<Output = Result<(), String>> + Send + 'static,
    ) -> bool {
        let thread_id = message.thread_id;
        {
            let mut flags = lock(&self.flags);
            if flags.sending.is_some() || flags.changing || !flags.signed_in {
                return false;
            }
            let mut shown = message_rows(&History::default(), std::slice::from_ref(message), &flags).remove(0);
            shown.ts_ms = mobile::unix_ms() as i64;
            shown.sending = true;
            flags.sending = Some((thread_id, shown.clone()));
            self.emit(UiEvent::Sending { thread_id, message: shown });
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let result = send.await;
                if let Err(error) = &result {
                    log::warn!("Message not sent: {error}");
                }
                let mut flags = lock(&core.flags);
                if flags.sending.take().is_none() {
                    return; // logged out meanwhile
                }
                core.emit(UiEvent::SendDone { thread_id, text: draft, error: result.err() });
            });
        true
    }

    /// Asks Zalo once to remove one of the user's own messages for everyone, and reports how it ended.
    /// Returns `false`, without asking, if the message cannot be recalled or something is being sent.
    pub fn recall(self: &Arc<Self>, thread_id: i64, id: i64) -> bool {
        let (uid, message) = held_message(thread_id, id);
        let body = message.as_ref().and_then(|message| mobile::outgoing_recall(message, uid));
        let (Some(message), Some(body)) = (message, body) else {
            return false;
        };
        self.start_change(thread_id, finish_recall(self.env.clone(), message, body))
    }

    /// Asks Zalo once to put an emoji on a message, or to take the user's own one back, and reports how
    /// it ended. Returns `false`, without asking, if the message cannot take one or something is being sent.
    pub fn react(self: &Arc<Self>, thread_id: i64, id: i64, emoji: &str, on: bool) -> bool {
        let (uid, message) = held_message(thread_id, id);
        let body = message.as_ref().and_then(|message| mobile::outgoing_reaction(message, uid, emoji, on));
        let (Some(message), Some(body)) = (message, body) else {
            return false;
        };
        let reaction = Reaction { thread_id, message_id: id, uid, emoji: emoji.to_string(), on, ts_ms: 0 };
        self.start_change(thread_id, finish_reaction(self.env.clone(), message, body, reaction))
    }

    /// Runs `change` once and reports how it ended, or returns `false` if nothing can be sent now.
    fn start_change(
        self: &Arc<Self>,
        thread_id: i64,
        change: impl Future<Output = Result<(), String>> + Send + 'static,
    ) -> bool {
        {
            let mut flags = lock(&self.flags);
            if flags.sending.is_some() || flags.changing || !flags.signed_in {
                return false;
            }
            flags.changing = true;
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let result = change.await;
                if let Err(error) = &result {
                    log::warn!("Message not changed: {error}");
                }
                let mut flags = lock(&core.flags);
                if !std::mem::take(&mut flags.changing) {
                    return; // logged out meanwhile
                }
                core.emit(UiEvent::ChangeDone { thread_id, error: result.err() });
            });
        true
    }

    /// Answered by `UiEvent::StickerPacks`.
    pub fn load_sticker_packs(self: &Arc<Self>) {
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let (packs, error) = match sticker_packs().await {
                    Ok(packs) => (packs, None),
                    Err(error) => (vec![0], Some(error)),
                };
                let mut flags = lock(&core.flags);
                if flags.signed_in {
                    flags.sticker_packs.clone_from(&packs);
                    core.emit(UiEvent::StickerPacks { packs, error });
                }
            });
    }

    /// Loads one of the packs from `UiEvent::StickerPacks`; any other is refused.
    pub fn load_sticker_pack(self: &Arc<Self>, pack: i32) -> bool {
        if !lock(&self.flags).sticker_packs.contains(&pack) {
            return false;
        }
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let result = sticker_pack(pack).await;
                if lock(&core.flags).signed_in {
                    core.emit(UiEvent::StickerPack { pack, result });
                }
            });
        true
    }

    /// Loads a picture, made smaller if a side is longer than `max_size` pixels.
    pub fn load_picture(self: &Arc<Self>, url: String, max_size: u32) {
        let core = self.clone();
        RUNTIME
            .get()
            .expect("runtime is initialized")
            .spawn(async move {
                let result = match &core.pictures {
                    Ok(client) => client.fetch_picture(&url, max_size).await,
                    Err(error) => Err(error.clone()),
                };
                match &result {
                    Ok(picture) => log::info!(
                        "Loaded a picture, {}x{}, limit {max_size}",
                        picture.width(),
                        picture.height()
                    ),
                    Err(error) => log::warn!("Could not load a picture, limit {max_size}: {error}"),
                }
                core.emit(UiEvent::Picture { url, max_size, picture: result.ok() });
            });
    }
}

fn conversations(items: Vec<ChatPreview>, flags: &Flags) -> Vec<Conversation> {
    let history = lock(&HISTORY);
    items
        .into_iter()
        .map(|item| Conversation {
            id: item.thread_id,
            is_group: item.is_group,
            unread: item.messages.last().is_some_and(|last| history.is_unread(last)),
            loads_older: history::loads_older(item.thread_id, item.is_group),
            muted: false, // `emit_inbox` knows
            last_ts_ms: item.last_ts_ms,
            messages: message_rows(&history, &item.messages, flags),
            title: item.title,
            avatar: if item.is_group { item.avatar } else { flags.picture_of(item.thread_id).cloned().unwrap_or_default() },
            preview: item.preview,
        })
        .collect()
}

fn message_rows(history: &History, messages: &[ChatMessage], flags: &Flags) -> Vec<Message> {
    messages
        .iter()
        .map(|message| Message {
            id: message.id,
            ts_ms: message.ts_ms,
            sender: if message.is_group && !message.is_self {
                message.sender_name.trim().to_string()
            } else {
                String::new()
            },
            avatar: Some(message.sender_id)
                .filter(|_| message.is_group && !message.is_self)
                .and_then(|id| flags.picture_of(id).cloned())
                .unwrap_or_default(),
            text: mobile::chat_message_text(message),
            link: mobile::message_link(message),
            picture: message.picture.clone(),
            card: mobile::message_card(message),
            file: message.file.as_ref().map(|file| FileInfo {
                name: file.name.clone(),
                size: file.size,
                video: file.is_video,
            }),
            from_me: message.is_self,
            sending: false,
            can_recall: mobile::can_recall(message),
            can_reply: mobile::can_reply(message),
            quote: message.quote.as_ref().map(|quote| QuoteInfo {
                sender: quote.sender_name.clone(),
                text: quote.text.clone(),
                from_me: quote.is_self,
            }),
            reactions: reaction_counts(history, message),
        })
        .collect()
}

fn reaction_counts(history: &History, message: &ChatMessage) -> Vec<ReactionCount> {
    let mut counts: Vec<ReactionCount> = Vec::new();
    for reaction in history.reactions_to(message) {
        let mine = reaction.uid == history.uid;
        match counts.iter_mut().find(|count| count.emoji == reaction.emoji) {
            Some(count) => {
                count.count += 1;
                count.mine |= mine;
            }
            None => counts.push(ReactionCount { emoji: reaction.emoji.clone(), count: 1, mine }),
        }
    }
    counts.sort_by_key(|count| std::cmp::Reverse(count.count));
    counts
}

/// The user's account ID, and the saved message.
fn held_message(thread_id: i64, id: i64) -> (i64, Option<ChatMessage>) {
    let history = lock(&HISTORY);
    let mut held = history.messages.iter();
    (history.uid, held.find(|held| held.thread_id == thread_id && held.id == id).cloned())
}

/// In Android's cache folder, which is beside the data folder.
fn downloads_dir(env: &Env) -> PathBuf {
    env.data_dir.with_file_name("cache").join("downloads")
}

fn save_friends(env: &Env, saved: &SavedFriends) {
    let text = serde_json::to_vec(saved).expect("friends are plain data");
    if let Err(error) = write_private(&env.data_dir.join(FRIENDS_FILE), &text) {
        log::warn!("Could not save the friends: {:?}", error.kind());
    }
}

/// Kept with the friends, so that they are as old and are deleted together.
fn save_strangers(env: &Env, flags: &Flags) {
    if let Some(saved) = read_friends(env) {
        save_friends(env, &SavedFriends { strangers: flags.found_strangers(), ..saved });
    }
}

/// The picture of each of `ids`, or an empty text. A failure counts as none, so that it is not asked for again and
/// again; it is not saved, so the next start of the app asks once more.
async fn stranger_pictures(
    env: Env,
    group_id: Option<i64>,
    ids: Vec<i64>,
) -> Result<(mobile::ChatSession, HashMap<i64, String>), String> {
    let chat = read_chat_session(&env)?;
    let client = MobileClient::new()?;
    let log_failure = |error: &String| log::warn!("Could not look up a picture: {error}");
    let mut found = HashMap::new();
    if let Some(group_id) = group_id {
        let list = client.chat_group_members(&chat, group_id).await.inspect_err(log_failure);
        let mut pictures = list.map(|list| list.pictures).unwrap_or_default();
        // Only of those who wrote, not of everyone in the group.
        found.extend(ids.into_iter().map(|id| (id, pictures.remove(&id).unwrap_or_default())));
    } else {
        for id in ids {
            let picture = client.chat_profile_picture(&chat, id).await.inspect_err(log_failure);
            found.insert(id, picture.unwrap_or_default());
        }
    }
    Ok((chat, found))
}

/// `None` if there are none for the account that is signed in.
fn read_friends(env: &Env) -> Option<SavedFriends> {
    let text = read_text(&env.data_dir.join(FRIENDS_FILE)).ok()??;
    let mut saved: SavedFriends = serde_json::from_str(&text).ok()?;
    for friend in &mut saved.friends {
        friend.name = mobile::shown_name(&friend.name);
    }
    (read_chat_session(env).ok()?.uid == saved.uid).then_some(saved)
}

fn clear_downloads(env: &Env) -> std::io::Result<()> {
    match std::fs::remove_dir_all(downloads_dir(env)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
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

async fn submit_push_token(env: &Env, token: Option<&str>) {
    // One at a time: a slow "stop" must not overtake the "start" after it.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = TURN.lock().await;
    let result = async {
        let chat = read_chat_session(env)?;
        let sign = mobile::extract_text(&read_saved_session(env)?.data, &["sign"]).unwrap_or_default();
        MobileClient::new()?.submit_push_token(&chat, token, &sign).await
    };
    match result.await {
        Ok(()) => log::info!("Zalo answered yes to pushing={}", token.is_some()),
        Err(error) => log::warn!("Zalo did not accept pushing={}: {error}", token.is_some()),
    }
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

/// The panic text can quote a message, so it stays out of the log.
fn crashed(task: &str, error: &tokio::task::JoinError) -> String {
    log::error!("{task} task failed, panicked={}", error.is_panic());
    "Something went wrong in zrust. Try again.".to_string()
}

/// Keeps the chat socket open while `Live` wants it, reconnecting with growing delays.
async fn keep_live(core: Arc<Core>) {
    // Two of these without "ended" between them mean two sockets, which Zalo does not allow.
    log::info!("Live updates task started");
    let mut live = LIVE.subscribe();
    let mut failures = 0;
    loop {
        wait_live(&mut live, true).await;
        if failures == 0 {
            // Closing the socket with the screen is not a failure, so hide Refresh until one happens.
            core.emit(UiEvent::LiveDown(false));
        }
        let started = Instant::now();
        let error = tokio::select! {
            Err(error) = run_live(&core, failures) => error,
            _ = wait_live(&mut live, false) => {
                log::info!("Live updates closed with the screen or the log-out");
                failures = 0;
                continue;
            }
            _ = back_after_long(LIVE.subscribe(), LONG_AWAY, || lock(&core.flags).call.is_some()) => {
                log::info!("Live updates start again with the screen");
                failures = 0;
                continue;
            }
        };
        log::warn!("Live updates stopped: {error:?}");
        if started.elapsed() > Duration::from_secs(60) {
            failures = 0;
        }
        failures += 1;
        // The second failure in a row counts too, in case Zalo refuses in a way zrust cannot read.
        let may_be_over = matches!(error, SocketError::Rejected(_)) || failures == 2;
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
        core.emit(UiEvent::LiveDown(true));
        core.note(note);
        if may_be_over && session_is_over(&core.env).await {
            core.end_dead_session();
            failures = 0;
            continue;
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(delay)) => {}
            _ = wait_live(&mut live, false) => failures = 0,
            _ = back_after_long(LIVE.subscribe(), Duration::ZERO, || false) => failures = 0,
        }
    }
}

/// Whether the app is on screen. Android can say so before there is a `Core`.
pub fn set_visible(visible: bool) {
    LIVE.send_modify(|live| live.visible = visible);
}

/// Whether the chat socket stays open when the app is not on screen.
pub fn set_stay_connected(on: bool) {
    LIVE.send_modify(|live| live.stay_connected = on);
}

/// Whether a call holds the chat socket open, on screen or not.
pub fn set_in_call(on: bool) {
    LIVE.send_modify(|live| live.in_call = on);
}

async fn wait_live(live: &mut watch::Receiver<Live>, wanted: bool) {
    let _ = live.wait_for(|live| live.wanted() == wanted).await;
}

/// Ends when the app comes back on screen after being away for at least `away`, unless a call then rings or goes on.
async fn back_after_long(mut live: watch::Receiver<Live>, away: Duration, has_call: impl Fn() -> bool) {
    loop {
        let _ = live.wait_for(|live| !live.visible).await;
        // Not `Instant`, which stands still while the phone sleeps.
        let left = SystemTime::now();
        let _ = live.wait_for(|live| live.visible).await;
        if !has_call() && !left.elapsed().is_ok_and(|gone| gone < away) {
            return;
        }
    }
}

/// Ends when a reload planned for `at` is due. While the app is not on screen, that is no sooner than
/// `HIDDEN_RELOAD_GAP` after the last one.
async fn reload_due(mut live: watch::Receiver<Live>, at: Instant, last: Option<Instant>) {
    let hidden_at = last.map_or(at, |last| at.max(last + HIDDEN_RELOAD_GAP));
    tokio::select! {
        _ = sleep_until(hidden_at) => {}
        _ = async {
            let _ = live.wait_for(|live| live.visible).await;
            sleep_until(at).await;
        } => {}
    }
}

fn can_be_called(id: i64, is_group: bool) -> bool {
    !is_group && id != history::MY_CLOUD && u32::try_from(id).is_ok_and(|id| id != 0)
}

/// The call on the open chat socket. Its methods return what to send. Dropping it ends the call and
/// leaves the relay, so neither outlives the socket.
struct Line<'a> {
    core: &'a Arc<Core>,
    own_id: u32,
    call: Option<Call>,
    /// Which relay let this phone in, until that is known.
    joined: Option<oneshot::Receiver<SocketAddr>>,
    /// Takes the sound to the relay. Dropping it, or the sound, leaves the relay.
    media: Option<oneshot::Sender<Media>>,
}

impl<'a> Line<'a> {
    fn new(core: &'a Arc<Core>, own_id: u32) -> Self {
        Self { core, own_id, call: None, joined: None, media: None }
    }

    fn on_command(&mut self, command: CallCommand) -> Option<OutgoingBody> {
        match command {
            CallCommand::Start(peer) => {
                // shortcut: the ID should be Zalo's time, which zrust does not keep; use it if Zalo refuses an ID.
                let id = (mobile::unix_ms() & 0x7fff_ffff) as i32;
                let (call, request) = Call::start(peer, id, std::time::Instant::now());
                self.call = Some(call);
                Some(request)
            }
            CallCommand::Accept => self.step(Call::accept),
            CallCommand::HangUp => self.step(|call, _| call.hang_up()),
        }
    }

    fn on_frame(&mut self, frame: &Frame) -> Option<OutgoingBody> {
        let Some(id) = call::new_call_id(frame) else {
            return self.step(|call, now| call.on_frame(frame, now));
        };
        {
            let mut flags = lock(&self.core.flags);
            if !flags.signed_in || !flags.takes_calls {
                return None;
            }
            let is_new = flags.seen_calls.insert((frame.from, id));
            let is_recent = call::is_recent(frame, mobile::unix_ms() as i64);
            if !is_new || !is_recent {
                log::info!("A pushed call is not taken: new={is_new}, recent={is_recent}");
                return None;
            }
            let call = match Call::incoming(frame, std::time::Instant::now()) {
                Ok(call) => call,
                Err(end) => {
                    log::warn!("A pushed call is not taken: {end:?}");
                    return None;
                }
            };
            if let Some(current) = &flags.call {
                return Some(call.busy(current.peer == call.peer));
            }
            let info = CallInfo { peer: call.peer, outgoing: false, state: call.state, refusal: String::new() };
            self.core.set_call(&mut flags, Some(info));
            self.call = Some(call);
        }
        self.step(|_, _| None)
    }

    /// The step that neither the user nor a frame brings: the relay's answer, the end of a limit, or
    /// the silence of the other phone.
    async fn next(&mut self) -> Option<OutgoingBody> {
        let deadline = self.call.as_ref().and_then(|call| call.deadline);
        let closed = lock(&self.core.sound).as_ref().map(|sound| sound.closed());
        let joined = async {
            match &mut self.joined {
                Some(joined) => joined.await.ok(),
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            relay = joined => {
                self.joined = None;
                self.step(|call, now| match relay {
                    Some(relay) => call.relay_ready(relay, now),
                    None => call.relay_failed(),
                })
            }
            Some(()) = async { Some(sleep_until(deadline?.into()).await) } => self.step(Call::check_time),
            Some(()) = async { Some(closed?.await) } => self.step(|call, _| call.lost()),
        }
    }

    fn step(
        &mut self,
        step: impl FnOnce(&mut Call, std::time::Instant) -> Option<OutgoingBody>,
    ) -> Option<OutgoingBody> {
        let call = self.call.as_mut()?;
        let message = step(call, std::time::Instant::now());
        // Before the interface hears of it, which then asks for sound at once.
        if let Some(keys) = call.srtp()
            && let Some(media) = self.media.take()
        {
            match sound::start(keys) {
                Ok((sound, carried)) => {
                    *lock(&self.core.sound) = Some(Arc::new(sound));
                    let _ = media.send(carried);
                }
                Err(error) => log::error!("The call has no sound: {error}"),
            }
        }
        self.core.change_call(CallInfo {
            peer: call.peer,
            outgoing: call.is_outgoing,
            state: call.state,
            refusal: call.refusal.clone(),
        });
        match call.state {
            call::State::SigningIn if self.media.is_none() => {
                let (sender, joined) = oneshot::channel();
                let (media, start) = oneshot::channel();
                (self.joined, self.media) = (Some(joined), Some(media));
                let relays = call.relays().iter().map(|relay| relay.rtp).collect();
                tokio::spawn(relay::join(call.party(self.own_id), call.session().to_string(), relays, sender, start));
            }
            call::State::Ended(_) => {
                (self.call, self.joined, self.media) = (None, None, None);
                *lock(&self.core.sound) = None;
            }
            _ => {}
        }
        message
    }
}

impl Drop for Line<'_> {
    fn drop(&mut self) {
        *lock(&self.core.sound) = None;
        let shown = lock(&self.core.flags).call.clone();
        if let Some(call) = shown {
            self.core.change_call(CallInfo { state: call::State::Ended(call::End::Disconnected), ..call });
        }
    }
}

/// What the live loop has to do besides reading frames.
enum Wake {
    Send(ToSocket),
    Call(Option<OutgoingBody>),
    Reload,
    Reloaded(Result<(Vec<ChatPreview>, String, bool), String>),
}

async fn run_live(
    core: &Arc<Core>,
    attempt: usize,
) -> Result<std::convert::Infallible, SocketError> {
    let env = &core.env;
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
    core.emit(UiEvent::Connected);
    let newest_saved = keep_pushed(env, &chat, Vec::new(), Vec::new(), Vec::new()).map_err(SocketError::Lost)?;
    socket.request_missed(socket::CMD_MISSED, 1, newest_saved).await?;
    let mutes_seq = socket.request(None, &mobile::mutes_request()).await?;
    // Zalo resends everything we never confirmed, even if it is saved, so page by its answers.
    let mut missed_after: HashMap<u16, i64> = HashMap::new();
    // The first reload catches anything that arrived while disconnected.
    let mut reload_at = Some(Instant::now());
    let mut last_reload = None;
    // Beside the loop, so that it holds up neither a call nor a message.
    let mut reload = None;
    // Before `outbox`, so that it is dropped after it: a call that was still queued ends too.
    let mut line = Line::new(core, chat.uid as u32);
    let (sender, mut outbox) = mpsc::unbounded_channel();
    *lock(&OUTBOX) = Some(sender);
    let mut unconfirmed = HashMap::new();
    let mut unanswered = HashMap::new();
    loop {
        let is_reloading = reload.is_some();
        let wake = async {
            tokio::select! {
                Some(outgoing) = outbox.recv() => Wake::Send(outgoing),
                message = line.next() => Wake::Call(message),
                _ = reload_due(LIVE.subscribe(), reload_at.unwrap_or_else(Instant::now), last_reload), if reload_at.is_some() && !is_reloading => Wake::Reload,
                result = async { reload.as_mut().expect("checked below").await }, if is_reloading => Wake::Reloaded(result),
            }
        };
        let event = match socket.next(wake).await? {
            Event::Woken(Wake::Send(ToSocket::Call(command))) => Event::Woken(Wake::Call(line.on_command(command))),
            Event::Woken(Wake::Send(ToSocket::Pushed(frame))) => Event::Frame(frame),
            event => event,
        };
        if let Event::Woken(Wake::Call(message)) = event {
            if let Some(message) = message {
                socket.request(None, &message).await?;
            }
            continue;
        }
        if let Event::Woken(Wake::Send(ToSocket::Request(to, request, reply))) = event {
            // The user may already have been told that Zalo did not answer.
            if !reply.is_closed() {
                unanswered.insert(socket.request(to, &request).await?, reply);
            }
            continue;
        }
        if let Event::Woken(Wake::Send(ToSocket::Message(outgoing))) = event {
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
            if frame.is_answer && frame.seq == mutes_seq {
                let data = frame.body.get("data").unwrap_or(&frame.body);
                // Not `describe_object`: its keys could be IDs if Zalo's lists are not arrays.
                log::info!("Mutes answer: code={}, data={}", frame.code, type_description(data));
                if core.keep_mutes(&frame) {
                    // The first reload is often done by now, without the mutes.
                    reload_at.get_or_insert(Instant::now());
                }
                continue;
            }
            if frame.is_answer && let Some(reply) = unanswered.remove(&frame.seq) {
                log::info!(
                    "Request answer: command={}, code={}, body={}",
                    frame.cmd,
                    frame.code,
                    describe_object(&frame.body)
                );
                if socket::is_recall_command(frame.cmd) {
                    // By then `finish_recall` has changed the saved message.
                    reload_at.get_or_insert(Instant::now() + Duration::from_millis(300));
                }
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
                        if message.kind == mobile::REACTION {
                            // By then `finish_reaction` has saved it.
                            reload_at.get_or_insert(Instant::now() + Duration::from_millis(300));
                            continue;
                        }
                        keep_pushed(env, &chat, vec![message], Vec::new(), Vec::new()).map_err(SocketError::Lost)?;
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
            if call::is_call_command(frame.cmd) {
                log::info!(
                    "Call frame: command={}, answer={}, code={}, body={}",
                    frame.cmd,
                    frame.is_answer,
                    frame.code,
                    describe_object(&frame.body)
                );
                if let Some(message) = line.on_frame(&frame) {
                    socket.request(None, &message).await?;
                }
                continue;
            }
            if socket::is_read_command(frame.cmd) && !frame.is_answer {
                if keep_reads(env, &chat, &frame).map_err(SocketError::Lost)? {
                    reload_at.get_or_insert(Instant::now() + Duration::from_millis(300));
                }
                continue;
            }
            let mut is_message = socket::is_message_command(frame.cmd);
            log::info!("Pushed command {}, message={is_message}", frame.cmd);
            let one_to_one = socket::is_one_to_one_command(frame.cmd);
            if is_message || one_to_one {
                let mut pushed = mobile::parse_pushed(&frame, !one_to_one, chat.uid, &chat.crypt_key);
                log::info!(
                    "Pushed items: {}, messages={}, recalls={}, reactions={}, code={}, body={}",
                    pushed.count,
                    pushed.messages.len(),
                    pushed.recalls.len(),
                    pushed.reactions.len(),
                    frame.code,
                    describe_object(&frame.body)
                );
                let only_reactions = socket::is_reaction_command(frame.cmd);
                if !one_to_one || only_reactions {
                    pushed.messages.clear(); // the reload brings them
                }
                is_message |=
                    !pushed.messages.is_empty() || !pushed.recalls.is_empty() || !pushed.reactions.is_empty();
                let more = json_flag(&frame.body, "more")
                    || json_flag(&frame.body, "hasMore")
                    || pushed.count >= socket::MISSED_PAGE;
                keep_pushed(env, &chat, pushed.messages, pushed.recalls, pushed.reactions)
                    .map_err(SocketError::Lost)?;
                let asked_after = missed_after.entry(frame.cmd).or_default();
                if socket::has_missed_pages(frame.cmd) && more && pushed.newest_id > *asked_after {
                    *asked_after = pushed.newest_id;
                    let sub_cmd = if frame.cmd == socket::CMD_MISSED { 0 } else { frame.sub_cmd };
                    socket.request_missed(frame.cmd, sub_cmd, pushed.newest_id).await?;
                }
            }
            if is_message {
                reload_at.get_or_insert(Instant::now() + Duration::from_millis(300));
            }
            continue;
        }
        let Event::Woken(Wake::Reloaded(result)) = event else {
            // shortcut: every push reloads the whole inbox; show pushed messages directly if busy groups make this slow.
            (reload_at, last_reload) = (None, Some(Instant::now()));
            reload = Some(Box::pin(finish_load_messages(env.clone())));
            continue;
        };
        reload = None;
        match result {
            Ok((items, note, true)) => {
                let flags = lock(&core.flags);
                if flags.signed_in {
                    core.emit(UiEvent::LoadFailed(false));
                    core.emit_inbox(&flags, conversations(items, &flags));
                    core.emit(UiEvent::Status { text: note, error: false });
                }
            }
            Err(error) if error == mobile::SESSION_OVER => return Err(SocketError::Rejected(102)),
            Ok((_, note, false)) | Err(note) => {
                log::warn!("Live reload failed: {note}");
                core.emit(UiEvent::LoadFailed(true));
                core.note("New messages could not be loaded. Trying again soon.");
                reload_at = Some(Instant::now() + Duration::from_secs(10));
            }
        }
    }
}

/// A message from this phone. Its client ID and time are set when it is sent.
fn outgoing(thread_id: i64, is_group: bool, kind: &str, text: String, picture: String) -> ChatMessage {
    ChatMessage {
        id: 0,
        cli_id: 0,
        thread_id,
        is_group,
        is_self: true,
        ts_ms: 0,
        sender_name: String::new(),
        text,
        kind: kind.to_string(),
        picture,
        file: None,
        sender_id: 0,
        quote: None,
        card: Card::default(),
    }
}

/// Choosing a file in another app closes the chat socket with the screen, so wait until it is open again.
async fn wait_connected() -> Result<(), String> {
    for _ in 0..30 {
        if lock(&OUTBOX).as_ref().is_some_and(|outbox| !outbox.is_closed()) {
            return Ok(());
        }
        sleep(Duration::from_millis(500)).await;
    }
    Err(NOT_CONNECTED.to_string())
}

/// Sends one message over the open chat socket. `Ok` only when Zalo confirmed it.
async fn deliver(message: ChatMessage, body: BuildBody) -> Result<(), String> {
    let (reply, answer) = oneshot::channel();
    let outbox = lock(&OUTBOX).clone();
    let message = ToSocket::Message(Outgoing { message, body, reply });
    if !outbox.is_some_and(|outbox| outbox.send(message).is_ok()) {
        return Err(NOT_CONNECTED.to_string());
    }
    match timeout(Duration::from_secs(20), answer).await {
        Ok(Ok(result)) => result,
        _ => Err("Zalo did not confirm this message. Check the chat before sending it again.".to_string()),
    }
}

/// `false` if there is no chat socket, and then no call either.
fn send_call_command(command: CallCommand) -> bool {
    lock(&OUTBOX).as_ref().is_some_and(|outbox| outbox.send(ToSocket::Call(command)).is_ok())
}

/// Asks Zalo something over the open chat socket.
async fn ask(request: OutgoingBody) -> Result<Frame, String> {
    let answer = ask_once(None, request).await?;
    answer.ok_or_else(|| "Zalo did not answer. Try again in a moment.".to_string())
}

/// `None` if Zalo did not answer, and an error if it was not asked.
async fn ask_once(to: Option<Recipient>, request: OutgoingBody) -> Result<Option<Frame>, String> {
    let (reply, answer) = oneshot::channel();
    let outbox = lock(&OUTBOX).clone();
    if !outbox.is_some_and(|outbox| outbox.send(ToSocket::Request(to, request, reply)).is_ok()) {
        return Err("Not connected to Zalo. Try again in a moment.".to_string());
    }
    Ok(timeout(Duration::from_secs(20), answer).await.ok().and_then(Result::ok))
}

/// Recalls one of the user's messages. `Ok` only when Zalo confirmed it; otherwise the message stays
/// as it is until Zalo's own notice comes.
async fn finish_recall(env: Env, message: ChatMessage, body: OutgoingBody) -> Result<(), String> {
    let chat = read_chat_session(&env)?;
    let to = Recipient {
        id: u32::try_from(message.thread_id).map_err(|_| "Unknown recipient.")?,
        is_group: message.is_group,
        message_id: message.cli_id,
    };
    let cmd = body.cmd;
    let recall = Recall {
        thread_id: message.thread_id,
        id: message.id,
        cli_id: message.cli_id,
        is_self: true,
        gone: false,
    };
    let confirmed = match ask_once(Some(to), body).await? {
        Some(answer) => mobile::recall_confirmed(&answer, cmd)?,
        None => false,
    };
    if confirmed {
        keep_pushed(&env, &chat, Vec::new(), vec![recall], Vec::new())?;
    } else if !lock(&HISTORY).recalled.iter().any(|known| known.is_about(&message)) {
        return Err("Zalo did not confirm the recall, so the others may still see this message.".to_string());
    }
    Ok(())
}

/// Sends the user's reaction. `Ok` only when Zalo confirmed it like a message; otherwise nothing changes here.
async fn finish_reaction(
    env: Env,
    message: ChatMessage,
    body: OutgoingBody,
    mut reaction: Reaction,
) -> Result<(), String> {
    let chat = read_chat_session(&env)?;
    let carrier = outgoing(message.thread_id, message.is_group, mobile::REACTION, String::new(), String::new());
    deliver(carrier, Box::new(move |_| Ok(body))).await.map_err(|error| {
        if error == NOT_CONNECTED { error } else { "Zalo refused or did not confirm this reaction.".to_string() }
    })?;
    // Later than what is held, also when the phone's clock is behind Zalo's.
    let held = lock(&HISTORY).reactions.get(&message.id).into_iter().flatten().map(|held| held.ts_ms).max();
    reaction.ts_ms = (mobile::unix_ms() as i64).max(held.unwrap_or(0) + 1);
    keep_pushed(&env, &chat, Vec::new(), Vec::new(), vec![reaction])?;
    Ok(())
}

/// The IDs of the user's sticker packs, in their order.
async fn sticker_packs() -> Result<Vec<i32>, String> {
    mobile::parse_sticker_packs(&ask(mobile::sticker_packs_request()).await?)
}

/// The name and stickers of one of the packs from `sticker_packs`; do not ask for any other pack.
async fn sticker_pack(pack: i32) -> Result<(String, Vec<Sticker>), String> {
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

/// Uploads a photo, video or file from the phone, then sends its message to the chat.
/// `progress` gets the bytes uploaded so far and the total. `Ok` only when Zalo confirmed the
/// message; an error is for the user, and nothing is sent again by itself.
async fn upload_and_deliver(
    env: Env,
    mut message: ChatMessage,
    path: PathBuf,
    send_as: SendAs,
    progress: impl Fn(u64, u64),
) -> Result<(), String> {
    let chat = read_chat_session(&env)?;
    let mut media = tokio::task::spawn_blocking(move || media::read(&path, send_as))
        .await
        .map_err(|error| crashed("File", &error))??;
    wait_connected().await?;
    let uploaded = MobileClient::new()?
        .upload(&chat, message.thread_id, message.is_group, &mut media, progress)
        .await?;
    let body = media::outgoing_media(&media, &uploaded, message.is_group)?;
    if let Kind::Photo { .. } = media.kind {
        message.picture = uploaded.url;
    }
    wait_connected().await?;
    if !is_current_session(&env, &chat) {
        return Err("The account changed, so nothing was sent.".to_string());
    }
    deliver(message, Box::new(move |_| Ok(body))).await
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
        history.recall(older.recalls);
        history.react(older.reactions);
        let added = history.add_older(thread_id, id, older.messages, oldest_id, finished);
        save_history(&env, &history);
        if added || finished {
            return Ok((history.thread(thread_id), !finished));
        }
    }
    Ok((lock(&HISTORY).thread(thread_id), true))
}

/// Saves one-to-one messages and any recalls and reactions from the socket and returns the newest saved ID.
fn keep_pushed(
    env: &Env,
    chat: &mobile::ChatSession,
    messages: Vec<ChatMessage>,
    recalls: Vec<Recall>,
    reactions: Vec<Reaction>,
) -> Result<i64, String> {
    let mut history = lock(&HISTORY);
    if !is_current_session(env, chat) {
        return Err("the account changed".to_string());
    }
    open_history(&mut history, env, chat.uid)?;
    let held = history.clone();
    history.recall(recalls);
    history.add_pushed(messages);
    history.react(reactions);
    if *history != held {
        save_history(env, &history);
    }
    Ok(history.newest_pushed())
}

/// Clears the unread marks of what was read on another device. Zalo gets no answer.
/// Returns whether the inbox has to be shown again.
fn keep_reads(env: &Env, chat: &mobile::ChatSession, frame: &Frame) -> Result<bool, String> {
    let Some(reads) = mobile::parse_reads(frame) else {
        // Not `describe_object`, which shows some values.
        log::info!("Read elsewhere: command={}, unknown shape {}", frame.cmd, type_description(&frame.body));
        return Ok(false);
    };
    let mut history = lock(&HISTORY);
    if !is_current_session(env, chat) {
        return Err("the account changed".to_string());
    }
    open_history(&mut history, env, chat.uid)?;
    let named = reads.len();
    let (opened, waiting) = (history.opened.clone(), history.reads.clone());
    history.read_elsewhere(reads);
    let changed = history.opened != opened;
    if changed || history.reads != waiting {
        save_history(env, &history);
    }
    log::info!(
        "Read elsewhere: command={}, type={:?}, conversations={named}, changed={changed}, waiting={}",
        frame.cmd,
        mobile::value_to_i64(&frame.body["type"]),
        history.reads.len()
    );
    Ok(changed)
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

/// Whether Zalo refuses the saved session itself. One refusal elsewhere is only a reason to ask: the
/// chat socket also refuses an old key set, and a failed connection says nothing.
async fn session_is_over(env: &Env) -> bool {
    let (Ok(chat), Ok(client)) = (read_chat_session(env), MobileClient::new()) else {
        return false;
    };
    let refused = client.chat_groups(&chat).await.is_err_and(|error| error == mobile::SESSION_OVER);
    refused && is_current_session(env, &chat)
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

/// The sign-in answer can come without a name, so the one from the profile is kept for the next start.
fn keep_own_name(env: &Env, name: &str) {
    let Ok(mut saved) = read_saved_session(env) else { return };
    if saved.display_name != name {
        saved.display_name = name.to_string();
        if let Err(error) = save_session(env, &saved) {
            log::warn!("Could not save the name of the account: {error}");
        }
    }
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

/// Newest first. My Cloud stays however old it is, because the interface has its own way to it.
fn keep_newest(items: &mut Vec<ChatPreview>) {
    let mut place = 0;
    items.retain(|item| {
        place += 1;
        place <= 50 || item.thread_id == history::MY_CLOUD && !item.is_group
    });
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
        Err(error) if error == mobile::SESSION_OVER => return Err(error),
        Err(error) => {
            errors.push(error);
            Vec::new()
        }
    };
    let group_ids: HashSet<i64> = groups.iter().map(|group| group.id).collect();
    let mut messages = Vec::new();
    let mut recalls = Vec::new();
    let mut reactions = Vec::new();
    let mut cursor_cli = 0i64;
    let mut cursor_glb = 0i64;
    for _ in 0..3 {
        match client.chat_femc(&chat, cursor_cli, cursor_glb).await {
            Ok(data) => {
                let page =
                    mobile::parse_chat_messages(&data, chat.uid, &group_ids, &chat.crypt_key);
                recalls.extend(mobile::parse_recalls(&data, chat.uid, &group_ids));
                reactions.extend(mobile::parse_reactions(&data, chat.uid, &group_ids));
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
                recalls.extend(mobile::parse_recalls(&data, chat.uid, &group_ids));
                reactions.extend(mobile::parse_reactions(&data, chat.uid, &group_ids));
                log::info!(
                    "Preload page: {} messages; so far {} recalls and {} reactions",
                    page.len(),
                    recalls.len(),
                    reactions.len()
                );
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
        let mut next = history.clone();
        next.recall(recalls);
        next.react(reactions);
        next.hide_recalled(&mut messages);
        messages.extend(next.messages.iter().cloned());
        items = mobile::build_chat_previews(messages, &groups, usize::MAX);
        // Without the group list, group messages can be filed under their sender, so do not keep them.
        if errors.is_empty() && is_current_session(&env, &chat) {
            next.note_latest(&latest);
            next.messages = items.iter().flat_map(|item| item.messages.clone()).collect();
            next.start_unread();
            next.settle_reads();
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
    keep_newest(&mut items);
    let mut names = HashMap::new();
    let mut missed = 0;
    // One that was looked up and is still unnamed has a phone number as its name, so do not ask again.
    let looked_up = |item: &ChatPreview| lock(&HISTORY).names.contains_key(&item.thread_id);
    for preview in items.iter_mut().filter(|item| is_unnamed(item) && !looked_up(item)) {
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
    phone: &str,
    password: &str,
    attempt: &Attempt,
    step: Step,
) -> Result<(), String> {
    if phone.is_empty() || password.is_empty() {
        return Err("Enter your phone number and password.".into());
    }
    match step {
        Step::Fresh => Ok(()),
        Step::Question => {
            let question = attempt
                .question
                .as_ref()
                .ok_or_else(|| INTERRUPTED.to_string())?;
            let required = question.answer_type.max(1);
            if attempt.selected_count() < required {
                return Err(if required == 1 {
                    "Select an answer.".into()
                } else {
                    format!("Select {required} answers.")
                });
            }
            Ok(())
        }
        Step::Code => {
            if attempt.code.len() != 6 || !attempt.code.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("Enter the 6 digits of the code.".into());
            }
            Ok(())
        }
        Step::Captcha => {
            if attempt.captcha_answer.trim().is_empty() {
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
    core: Arc<Core>,
) -> UiEvent {
    let mut state = lock(&core.attempt).clone();
    let api = match MobileClient::new() {
        Ok(api) => api,
        Err(error) => {
            return UiEvent::Failed { message: error };
        }
    };

    if step == Step::Fresh {
        let device_id = match api.register_device(&core.env.advertising_id).await {
            Ok(device_id) => device_id,
            Err(error) => return UiEvent::Failed { message: error },
        };
        log::info!("Registered mobile device identity");
        let device = match MobileDevice::new(&core.env.advertising_id, &device_id) {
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

    if state.mode == Mode::TwoStep {
        let way = state.question.as_ref().and_then(|question| {
            let index = state.selected.iter().position(|selected| *selected)?;
            question.choices.get(index).cloned()
        });
        let (Some(url), Some(way)) = (state.two_step.clone(), way) else {
            return UiEvent::Failed {
                message: INTERRUPTED.to_string(),
            };
        };
        if step != Step::Code {
            return match api.send_two_step_code(&device.user_agent, &url, &way.id).await {
                Ok(()) => UiEvent::AskCode {
                    wait_minutes: if way.id == "2" { 15 } else { 5 },
                    way: way.label,
                },
                Err(message) => UiEvent::Failed { message },
            };
        }
        match api.check_two_step_code(&device.user_agent, &url, &way.id, &state.code).await {
            Ok(Some(token)) => {
                state.verification_token = token;
                state.mode = Mode::VerifyAccount;
            }
            // With the same device, which Zalo now knows.
            Ok(None) => {
                state.question = None;
                state.selected.clear();
                state.mode = Mode::Password;
            }
            Err(message) => return UiEvent::Failed { message },
        }
        // A code works once, so a network error below must not lose what it gave.
        *lock(&core.attempt) = state.clone();
    }

    let response = match state.mode {
        Mode::TwoStep => unreachable!("the code was checked above"),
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
                        *lock(&core.attempt) = state;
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
            *lock(&core.attempt) = state.clone();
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
                core.env.clone(),
            )
            .await;
            if matches!(event, UiEvent::SignedIn { .. }) {
                *lock(&core.attempt) = Attempt::default();
            } else {
                *lock(&core.attempt) = state;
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
        if let Some(url) = mobile::two_step_url(data) {
            let choices = match api.two_step_ways(&device.user_agent, &url).await {
                Ok(ways) => ways,
                Err(message) => return UiEvent::Failed { message },
            };
            log::info!("Two-step check requested ({} ways)", choices.len());
            let title = "Two-step verification".to_string();
            let message = "Select where Zalo should send the code.".to_string();
            state.mode = Mode::TwoStep;
            state.h5 = None;
            state.two_step = Some(url);
            state.selected = vec![false; choices.len()];
            state.question = Some(Question {
                content: title.clone(),
                note: message.clone(),
                question_type: String::new(),
                answer_type: 1,
                choices: choices.clone(),
            });
            return UiEvent::AskQuestion { title, message, choices, required: 1, rejection: None };
        }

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

    // No challenge that zrust knows. Without the shape of the answer nobody can tell what Zalo wants.
    log_question_shape("Sign-in", response.data.as_ref().unwrap_or(&Value::Null));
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

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    /// Held by the tests that change the messages, which all cores share.
    static HISTORY_IN_USE: Mutex<()> = Mutex::new(());

    /// A core with its own folder, and what it says. Nothing here may reach Zalo.
    fn start(name: &str) -> (Arc<Core>, Receiver<UiEvent>, PathBuf) {
        // As on Android, the cache folder is beside this one.
        let dir = std::env::temp_dir().join(format!("zrust-core-{name}-{}/files", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (sender, events) = std::sync::mpsc::channel();
        let core = Core::start(&dir, move |_, event| {
            let _ = sender.send(event);
        })
        .unwrap();
        (core, events, dir)
    }

    fn wait<T>(events: &Receiver<UiEvent>, pick: impl Fn(UiEvent) -> Option<T>) -> T {
        loop {
            let event = events.recv_timeout(Duration::from_secs(10)).expect("the event never came");
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    fn status(event: UiEvent) -> Option<(String, bool)> {
        match event {
            UiEvent::Status { text, error } => Some((text, error)),
            _ => None,
        }
    }

    #[test]
    fn a_saved_session_is_restored_and_removed_by_logging_out() {
        let _alone = lock(&HISTORY_IN_USE);
        for delete_messages in [false, true] {
            let (core, events, dir) = start(&format!("session-{delete_messages}"));
            assert_eq!(core.restore_session(), None);
            // Without a user ID every request stops before the network.
            let session = r#"{"session_key":"k","display_name":" Test ","data":{}}"#;
            write_private(&dir.join(SESSION_FILE), session.as_bytes()).unwrap();
            write_private(&dir.join(HISTORY_FILE), b"{}").unwrap();
            assert_eq!(core.restore_session().as_deref(), Some("Test"));
            assert_eq!(wait(&events, status), ("Loading messages...".to_string(), false));
            assert!(wait(&events, status).1);

            core.log_out(delete_messages);
            wait(&events, |event| matches!(event, UiEvent::SignedOut).then_some(()));
            assert!(wait(&events, status).0.starts_with("Logged out on this phone, but"));
            assert!(!dir.join(SESSION_FILE).exists());
            assert_eq!(dir.join(HISTORY_FILE).exists(), !delete_messages);
            assert!(!core.send_text(1, false, "hi", 0));
            std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn the_own_name_replaces_the_phone_number_and_nothing_else() {
        let (core, _events, dir) = start("own-name");
        let session = r#"{"session_key":"k","phone_num":"0900000001","data":{"user_id":"5"}}"#;
        write_private(&dir.join(SESSION_FILE), session.as_bytes()).unwrap();
        assert_eq!(read_saved_session(&core.env).unwrap().account_name(), "0900000001");
        keep_own_name(&core.env, "Bạn Thử");
        let saved = read_saved_session(&core.env).unwrap();
        assert_eq!((saved.account_name(), saved.session_key.as_str()), ("Bạn Thử", "k"));
        assert_eq!((saved.phone_num.as_str(), &saved.data["user_id"]), ("0900000001", &serde_json::json!("5")));
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_session_that_zalo_ended_leaves_only_the_messages() {
        let (core, events, dir) = start("dead");
        let session = r#"{"session_key":"k","data":{}}"#;
        write_private(&dir.join(SESSION_FILE), session.as_bytes()).unwrap();
        write_private(&dir.join(HISTORY_FILE), b"{}").unwrap();
        lock(&core.flags).signed_in = true;
        // Without a user ID the question stops before the network, which must not count as a refusal.
        assert!(!tokio::runtime::Runtime::new().unwrap().block_on(session_is_over(&core.env)));

        lock(&core.flags).logging_out = true;
        core.end_dead_session(); // the user was faster
        assert!(dir.join(SESSION_FILE).exists());

        lock(&core.flags).logging_out = false;
        core.end_dead_session();
        wait(&events, |event| matches!(event, UiEvent::SignedOut).then_some(()));
        assert_eq!(wait(&events, status), (mobile::SESSION_OVER.to_string(), true));
        wait(&events, |event| matches!(event, UiEvent::SessionOver).then_some(()));
        assert!(!dir.join(SESSION_FILE).exists() && dir.join(HISTORY_FILE).exists());
        assert!(!lock(&core.flags).signed_in && !lock(&core.flags).logging_out);
        core.end_dead_session(); // found out twice
        assert!(events.try_recv().is_err());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn commands_are_refused_when_signed_out_or_busy() {
        let (core, events, dir) = start("refused");
        while events.try_recv().is_ok() {}
        core.load_messages();
        core.log_out(true);
        assert!(!core.load_members(1) && !core.load_older(1, true) && !core.send_text(1, true, "hi", 0));
        assert!(!core.download(1, 1, 1));
        assert!(events.try_recv().is_err());

        core.sign_in("0900000000", "");
        assert_eq!(status(events.try_recv().unwrap()).unwrap().0, "Enter your phone number and password.");
        assert!(!lock(&core.flags).busy);

        *lock(&core.flags) = Flags { busy: true, signed_in: true, older_loading: true, ..Flags::default() };
        core.sign_in("0900000000", "password");
        core.cancel_sign_in();
        core.toggle_choice(0);
        core.load_messages();
        assert!(!core.load_members(1) && !core.load_older(1, true) && !core.send_text(1, true, "  ", 0));
        assert!(events.try_recv().is_err());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_message_being_sent_survives_a_reload_and_comes_back_when_it_fails() {
        let (core, events, dir) = start("send");
        lock(&core.flags).signed_in = true;
        assert!(core.send_text(7, false, " hi ", 0));
        let sent = wait(&events, |event| match event {
            UiEvent::Sending { thread_id: 7, message } => Some(message),
            _ => None,
        });
        assert!(sent.sending && sent.text == "hi");
        // There is no socket, so it is not sent.
        let error = wait(&events, |event| match event {
            UiEvent::SendDone { thread_id: 7, text, error } if text == "hi" => error,
            _ => None,
        });
        assert!(error.starts_with("Not connected to Zalo"));

        let mut flags = lock(&core.flags);
        assert!(flags.sending.is_none());
        flags.sending = Some((7, Message { text: "again".to_string(), ..sent }));
        let preview = |thread_id| ChatPreview {
            title: String::new(),
            avatar: String::new(),
            preview: String::new(),
            last_ts_ms: 0,
            thread_id,
            is_group: false,
            messages: Vec::new(),
        };
        core.emit_inbox(&flags, conversations(vec![preview(7), preview(8)], &Flags::default()));
        drop(flags);
        assert!(!core.send_text(8, false, "second", 0));
        let items = wait(&events, |event| match event {
            UiEvent::Inbox(items) => Some(items),
            _ => None,
        });
        assert!(items[0].messages[0].sending && items[0].messages[0].text == "again");
        assert!(items[1].messages.is_empty());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn my_cloud_is_kept_however_old_it_is() {
        let ids = |cloud_at: usize| {
            let mut items: Vec<_> = (1..=60)
                .map(|id| ChatPreview {
                    title: String::new(),
                    avatar: String::new(),
                    preview: String::new(),
                    last_ts_ms: 0,
                    thread_id: id,
                    is_group: false,
                    messages: Vec::new(),
                })
                .collect();
            items[cloud_at].thread_id = history::MY_CLOUD;
            keep_newest(&mut items);
            items.iter().map(|item| item.thread_id).collect::<Vec<_>>()
        };
        assert_eq!(ids(55), (1..=50).chain([history::MY_CLOUD]).collect::<Vec<_>>());
        assert_eq!(ids(0).len(), 50);
    }

    #[test]
    fn only_a_message_of_the_user_is_recalled_and_nothing_is_sent_meanwhile() {
        const CHAT: i64 = 7;
        let _alone = lock(&HISTORY_IN_USE);
        let (core, events, dir) = start("recall");
        let mut own = outgoing(CHAT, false, "webchat", "secret".to_string(), String::new());
        (own.id, own.cli_id) = (5, 6);
        let other = ChatMessage { id: 7, is_self: false, ..own.clone() };
        lock(&HISTORY).messages.extend([own, other]);

        assert!(!core.recall(CHAT, 5)); // signed out
        lock(&core.flags).signed_in = true;
        assert!(!core.recall(CHAT, 7) && !core.recall(CHAT, 0) && !core.recall(1, 5));
        assert!(!core.react(CHAT, 8, "👍", true) && !core.react(CHAT, 7, "hi", true));
        assert!(!core.send_text(CHAT, false, "hi", 8) && !core.send_text(1, false, "hi", 5));
        lock(&core.flags).changing = true;
        assert!(!core.recall(CHAT, 5) && !core.send_text(CHAT, false, "hi", 0));
        assert!(!core.react(CHAT, 7, "👍", true));
        lock(&core.flags).changing = false;

        assert!(core.send_text(CHAT, false, "answer", 7));
        let quote = wait(&events, |event| match event {
            UiEvent::Sending { message, .. } => message.quote,
            _ => None,
        });
        assert_eq!((quote.text.as_str(), quote.from_me), ("secret", false));
        let draft = wait(&events, |event| match event {
            UiEvent::SendDone { text, error: Some(_), .. } => Some(text),
            _ => None,
        });
        assert_eq!(draft, "answer");

        // Without a session it stops before the socket, and the message stays.
        assert!(core.recall(CHAT, 5));
        let error = wait(&events, |event| match event {
            UiEvent::ChangeDone { thread_id: CHAT, error } => error,
            _ => None,
        });
        assert!(!error.is_empty() && !lock(&core.flags).changing);
        assert!(core.react(CHAT, 7, "👍", true)); // another person's message as well
        wait(&events, |event| matches!(event, UiEvent::ChangeDone { error: Some(_), .. }).then_some(()));
        let mut history = lock(&HISTORY);
        assert!(!history.reactions.contains_key(&7));
        assert!(history.messages.iter().any(|held| held.thread_id == CHAT && held.id == 5 && held.text == "secret"));
        history.messages.retain(|held| held.thread_id != CHAT);
        drop(history);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn reactions_are_counted_by_person() {
        let reaction = |uid, emoji: &str| {
            Reaction { thread_id: 7, message_id: 5, uid, emoji: emoji.to_string(), on: true, ts_ms: 1 }
        };
        let mut history = History { uid: 42, ..History::default() };
        history.react(vec![reaction(1, "👍"), reaction(1, "❤️"), reaction(42, "❤️")]);
        let message = ChatMessage { id: 5, ..outgoing(7, false, "webchat", "hi".to_string(), String::new()) };
        let row = message_rows(&history, &[message], &Flags::default()).remove(0);
        let counts: Vec<_> = row.reactions.iter().map(|it| (it.emoji.as_str(), it.count, it.mine)).collect();
        assert_eq!(counts, [("❤️", 2, true), ("👍", 1, false)]);
    }

    #[test]
    fn a_known_sender_in_a_group_has_a_picture_beside_the_message() {
        let mut flags = Flags {
            friends: vec![Friend { id: 9, name: String::new(), avatar: "a.jpg".to_string() }],
            strangers: HashMap::from([(10, "b.jpg".to_string()), (11, String::new())]),
            signed_in: true,
            ..Flags::default()
        };
        let avatar = |sender_id, is_group, is_self| {
            let sent = outgoing(7, is_group, "webchat", "hi".to_string(), String::new());
            let message = ChatMessage { sender_id, is_self, ..sent };
            message_rows(&History::default(), &[message], &flags).remove(0).avatar
        };
        assert_eq!(avatar(9, true, false), "a.jpg");
        assert!(avatar(8, true, false).is_empty() && avatar(0, true, false).is_empty());
        assert!(avatar(9, true, true).is_empty() && avatar(9, false, false).is_empty());
        assert_eq!((avatar(10, true, false).as_str(), avatar(11, true, false).as_str()), ("b.jpg", ""));

        // Nobody is asked for twice, and nobody at all without the friends list or against the user's wish.
        assert_eq!(flags.not_looked_up([8, 9, 10, 11, 12]), [8, 12]);
        assert_eq!(flags.found_strangers().len(), 1);
        flags.hides_strangers = true;
        assert!(flags.not_looked_up([8]).is_empty());
        flags.hides_strangers = false;
        flags.friends.clear();
        assert!(flags.not_looked_up([8]).is_empty());
    }

    #[test]
    fn media_and_stickers_fail_once_and_leave_the_draft_alone() {
        let (core, events, dir) = start("media");
        let sticker = Sticker { id: 5, pack: 0, kind: 2 };
        let send_file = |core: &Arc<Core>| {
            core.send_media(7, false, dir.join("none"), SendAs::File { name: "a.pdf".to_string() })
        };
        assert!(!core.send_sticker(7, false, sticker) && !send_file(&core)); // signed out
        lock(&core.flags).signed_in = true;
        for (is_sticker, label) in [(true, "[Sticker]"), (false, "[File]")] {
            assert!(if is_sticker { core.send_sticker(7, false, sticker) } else { send_file(&core) });
            let sent = wait(&events, |event| match event {
                UiEvent::Sending { thread_id: 7, message } => Some(message),
                _ => None,
            });
            assert!(sent.sending && sent.from_me && sent.text.starts_with(label));
            assert_eq!(sent.picture.is_empty(), !is_sticker);
            let (text, error) = wait(&events, |event| match event {
                UiEvent::SendDone { thread_id: 7, text, error } => Some((text, error)),
                _ => None,
            });
            assert!(text.is_empty() && error.is_some());
        }
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_profile_that_fails_names_its_person() {
        let (core, events, dir) = start("profile");
        core.load_profile(5); // signed out, so no event
        std::thread::sleep(Duration::from_millis(200));
        lock(&core.flags).signed_in = true;
        core.load_profile(7);
        // There is no session.
        let id = wait(&events, |event| match event {
            UiEvent::Profile { id, result: Err(_) } => Some(id),
            _ => None,
        });
        assert_eq!(id, 7);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_chat_starts_only_with_a_friend_from_the_list() {
        let (core, events, dir) = start("friends");
        let answer = || {
            wait(&events, |event| match event {
                UiEvent::Friends { friends, error } => Some((friends, error.is_some())),
                _ => None,
            })
        };
        core.load_friends(); // signed out, so no event
        assert!(lock(&core.flags).friends_task.is_none() && !core.start_chat(7));
        lock(&core.flags).signed_in = true;
        core.load_friends();
        // There is no session.
        assert_eq!(answer(), (Vec::new(), true));

        let friend = Friend { id: 7, name: "Test".to_string(), avatar: String::new() };
        lock(&core.flags).friends = vec![friend.clone()];
        core.load_friends();
        assert_eq!(answer(), (vec![friend], true));
        assert!(core.start_chat(7) && !core.start_chat(8));

        core.leave_account(String::new(), false);
        assert!(!core.start_chat(7) && lock(&core.flags).friends.is_empty());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    /// An old or missing list would ask Zalo, because this session has a user ID.
    #[test]
    fn saved_friends_show_without_a_request_and_only_to_their_account() {
        let (core, events, dir) = start("saved-friends");
        let session = r#"{"session_key":"k","zcid":"z","data":{"user_id":"5"}}"#;
        write_private(&dir.join(SESSION_FILE), session.as_bytes()).unwrap();
        let friend = |name: &str| Friend { id: 7, name: name.to_string(), avatar: "a.jpg".to_string() };
        let save = |uid| {
            let friends = vec![friend("0900000001")];
            let strangers = HashMap::from([(8, "b.jpg".to_string())]);
            save_friends(&core.env, &SavedFriends { uid, loaded_ms: mobile::unix_ms() as i64, friends, strangers });
        };
        save(6);
        assert!(read_friends(&core.env).is_none());
        save(5);
        lock(&core.flags).signed_in = true;
        core.open_friends();
        let shown = wait(&events, |event| match event {
            UiEvent::Friends { friends, error: None } => Some(friends),
            _ => None,
        });
        assert_eq!(shown, [friend(mobile::UNKNOWN_CONTACT)]);
        assert!(lock(&core.flags).friends_task.is_none());
        assert_eq!(lock(&core.flags).picture_of(8).unwrap(), "b.jpg");

        lock(&core.flags).busy = true; // so that nothing loads
        core.set_hides_strangers(true);
        assert!(lock(&core.flags).picture_of(8).is_none() && read_friends(&core.env).unwrap().strangers.is_empty());

        core.leave_account(String::new(), false);
        assert!(!dir.join(FRIENDS_FILE).exists());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_packs_from_the_list_are_asked_for() {
        let (core, events, dir) = start("stickers");
        lock(&core.flags).signed_in = true;
        assert!(!core.load_sticker_pack(0));
        core.load_sticker_packs();
        // There is no socket, so only the built-in pack is left.
        let (packs, error) = wait(&events, |event| match event {
            UiEvent::StickerPacks { packs, error } => Some((packs, error)),
            _ => None,
        });
        assert!(packs == [0] && error.is_some());
        assert!(!core.load_sticker_pack(50) && core.load_sticker_pack(0));
        let stickers = wait(&events, |event| match event {
            UiEvent::StickerPack { pack: 0, result } => Some(result.unwrap().1),
            _ => None,
        });
        assert_eq!(stickers, mobile::built_in_stickers());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_a_finished_download_stays_and_signing_out_deletes_it() {
        let (core, events, dir) = start("download");
        let path = downloads_dir(&core.env).join("1");
        let save = |ending: Option<Result<(), String>>| {
            let (saved, is_saved) = std::sync::mpsc::channel();
            let at = path.clone();
            let run = async move {
                write_private(&at, b"hello").unwrap();
                saved.send(()).unwrap();
                match ending {
                    Some(result) => result,
                    None => std::future::pending().await,
                }
            };
            let started = core.start_download(path.clone(), run, |result| UiEvent::DownloadDone {
                thread_id: 7,
                id: 1,
                ts_ms: 2,
                result: result.map(|path| (path, "a.pdf".to_string())),
            });
            started.then(|| is_saved.recv_timeout(Duration::from_secs(10)).unwrap()).is_some()
        };
        let done = || {
            wait(&events, |event| match event {
                UiEvent::DownloadDone { result, .. } => Some(result),
                _ => None,
            })
        };
        let gone = || (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            !path.exists()
        });
        assert!(!save(None)); // signed out
        lock(&core.flags).signed_in = true;
        assert!(save(Some(Err("No".to_string()))));
        assert_eq!(done(), Err("No".to_string()));
        assert!(!path.exists() && lock(&core.flags).download.is_none());

        assert!(save(None));
        assert!(!save(None)); // one at a time
        while events.try_recv().is_ok() {}
        core.cancel_download();
        assert!(gone() && events.try_recv().is_err());

        assert!(save(Some(Ok(()))));
        assert_eq!(done(), Ok((path.clone(), "a.pdf".to_string())));
        assert!(path.exists());
        core.leave_account(String::new(), false);
        assert!(!path.exists() && !path.parent().unwrap().exists());

        lock(&core.flags).signed_in = true;
        assert!(save(None));
        core.leave_account(String::new(), false);
        assert!(gone() && lock(&core.flags).download.is_none());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_conversation_is_muted_until_the_end_of_its_mute() {
        let (core, events, dir) = start("mutes");
        let answer = |code, body| Frame {
            cmd: 620,
            sub_cmd: 0,
            seq: 1,
            code,
            is_answer: true,
            is_receipt: false,
            from: 0,
            to: 0,
            id: 0,
            body,
        };
        let muted = || {
            let items = [(1, true), (2, true), (3, true), (1, false)].map(|(id, is_group)| Conversation {
                id,
                is_group,
                title: String::new(),
                avatar: String::new(),
                preview: String::new(),
                last_ts_ms: 0,
                unread: true,
                loads_older: false,
                muted: false,
                messages: Vec::new(),
            });
            core.emit_inbox(&lock(&core.flags), items.into());
            wait(&events, |event| match event {
                UiEvent::Inbox(items) => Some(items.iter().map(|item| item.muted).collect::<Vec<_>>()),
                _ => None,
            })
        };
        assert_eq!(muted(), [false; 4]);
        let now = mobile::unix_ms() / 1000;
        let mutes = answer(0, serde_json::json!({"data": {"group": [
            {"id": 1, "start_time": now - 100, "duration": 3600},
            {"id": 2, "start_time": now - 100, "duration": 50},
            {"id": 3, "start_time": now - 100, "duration": -1},
        ]}}));
        assert!(core.keep_mutes(&mutes) && !core.keep_mutes(&mutes));
        assert_eq!(muted(), [true, false, true, false]);
        // A refused or unreadable answer changes nothing.
        assert!(!core.keep_mutes(&answer(5, Value::Null)) && !core.keep_mutes(&answer(0, Value::Null)));
        assert_eq!(muted(), [true, false, true, false]);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    fn call_state(event: UiEvent) -> Option<call::State> {
        match event {
            UiEvent::Call(call) => Some(call.state),
            _ => None,
        }
    }

    /// The push of a new call from `from`, through a relay on this computer.
    fn pushed_call(from: i64, id: i32, age_ms: i64, relay: SocketAddr) -> Frame {
        let body = serde_json::json!({ "data": {
            "id": id, "ts": mobile::unix_ms() as i64 - age_ms, "checkExpire": 30_000,
            "protocol": 3, "sessId": "an-invented-session-with-more-than-thirty-characters",
            "rtpIP": relay.to_string(),
            "zrtc_config": { "srtpMode": 1 }, "codec": [{ "name": "opus/16000/1" }],
            "extendData": { "srtpMode": 1 },
        }});
        Frame { cmd: 402, sub_cmd: 0, seq: 1, code: 0, is_answer: false, is_receipt: false, from, to: 0, id: 0, body }
    }

    /// Lets the phone in, and returns its address.
    async fn let_in(relay: &tokio::net::UdpSocket, call_id: i32) -> SocketAddr {
        let mut buffer = [0; 1500];
        let (_, phone) = relay.recv_from(&mut buffer).await.unwrap();
        // The header of the answer repeats the request's, with 2 for a response.
        buffer[0] = 2;
        let answer = [&buffer[..21], &[0; 4], &call_id.to_le_bytes(), &77u32.to_le_bytes()].concat();
        relay.send_to(&answer, phone).await.unwrap();
        phone
    }

    #[test]
    fn a_pushed_call_rings_once_and_ends_with_the_socket() {
        const ALICE: i64 = 462_000_123;
        const BOB: i64 = 462_000_456;
        let (core, events, dir) = start("pushed-call");
        lock(&core.flags).signed_in = true;
        while events.try_recv().is_ok() {}
        RUNTIME.get().unwrap().block_on(async {
            let relay = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let push = |from, id, age_ms| pushed_call(from, id, age_ms, relay.local_addr().unwrap());
            let mut line = Line::new(&core, 1);
            // Off at first, and an old one never rings.
            assert!(line.on_frame(&push(ALICE, 5, 0)).is_none() && line.call.is_none());
            core.set_takes_calls(true);
            assert!(line.on_frame(&push(ALICE, 5, 40_000)).is_none());
            assert!(line.on_frame(&push(ALICE, 5, 0)).is_none() && line.call.is_none());
            assert!(events.try_recv().is_err());

            assert!(line.on_frame(&push(ALICE, 6, 0)).is_none());
            assert_eq!(call_state(events.try_recv().unwrap()), Some(call::State::SigningIn));
            assert!(!core.start_call(BOB, false));
            let_in(&relay, 6).await;
            assert_eq!(line.next().await.unwrap().cmd, 407);
            assert_eq!(call_state(events.try_recv().unwrap()), Some(call::State::Ringing));

            // The same push again, and another call meanwhile.
            assert!(line.on_frame(&push(ALICE, 6, 0)).is_none());
            let busy = line.on_frame(&push(BOB, 7, 0)).unwrap();
            assert_eq!((busy.cmd, busy.body[4]), (402, 1));
            assert_eq!(line.call.as_ref().unwrap().peer, ALICE);

            assert_eq!(line.on_command(CallCommand::Accept).unwrap().body[4], 0);
            assert_eq!(call_state(events.try_recv().unwrap()), Some(call::State::Accepted));
            let mut frame = [0; FRAME];
            assert!(!core.speak(&frame) && !core.listen(&mut frame));
            assert!(line.on_frame(&Frame { cmd: 408, ..push(ALICE, 6, 0) }).is_none());
            assert_eq!(call_state(events.try_recv().unwrap()), Some(call::State::Active));
            assert!(core.speak(&frame) && core.listen(&mut frame));
            let mut buffer = [0; 1500];
            relay.recv_from(&mut buffer).await.unwrap();
            assert_eq!((buffer[0], buffer[1]), (3, 77)); // sound

            drop(line);
            assert_eq!(call_state(events.try_recv().unwrap()), Some(call::State::Ended(call::End::Disconnected)));
            assert!(!core.speak(&frame) && !core.listen(&mut frame));
            relay.recv_from(&mut buffer).await.unwrap();
            assert_eq!((buffer[14], buffer[18]), (77, 3)); // told that the phone leaves

            // The relay task gives up when the other phone goes silent.
            let mut line = Line::new(&core, 1);
            line.on_frame(&push(ALICE, 8, 0));
            let_in(&relay, 8).await;
            line.next().await;
            line.on_command(CallCommand::Accept);
            line.on_frame(&Frame { cmd: 408, ..push(ALICE, 8, 0) });
            let keys = (crate::relay::Srtp::new(&[0; 30], 10), crate::relay::Srtp::new(&[0; 30], 10));
            *lock(&core.sound) = Some(Arc::new(sound::start(keys).ok().unwrap().0));
            assert_eq!(line.next().await.unwrap().cmd, 409);
            assert_eq!(call_state(events.try_iter().last().unwrap()), Some(call::State::Ended(call::End::Lost)));
            assert!(line.call.is_none() && !core.speak(&frame));
        });
        assert!(lock(&core.flags).call.is_none());
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_call_is_refused_without_a_person_or_a_socket_and_signing_out_ends_it() {
        assert!(can_be_called(462_000_456, false) && !can_be_called(462_000_456, true));
        assert!(!can_be_called(history::MY_CLOUD, false) && !can_be_called(0, false) && !can_be_called(-1, false));

        let (core, events, dir) = start("call");
        assert!(!core.start_call(462_000_456, false));
        lock(&core.flags).signed_in = true;
        while events.try_recv().is_ok() {}
        // There is no socket.
        assert!(!core.start_call(462_000_456, false) && events.try_recv().is_err());

        let info = CallInfo {
            peer: 462_000_456,
            outgoing: true,
            state: call::State::Requested,
            refusal: String::new(),
        };
        let mut line = Line::new(&core, 1);
        core.set_call(&mut lock(&core.flags), Some(info.clone()));
        assert_eq!(line.on_command(CallCommand::Start(info.peer)).unwrap().cmd, 401);
        assert!(line.on_command(CallCommand::HangUp).is_none()); // nobody was called yet
        let states: Vec<_> = events.try_iter().filter_map(call_state).collect();
        assert!(states == [call::State::Requested, call::State::Ended(call::End::HungUp)]);

        core.set_call(&mut lock(&core.flags), Some(info.clone()));
        line.on_command(CallCommand::Start(info.peer));
        core.set_takes_calls(true);
        core.leave_account(String::new(), false);
        drop(line);
        let events: Vec<_> = events.try_iter().collect();
        let signed_out = events.iter().position(|event| matches!(event, UiEvent::SignedOut)).unwrap();
        assert!(!events[signed_out..].iter().any(|event| matches!(event, UiEvent::Call(_))));
        assert!(lock(&core.flags).call.is_none() && !lock(&core.flags).takes_calls);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn members_come_before_the_next_request_and_not_after_a_log_out() {
        let (core, events, dir) = start("members");
        while events.try_recv().is_ok() {}
        for signed_in in [true, false] {
            *lock(&core.flags) = Flags { busy: true, signed_in, ..Flags::default() };
            core.finish_load_members(Err("No".to_string()));
            if signed_in {
                assert!(matches!(events.try_recv(), Ok(UiEvent::Members(Err(_)))));
            }
            assert!(matches!(events.try_recv(), Ok(UiEvent::Busy(false))));
            assert!(events.try_recv().is_err() && !lock(&core.flags).busy);
        }
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn the_socket_stays_for_notifications_and_is_renewed_after_a_long_absence() {
        let (state, mut live) = watch::channel(Live { signed_in: true, ..Default::default() });
        let soon = Duration::from_millis(100);
        assert!(!live.borrow().wanted());
        state.send_modify(|live| live.stay_connected = true);
        assert!(live.borrow().wanted());
        assert!(Live { signed_in: true, in_call: true, ..Default::default() }.wanted());

        // Hidden: a message is announced at once, but the next reload waits, unless the user looks.
        let now = Instant::now();
        assert!(timeout(soon, reload_due(live.clone(), now, None)).await.is_ok());
        assert!(timeout(soon, reload_due(live.clone(), now, Some(now))).await.is_err());
        state.send_modify(|live| live.visible = true);
        assert!(timeout(soon, reload_due(live.clone(), now, Some(now))).await.is_ok());

        let has_call = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let calls = has_call.clone();
        let calling = move || calls.load(std::sync::atomic::Ordering::Relaxed);
        let back = tokio::spawn(back_after_long(live.clone(), Duration::ZERO, calling));
        let soon_back = tokio::spawn(back_after_long(live.clone(), LONG_AWAY, || false));
        sleep(soon).await;
        assert!(!back.is_finished());
        for calls in [true, false] {
            has_call.store(calls, std::sync::atomic::Ordering::Relaxed);
            state.send_modify(|live| live.visible = false);
            sleep(soon).await;
            assert!(!back.is_finished());
            state.send_modify(|live| live.visible = true);
            sleep(soon).await;
            assert_eq!(back.is_finished(), !calls);
        }
        assert!(timeout(soon, back).await.is_ok());
        assert!(!soon_back.is_finished());

        state.send_modify(|live| live.signed_in = false);
        assert!(timeout(soon, wait_live(&mut live, false)).await.is_ok());
    }

    #[test]
    fn choices_follow_the_question() {
        let choice = |id: &str| Choice {
            id: id.to_string(),
            label: String::new(),
            avatar_url: String::new(),
        };
        let mut attempt = Attempt {
            question: Some(Question {
                content: String::new(),
                note: String::new(),
                question_type: String::new(),
                answer_type: 1,
                choices: vec![choice("a"), choice("b")],
            }),
            selected: vec![false; 2],
            mode: Mode::VerifyAccount,
            verification_token: "accepted".to_string(),
            ..Attempt::default()
        };
        assert_eq!(attempt.toggle(2), None);
        assert!(attempt.mode == Mode::VerifyAccount);
        assert_eq!(attempt.toggle(0), Some(vec![true, false]));
        // The accepted answer no longer counts.
        assert!(attempt.mode == Mode::H5 && attempt.verification_token.is_empty());
        attempt.mode = Mode::VerifyAccount;
        attempt.two_step = Some("https://example.com/2fa".parse().unwrap());
        assert_eq!(attempt.toggle(1), Some(vec![false, true]));
        assert!(attempt.mode == Mode::TwoStep);
        assert_eq!(attempt.toggle(1), Some(vec![false, false]));
        attempt.question.as_mut().unwrap().answer_type = 2;
        attempt.toggle(0);
        attempt.toggle(1);
        assert_eq!(attempt.answer_value(), "a,b");

        for (code, good) in [("123456", true), ("12345", false), ("1234567", false), ("12345a", false)] {
            attempt.code = code.to_string();
            assert_eq!(validate_input("0", "x", &attempt, Step::Code).is_ok(), good, "{code}");
        }
    }
}
