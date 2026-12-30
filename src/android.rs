use crate::{
    mobile::{
        self, MobileClient, MobileDevice, Question,
    },
    store::{read_text, write_private},
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use slint::{
    ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};
use tokio::runtime::Runtime;

slint::include_modules!();

const SESSION_FILE: &str = "zalo-session.json";
const DEVICE_ID_FILE: &str = "mobile-advertising-id";

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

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
        choices: Vec<String>,
    },
    AskCaptcha {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    SignedIn {
        uid: String,
        note: String,
    },
    Messages {
        items: Vec<(String, String)>,
        note: String,
    },
    MessagesFailed {
        message: String,
    },
    Failed {
        message: String,
    },
}

pub fn run(app: slint::android::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    let data_dir = app.internal_data_path();
    slint::android::init(app).expect("initialize Slint Android backend");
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
            ui.set_status(format!("Cannot prepare app storage: {error}").into());
            ui.set_error(true);
            let _ = ui.run();
            return;
        }
    };
    restore_session(&ui, &env.data_dir);

    let attempt = Arc::new(Mutex::new(Attempt::default()));
    wire_callbacks(&ui, &env, &attempt);
    if ui.get_signed_in() {
        load_messages(ui.as_weak(), env.clone());
    }
    ui.run().expect("run Slint event loop");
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
    log::info!("Restored session fields: {}", describe_object(&session.data));
    if let Some(object) = session.data.as_object() {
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
    let account = if session.uid.is_empty() {
        session.phone_num
    } else {
        session.uid
    };
    ui.set_signed_in(true);
    ui.set_account_id(account.into());
    ui.set_status("Restored the mobile session saved on this phone.".into());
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
            let labels = {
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
                choice_labels(&question, &state.selected)
            };
            set_choices(&ui, labels);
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
            load_messages(ui.as_weak(), env.clone());
        });
    }
    {
        let weak = ui.as_weak();
        let data_dir = env.data_dir.clone();
        let attempt = attempt.clone();
        ui.on_forget_session(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match std::fs::remove_file(data_dir.join(SESSION_FILE)) {
                Ok(()) => {
                    lock(&attempt).clear();
                    ui.set_signed_in(false);
                    ui.set_account_id(SharedString::default());
                    ui.set_password(SharedString::default());
                    ui.set_status(
                        "Local session removed. The Zalo server session was not logged out.".into(),
                    );
                    ui.set_error(false);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    ui.set_signed_in(false);
                    ui.set_account_id(SharedString::default());
                    ui.set_status("No saved session was found.".into());
                    ui.set_error(false);
                }
                Err(error) => {
                    ui.set_status(format!("Could not remove the local session: {error}").into());
                    ui.set_error(true);
                }
            }
        });
    }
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
                Err(error) => UiEvent::Failed {
                    message: format!("Sign-in task failed: {error}"),
                },
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    apply_event(&ui, event);
                    if ui.get_signed_in() {
                        load_messages(ui.as_weak(), env_for_ui);
                    }
                }
            });
        });
}

fn load_messages(weak: slint::Weak<AppWindow>, env: Env) {
    let Some(ui) = weak.upgrade() else {
        return;
    };
    if ui.get_busy() || !ui.get_signed_in() {
        return;
    }
    ui.set_busy(true);
    ui.set_error(false);
    ui.set_status("Loading messages...".into());
    RUNTIME
        .get()
        .expect("runtime is initialized")
        .spawn(async move {
            let event = match tokio::spawn(finish_load_messages(env)).await {
                Ok(Ok((items, note))) => UiEvent::Messages { items, note },
                Ok(Err(message)) => UiEvent::MessagesFailed { message },
                Err(error) => UiEvent::MessagesFailed {
                    message: format!("Message task failed: {error}"),
                },
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    apply_event(&ui, event);
                }
            });
        });
}

async fn finish_load_messages(env: Env) -> Result<(Vec<(String, String)>, String), String> {
    let text = read_text(&env.data_dir.join(SESSION_FILE))
        .map_err(|e| format!("Could not read the saved session: {e}"))?
        .ok_or_else(|| "No saved session. Sign in again.".to_string())?;
    let mut saved: SavedSession = serde_json::from_str(&text)
        .map_err(|e| format!("The saved session is unreadable: {e}"))?;
    let (chat, zcid_changed) = build_chat_session(&mut saved, &env)?;
    if zcid_changed {
        let bytes = serde_json::to_vec_pretty(&saved)
            .map_err(|e| format!("Could not encode the saved session: {e}"))?;
        write_private(&env.data_dir.join(SESSION_FILE), &bytes)
            .map_err(|e| format!("Could not update the saved session: {e}"))?;
    }
    let client = MobileClient::new()?;
    let mut errors = Vec::new();
    let groups = match client.chat_groups(&chat).await {
        Ok(groups) => {
            log::info!("Loaded {} mobile groups", groups.len());
            groups
        }
        Err(error) => {
            errors.push(format!("group list: {error}"));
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
                errors.push(format!("FEMC: {error}"));
                break;
            }
        }
    }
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
            }
            Err(error) => errors.push(format!("preload: {error}")),
        }
    }
    let thread_count: HashSet<i64> = messages.iter().map(|message| message.thread_id).collect();
    log::info!(
        "Parsed {} messages across {} threads",
        messages.len(),
        thread_count.len()
    );
    let mut previews = mobile::build_chat_previews(messages, &groups, 50);
    let mut resolved = 0;
    for preview in &mut previews {
        if resolved >= 10 {
            break;
        }
        if !preview.is_group && preview.title.starts_with("UID ") {
            resolved += 1;
            match client.chat_profile_name(&chat, preview.thread_id).await {
                Ok(name) if !name.trim().is_empty() => preview.title = name.trim().to_string(),
                Ok(_) => {}
                Err(error) => {
                    log::warn!("Could not resolve a conversation title: {error}");
                }
            }
        }
    }
    let items: Vec<(String, String)> = previews
        .into_iter()
        .map(|preview| (preview.title, preview.preview))
        .collect();
    if items.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    let note = if items.is_empty() {
        "No recent conversations.".to_string()
    } else {
        format!(
            "{} conversation{}",
            items.len(),
            if items.len() == 1 { "" } else { "s" }
        )
    };
    Ok((items, note))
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
        .ok_or_else(|| "The saved session has no numeric user ID. Sign in again.".to_string())?;
    let session_key = if saved.session_key.trim().is_empty() {
        mobile::extract_text(&saved.data, &["session_key", "sessionKey"]).unwrap_or_default()
    } else {
        saved.session_key.clone()
    };
    if session_key.is_empty() {
        return Err("The saved session is incomplete. Sign in again.".to_string());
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
                .ok_or_else(|| "No security question is active.".to_string())?;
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
            return UiEvent::Failed {
                message: format!("Could not start the mobile HTTP client: {error}"),
            };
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
            message: "The mobile device registration was lost. Start over.".to_string(),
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
                    message: "The security question was lost. Start over.".to_string(),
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
                    message: "The security check session was lost. Start over.".to_string(),
                };
            };
            let Some(question) = state.question.as_ref() else {
                return UiEvent::Failed {
                    message: "The security question was lost. Start over.".to_string(),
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
                let detail = mobile::extract_text(
                    &h5_response,
                    &["error_message", "errorMessage", "error", "message"],
                )
                .unwrap_or_default();
                return UiEvent::Failed {
                    message: if detail.is_empty() {
                        "Zalo did not return a verification token. Try again.".to_string()
                    } else {
                        format!("Zalo did not return a verification token: {detail}")
                    },
                };
            }
            state.verification_token = token;
            state.mode = Mode::VerifyAccount;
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
            let question_response = match api
                .h5_question(&device.user_agent, &secure_url, &session_token)
                .await
            {
                Ok(value) => value,
                Err(error) => return UiEvent::Failed { message: error },
            };
            log_question_shape("H5", &question_response);
            let Some(question) = mobile::parse_h5_question(&question_response) else {
                return UiEvent::Failed {
                    message: "Zalo returned an unsupported friend-verification question.".to_string(),
                };
            };
            let title = question.content.clone();
            let message = question_hint(&question, true);
            let labels = {
                state.mode = Mode::H5;
                state.h5 = Some(H5State {
                    secure_url,
                    session_token,
                });
                state.selected = vec![false; question.choices.len()];
                let labels = choice_labels(&question, &state.selected);
                state.question = Some(question);
                labels
            };
            return UiEvent::AskQuestion {
                title,
                message,
                choices: labels,
            }
            .into();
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
            let message = question_hint(&question, false);
            let labels = {
                state.mode = Mode::Question;
                state.h5 = None;
                state.selected = vec![false; question.choices.len()];
                let labels = choice_labels(&question, &state.selected);
                state.question = Some(question);
                labels
            };
            return UiEvent::AskQuestion {
                title,
                message,
                choices: labels,
            }
            .into();
        }

        if let Some((bitmap, token)) = mobile::captcha_from_data(data) {
            let bytes = match base64::engine::general_purpose::STANDARD.decode(bitmap) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return UiEvent::Failed {
                        message: format!("Zalo sent an unreadable captcha: {error}"),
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
                        message: format!("Zalo sent a captcha that this build cannot decode: {error}"),
                    };
                }
            }
        }
    }

    if response.code == 0 {
        return UiEvent::Failed {
            message: "Zalo accepted the password but did not return a mobile session. Try again."
                .to_string(),
        };
    }
    UiEvent::Failed {
        message: response.error_text(),
    }
}

fn save_signed_in(data: &Value, phone_num: &str, env: &Env, zcid: &str) -> UiEvent {
    let session_key =
        mobile::extract_text(data, &["session_key", "sessionKey"]).unwrap_or_default();
    let uid = mobile::extract_text(data, &["user_id", "userId", "uid"]).unwrap_or_default();
    let display_name =
        mobile::extract_text(data, &["display_name", "displayName", "zaloName"]).unwrap_or_default();
    let account = if uid.is_empty() {
        phone_num.to_string()
    } else {
        uid.clone()
    };
    let saved = SavedSession {
        uid: account.clone(),
        display_name,
        phone_num: phone_num.to_string(),
        session_key,
        zcid: zcid.to_string(),
        data: data.clone(),
    };
    let note = match serde_json::to_vec_pretty(&saved) {
        Ok(bytes) => match write_private(&env.data_dir.join(SESSION_FILE), &bytes) {
            Ok(()) => "Mobile session saved on this phone.".to_string(),
            Err(error) => format!("Signed in, but the session could not be saved: {error}"),
        },
        Err(error) => format!("Signed in, but the session could not be encoded: {error}"),
    };
    log::info!("Mobile sign-in succeeded");
    UiEvent::SignedIn { uid: account, note }
}

fn apply_event(ui: &AppWindow, event: UiEvent) {
    ui.set_busy(false);
    match event {
        UiEvent::AskQuestion {
            title,
            message,
            choices,
        } => {
            ui.set_show_question(true);
            ui.set_show_captcha(false);
            ui.set_question_title(title.into());
            ui.set_question_message(message.into());
            set_choices(ui, choices);
            ui.set_error(false);
            ui.set_status("Zalo needs a security answer before this sign-in can continue.".into());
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
        UiEvent::SignedIn { uid, note } => {
            clear_challenges(ui);
            ui.set_messages(ModelRc::new(VecModel::from(Vec::<MessageItem>::new())));
            ui.set_signed_in(true);
            ui.set_account_id(uid.into());
            ui.set_status(note.into());
            ui.set_error(false);
            ui.set_phone(SharedString::default());
            ui.set_password(SharedString::default());
            ui.set_captcha_answer(SharedString::default());
            log::info!("Phone sign-in succeeded");
        }
        UiEvent::Messages { items, note } => {
            let items: Vec<MessageItem> = items
                .into_iter()
                .map(|(title, preview)| MessageItem {
                    title: title.into(),
                    preview: preview.into(),
                })
                .collect();
            ui.set_messages(ModelRc::new(VecModel::from(items)));
            ui.set_status(note.into());
            ui.set_error(false);
        }
        UiEvent::MessagesFailed { message } => {
            log::error!("Could not load messages: {message}");
            ui.set_status(message.into());
            ui.set_error(true);
        }
        UiEvent::Failed { message } => {
            log::error!("Sign-in failed: {message}");
            ui.set_status(message.into());
            ui.set_error(true);
        }
    }
}

fn clear_challenges(ui: &AppWindow) {
    ui.set_show_question(false);
    ui.set_show_captcha(false);
    ui.set_question_title(SharedString::default());
    ui.set_question_message(SharedString::default());
    ui.set_choices(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
    ui.set_captcha_answer(SharedString::default());
}

fn set_choices(ui: &AppWindow, labels: Vec<String>) {
    let labels: Vec<SharedString> = labels.into_iter().map(SharedString::from).collect();
    ui.set_choices(ModelRc::new(VecModel::from(labels)));
}

fn question_hint(question: &Question, h5: bool) -> String {
    let mut lines = Vec::new();
    if !question.note.trim().is_empty() {
        lines.push(question.note.trim().to_string());
    }
    if question.answer_type > 1 {
        lines.push(format!("Select {} answers.", question.answer_type));
    } else if h5 {
        lines.push(if question.answer_type == 0 {
            "Select one or more friends.".to_string()
        } else {
            "Select the friend you know.".to_string()
        });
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
        Value::Array(items) => format!("{key}[{}]", items.len()),
        Value::Object(object) => format!(
            "{key}{{{}}}",
            object.keys().cloned().collect::<Vec<_>>().join(",")
        ),
        Value::String(text) if question_metadata_key(key) => {
            let text: String = text.chars().take(120).collect();
            format!("{key}={text:?}")
        }
        Value::String(text) => format!("{key}:str({})", text.chars().count()),
        Value::Number(number) => format!("{key}={number}"),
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

fn choice_labels(question: &Question, selected: &[bool]) -> Vec<String> {
    question
        .choices
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            let mark = if selected.get(index).copied().unwrap_or(false) {
                "[x]"
            } else {
                "[ ]"
            };
            format!("{mark} {}", choice.label)
        })
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
