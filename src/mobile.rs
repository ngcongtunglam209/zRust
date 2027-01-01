use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};

use aes::{
    Aes128, Aes256,
    cipher::{BlockEncrypt, generic_array::GenericArray},
};
use base64::Engine as _;
use cbc::cipher::{
    block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit,
};
use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use md5::{Digest, Md5};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    history::MY_CLOUD,
    socket::{Frame, OutgoingBody, SocketConfig},
};

const HOST_REGISTER: &str = "https://register.zaloapp.com";
const HOST_CENTRALIZED: &str = "https://centralized.zaloapp.com";
const HOST_CHAT_FEMC: &str = "https://fe-mc.chat.zalo.me";
const HOST_CHAT_PRELOAD: &str = "https://fe-gr-chat.zalo.me";
const HOST_GROUP_API: &str = "https://group.api.zaloapp.com";
const HOST_FRIEND: &str = "https://friend.api.zaloapp.com";
const HOST_TALK: &str = "https://talk-m.zaloapp.com";
const HOST_TAPI: &str = "https://tapi.api.zaloapp.com";
const HOST_BACKUP: &str = "https://bkmsg-talk.zaloapp.com";
const HOST_CLOUD: &str = "https://zcld.chat.zalo.me";
pub const ZALO_API_KEY: &str = "3bb9d514148ca6dd16ba88d6bff387bf";
const ZALO_API_SECRET: &str = "ab7df2c3573d7f5d3727126670aad414";
const PWD_KEY_PREFIX: &str = "2c55197a0a52c30a16def06d5681b7b3";
const ZCID_AES256_KEY: &[u8; 32] = b"IXX3RM3GABH3NS0AED3VV04N9ABCDA1D";
const ZDK_SECRET: &str = "@#centralize#@";
const ZALO_APP_TYPE: i64 = 2;
pub const CLIENT_TYPE: i64 = 1;
pub const ZALO_APP_VERSION: i64 = 261202911;
const DISTRIBUTOR: &str = "GOO";
pub const ANDROID_MODEL: &str = "SM-G998U";
/// Title of a one-to-one conversation, or name of a group member, that Zalo sent no name for.
pub const UNKNOWN_CONTACT: &str = "Unknown contact";
const UNNAMED_GROUP: &str = "Unnamed group";
const ANDROID_NAME: &str = "Samsung SM-G998U";
const ANDROID_OS: &str = "15";
const LANGUAGE: &str = "vi";
const COUNTRY: &str = "VN";
const TIME_ZONE: &str = "+07:00";
const LOG_DISK: &str = r#"{"total_MB":60918,"free_MB":41200}"#;
// shortcut: the file is held in memory, read it from disk when a real backup needs more.
const MAX_BACKUP_BYTES: usize = 64 << 20;
const MAX_PICTURE_BYTES: usize = 10 * 1024 * 1024;
const MAX_PICTURE_SIDE: u32 = 8192;
const MESSAGE_ID_KEYS: &[&str] = &["id", "msgId", "globalMsgId", "gmi"];
const SENDER_KEYS: &[&str] = &["fromU", "uidFrom", "src", "si"];

/// The kind of a recalled message. Zalo uses it for the notice that recalls one.
pub const RECALLED: &str = "chat.undo";
const DELETED: &str = "chat.delete";
pub const REACTION: &str = "chat.reaction";

/// The reactions a user can send: what is shown, and Zalo's code and number for it.
const REACTIONS: [(&str, &str, i32); 6] = [
    ("👍", "/-strong", 3),
    ("❤️", "/-heart", 5),
    ("😆", ":>", 0),
    ("😮", ":o", 32),
    ("😢", ":-((", 2),
    ("😡", ":-h", 20),
];

static RUSTLS_PROVIDER: OnceLock<()> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct MobileDevice {
    pub advertising_id: String,
    pub device_identifier: String,
    pub zcid: String,
    pub user_agent: String,
}

impl MobileDevice {
    pub fn new(advertising_id: &str, device_identifier: &str) -> Result<Self, String> {
        let zcid = generate_zcid(advertising_id, ANDROID_MODEL, unix_ms())?;
        Ok(Self {
            advertising_id: advertising_id.to_string(),
            device_identifier: device_identifier.to_string(),
            zcid,
            user_agent: format!(
                "Zalo/{ZALO_APP_VERSION} (Linux; U; Android {ANDROID_OS}; {ANDROID_MODEL}; vi_VN)"
            ),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// Empty when Zalo sends no picture for this choice.
    pub avatar_url: String,
}

#[derive(Clone, Debug)]
pub struct Question {
    pub content: String,
    pub note: String,
    pub question_type: String,
    /// Number of choices the server expects; zero means it was not supplied.
    pub answer_type: usize,
    pub choices: Vec<Choice>,
}

#[derive(Clone)]
pub struct ChatSession {
    pub uid: i64,
    pub session_key: String,
    pub zcid: String,
    pub crypt_key: Vec<u8>,
    pub user_agent: String,
    pub socket: Option<SocketConfig>,
}

#[derive(Clone, Debug)]
pub struct GroupInfo {
    pub id: i64,
    pub name: String,
    /// Address on a Zalo host, or empty.
    pub avatar: String,
}

#[derive(Clone, Debug)]
pub struct GroupMember {
    pub id: i64,
    pub name: String,
    /// "Owner", "Admin" or empty.
    pub role: &'static str,
}

/// A person's profile. Text that is not shared is empty.
/// Zalo's list also has phone numbers, birthdays and when people were active. Never add those here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub id: i64,
    pub name: String,
    pub avatar: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Profile {
    pub name: String,
    pub username: String,
    pub bio: String,
    /// "Male", "Female" or empty.
    pub gender: &'static str,
    /// As Zalo writes it, sometimes without the year.
    pub birthday: String,
    /// Only the user's own number: Zalo's app hides those of people outside the phone's contacts.
    pub phone: String,
    /// Addresses on Zalo's hosts.
    pub avatar: String,
    pub cover: String,
    pub official: bool,
    pub business: bool,
}

#[derive(Clone, Debug)]
pub struct GroupMembers {
    /// Owner first, then admins, then everyone else.
    pub members: Vec<GroupMember>,
    /// By ID, also of members that are left out because the list is hidden: only for messages they sent.
    pub pictures: HashMap<i64, String>,
    /// Unique people Zalo sent, before a hidden list is filtered.
    pub received: usize,
    pub total: usize,
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: i64,
    pub cli_id: i64,
    pub thread_id: i64,
    pub is_group: bool,
    pub is_self: bool,
    pub ts_ms: i64,
    pub sender_name: String,
    pub text: String,
    pub kind: String,
    /// Address of the photo or sticker, empty if there is none.
    #[serde(default)]
    pub picture: String,
    #[serde(default)]
    pub file: Option<AttachedFile>,
    /// Account ID of the author, 0 if unknown. A reply in a group needs it.
    #[serde(default)]
    pub sender_id: i64,
    /// The message this one replies to.
    #[serde(default)]
    pub quote: Option<Quote>,
    #[serde(default)]
    pub card: Card,
}

/// What an official account laid out in a message, or a shared link with its preview.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// The first is the header. Empty when the message only has buttons.
    pub parts: Vec<CardItem>,
    pub buttons: Vec<CardItem>,
}

/// The sender chose all of it. Empty strings for what it does not have.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardItem {
    pub title: String,
    pub text: String,
    /// On a Zalo host, because it loads by itself.
    pub picture: String,
    /// A web address, to open only on a tap.
    pub link: String,
    /// What a tap would send as the user's own message.
    pub reply: String,
}

/// What a reply shows of the message it answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub id: i64,
    pub cli_id: i64,
    pub is_self: bool,
    pub sender_name: String,
    /// A short part of the text, or what kind of message it was. Never an address to load.
    pub text: String,
}

/// A file or video in a message. The sender chose all of it, so check the address before using it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachedFile {
    pub url: String,
    /// Safe to use as a file name.
    pub name: String,
    /// In bytes, 0 if unknown.
    pub size: u64,
    /// Empty for videos.
    pub md5: String,
    pub is_video: bool,
}

/// How far the user read a conversation on another device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadUpTo {
    pub thread_id: i64,
    pub is_group: bool,
    /// The last message read. `None`: everything.
    pub id: Option<i64>,
}

/// A message that its author recalled, or that was deleted in Zalo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recall {
    pub thread_id: i64,
    pub id: i64,
    pub cli_id: i64,
    /// Whether the message is the user's own.
    pub is_self: bool,
    /// Nothing is left of the message, not even a note.
    pub gone: bool,
}

impl Recall {
    // shortcut: saved messages do not say who sent them, so in a group this only tells the user's own
    // from the others'; save the sender's ID if Zalo ever passes on a recall by someone else.
    pub fn is_about(&self, message: &ChatMessage) -> bool {
        message.thread_id == self.thread_id
            && message.is_self == self.is_self
            && if message.id > 0 && self.id > 0 {
                message.id == self.id
            } else {
                message.is_self && message.cli_id > 0 && message.cli_id == self.cli_id
            }
    }

    pub fn is_quoted_in(&self, message: &ChatMessage) -> bool {
        message.thread_id == self.thread_id
            && message.quote.as_ref().is_some_and(|quote| {
                self.id > 0 && quote.id == self.id || self.cli_id > 0 && quote.cli_id == self.cli_id
            })
    }
}

/// Someone put a reaction on a message, or took it back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reaction {
    pub thread_id: i64,
    pub message_id: i64,
    /// Who did it.
    pub uid: i64,
    /// Empty when all of this person's reactions to the message were taken back.
    pub emoji: String,
    pub on: bool,
    pub ts_ms: i64,
}

/// What a pushed frame brings.
pub struct Pushed {
    pub messages: Vec<ChatMessage>,
    pub recalls: Vec<Recall>,
    pub reactions: Vec<Reaction>,
    /// These also count items that are not shown.
    pub newest_id: i64,
    pub count: usize,
}

#[derive(Debug)]
pub struct OlderPage {
    pub messages: Vec<ChatMessage>,
    pub recalls: Vec<Recall>,
    pub reactions: Vec<Reaction>,
    /// Lowest message ID in the page, also counting items that are not shown; `None` if it is empty.
    pub oldest_id: Option<i64>,
    pub has_more: bool,
}

#[derive(Clone, Debug)]
pub struct ChatPreview {
    pub title: String,
    /// Only for groups: messages do not carry the picture of a person.
    pub avatar: String,
    pub preview: String,
    pub last_ts_ms: i64,
    pub thread_id: i64,
    pub is_group: bool,
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug)]
pub struct MobileResponse {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

#[derive(Clone, Copy)]
pub enum Method {
    Get,
    Post,
}

pub struct MobileClient {
    pub client: reqwest::Client,
}

/// HTTPS only, and redirects only to the addresses that `allowed` accepts.
pub fn client_builder(allowed: fn(&reqwest::Url) -> bool) -> reqwest::ClientBuilder {
    install_rustls_provider();
    reqwest::Client::builder()
        .https_only(true)
        .redirect(redirects_to(allowed))
        .connect_timeout(std::time::Duration::from_secs(15))
        // Shortcut: use bundled Mozilla roots on Android instead of the JVM verifier.
        // Upgrade to system roots if enterprise or user-installed CAs must be trusted.
        .tls_certs_only(
            webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .filter_map(|cert| reqwest::Certificate::from_der(cert.as_ref()).ok()),
        )
}

pub fn build_client(builder: reqwest::ClientBuilder) -> Result<reqwest::Client, String> {
    builder.build().map_err(|error| {
        log::error!("Could not start the HTTP client: {error:?}");
        "zrust could not start its connection. Close the app and open it again.".to_string()
    })
}

impl MobileClient {
    pub fn new() -> Result<Self, String> {
        let builder = client_builder(is_zalo_url).timeout(std::time::Duration::from_secs(35));
        Ok(Self { client: build_client(builder)? })
    }

    /// Registers a real ZAID device identity with Zalo's device service.
    pub async fn register_device(&self, advertising_id: &str) -> Result<String, String> {
        let timestamp = unix_ms().to_string();
        let device_json = format!(
            r#"{{"mod":"{ANDROID_MODEL}","dId":"{advertising_id}"}}"#
        );
        let tracking_json = format!(
            concat!(
                r#"{{"adId":"{}","bId":"com.zing.zalo","mnft":"samsung","dev_type":"{}","#,
                r#""av":"{}","mod":"{}","dId":"{}","dIdType":"advertiserId","sId":"","#,
                r#""lang":"vi","tz":"+0700","ss":"1080x2400","dpi":"480","osv":"{}","#,
                r#""sdkv":"4.3.0730","an":"Zalo"}}"#
            ),
            advertising_id,
            ANDROID_MODEL,
            ZALO_APP_VERSION,
            ANDROID_MODEL,
            advertising_id,
            ANDROID_OS
        );
        let signature = zdk_signature(&[
            ("pl", "android"),
            ("ts", &timestamp),
            ("device", &device_json),
            ("data", &tracking_json),
            ("appId", ""),
            ("viewer", ""),
            ("sdkId", ""),
        ]);
        let body = [
            ("pl", "android"),
            ("device", device_json.as_str()),
            ("data", tracking_json.as_str()),
            ("appId", ""),
            ("viewer", ""),
            ("ts", timestamp.as_str()),
            ("sig", signature.as_str()),
            ("sdkId", ""),
        ];
        let request = self
            .client
            .post(format!("{HOST_CENTRALIZED}/id/mobile/android"))
            .header("User-Agent", android_user_agent())
            .form(&body);
        let parsed = read_json("device registration", request).await?;
        let error = parsed.get("error").and_then(Value::as_i64).unwrap_or(-1);
        if error != 0 {
            let reason = parsed.get("errorMsg").and_then(Value::as_str).unwrap_or_default();
            log::warn!("device registration: error {error}, {reason}");
            return Err("Zalo did not accept this device. Try again later.".to_string());
        }
        parsed
            .pointer("/data/deviceId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| bad_answer("device registration", "no device ID"))
    }

    pub async fn login_password(
        &self,
        device: &MobileDevice,
        phone: &str,
        password: &str,
        question: Option<&Question>,
        answer_value: &str,
        captcha_value: &str,
        captcha_token: &str,
    ) -> Result<MobileResponse, String> {
        let phone = normalize_phone(phone);
        let mut params = base_params(device);
        params.insert("user_language".into(), json!(LANGUAGE));
        params.insert("iso_country_code".into(), json!(COUNTRY));
        params.insert("phone_num".into(), json!(phone));
        params.insert(
            "password".into(),
            json!(encrypt_password(&phone, password)?),
        );
        params.insert(
            "question_type".into(),
            json!(question.map_or("", |q| q.question_type.as_str())),
        );
        params.insert(
            "answer_type".into(),
            json!(question.map_or(String::new(), |q| q.answer_type.to_string())),
        );
        params.insert("answer_value".into(), json!(answer_value));
        params.insert("checkActiveCode".into(), json!(1));
        params.insert("source_type".into(), json!(1));
        params.insert("client_version".into(), json!(ZALO_APP_VERSION));
        params.insert("error_code_fallback".into(), json!("1"));
        params.insert("source_action".into(), json!("0"));
        params.insert("switch_account".into(), json!("0"));
        params.insert("source_switch".into(), json!("0"));
        params.insert("protover".into(), json!("1"));
        params.insert("ckeyset".into(), json!(generate_ckeyset()));
        params.insert("captcha_value".into(), json!(captcha_value));
        params.insert("captcha_token".into(), json!(captcha_token));
        params.insert("log_disk".into(), json!(LOG_DISK));
        params.insert("fresh_install".into(), json!(1));
        params.insert("encryptParams".into(), json!(true));
        self.send(
            device,
            "/api/register/activeAccountByPassword",
            params,
            Method::Get,
        )
        .await
    }

    pub async fn active_password_with_question(
        &self,
        device: &MobileDevice,
        phone: &str,
        password: &str,
        question: &Question,
        answer_value: &str,
        pwd_token: &str,
        captcha_value: &str,
        captcha_token: &str,
    ) -> Result<MobileResponse, String> {
        let phone = normalize_phone(phone);
        let mut params = base_params(device);
        params.insert("user_language".into(), json!(LANGUAGE));
        params.insert("iso_country_code".into(), json!(COUNTRY));
        params.insert("phone_num".into(), json!(phone));
        params.insert(
            "password".into(),
            json!(encrypt_password(&phone, password)?),
        );
        params.insert("question_type".into(), json!(question.question_type));
        params.insert("answer_type".into(), json!(question.answer_type.to_string()));
        params.insert("answer_value".into(), json!(answer_value));
        params.insert("checkActiveCode".into(), json!(1));
        params.insert("fall_back".into(), json!("0"));
        params.insert("error_code_fallback".into(), json!("1"));
        params.insert("pwd_token".into(), json!(pwd_token));
        params.insert("source_action".into(), json!("0"));
        params.insert("switch_account".into(), json!("0"));
        params.insert("source_switch".into(), json!("0"));
        params.insert("protover".into(), json!("1"));
        params.insert("ckeyset".into(), json!(generate_ckeyset()));
        params.insert("captcha_value".into(), json!(captcha_value));
        params.insert("captcha_token".into(), json!(captcha_token));
        params.insert("log_disk".into(), json!(LOG_DISK));
        params.insert("fresh_install".into(), json!(1));
        params.insert("encryptParams".into(), json!(true));
        self.send(
            device,
            "/api/register/activePasswordWithQuestion",
            params,
            Method::Post,
        )
        .await
    }

    pub async fn verify_account(
        &self,
        device: &MobileDevice,
        phone: &str,
        password: &str,
        verification_token: &str,
        pwd_token: &str,
        captcha_value: &str,
        captcha_token: &str,
    ) -> Result<MobileResponse, String> {
        let phone = normalize_phone(phone);
        let mut params = base_params(device);
        params.insert("user_language".into(), json!(LANGUAGE));
        params.insert("iso_country_code".into(), json!(COUNTRY));
        params.insert("phone_num".into(), json!(phone));
        params.insert(
            "password".into(),
            json!(encrypt_password(&phone, password)?),
        );
        params.insert("checkActiveCode".into(), json!(1));
        params.insert("client_version".into(), json!(ZALO_APP_VERSION));
        params.insert("verificationToken".into(), json!(verification_token));
        params.insert("error_code_fallback".into(), json!("1"));
        params.insert("pwd_token".into(), json!(pwd_token));
        params.insert("source_action".into(), json!("0"));
        params.insert("switch_account".into(), json!("0"));
        params.insert("source_switch".into(), json!("0"));
        params.insert("protover".into(), json!("1"));
        params.insert("ckeyset".into(), json!(generate_ckeyset()));
        params.insert("src_type".into(), json!("-1"));
        params.insert("captcha_value".into(), json!(captcha_value));
        params.insert("captcha_token".into(), json!(captcha_token));
        params.insert("log_disk".into(), json!(LOG_DISK));
        params.insert("fresh_install".into(), json!(1));
        params.insert("encryptParams".into(), json!(true));
        self.send(
            device,
            "/api/register/verifyAccount",
            params,
            Method::Get,
        )
        .await
    }

    /// Asks Zalo to end this session. `phone`, `token` and `sign` come from the sign-in.
    pub async fn log_out(
        &self,
        chat: &ChatSession,
        phone: &str,
        token: &str,
        sign: &str,
    ) -> Result<MobileResponse, String> {
        let ts = unix_ms() / 1000;
        let form = log_out_form(&chat.session_key, phone, token, sign, ts, &chat.zcid)?;
        let request = self
            .client
            .post(format!("{HOST_REGISTER}/api/login/doLogout"))
            .form(&form)
            .header("User-Agent", &chat.user_agent)
            .header("zcid", zcid_without_prefix(&chat.zcid))
            .header("v", "v2")
            .header("session_key", &chat.session_key)
            .header("nretry", "0")
            .header("platform", "1")
            .header("clientVersion", ZALO_APP_VERSION)
            // Fixed, not read from the phone: Wi-Fi, no SIM.
            .header("networktype", "0")
            .header("operator", "-1");
        read_response("log-out", request).await
    }

    pub async fn h5_question(
        &self,
        user_agent: &str,
        secure_url: &str,
        session_token: &str,
    ) -> Result<Value, String> {
        let url = Url::parse(secure_url).map_err(|e| bad_answer("security check", e))?;
        let host = url
            .host_str()
            .ok_or_else(|| bad_answer("security check", "address without a host"))?;
        let session = url
            .query_pairs()
            .find(|(key, _)| key == "session")
            .map(|(_, value)| value.into_owned())
            .ok_or_else(|| bad_answer("security check", "address without a session"))?;
        let cookie = format!("zacc_session={session_token}; zlink3rd={secure_url}");
        // The H5 check-session endpoint warms the server-side session. Its body is
        // ignored; the next call is the one that returns the question.
        self.h5_post_raw(
            host,
            "/verify/v3/api/check-session",
            user_agent,
            secure_url,
            &cookie,
            &[("session", session.as_str())],
        )
        .await?;
        let text = self
            .h5_post_raw(
                host,
                "/verify/v3/api/seq/get-question",
                user_agent,
                secure_url,
                &cookie,
                &[("session", session.as_str())],
            )
            .await?;
        serde_json::from_str(&text).map_err(|e| bad_answer("security question", e))
    }

    pub async fn h5_answer(
        &self,
        user_agent: &str,
        secure_url: &str,
        session_token: &str,
        question_type: &str,
        answers: &[String],
    ) -> Result<Value, String> {
        let url = Url::parse(secure_url).map_err(|e| bad_answer("security check", e))?;
        let host = url
            .host_str()
            .ok_or_else(|| bad_answer("security check", "address without a host"))?;
        let session = url
            .query_pairs()
            .find(|(key, _)| key == "session")
            .map(|(_, value)| value.into_owned())
            .ok_or_else(|| bad_answer("security check", "address without a session"))?;
        let cookie = format!("zacc_session={session_token}; zlink3rd={secure_url}");
        let answers = answers.join(",");
        let text = self
            .h5_post_raw(
                host,
                "/verify/v3/api/seq/answer",
                user_agent,
                secure_url,
                &cookie,
                &[
                ("session", session.as_str()),
                ("question_type", question_type),
                ("answers", answers.as_str()),
                ],
            )
            .await?;
        serde_json::from_str(&text).map_err(|e| bad_answer("security answer", e))
    }

    /// The ways to receive a code that the page at `url` offers.
    pub async fn two_step_ways(&self, user_agent: &str, url: &Url) -> Result<Vec<Choice>, String> {
        let request = self.client.get(url.clone()).header("User-Agent", user_agent);
        let ways = parse_two_step_ways(&read_body("two-step page", request).await?);
        if ways.is_empty() {
            return Err("Zalo offers no way to receive the code that zrust supports. Sign in with Zalo's own app first.".to_string());
        }
        Ok(ways)
    }

    /// Makes Zalo send a real code, and Zalo limits how often.
    /// For hotline/call methods (6..=8), also loads `/otp-input` with `method=<way>` so Zalo activates the call session.
    pub async fn send_two_step_code(&self, user_agent: &str, url: &Url, way: &str) -> Result<(), String> {
        let body = json!({ "method": value_to_i64(&json!(way)) });
        self.two_step_post("/api/v1/2fa/methods", user_agent, url.clone(), body).await?;
        if matches!(way, "6" | "7" | "8") {
            let mut otp_url = url.clone();
            let referer = url.to_string();
            otp_url.set_path("/otp-input");
            otp_url.query_pairs_mut().append_pair("method", way);
            let request = self
                .client
                .get(otp_url)
                .header("User-Agent", user_agent)
                .header("Referer", referer);
            let _ = read_body("two-step otp-input", request).await;
        }
        Ok(())
    }

    /// The token for `verify_account`, or `None` when Zalo wants the password once more.
    pub async fn check_two_step_code(
        &self,
        user_agent: &str,
        url: &Url,
        way: &str,
        code: &str,
    ) -> Result<Option<String>, String> {
        let mut url = url.clone();
        url.query_pairs_mut().append_pair("method", way);
        let body = json!({ "method": value_to_i64(&json!(way)), "code": code });
        let answer = self.two_step_post("/api/v1/2fa/verify", user_agent, url, body).await?;
        two_step_token(answer.data.as_ref().unwrap_or(&Value::Null))
    }

    async fn two_step_post(
        &self,
        path: &str,
        user_agent: &str,
        mut url: Url,
        body: Value,
    ) -> Result<MobileResponse, String> {
        let referer = url.to_string();
        url.set_path(path);
        let request = self
            .client
            .post(url)
            .header("User-Agent", user_agent)
            .header("Referer", referer)
            .json(&body);
        let answer = read_response(path, request).await?;
        if answer.code == 0 {
            return Ok(answer);
        }
        log::warn!("{path}: Zalo error {}", answer.code);
        Err(match answer.code {
            -1003 => "Wrong code. Check it, then try again.".to_string(),
            -1001 => "Zalo sent too many codes. Choose another way, or try again later.".to_string(),
            BAD_SESSION => "This check has expired. Start over.".to_string(),
            _ => answer.error_text(),
        })
    }

    /// Sends no cookies, tokens or device headers: the URL comes from server data and may be any host.
    /// The picture, shrunk to fit a square of `side` pixels.
    pub async fn fetch_picture(&self, url: &str, side: u32) -> Result<image::RgbaImage, String> {
        // Errors drop the URL because it identifies a friend and ends up in the log.
        let describe = |error: reqwest::Error| error.without_url().to_string();
        let mut response = self
            .client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(describe)?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(describe)? {
            if bytes.len() + chunk.len() > MAX_PICTURE_BYTES {
                return Err("picture is too large".to_string());
            }
            bytes.extend_from_slice(&chunk);
        }
        decode_picture(&bytes, side)
    }

    async fn h5_post_raw(
        &self,
        host: &str,
        path: &str,
        user_agent: &str,
        referer: &str,
        cookie: &str,
        form: &[(&str, &str)],
    ) -> Result<String, String> {
        let request = self
            .client
            .post(format!("https://{host}{path}"))
            .header("User-Agent", user_agent)
            .header("Referer", referer)
            .header("Cookie", cookie)
            .form(form);
        read_body(path, request).await
    }

    pub async fn chat_femc(
        &self,
        chat: &ChatSession,
        last_client_msg_id: i64,
        last_global_msg_id: i64,
    ) -> Result<Value, String> {
        self.chat_post(
            chat,
            HOST_CHAT_FEMC,
            "/api/cm/femc",
            json!({
                "lastClientMsgId": last_client_msg_id,
                "lastGlobalMsgId": last_global_msg_id,
            }),
        )
        .await
    }

    pub async fn chat_preload(
        &self,
        chat: &ChatSession,
        groups: &[(i64, i64, i64)],
        singles: &[(i64, i64)],
    ) -> Result<Value, String> {
        let groups: Vec<Value> = groups
            .iter()
            .map(|(gid, glb, ts)| {
                json!({
                    "gid": gid,
                    "glbMsgId": (*glb).max(1),
                    "tsJoinGroup": (*ts).max(1),
                })
            })
            .collect();
        let singles: Vec<Value> = singles
            .iter()
            .map(|(uid, glb)| {
                json!({
                    "uid": uid,
                    "glbMsgId": (*glb).max(1),
                })
            })
            .collect();
        self.chat_post(
            chat,
            HOST_CHAT_PRELOAD,
            "/api/preload",
            json!({
                "group": groups,
                "single": singles,
                "loadType": 0,
            }),
        )
        .await
    }

    /// Group messages older than `global_msg_id`.
    pub async fn chat_mfetch(
        &self,
        chat: &ChatSession,
        group_id: i64,
        client_msg_id: i64,
        global_msg_id: i64,
    ) -> Result<Value, String> {
        self.chat_post(
            chat,
            HOST_CHAT_PRELOAD,
            "/api/cm/mfetch",
            // Zalo pages back from `f*` down to the optional `t*`, so `f*` is the newer end.
            json!({
                "gIds": [{
                    "gId": group_id.to_string(),
                    "fGmi": global_msg_id,
                    "fCmi": client_msg_id,
                    "load": 1,
                }],
            }),
        )
        .await
    }

    pub async fn chat_groups(&self, chat: &ChatSession) -> Result<Vec<GroupInfo>, String> {
        let mut groups = Vec::new();
        let mut last_group_id = 0i64;
        for page in 1..=3 {
            let public_key = 100_000_000 + (rand::random::<u32>() % 900_000_000) as i64;
            let mut params = Map::new();
            params.insert("session_key".into(), json!(chat.session_key));
            params.insert("publicKey".into(), json!(public_key.to_string()));
            params.insert("avatar_size".into(), json!("120"));
            params.insert("page".into(), json!(page.to_string()));
            params.insert("last_group_id".into(), json!(last_group_id.to_string()));
            params.insert("tip".into(), json!("0"));
            params.insert("reddot".into(), json!("0"));
            let data = self
                .chat_plain_get(chat, HOST_GROUP_API, "/group/list", params, Some(public_key.to_string()))
                .await?;
            let page_groups = parse_group_infos(&data);
            if page_groups.is_empty() {
                break;
            }
            for group in page_groups {
                if group.id > 0
                    && !groups
                        .iter()
                        .any(|existing: &GroupInfo| existing.id == group.id)
                {
                    last_group_id = group.id;
                    groups.push(group);
                }
            }
            let has_more = data
                .get("hasMoreList")
                .or_else(|| data.get("hasMore"))
                .and_then(value_to_i64)
                .unwrap_or(0)
                != 0;
            if !has_more {
                break;
            }
        }
        Ok(groups)
    }

    pub async fn chat_group_members(
        &self,
        chat: &ChatSession,
        group_id: i64,
    ) -> Result<GroupMembers, String> {
        let public_key = 100_000_000 + (rand::random::<u32>() % 900_000_000) as i64;
        let mut params = Map::new();
        params.insert("session_key".into(), json!(chat.session_key));
        params.insert("publicKey".into(), json!(public_key.to_string()));
        params.insert("group_id".into(), json!(group_id.to_string()));
        params.insert("avatar_size".into(), json!("120"));
        // Bitmask: 1 = members, 2 = admins.
        params.insert("filterType".into(), json!("3"));
        params.insert("checkStatus".into(), json!("0"));
        let key_suffix = format!("{group_id}{public_key}");
        let data = self
            .chat_plain_get(chat, HOST_GROUP_API, "/group/info", params, Some(key_suffix))
            .await?;
        parse_group_members(&data, chat.uid)
            .ok_or_else(|| "Zalo did not send a member list for this group. Try again later.".to_string())
    }

    pub async fn chat_profile_name(
        &self,
        chat: &ChatSession,
        uid: i64,
    ) -> Result<String, String> {
        Ok(shown_name(&profile_name(&self.chat_profile_data(chat, uid, "120").await?)))
    }

    /// Empty if the person has none.
    pub async fn chat_profile_picture(&self, chat: &ChatSession, uid: i64) -> Result<String, String> {
        Ok(profile_picture(&self.chat_profile_data(chat, uid, "120").await?))
    }

    /// All friends, by name. Zalo sends them in one answer.
    pub async fn chat_friends(&self, chat: &ChatSession) -> Result<Vec<Friend>, String> {
        let path = "/api/friend/loginfriend";
        let mut params = Map::new();
        params.insert("session_key".into(), json!(chat.session_key));
        params.insert("avatarSize".into(), json!("160"));
        params.insert("actiontime".into(), json!("1"));
        params.insert("isSorted".into(), json!("1"));
        let data = self.chat_plain_get(chat, HOST_FRIEND, path, params, None).await?;
        log::info!("{}", friends_shape(&data));
        parse_friends(&data, chat.uid).ok_or_else(|| bad_answer(path, "no list of friends"))
    }

    pub async fn chat_profile(&self, chat: &ChatSession, uid: i64) -> Result<Profile, String> {
        let data = self.chat_profile_data(chat, uid, "240").await?;
        let is_self = uid == chat.uid;
        log::info!("{}", profile_shape(&data, is_self));
        parse_profile(&data, is_self)
            .ok_or_else(|| "Zalo did not send this profile. Try again later.".to_string())
    }

    async fn chat_profile_data(
        &self,
        chat: &ChatSession,
        uid: i64,
        avatar_size: &str,
    ) -> Result<Value, String> {
        let mut params = Map::new();
        params.insert("session_key".into(), json!(chat.session_key));
        params.insert("id".into(), json!(uid.to_string()));
        params.insert("avatarSize".into(), json!(avatar_size));
        params.insert("method".into(), json!("getProfile"));
        self.chat_plain_get(chat, HOST_TAPI, "/api/contact/getProfile", params, None).await
    }

    /// Lets Zalo wake this phone through its own Firebase project while no chat socket is open.
    /// Not `chat_plain_get`: the app builds this request differently.
    pub async fn submit_push_token(&self, chat: &ChatSession, token: &str, sign: &str) -> Result<(), String> {
        let mut params = Map::new();
        for (key, value) in [
            ("method", "submitToken"),
            ("api_key", ZALO_API_KEY),
            ("session_key", &chat.session_key),
            ("sign", sign),
            ("type", "1"),
            ("token", token),
            ("extType", "fcm"),
            ("source", "1"),
            ("ts", &(unix_ms() / 1000).to_string()),
            ("clientType", &CLIENT_TYPE.to_string()),
            ("clientVersion", &ZALO_APP_VERSION.to_string()),
        ] {
            params.insert(key.into(), json!(value));
        }
        let signature = generate_sig(&params);
        params.insert("sig".into(), json!(signature));
        let request = self
            .client
            .get(format!("{HOST_TALK}/api/fcm"))
            .query(&params)
            .header("User-Agent", &chat.user_agent)
            .header("zcid", zcid_without_prefix(&chat.zcid))
            .header("nretry", "0")
            .header("platform", "1")
            .header("clientVersion", ZALO_APP_VERSION)
            // Fixed, not read from the phone: Wi-Fi, no SIM.
            .header("networktype", "0")
            .header("operator", "-1");
        let response = read_response("push token", request).await?;
        log::info!("Push token answer: code {}, has data={}", response.code, response.data.is_some());
        if response.code != 0 {
            return Err(refused("push token", &response));
        }
        Ok(())
    }

    /// Describes the message backup the official app last uploaded. Read-only.
    pub async fn chat_backup_info(&self, chat: &ChatSession) -> Result<Value, String> {
        let mut params = Map::new();
        params.insert("session_key".into(), json!(chat.session_key));
        params.insert("device_type".into(), json!("1"));
        self.chat_plain_get(chat, HOST_BACKUP, "/api/msgbackup/info", params, None)
            .await
    }

    /// Fetches the locked backup key. Zalo counts wrong codes and blocks after too many, so never
    /// call this without a code the user just typed, and never retry.
    pub async fn chat_backup_key(
        &self,
        chat: &ChatSession,
        protection_key_sha256: &str,
        encrypt_type: i64,
    ) -> Result<Value, String> {
        let mut params = Map::new();
        params.insert("session_key".into(), json!(chat.session_key));
        let secured = apply_api_security(params, &chat.zcid)?;
        let data = json!({
            "client_type": CLIENT_TYPE,
            "client_version": ZALO_APP_VERSION,
            "protection_key_sha256": protection_key_sha256,
            "encrypt_type": encrypt_type,
        });
        // shortcut: free accounts only, add /keys/plus/v1 when a zCloud subscriber needs it.
        let response = self
            .client
            .post(format!("{HOST_CLOUD}/cloudmedia/keys/basic/v1/fetch-key"))
            .query(&secured)
            .header("User-Agent", &chat.user_agent)
            .header("Content-Type", "multipart/form-data; boundary=ZiNgMeMoBiLe")
            .header("session_key", &chat.session_key)
            .header(
                "Cookie",
                format!("session_key={}; api_key={};", chat.session_key, ZALO_API_KEY),
            )
            .body(format!(
                "--ZiNgMeMoBiLe\r\nContent-Disposition: form-data; name=\"data\"; filename=\"\"\r\n\
                 Content-Type: application/json\r\n\r\n{data}\r\n--ZiNgMeMoBiLe--\r\n"
            ))
            .send()
            .await
            .map_err(|error| no_answer("backup key", error))?;
        let status = response.status();
        let answer: Value = response
            .json()
            .await
            .map_err(|_| bad_answer("backup key", format!("HTTP {status}")))?;
        let answer = MobileResponse::from_json(answer);
        let data = decode_chat_data(answer.data.clone().unwrap_or(Value::Null), &chat.zcid);
        backup_key_answer(&answer, data)
    }

    /// Downloads the backup file at the `url` from `chat_backup_info`.
    pub async fn chat_backup_file(
        &self,
        chat: &ChatSession,
        url: &str,
    ) -> Result<Vec<u8>, String> {
        let mut url = reqwest::Url::parse(url).map_err(|_| "Zalo sent no backup address.")?;
        // The request carries the session key.
        if !url.host_str().is_some_and(|host| host.ends_with(".zaloapp.com")) {
            return Err("Zalo sent an unexpected backup address.".to_string());
        }
        url.query_pairs_mut()
            .append_pair("backup_type", "1")
            .append_pair("encrypt_type", "0")
            .append_pair("imei_status", "2");
        let params = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), json!(value)))
            .collect();
        let mut response = self
            .client
            .get(url)
            .timeout(std::time::Duration::from_secs(600))
            .header("User-Agent", &chat.user_agent)
            .header(
                "Cookie",
                format!(
                    "session_key={}; api_key={}; sig={};",
                    chat.session_key,
                    ZALO_API_KEY,
                    generate_sig(&params)
                ),
            )
            .send()
            .await
            .map_err(|error| no_answer("backup file", error))?;
        if !response.status().is_success() {
            return Err(bad_answer("backup file", format!("HTTP {}", response.status())));
        }
        let mut file = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| no_answer("backup file", error))?
        {
            if file.len() + chunk.len() > MAX_BACKUP_BYTES {
                return Err("The backup is too large for this version.".to_string());
            }
            file.extend_from_slice(&chunk);
        }
        Ok(file)
    }

    async fn chat_post(
        &self,
        chat: &ChatSession,
        host: &str,
        path: &str,
        data_object: Value,
    ) -> Result<Value, String> {
        let mut params = Map::new();
        params.insert("api_key".into(), json!(ZALO_API_KEY));
        params.insert("client_type".into(), json!(CLIENT_TYPE));
        params.insert("clientType".into(), json!(CLIENT_TYPE));
        params.insert("client_version".into(), json!(ZALO_APP_VERSION));
        params.insert("clientVersion".into(), json!(ZALO_APP_VERSION));
        params.insert("clientLanguage".into(), json!(0));
        params.insert("trackingData".into(), json!(""));
        params.insert("trackingSource".into(), json!(0));
        params.insert("session_key".into(), json!(chat.session_key));
        params.insert(
            "data".into(),
            json!(serde_json::to_string(&data_object).map_err(|e| e.to_string())?),
        );
        params.insert("encryptParams".into(), json!(true));
        let secured = apply_chat_api_security(params, &chat.zcid)?;
        let request = self
            .client
            .post(format!("{host}{path}"))
            .header("User-Agent", &chat.user_agent)
            .header("Accept", "*/*")
            .header("Accept-Language", "vi-VN,vi;q=0.9")
            .header("zcid", zcid_without_prefix(&chat.zcid))
            .header("session_key", &chat.session_key)
            .header("Cookie", format!("session_key={}", chat.session_key))
            .header("v", "v2")
            .header("retry", "0")
            .form(&secured);
        let response = read_response(path, request).await?;
        if response.code != 0 {
            return Err(refused(path, &response));
        }
        decode_chat_data(response.data.unwrap_or(Value::Null), &chat.zcid)
            .map_err(|error| bad_answer(path, error))
    }

    async fn chat_plain_get(
        &self,
        chat: &ChatSession,
        host: &str,
        path: &str,
        params: Map<String, Value>,
        noised_key_suffix: Option<String>,
    ) -> Result<Value, String> {
        let secured = apply_api_security(params, &chat.zcid)?;
        let signature = secured
            .get("sig")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let request = self
            .client
            .get(format!("{host}{path}"))
            .query(&secured)
            .header("User-Agent", &chat.user_agent)
            .header("Accept", "*/*")
            .header("Accept-Language", "vi-VN,vi;q=0.9")
            .header("session_key", &chat.session_key)
            .header(
                "Cookie",
                format!(
                    "session_key={}; api_key={}; sig={}",
                    chat.session_key, ZALO_API_KEY, signature
                ),
            );
        let parsed = read_json(path, request).await?;
        let noised = parsed.get("isNoised").and_then(value_to_i64).unwrap_or(0) == 1;
        let response = MobileResponse::from_json(parsed);
        if response.code != 0 {
            return Err(refused(path, &response));
        }
        let data = response.data.unwrap_or(Value::Null);
        if noised {
            let key_suffix =
                noised_key_suffix.ok_or_else(|| bad_answer(path, "noised without a public key"))?;
            let encoded =
                data.as_str().ok_or_else(|| bad_answer(path, "noised data is not text"))?;
            return decrypt_noised_group_data(encoded, chat.uid, &key_suffix)
                .map_err(|error| bad_answer(path, error));
        }
        decode_chat_data(data, &chat.zcid).map_err(|error| bad_answer(path, error))
    }

    async fn send(
        &self,
        device: &MobileDevice,
        path: &str,
        params: Map<String, Value>,
        method: Method,
    ) -> Result<MobileResponse, String> {
        let secured = apply_api_security(params, &device.zcid)?;
        let url = format!("{HOST_REGISTER}{path}");
        let request = match method {
            Method::Get => self.client.get(url).query(&secured),
            Method::Post => self.client.post(url).form(&secured),
        };
        let request = request
            .header("User-Agent", &device.user_agent)
            .header("Accept", "*/*")
            .header("Accept-Language", "vi-VN,vi;q=0.9")
            .header("zcid", zcid_without_prefix(&device.zcid))
            .header("v", "v2")
            .header("retry", "0");
        read_response(path, request).await
    }
}

/// Logs why Zalo could not be reached and says what to do. The address is left out: it carries the request.
pub fn no_answer(name: &str, error: reqwest::Error) -> String {
    log::warn!("{name}: {:?}", error.without_url());
    "Could not reach Zalo. Check your internet connection, then try again.".to_string()
}

pub fn bad_answer(name: &str, reason: impl std::fmt::Display) -> String {
    log::warn!("{name}: {reason}");
    "Zalo sent an answer zrust could not use. Try again in a moment.".to_string()
}

/// Zalo's code for a session key it no longer accepts.
const BAD_SESSION: i64 = 102;

/// What `refused` returns for `BAD_SESSION`, so callers can compare with it.
pub const SESSION_OVER: &str = "Zalo signed you out of zrust. This happens when you sign in to Zalo on another phone, because it allows only one at a time. If you sign in again here, that phone is signed out.";

pub fn refused(name: &str, response: &MobileResponse) -> String {
    log::warn!("{name}: Zalo error {}", response.code);
    match response.code {
        BAD_SESSION => SESSION_OVER.to_string(),
        _ => response.error_text(),
    }
}

/// Sends a request and returns the answer's text. `name` is only for the log.
async fn read_body(name: &str, request: reqwest::RequestBuilder) -> Result<String, String> {
    let response = request.send().await.map_err(|error| no_answer(name, error))?;
    let status = response.status();
    let text = response.text().await.map_err(|error| no_answer(name, error))?;
    if !status.is_success() {
        return Err(bad_answer(name, format!("HTTP {status}")));
    }
    Ok(text)
}

async fn read_json(name: &str, request: reqwest::RequestBuilder) -> Result<Value, String> {
    serde_json::from_str(&read_body(name, request).await?).map_err(|error| bad_answer(name, error))
}

pub async fn read_response(
    name: &str,
    request: reqwest::RequestBuilder,
) -> Result<MobileResponse, String> {
    Ok(MobileResponse::from_json(read_json(name, request).await?))
}

impl MobileResponse {
    fn from_json(value: Value) -> Self {
        let code = value
            .get("error_code")
            .or_else(|| value.get("errorCode"))
            .or_else(|| value.get("e"))
            .or_else(|| value.get("error"))
            .and_then(value_to_i64)
            .unwrap_or(-1);
        let message = value
            .get("error_message")
            .or_else(|| value.get("errorMessage"))
            .or_else(|| value.get("errMessage"))
            .or_else(|| value.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let data = value.get("data").and_then(|data| match data {
            Value::Null => None,
            Value::String(text) => Some(
                serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::String(text.clone())),
            ),
            other => Some(other.clone()),
        });
        Self {
            code,
            message,
            data,
        }
    }

    /// Zalo's own words, or a plain sentence if it gave none. The caller logs the code.
    pub fn error_text(&self) -> String {
        if self.message.is_empty() {
            "Zalo refused this without saying why. Try again later.".to_string()
        } else {
            self.message.clone()
        }
    }
}

pub fn parse_native_question(data: &Value) -> Option<Question> {
    let root = data
        .get("question")
        .or_else(|| data.get("data").and_then(|value| value.get("question")))
        .unwrap_or(data);
    let choices = root
        .get("questions")
        .or_else(|| root.get("choices"))
        .and_then(Value::as_array)?;
    if choices.is_empty() {
        return None;
    }
    Some(build_question(
        root,
        data,
        choices,
        text_field(root, &["content", "title"]),
        text_field(root, &["note"]).unwrap_or_default(),
        int_field(root, &["answer_type"]).unwrap_or(1).max(1),
    ))
}

pub fn parse_h5_question(value: &Value) -> Option<Question> {
    let data = value.get("data").unwrap_or(value);
    let root = data.get("question").unwrap_or(data);
    let choices = root
        .get("choices")
        .or_else(|| root.get("questions"))
        .and_then(Value::as_array)?;
    if choices.is_empty() {
        return None;
    }
    let answer_type = int_field(
        root,
        &[
            "answer_type",
            "answerType",
            "choice",
            "num_choice",
            "numChoice",
            "quantity",
        ],
    )
        .or_else(|| {
            int_field(
                data,
                &[
                    "answer_type",
                    "answerType",
                    "choice",
                    "num_choice",
                    "numChoice",
                    "quantity",
                ],
            )
        })
        .unwrap_or(0);
    let content = text_field(data, &["message", "content", "title", "text", "prompt"])
        .or_else(|| {
            text_field(
                root,
                &[
                    "content",
                    "message",
                    "title",
                    "text",
                    "prompt",
                    "question_text",
                    "questionText",
                    "description",
                    "hint",
                ],
            )
        })
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| "Select the friends you know.".to_string());
    Some(build_question(
        root,
        data,
        choices,
        Some(content),
        text_field(root, &["note", "description", "hint"]).unwrap_or_default(),
        answer_type,
    ))
}

/// Why an H5 answer produced no token, or `None` when Zalo accepted it and simply wants another one.
pub fn h5_rejection(value: &Value) -> Option<String> {
    match value.get("error_code").and_then(value_to_i64) {
        Some(0) => None,
        // Zalo sends this code with an empty message when the wrong friends were selected.
        Some(-1003) => Some("Wrong answer.".to_string()),
        _ => Some(
            text_field(value, &["error_message"])
                .unwrap_or_else(|| "Zalo did not accept the answer.".to_string()),
        ),
    }
}

fn build_question(
    root: &Value,
    data: &Value,
    raw_choices: &[Value],
    content: Option<String>,
    note: String,
    answer_type: usize,
) -> Question {
    let question_type = text_field(root, &["question_type"])
        .or_else(|| text_field(data, &["question_type"]))
        .unwrap_or_else(|| "1".to_string());
    let choices = raw_choices
        .iter()
        .filter_map(|item| {
            let label = text_field(item, &["title", "displayName", "dName", "name"])?;
            let id = text_field(item, &["value", "contactId", "uid", "id"])?;
            let avatar_url = text_field(item, &["thumb"])
                .or_else(|| text_field(item, &["avatar"]))
                .map(|url| url.replacen("http://", "https://", 1))
                .unwrap_or_default();
            Some(Choice {
                id,
                label,
                avatar_url,
            })
        })
        .collect();
    Question {
        content: content.unwrap_or_else(|| "Security verification".to_string()),
        note,
        question_type,
        answer_type,
        choices,
    }
}

// shortcut: PNG and JPEG only, enable image's "webp" feature if Zalo starts sending WebP.
fn decode_picture(bytes: &[u8], side: u32) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| e.to_string())?;
    // `thumbnail` would enlarge a small sticker.
    let side = side.min(picture.width().max(picture.height()));
    Ok(picture.thumbnail(side, side).to_rgba8())
}

pub fn extract_field(value: &Value, keys: &[&str]) -> Option<Value> {
    for key in keys {
        if let Some(found) = find_field(value, key) {
            return Some(found.clone());
        }
    }
    None
}

pub fn extract_text(value: &Value, keys: &[&str]) -> Option<String> {
    extract_field(value, keys).and_then(|value| value_to_string(&value))
}

fn find_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    if let Some(found) = value.get(key) {
        if !found.is_null() {
            return Some(found);
        }
    }
    for container in ["data", "zauinfo", "zauinfo_decrypted"] {
        if let Some(found) = value.get(container).and_then(|v| v.get(key)) {
            if !found.is_null() {
                return Some(found);
            }
        }
    }
    None
}

pub fn captcha_from_data(data: &Value) -> Option<(String, String)> {
    let bitmap = text_field(data, &["captchaBitmap", "captcha_bitmap"])?;
    let token = text_field(data, &["captchaToken", "captcha_token"])?;
    if bitmap.is_empty() || token.is_empty() {
        return None;
    }
    Some((bitmap, token))
}

pub fn h5_challenge(data: &Value) -> Option<(String, String)> {
    let secure_url = text_field(data, &["secureUrl", "secure_url"])?;
    let session_token = text_field(data, &["sessionToken", "session_token"])?;
    if secure_url.is_empty() || session_token.is_empty() {
        return None;
    }
    Some((secure_url, session_token))
}

/// The page of the two-step check, which comes without a session token. Only from Zalo's own host,
/// because the code the user types goes there.
pub fn two_step_url(data: &Value) -> Option<Url> {
    let url = Url::parse(&text_field(data, &["secureUrl", "secure_url"])?).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("zm-verification-center.zaloapp.com")
        && url.path() == "/2fa")
        .then_some(url)
}

/// shortcut: recent device, email and phone number only, add 6 to 8 (calling Zalo) when someone has no other way.
fn parse_two_step_ways(page: &str) -> Vec<Choice> {
    page.split("class=\"login-button")
        .skip(1)
        .filter_map(|part| {
            let tag = part.split('>').next()?;
            let id = tag
                .split_once("method=\"")
                .or_else(|| tag.split_once("data-method=\""))?
                .1
                .split('"')
                .next()?;
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let text = |class: &str| -> Option<String> {
                let (_, after_class) = part.split_once(class)?;
                let (_, inside) = after_class.split_once('>')?;
                let value = inside.split('<').next()?.trim();
                (!value.is_empty()).then(|| value.to_string())
            };
            let title = text("button-title")?;
            let label = match text("button-description") {
                Some(desc) => format!("{title}\n{desc}"),
                None => title,
            };
            Some(Choice { id: id.to_string(), label, avatar_url: String::new() })
        })
        .collect()
}

fn two_step_token(data: &Value) -> Result<Option<String>, String> {
    match i64_field(data, &["verificationType"]) {
        Some(1) => text_field(data, &["verificationToken"])
            .map(Some)
            .ok_or_else(|| bad_answer("two-step code", "no token")),
        Some(2) => Ok(None),
        other => Err(bad_answer("two-step code", format!("type {other:?}"))),
    }
}

pub fn normalize_phone(phone: &str) -> String {
    let trimmed = phone.trim();
    let digits: String = trimmed
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .collect();
    if trimmed.starts_with('+') {
        return format!("+{digits}");
    }
    // The number keyboard has no +.
    if let Some(international) = digits.strip_prefix("00") {
        return format!("+{international}");
    }
    if digits.starts_with('0') && digits.len() >= 10 {
        return format!("+84{}", &digits[1..]);
    }
    if digits.starts_with("84") {
        return format!("+{digits}");
    }
    format!("+84{digits}")
}

pub fn android_user_agent() -> String {
    format!("Zalo/{ZALO_APP_VERSION} (Linux; U; Android {ANDROID_OS}; {ANDROID_MODEL}; vi_VN)")
}

pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn install_rustls_provider() {
    RUSTLS_PROVIDER.get_or_init(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

fn base_params(device: &MobileDevice) -> Map<String, Value> {
    let now = unix_ms();
    let mut params = Map::new();
    params.insert("type".into(), json!(ZALO_APP_TYPE));
    params.insert("distributor".into(), json!(DISTRIBUTOR));
    params.insert("client_version".into(), json!(ZALO_APP_VERSION));
    params.insert("width".into(), json!(1080));
    params.insert("height".into(), json!(2400));
    params.insert("heap".into(), json!(512));
    params.insert("time_zone".into(), json!(TIME_ZONE));
    params.insert("language".into(), json!(LANGUAGE));
    params.insert("local_time".into(), json!(format!("{now}.000000")));
    params.insert("network".into(), json!("1"));
    params.insert("operator".into(), json!("VIETTEL"));
    params.insert("imei".into(), json!(device.advertising_id));
    params.insert("advertising_id".into(), json!(device.advertising_id));
    params.insert("jailbroken".into(), json!("0"));
    params.insert("model".into(), json!(ANDROID_MODEL));
    params.insert("device_name".into(), json!(ANDROID_NAME));
    params.insert("zcid".into(), json!(device.zcid));
    params.insert("device_identifier".into(), json!(device.device_identifier));
    params
}

/// The app builds this request differently from sign-in: no device fields, and only text values.
fn log_out_form(
    session_key: &str,
    phone: &str,
    token: &str,
    sign: &str,
    ts: u64,
    zcid: &str,
) -> Result<Map<String, Value>, String> {
    let mut params = Map::new();
    params.insert("phone_num".into(), json!(phone));
    params.insert("token".into(), json!(token));
    params.insert("login_type".into(), json!("0")); // signed in by phone number, not e-mail
    params.insert("login_type_id".into(), json!(phone));
    params.insert("api_key".into(), json!(ZALO_API_KEY));
    params.insert("session_key".into(), json!(session_key));
    params.insert("sign".into(), json!(sign));
    params.insert("ts".into(), json!(ts.to_string()));
    params.insert("clientType".into(), json!(CLIENT_TYPE.to_string()));
    params.insert("clientVersion".into(), json!(ZALO_APP_VERSION.to_string()));
    let mut form = Map::new();
    form.insert("api_key".into(), json!(ZALO_API_KEY));
    form.insert("data".into(), json!(encrypt_params(&params, zcid)?));
    let signature = generate_sig(&form);
    form.insert("sig".into(), json!(signature));
    Ok(form)
}

fn apply_api_security(
    params: Map<String, Value>,
    zcid: &str,
) -> Result<Map<String, Value>, String> {
    let now = unix_ms();
    secure_params(params, zcid, json!(now.to_string()))
}

fn apply_chat_api_security(
    params: Map<String, Value>,
    zcid: &str,
) -> Result<Map<String, Value>, String> {
    let now = unix_ms();
    secure_params(params, zcid, json!(now))
}

fn secure_params(
    mut params: Map<String, Value>,
    zcid: &str,
    call_id: Value,
) -> Result<Map<String, Value>, String> {
    params.insert("client_type".into(), json!(CLIENT_TYPE));
    params.insert("client_version".into(), json!(ZALO_APP_VERSION));
    params.insert("api_key".into(), json!(ZALO_API_KEY));
    params.insert("v".into(), json!("3.0"));
    params.insert("error_code_fallback".into(), json!("1"));
    params.insert("call_id".into(), call_id);
    let encrypt = params
        .get("encryptParams")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if encrypt {
        let encrypted = encrypt_params(&params, zcid)?;
        let mut secured = Map::new();
        secured.insert("data".into(), json!(encrypted));
        secured.insert("encryptParams".into(), json!("1"));
        secured.insert("api_key".into(), json!(ZALO_API_KEY));
        let signature = generate_sig(&secured);
        secured.insert("sig".into(), json!(signature));
        Ok(secured)
    } else {
        let signature = generate_sig(&params);
        params.insert("sig".into(), json!(signature));
        Ok(params)
    }
}

pub fn zcid_without_prefix(zcid: &str) -> &str {
    zcid.strip_prefix("1_").unwrap_or(zcid)
}

fn generate_zcid(advertising_id: &str, model: &str, timestamp_ms: u64) -> Result<String, String> {
    let plain = format!("{advertising_id},{model},{timestamp_ms:013}");
    let encrypted = aes256_cbc_encrypt(plain.as_bytes(), ZCID_AES256_KEY)?;
    Ok(format!("1_{}", hex::encode_upper(encrypted)))
}

fn derive_params_aes256_key(zcid: &str) -> Vec<u8> {
    let raw = zcid_without_prefix(zcid);
    let even: String = raw.chars().step_by(2).take(16).collect();
    let mut odd = String::new();
    for (index, ch) in raw.char_indices().rev() {
        if index % 2 == 1 {
            odd.push(ch);
            if odd.chars().count() == 16 {
                break;
            }
        }
    }
    format!("{even}{odd}").into_bytes()
}

pub fn encrypt_params(params: &Map<String, Value>, zcid: &str) -> Result<String, String> {
    let key = derive_params_aes256_key(zcid);
    let plain = serde_json::to_string(params).map_err(|e| e.to_string())?;
    let encrypted = aes256_cbc_encrypt(plain.as_bytes(), &key)?;
    Ok(hex::encode_upper(encrypted))
}

fn encrypt_password(phone: &str, password: &str) -> Result<String, String> {
    let raw_key = format!("{PWD_KEY_PREFIX}{}", phone.to_lowercase());
    let digest = md5_hex(raw_key.as_bytes());
    let key = &digest.as_bytes()[5..21];
    let cipher = Aes128::new_from_slice(key)
        .map_err(|_| "Invalid password encryption key".to_string())?;
    // The Android APK zero-fills the last block and appends a zero block when
    // the password is exactly block-sized. This is not PKCS#7.
    let mut data = password.as_bytes().to_vec();
    let blocks = data.len() / 16 + 1;
    data.resize(blocks * 16, 0);
    let mut encrypted = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.encrypt_block(&mut block);
        encrypted.extend_from_slice(&block);
    }
    Ok(hex::encode(encrypted))
}

fn aes256_cbc_encrypt(plaintext: &[u8], key: &[u8]) -> Result<Vec<u8>, String> {
    let iv = [0u8; 16];
    let encryptor = cbc::Encryptor::<Aes256>::new_from_slices(key, &iv)
        .map_err(|_| "Invalid AES-256 key".to_string())?;
    Ok(encryptor.encrypt_padded_vec_mut::<Pkcs7>(plaintext))
}

#[allow(dead_code)]
fn aes256_cbc_decrypt(ciphertext: &[u8], key: &[u8]) -> Result<Vec<u8>, String> {
    let iv = [0u8; 16];
    let decryptor = cbc::Decryptor::<Aes256>::new_from_slices(key, &iv)
        .map_err(|_| "Invalid AES-256 key".to_string())?;
    decryptor
        .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
        .map_err(|_| "Invalid AES-256 ciphertext".to_string())
}

fn generate_ckeyset() -> String {
    let value: u32 = rand::random();
    let mut bytes = [0u8; 8];
    bytes[..4].copy_from_slice(&value.to_le_bytes());
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn generate_sig(params: &Map<String, Value>) -> String {
    let mut keys: Vec<&String> = params.keys().collect();
    keys.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let mut raw = String::new();
    for key in keys {
        raw.push_str(key);
        raw.push('=');
        raw.push_str(&value_to_string(&params[key]).unwrap_or_default());
    }
    raw.push_str(ZALO_API_SECRET);
    md5_hex(raw.as_bytes())
}

fn zdk_signature(params: &[(&str, &str)]) -> String {
    let mut pairs: Vec<String> = params
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect();
    pairs.sort();
    let raw = format!("{}{ZDK_SECRET}", pairs.concat());
    md5_hex(raw.as_bytes())
}

fn profile_name(data: &Value) -> String {
    let profile = data.get("profile").unwrap_or(data);
    text_field(profile, &["dpn", "displayName", "zaloName", "name"]).unwrap_or_default()
}

/// Without letters, so whatever separates or decorates the digits does not matter.
fn is_phone_number(text: &str) -> bool {
    text.chars().filter(|char| char.is_numeric()).count() >= 8 && !text.chars().any(char::is_alphabetic)
}

/// Another person's name as it may be shown and saved: some use their phone number as their name.
/// Every name that comes from Zalo or from the disk goes through this.
pub fn shown_name(name: &str) -> String {
    if is_phone_number(name) { UNKNOWN_CONTACT.to_string() } else { name.trim().to_string() }
}

/// The link, or empty if the picture is not on a Zalo server.
fn zalo_picture(link: &str) -> String {
    Some(link.trim().replacen("http://", "https://", 1))
        .filter(|link| reqwest::Url::parse(link).is_ok_and(|url| is_zalo_url(&url)))
        .unwrap_or_default()
}

fn friend_entries(data: &Value) -> Option<&Vec<Value>> {
    data.get("friends").unwrap_or(data).as_array()
}

/// `None` if the answer has no list. The user and My Cloud are left out.
pub fn parse_friends(data: &Value, own_id: i64) -> Option<Vec<Friend>> {
    let mut seen = HashSet::from([own_id, MY_CLOUD]);
    let mut friends: Vec<_> = friend_entries(data)?
        .iter()
        .filter_map(|entry| {
            let id = i64_field(entry, &["userId"]).filter(|id| *id > 0 && seen.insert(*id))?;
            let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().trim();
            let name = Some(shown_name(text("displayName"))).filter(|name| !name.is_empty());
            Some(Friend {
                id,
                name: name.unwrap_or_else(|| UNKNOWN_CONTACT.to_string()),
                avatar: zalo_picture(text("avatar")),
            })
        })
        .collect();
    friends.sort_by_cached_key(|friend| friend.name.to_lowercase());
    Some(friends)
}

/// For the log: how many friends, and the fields of the first one, but no values.
fn friends_shape(data: &Value) -> String {
    let entries = friend_entries(data);
    let keys = field_names(entries.map_or(Some(data), |entries| entries.first()));
    format!("Friends answer: count={:?} keys={keys:?}", entries.map(Vec::len))
}

/// For the log. A key that is a number could be an ID, so it is left out.
fn field_names(entry: Option<&Value>) -> Vec<&String> {
    entry
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|entry| entry.keys())
        .filter(|key| key.parse::<i64>().is_err())
        .collect()
}

/// The small one, or empty.
fn profile_picture(data: &Value) -> String {
    let profile = data.get("profile").unwrap_or(data);
    ["avt", "avt_full"]
        .map(|key| zalo_picture(&text_field(profile, &[key]).unwrap_or_default()))
        .into_iter()
        .find(|link| !link.is_empty())
        .unwrap_or_default()
}

/// `None` without a name, as every account has one.
fn parse_profile(data: &Value, is_self: bool) -> Option<Profile> {
    let profile = data.get("profile").unwrap_or(data);
    // Numbers in the text fields are flags, not text.
    let text = |key: &str| {
        let text = profile.get(key).and_then(Value::as_str).unwrap_or_default().trim();
        if text.eq_ignore_ascii_case("null") { String::new() } else { text.to_string() }
    };
    let first = |keys: [&str; 2]| keys.map(text).into_iter().find(|text| !text.is_empty());
    let picture = |key: &str| zalo_picture(&text(key));
    let number = |key: &str| i64_field(profile, &[key]);
    let name = profile_name(data);
    Some(Profile {
        name: Some(if is_self { name.trim().to_string() } else { shown_name(&name) })
            .filter(|name| !name.is_empty())?,
        // A phone number can be a username, and those of others must not show.
        username: first(["uname", "usr"])
            .filter(|name| is_self || !is_phone_number(name))
            .unwrap_or_default(),
        bio: text("stt"),
        gender: match number("ged") {
            Some(0) => "Male",
            Some(1) => "Female",
            _ => "",
        },
        birthday: text("sdob"),
        phone: text_field(profile, &["phone"])
            .filter(|phone| is_self && is_phone_number(phone))
            .unwrap_or_default(),
        avatar: ["avt_full", "avt"].map(picture).into_iter().find(|link| !link.is_empty()).unwrap_or_default(),
        cover: picture("cover"),
        official: number("type").is_some_and(|flags| flags & 1 == 1),
        business: number("account_type") == Some(2),
    })
}

/// For the log: which fields came, and whether a phone number did, but no values.
fn profile_shape(data: &Value, is_self: bool) -> String {
    let profile = data.get("profile").unwrap_or(data);
    let keys: Vec<_> = profile.as_object().into_iter().flat_map(|profile| profile.keys()).collect();
    let phone = match text_field(profile, &["phone"]) {
        Some(phone) if is_phone_number(&phone) => "sent",
        Some(_) => "not a number",
        None => "empty",
    };
    let status = i64_field(profile, &["phone_status"]);
    format!("Profile answer: own={is_self} phone={phone} phone_status={status:?} keys={keys:?}")
}

fn backup_key_answer(
    answer: &MobileResponse,
    data: Result<Value, String>,
) -> Result<Value, String> {
    let left = || {
        let left = data.as_ref().ok().and_then(|data| value_to_i64(data.get("attempt_left")?));
        left.filter(|left| *left >= 0).map_or(String::new(), |left| format!(" Tries left: {left}."))
    };
    match answer.code {
        0 => Ok(data.map_err(|error| bad_answer("backup key", error))?["backup_key"].take()),
        -210 => Err(format!("The data access code is wrong.{}", left())),
        -212 => Err("Too many wrong codes. Zalo has blocked more tries for now.".to_string()),
        _ => Err(refused("backup key", answer)),
    }
}

pub fn md5_hex(data: &[u8]) -> String {
    let mut digest = Md5::new();
    digest.update(data);
    hex::encode(digest.finalize())
}

fn text_field(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value.get(*key))
        .and_then(value_to_string)
        .filter(|text| !text.is_empty())
}

fn int_field(value: &Value, keys: &[&str]) -> Option<usize> {
    keys.iter()
        .find_map(|key| value.get(*key))
        .and_then(|value| value_to_i64(value).and_then(|n| usize::try_from(n).ok()))
}

pub fn value_to_i64(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        value
            .as_str()
            .and_then(|text| text.trim().parse::<i64>().ok())
    })
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

pub fn decode_chat_data(data: Value, zcid: &str) -> Result<Value, String> {
    let Value::String(text) = data else {
        return Ok(data);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    if let Ok(value) = serde_json::from_str(trimmed) {
        return Ok(value);
    }
    let key = derive_params_aes256_key(zcid);
    if let Some(bytes) = decode_base64_or_hex(trimmed) {
        if let Ok(plain) = aes256_cbc_decrypt(&bytes, &key) {
            if let Some(value) = value_from_bytes(&plain) {
                return Ok(value);
            }
        }
        if let Some(value) = value_from_bytes(&bytes) {
            return Ok(value);
        }
    }
    Err("Could not decode Zalo chat data.".to_string())
}

/// `key_suffix` is the public key for `/group/list`, or the group ID then the public key for `/group/info`.
fn decrypt_noised_group_data(encoded: &str, uid: i64, key_suffix: &str) -> Result<Value, String> {
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| "Zalo group data was not valid Base64.".to_string())?;
    let key = md5_hex(format!("{uid}{key_suffix}").as_bytes());
    let plain = aes256_cbc_decrypt(&ciphertext, key.as_bytes())?;
    value_from_bytes(&plain)
        .ok_or_else(|| "Could not decode the Zalo group data.".to_string())
}

pub fn value_from_bytes(bytes: &[u8]) -> Option<Value> {
    if let Ok(value) = serde_json::from_slice(bytes) {
        return Some(value);
    }
    let candidates = [
        read_all(GzDecoder::new(bytes)),
        read_all(ZlibDecoder::new(bytes)),
        read_all(DeflateDecoder::new(bytes)),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Ok(value) = serde_json::from_slice(&candidate) {
            return Some(value);
        }
    }
    None
}

fn read_all<R: Read>(mut reader: R) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    reader.read_to_end(&mut output).ok()?;
    (!output.is_empty()).then_some(output)
}

fn decode_base64_or_hex(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() >= 32
        && trimmed.len() % 2 == 0
        && trimmed.chars().all(|ch| ch.is_ascii_hexdigit())
    {
        if let Ok(bytes) = hex::decode(trimmed) {
            return Some(bytes);
        }
    }
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    for engine in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
        if let Ok(bytes) = engine.decode(trimmed) {
            return Some(bytes);
        }
    }
    hex::decode(trimmed).ok()
}

fn parse_group_infos(data: &Value) -> Vec<GroupInfo> {
    let mut raw: Vec<&Value> = Vec::new();
    if let Some(items) = data.as_array() {
        raw.extend(items.iter());
    } else if let Some(object) = data.as_object() {
        for key in ["data", "groups", "list", "groupList"] {
            if let Some(items) = object.get(key).and_then(Value::as_array) {
                raw.extend(items.iter());
                break;
            }
        }
        if raw.is_empty()
            && ["groupId", "group_id", "grid", "id"]
                .iter()
                .any(|key| object.contains_key(*key))
        {
            raw.push(data);
        }
    }
    let groups: Vec<_> = raw
        .iter()
        .filter_map(|item| {
            let id = i64_field(item, &["groupId", "group_id", "grid", "id"])?;
            let name = text_field(item, &["name", "groupName", "displayName"])
                .unwrap_or_else(|| UNNAMED_GROUP.to_string());
            // Not seen yet which of these Zalo sends; the log line below tells if it is none.
            let avatar = ["avt", "avatar", "fullAvt"]
                .map(|key| zalo_picture(&text_field(item, &[key]).unwrap_or_default()))
                .into_iter()
                .find(|link| !link.is_empty())
                .unwrap_or_default();
            (id > 0).then_some(GroupInfo { id, name, avatar })
        })
        .collect();
    if !groups.is_empty() && groups.iter().all(|group| group.avatar.is_empty()) {
        log::info!("No group has a picture. Fields: {:?}", field_names(raw.first().copied()));
    }
    groups
}

fn parse_group_members(data: &Value, self_uid: i64) -> Option<GroupMembers> {
    let group = data.get("group").unwrap_or(data);
    let list = |key: &str| {
        group
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    };
    let owner = i64_field(group, &["creatorId"])
        .or_else(|| i64_field(group, &["owner_id"]))
        .unwrap_or(0);
    let admins: HashSet<i64> = list("admins")
        .iter()
        .filter_map(|item| i64_field(item, &["id"]))
        .chain(list("adminIds").iter().filter_map(value_to_i64))
        .collect();
    let pictures = list("admins")
        .iter()
        .chain(list("currentMems"))
        .filter_map(|item| Some((i64_field(item, &["id"])?, zalo_picture(&text_field(item, &["avatar"])?))))
        .filter(|(_, picture)| !picture.is_empty())
        .collect();
    let mut seen = HashSet::new();
    let mut members: Vec<GroupMember> = list("admins")
        .iter()
        .chain(list("currentMems"))
        .filter_map(|item| {
            let id = i64_field(item, &["id"]).filter(|id| *id > 0 && seen.insert(*id))?;
            let name = ["dName", "displayName", "zaloName"]
                .iter()
                .find_map(|key| text_field(item, &[key]))
                .map(|name| shown_name(&name))
                .unwrap_or_else(|| UNKNOWN_CONTACT.to_string());
            let role = if id == owner {
                "Owner"
            } else if admins.contains(&id) {
                "Admin"
            } else {
                ""
            };
            Some(GroupMember { id, name, role })
        })
        .collect();
    if members.is_empty() {
        return None;
    }
    let received = members.len();
    let total = int_field(group, &["totalMembers"]).unwrap_or(0).max(received);
    // Zalo sends some group sub-objects as a JSON string.
    let setting = match group.get("setting") {
        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or(Value::Null),
        Some(value) => value.clone(),
        None => Value::Null,
    };
    let hidden = i64_field(&setting, &["lockViewMember"]) == Some(1)
        && self_uid != owner
        && !admins.contains(&self_uid);
    if hidden {
        members.retain(|member| !member.role.is_empty() || member.id == self_uid);
    }
    members.sort_by_key(|member| match member.role {
        "Owner" => 0,
        "Admin" => 1,
        _ => 2,
    });
    Some(GroupMembers {
        members,
        pictures,
        received,
        total,
        hidden,
    })
}

pub fn parse_chat_messages(
    value: &Value,
    self_uid: i64,
    group_ids: &HashSet<i64>,
    crypt_key: &[u8],
) -> Vec<ChatMessage> {
    let mut items = Vec::new();
    collect_chat_items(value, &mut items);
    items
        .into_iter()
        .filter_map(|item| parse_chat_item(item, self_uid, group_ids, crypt_key))
        .collect()
}

/// The recalls and deletions among the same items that `parse_chat_messages` reads.
pub fn parse_recalls(value: &Value, self_uid: i64, group_ids: &HashSet<i64>) -> Vec<Recall> {
    let mut items = Vec::new();
    collect_chat_items(value, &mut items);
    items.into_iter().flat_map(|item| parse_item_recalls(item, self_uid, group_ids)).collect()
}

/// The same for the reactions.
pub fn parse_reactions(value: &Value, self_uid: i64, group_ids: &HashSet<i64>) -> Vec<Reaction> {
    let mut items = Vec::new();
    collect_chat_items(value, &mut items);
    items.into_iter().flat_map(|item| parse_item_reactions(item, self_uid, group_ids)).collect()
}

fn parse_item_reactions(item: &Value, self_uid: i64, group_ids: &HashSet<i64>) -> Vec<Reaction> {
    let read = || {
        let inner = item.pointer("/text/data").unwrap_or(item);
        let attach = json_object(inner.get("attach").or_else(|| item.get("attach"))?)?;
        let params = json_object(attach.get("params")?)?;
        let about = params.get("rMsg")?.as_array()?;
        let notice = read_chat_item(item, self_uid, group_ids, &[]).filter(|notice| notice.sender_id > 0)?;
        let on = map_i64(&params, &["rType"]) != Some(-1);
        let emoji = match map_text(&params, &["rIcon"]) {
            Some(icon) => reaction_emoji(&icon)?,
            None if on => return None,
            None => String::new(),
        };
        let reaction = |target: &Value| {
            Some(Reaction {
                thread_id: notice.thread_id,
                message_id: i64_field(target, &["gMsgID"]).filter(|id| *id > 0)?,
                uid: notice.sender_id,
                emoji: emoji.clone(),
                on,
                ts_ms: notice.ts_ms,
            })
        };
        Some(about.iter().filter_map(reaction).collect())
    };
    read().unwrap_or_default()
}

/// What is shown for a reaction. The sender chose it, so anything that is not an emoji is left out.
fn reaction_emoji(icon: &str) -> Option<String> {
    const VARIATION: char = '\u{fe0f}'; // some apps leave it out
    let icon = icon.trim();
    let known = REACTIONS.iter().find(|(emoji, code, _)| {
        icon == *code || icon.trim_end_matches(VARIATION) == emoji.trim_end_matches(VARIATION)
    });
    if let Some((emoji, ..)) = known {
        return Some(emoji.to_string());
    }
    if icon == ":-o" {
        return Some("😮".to_string()); // from the iOS app
    }
    let is_part = |c: char| {
        matches!(c, '0'..='9' | '#' | '*' | '©' | '®' | '\u{200d}') || c >= '\u{203c}' && !c.is_alphanumeric()
    };
    (!icon.is_ascii() && icon.chars().count() <= 16 && icon.chars().all(is_part)).then(|| icon.to_string())
}

fn parse_item_recalls(item: &Value, self_uid: i64, group_ids: &HashSet<i64>) -> Vec<Recall> {
    let Some(notice) = read_chat_item(item, self_uid, group_ids, &[]).filter(is_recall_notice) else {
        return Vec::new();
    };
    let inner = item.pointer("/text/data").unwrap_or(item);
    let sender = i64_field(inner, SENDER_KEYS).or_else(|| i64_field(item, SENDER_KEYS)).unwrap_or(0);
    let about = ["attach", "content", "msg"]
        .into_iter()
        .filter_map(|key| json_object(inner.get(key).or_else(|| item.get(key))?))
        .find(|object| !object.is_empty())
        .unwrap_or_default();
    let number = |object: &Map<String, Value>, key| map_i64(object, &[key]).unwrap_or(0);
    if notice.kind == RECALLED {
        let recall = Recall {
            thread_id: notice.thread_id,
            id: number(&about, "globalMsgId"),
            cli_id: number(&about, "cliMsgId"),
            is_self: notice.is_self,
            gone: number(&about, "deleteMsg") == 1,
        };
        // Only the author can recall a message.
        let is_author = sender > 0 && number(&about, "srcId") == sender;
        return Some(recall).filter(|recall| is_author && (recall.id > 0 || recall.cli_id > 0)).into_iter().collect();
    }
    let for_everyone = number(&about, "type") == 1; // 0 is "only me"
    let contents = about.get("contents").and_then(Value::as_array);
    contents
        .into_iter()
        .flatten()
        .filter_map(|content| {
            let content = content.as_object()?;
            let is_group = match number(content, "type") {
                1 => false,
                3 => true,
                _ => {
                    // A whole conversation (2 and 4) stays: Zalo could not give it back.
                    static LOGGED: std::sync::Once = std::sync::Once::new();
                    let keys = |object: &Map<String, Value>| object.keys().cloned().collect::<Vec<_>>().join(",");
                    LOGGED.call_once(|| {
                        log::info!("Kept a conversation deleted in Zalo: attach{{{}}}, content{{{}}}", keys(&about), keys(content));
                    });
                    return None;
                }
            };
            let (author, to) = (number(content, "uidFrom"), number(content, "uidTo"));
            let recall = Recall {
                thread_id: if is_group || author == self_uid { to } else { author },
                id: number(content, "globalDelMsgId"),
                cli_id: number(content, "clientDelMsgId"),
                is_self: author == self_uid,
                gone: true,
            };
            // Someone else can only delete for everyone and here: their own message, or any as a group's admin.
            let allowed = notice.is_self
                || for_everyone && recall.thread_id == notice.thread_id && (is_group || author == sender);
            (allowed && (recall.id > 0 || recall.cli_id > 0)).then_some(recall)
        })
        .collect()
}

fn is_recall_notice(message: &ChatMessage) -> bool {
    matches!(message.kind.as_str(), RECALLED | DELETED)
}

/// Zalo's number for the kind of a message that the user can recall or reply to.
fn message_type(message: &ChatMessage) -> Option<u16> {
    if message.id <= 0 || message.cli_id <= 0 {
        return None;
    }
    match message.kind.as_str() {
        "webchat" => Some(1),
        "chat.voice" => Some(31),
        "chat.photo" => Some(32),
        "chat.sticker" => Some(36),
        "chat.video" | "chat.video.msg" => Some(44),
        "chat.file" | "share.file" => Some(46),
        _ => None,
    }
}

pub fn can_recall(message: &ChatMessage) -> bool {
    message.is_self && message_type(message).is_some()
}

pub fn can_reply(message: &ChatMessage) -> bool {
    quote_property(message, 0).is_some()
}

/// The account ID of who wrote `message`.
fn author(message: &ChatMessage, self_uid: i64) -> Option<i64> {
    match message {
        _ if message.is_self => Some(self_uid),
        _ if message.is_group => Some(message.sender_id).filter(|id| *id > 0),
        _ => Some(message.thread_id),
    }
}

/// The property of a text that makes it a reply to `message`. As in the APK, except that attachments
/// go without their details: the recipient's app then names the kind, or finds the original itself.
pub fn quote_property(message: &ChatMessage, self_uid: i64) -> Option<Vec<u8>> {
    let kind = message_type(message)?;
    let author = author(message, self_uid)?;
    let text = if kind == 1 { message.text.as_bytes() } else { &[] };
    let mut property = vec![2];
    property.extend(u32::try_from(author).ok()?.to_le_bytes());
    property.extend(message.cli_id.to_le_bytes());
    property.extend(message.id.to_le_bytes());
    property.extend(message.ts_ms.to_le_bytes());
    property.extend(kind.to_le_bytes());
    property.extend(u16::try_from(text.len()).ok()?.to_le_bytes());
    property.extend(text);
    property.extend([0; 2 + 8]); // no attachment details, and no time to live
    Some(property)
}

/// What a reply to `message` shows of it.
pub fn quote_of(message: &ChatMessage) -> Option<Quote> {
    Some(Quote {
        id: message.id,
        cli_id: message.cli_id,
        is_self: message.is_self,
        sender_name: message.sender_name.trim().to_string(),
        text: quoted_text(message_type(message)?.into(), &message.text),
    })
}

fn parse_quote(quote: &Value, self_uid: i64) -> Option<Quote> {
    let quote = json_object(quote)?;
    Some(Quote {
        id: map_i64(&quote, &["globalMsgId"]).unwrap_or(0),
        cli_id: map_i64(&quote, &["cliMsgId"]).unwrap_or(0),
        is_self: map_i64(&quote, &["ownerId"]) == Some(self_uid),
        sender_name: shown_name(&map_text(&quote, &["fromD"]).unwrap_or_default()),
        text: quoted_text(
            map_i64(&quote, &["cliMsgType"]).unwrap_or(1),
            &map_text(&quote, &["msg"]).unwrap_or_default(),
        ),
    })
}

/// A short part of a quoted text, or the name of its kind by Zalo's number.
fn quoted_text(kind: i64, text: &str) -> String {
    const MAX_CHARS: usize = 100;
    let label = match kind {
        31 => "[Voice message]",
        32 => "[Photo]",
        36 => "[Sticker]",
        38 => "[Link]",
        43 => "[Location]",
        44 => "[Video]",
        46 => "[File]",
        _ if !text.trim().is_empty() => "",
        1 | 41 => "[Message]",
        _ => "[Attachment]",
    };
    if !label.is_empty() {
        return label.to_string();
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// The socket body that recalls one of the user's own messages; the answer is for `recall_confirmed`.
pub fn outgoing_recall(message: &ChatMessage, self_uid: i64) -> Option<OutgoingBody> {
    if !can_recall(message) {
        return None;
    }
    let mut body = u32::try_from(message.thread_id).ok()?.to_le_bytes().to_vec();
    body.extend(message.cli_id.to_le_bytes());
    body.extend(message.id.to_le_bytes());
    body.extend(u32::from(message_type(message)?).to_le_bytes());
    body.extend(u32::try_from(self_uid).ok()?.to_le_bytes());
    Some(OutgoingBody { cmd: if message.is_group { 204 } else { 114 }, sub_cmd: 2, body })
}

/// The socket body that puts one of `REACTIONS` on a message or takes it back. Without the APK's `source`
/// and `insight`: they only track usage, and its own body for taking back has neither.
pub fn outgoing_reaction(message: &ChatMessage, self_uid: i64, emoji: &str, on: bool) -> Option<OutgoingBody> {
    let (_, code, number) = REACTIONS.iter().find(|(shown, ..)| *shown == emoji)?;
    let params = json!({
        "rType": if on { *number } else { -1 },
        "rIcon": code,
        "msgSender": author(message, self_uid)?.to_string(),
        "rMsg": [{"cMsgID": message.cli_id, "gMsgID": message.id, "msgType": message_type(message)?}],
    })
    .to_string();
    let mut body = vec![55, 0, 0]; // message type as u16, then a byte and six u16 that are always 0
    body.extend([0; 6 * 2]);
    body.extend(u16::try_from(params.len()).ok()?.to_le_bytes());
    body.extend(params.as_bytes());
    Some(OutgoingBody { cmd: if message.is_group { 1785 } else { 1780 }, sub_cmd: 0, body })
}

/// `true` only if Zalo clearly says that it recalled the message, and an error if it refused.
pub fn recall_confirmed(answer: &Frame, cmd: u16) -> Result<bool, String> {
    if answer.cmd != cmd {
        return Ok(false);
    }
    match answer_code(answer) {
        0 => Ok(i64_field(&answer.body, &["error_code"]) == Some(0)),
        -105 => Err("Not recalled: Zalo says that the other person's app does not support it.".to_string()),
        code => Err(format!("Zalo refused to recall this message (error {code}), so the others can still see it. It may be too old.")),
    }
}

/// The socket body for a text message, with the `quote_property` of what it replies to. One-to-one
/// text is encrypted with the session's `CrypKey`; the quote is not, as in the APK.
pub fn outgoing_text(
    text: &str,
    is_group: bool,
    quote: Option<&[u8]>,
    crypt_key: &[u8],
) -> Result<OutgoingBody, String> {
    if is_group && quote.is_none() {
        return Ok(OutgoingBody { cmd: 201, sub_cmd: 1, body: text.as_bytes().to_vec() });
    }
    let encrypted = !is_group && crypt_key.len() == 16;
    let sub_cmd = if encrypted { 41 } else { 1 };
    let mut body = vec![sub_cmd, 0, quote.is_some().into()]; // sub-command as u16, number of properties
    body.extend(quote.unwrap_or_default());
    if encrypted {
        let iv: [u8; 16] = rand::random();
        let cipher = cbc::Encryptor::<Aes128>::new_from_slices(crypt_key, &iv)
            .map_err(|_| "Invalid AES-128 chat key".to_string())?
            .encrypt_padded_vec_mut::<Pkcs7>(text.as_bytes());
        let len = u16::try_from(cipher.len()).map_err(|_| "The message is too long. Shorten it, then send it again.".to_string())?;
        body.push(1);
        body.extend(iv);
        body.extend(len.to_le_bytes());
        body.extend(cipher);
    } else {
        body.extend(text.as_bytes());
    }
    Ok(OutgoingBody { cmd: if is_group { 207 } else { 113 }, sub_cmd, body })
}

/// A sticker the user can send. Pack 0 is the built-in one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sticker {
    pub id: i32,
    pub pack: i32,
    pub kind: u8,
}

impl Sticker {
    pub fn picture_url(&self) -> String {
        picture_url("chat.sticker", &json!({"id": self.id, "catId": self.pack}))
    }
}

/// The socket body for a sticker. Unlike text, it is not encrypted with the session's `CrypKey`.
pub fn outgoing_sticker(sticker: &Sticker, is_group: bool) -> OutgoingBody {
    let mut body = if is_group { Vec::new() } else { vec![36, 0, 0] }; // as in `outgoing_text`
    body.extend(sticker.id.to_le_bytes());
    body.extend(sticker.pack.to_le_bytes());
    body.push(sticker.kind);
    body.extend([0; 4]); // the length of Zalo's usage tracking, which zrust does not send
    OutgoingBody { cmd: if is_group { 201 } else { 113 }, sub_cmd: 36, body }
}

/// The built-in pack is part of the official app, so Zalo is not asked for it.
pub fn built_in_stickers() -> Vec<Sticker> {
    (1..=30).map(|id| Sticker { id, pack: 0, kind: 2 }).collect()
}

/// Asks for the user's packs; the answer is for `parse_sticker_packs`.
pub fn sticker_packs_request() -> OutgoingBody {
    let mut body = vec![1];
    body.extend((ZALO_APP_VERSION as i32).to_le_bytes());
    OutgoingBody { cmd: 1411, sub_cmd: 0, body }
}

/// Asks for one pack's stickers; the answer is for `parse_stickers`.
pub fn stickers_request(pack: i32) -> OutgoingBody {
    // 12 is the APK's reason for only reading a pack. A position other than -1 may add the pack to the account.
    let body = [pack, 12, -1].into_iter().flat_map(i32::to_le_bytes).collect();
    OutgoingBody { cmd: 172, sub_cmd: 4, body }
}

/// Asks for one pack's details; the answer is for `parse_sticker_pack_name`.
pub fn sticker_pack_request(pack: i32) -> OutgoingBody {
    OutgoingBody { cmd: 175, sub_cmd: 0, body: pack.to_le_bytes().to_vec() }
}

fn answer_code(answer: &Frame) -> i64 {
    match answer.code {
        0 => i64_field(&answer.body, &["error_code"]).unwrap_or(0),
        code => code as i64,
    }
}

fn answer_data<'a>(name: &str, answer: &'a Frame) -> Result<&'a Value, String> {
    match answer_code(answer) {
        0 => Ok(answer.body.get("data").unwrap_or(&answer.body)),
        code => Err(bad_answer(name, format!("Zalo error {code}"))),
    }
}

/// The IDs of the user's packs, in their order.
pub fn parse_sticker_packs(answer: &Frame) -> Result<Vec<i32>, String> {
    // Zalo has no list for this account yet. The APK then uploads its own; zrust changes nothing there.
    if answer_code(answer) == 252 {
        return Ok(vec![0]);
    }
    let name = "sticker packs";
    let ids = answer_data(name, answer)?["stickerCates"]
        .as_array()
        .ok_or_else(|| bad_answer(name, "no list"))?;
    let mut packs = Vec::new();
    for id in ids.iter().filter_map(value_to_i64).filter_map(|id| i32::try_from(id).ok()) {
        if id >= 0 && !packs.contains(&id) {
            packs.push(id);
        }
    }
    Ok(packs)
}

pub fn parse_stickers(answer: &Frame, pack: i32) -> Result<Vec<Sticker>, String> {
    let name = "stickers";
    let list = answer_data(name, answer)?["list"]
        .as_array()
        .ok_or_else(|| bad_answer(name, "no list"))?;
    Ok(list
        .iter()
        .filter_map(|item| {
            Some(Sticker {
                id: i64_field(item, &["id"])?.try_into().ok().filter(|id| *id > 0)?,
                pack: i64_field(item, &["cateId"]).map_or(Some(pack), |id| id.try_into().ok())?,
                kind: i64_field(item, &["type"])?.try_into().ok()?,
            })
        })
        .collect())
}

pub fn parse_sticker_pack_name(answer: &Frame) -> Result<String, String> {
    let name = "sticker pack";
    answer_data(name, answer)?["cate"]["name"]
        .as_str()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .ok_or_else(|| bad_answer(name, "no name"))
}

/// Asks for the muted conversations; the answer is for `parse_mutes`.
pub fn mutes_request() -> OutgoingBody {
    let mut body = vec![1];
    body.extend((ZALO_APP_VERSION as i32).to_le_bytes());
    body.extend(1u16.to_le_bytes()); // the APK's regular check; its settings screen sends 2
    OutgoingBody { cmd: 620, sub_cmd: 0, body }
}

/// When the mute of each conversation ends, in milliseconds. A conversation is `is_group` and its ID.
pub fn parse_mutes(answer: &Frame) -> Result<HashMap<(bool, i64), i64>, String> {
    let name = "muted conversations";
    let data = answer_data(name, answer)?;
    let lists = [(true, data["group"].as_array()), (false, data["chat"].as_array())];
    if lists.iter().all(|(_, list)| list.is_none()) {
        return Err(bad_answer(name, "no list"));
    }
    let mut mutes = HashMap::new();
    for (is_group, list) in lists {
        for item in list.into_iter().flatten() {
            let Some(id) = i64_field(item, &["id"]) else { continue };
            let seconds = |key| i64_field(item, &[key]).unwrap_or(0);
            let until = match seconds("duration") {
                ..0 => i64::MAX, // until the user ends it
                duration => seconds("start_time").saturating_add(duration).saturating_mul(1000),
            };
            mutes.insert((is_group, id), until);
        }
    }
    Ok(mutes)
}

/// Reads what the user read on another device. `None` if the shape is not the APK's.
pub fn parse_reads(frame: &Frame) -> Option<Vec<ReadUpTo>> {
    let body = &frame.body;
    if frame.cmd == 109 {
        let lists = [(false, body["userIds"].as_array()), (true, body["groupIds"].as_array())];
        if lists.iter().all(|(_, list)| list.is_none()) {
            return None;
        }
        let ids = lists.into_iter().flat_map(|(is_group, list)| {
            list.into_iter().flatten().filter_map(value_to_i64).map(move |id| (is_group, id))
        });
        return Some(ids.map(|(is_group, thread_id)| ReadUpTo { thread_id, is_group, id: None }).collect());
    }
    let seens = body["seens"].as_array()?;
    let is_group = match value_to_i64(&body["type"])? {
        1 => false,
        2 => true,
        3 => return Some(Vec::new()), // tabs of the official app's list, which zrust does not have
        _ => return None,
    };
    let read = |seen| {
        let id = |key| i64_field(seen, &[key]).filter(|id| *id > 0);
        Some(ReadUpTo { thread_id: id("id")?, is_group, id: Some(id("msgId")?) })
    };
    Some(seens.iter().filter_map(read).collect())
}

/// Reads the messages in a pushed frame. A lone message can leave its sender, recipient and ID to the
/// frame header.
pub fn parse_pushed(frame: &Frame, is_group: bool, self_uid: i64, crypt_key: &[u8]) -> Pushed {
    let mut items = Vec::new();
    collect_chat_items(&frame.body, &mut items);
    if items.is_empty() && ["msg", "content"].iter().any(|key| frame.body[*key].is_string()) {
        items.push(&frame.body);
    }
    let is_lone = items.len() == 1;
    let items: Vec<Value> = items
        .into_iter()
        .map(|item| {
            let mut item = item.clone();
            if is_group {
                item["isGroup"] = 1.into();
            }
            if is_lone {
                let header: [(&[&str], i64); 4] = [
                    (SENDER_KEYS, frame.from),
                    (&["to", "idTo", "des", "di"], frame.to),
                    (MESSAGE_ID_KEYS, frame.id),
                    (&["ts"], unix_ms() as i64),
                ];
                for (keys, value) in header {
                    let inner = item.pointer("/text/data").unwrap_or(&Value::Null);
                    let missing =
                        keys.iter().all(|key| item.get(*key).is_none() && inner.get(*key).is_none());
                    if missing && value > 0 {
                        item[keys[0]] = value.into();
                    }
                }
            }
            item
        })
        .collect();
    let no_groups = HashSet::new();
    Pushed {
        messages: items
            .iter()
            .filter_map(|item| parse_chat_item(item, self_uid, &no_groups, crypt_key))
            .collect(),
        recalls: items.iter().flat_map(|item| parse_item_recalls(item, self_uid, &no_groups)).collect(),
        reactions: items.iter().flat_map(|item| parse_item_reactions(item, self_uid, &no_groups)).collect(),
        newest_id: items.iter().filter_map(chat_item_id).max().unwrap_or(0),
        count: items.len(),
    }
}

/// Reads one page of older messages: `mfetch` for a group, `femc` for My Cloud.
pub fn parse_older_page(
    data: &Value,
    thread_id: i64,
    is_group: bool,
    self_uid: i64,
    crypt_key: &[u8],
) -> Result<OlderPage, String> {
    let empty = data.is_null() || data.as_object().is_some_and(Map::is_empty);
    let (page, key) = if is_group {
        let groups = data.get("groupMessages").and_then(Value::as_array);
        if groups.is_none() && !empty {
            return Err("Zalo returned older messages in an unexpected shape.".to_string());
        }
        let page = groups.into_iter().flatten().find(|group| {
            group.get("gid").and_then(value_to_i64) == Some(thread_id)
        });
        (page, "messages")
    } else {
        (Some(data), "msg")
    };
    let items: &[Value] = page
        .and_then(|page| page.get(key))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let group_ids: HashSet<i64> = is_group.then_some(thread_id).into_iter().collect();
    let messages = items
        .iter()
        .filter_map(|item| parse_chat_item(item, self_uid, &group_ids, crypt_key))
        .map(|message| ChatMessage {
            // Items inside a group's own list do not always repeat the group ID.
            thread_id: if is_group { thread_id } else { message.thread_id },
            is_group,
            ..message
        })
        .filter(|message| message.thread_id == thread_id)
        .collect();
    let recalls = items
        .iter()
        .flat_map(|item| parse_item_recalls(item, self_uid, &group_ids))
        .map(|recall| Recall { thread_id: if is_group { thread_id } else { recall.thread_id }, ..recall })
        .collect();
    let reactions = items
        .iter()
        .flat_map(|item| parse_item_reactions(item, self_uid, &group_ids))
        .map(|reaction| Reaction { thread_id: if is_group { thread_id } else { reaction.thread_id }, ..reaction })
        .collect();
    Ok(OlderPage {
        messages,
        recalls,
        reactions,
        oldest_id: items.iter().filter_map(chat_item_id).filter(|id| *id > 0).min(),
        has_more: page
            .and_then(|page| page.get("hasMore"))
            .is_none_or(|flag| flag.as_bool().unwrap_or_else(|| value_to_i64(flag) == Some(1))),
    })
}

fn chat_item_id(item: &Value) -> Option<i64> {
    let inner = item.get("text").and_then(|text| text.get("data"));
    [inner, Some(item)]
        .into_iter()
        .flatten()
        .find_map(|item| map_i64(item.as_object()?, MESSAGE_ID_KEYS))
}

fn collect_chat_items<'a>(value: &'a Value, output: &mut Vec<&'a Value>) {
    match value {
        Value::Array(items) => {
            for item in items {
                collect_chat_items(item, output);
            }
        }
        Value::Object(object) => {
            let looks_like_message = object.contains_key("text")
                || object.contains_key("fromU")
                || object.contains_key("uidFrom")
                || object.contains_key("fromD")
                || object.contains_key("dName")
                || object.contains_key("cliMsgId")
                || object.contains_key("cmi")
                || object.contains_key("gmi");
            if looks_like_message {
                output.push(value);
                return;
            }
            for key in ["msg", "msgs", "lastMsgs", "lastSeenMsgs", "data"] {
                if let Some(child) = object.get(key) {
                    collect_chat_items(child, output);
                }
            }
        }
        _ => {}
    }
}

/// `None` for what is not a message of its own, such as a recall or a reaction.
fn parse_chat_item(
    item: &Value,
    self_uid: i64,
    group_ids: &HashSet<i64>,
    crypt_key: &[u8],
) -> Option<ChatMessage> {
    read_chat_item(item, self_uid, group_ids, crypt_key)
        .filter(|message| !is_recall_notice(message) && !message.kind.to_ascii_lowercase().contains("reaction"))
}

fn read_chat_item(
    item: &Value,
    self_uid: i64,
    group_ids: &HashSet<i64>,
    crypt_key: &[u8],
) -> Option<ChatMessage> {
    let item_object = item.as_object()?;
    let (inner, wrapper_kind) = match item_object.get("text").and_then(Value::as_object) {
        Some(text_object) => {
            let inner = text_object
                .get("data")
                .and_then(Value::as_object)
                .unwrap_or(item_object);
            let kind = text_object
                .get("type")
                .and_then(Value::as_str)
                .map(str::to_string);
            (inner, kind)
        }
        None => (item_object, None),
    };
    let kind = wrapper_kind
        .or_else(|| map_text(inner, &["msgType"]))
        .or_else(|| map_text(item_object, &["msgType"]))
        .unwrap_or_else(|| "webchat".to_string());
    let kind_lower = kind.to_ascii_lowercase();
    if kind_lower.contains("typing")
        || kind_lower.contains("delivered")
        || kind_lower.contains("seen")
    {
        return None;
    }
    let from_uid = map_i64(inner, SENDER_KEYS)
        .or_else(|| map_i64(item_object, SENDER_KEYS))
        .unwrap_or(0);
    let mut to_id = map_i64(inner, &["to", "idTo", "des", "gId", "groupId", "di"])
        .or_else(|| map_i64(item_object, &["to", "idTo", "des", "gId", "groupId", "di"]))
        .unwrap_or(0);
    if to_id == 0 && from_uid > 0 && from_uid != self_uid {
        to_id = self_uid;
    }
    let mut ts_ms = map_i64(inner, &["ts"])
        .or_else(|| map_i64(item_object, &["ts"]))
        .unwrap_or(0);
    if ts_ms > 0 && ts_ms < 1_000_000_000_000 {
        ts_ms *= 1000;
    }
    let id = map_i64(inner, MESSAGE_ID_KEYS)
        .or_else(|| map_i64(item_object, MESSAGE_ID_KEYS))
        .unwrap_or(0);
    let cli_id = map_i64(inner, &["cliMsgId", "cmi"])
        .or_else(|| map_i64(item_object, &["cliMsgId", "cmi"]))
        .unwrap_or(0);
    let mcrypt = map_i64(inner, &["mcrypt"])
        .or_else(|| map_i64(item_object, &["mcrypt"]))
        .unwrap_or(0);
    let raw_text = map_text(inner, &["msg", "content"])
        .or_else(|| map_text(item_object, &["msg", "content"]))
        .unwrap_or_default();
    let iv = map_text(inner, &["iv"]).or_else(|| map_text(item_object, &["iv"]));
    let text = decrypt_chat_text(&raw_text, iv.as_deref(), mcrypt, crypt_key);
    // Photos keep their addresses in `attach`; stickers can be in the message content instead.
    let content = Value::from(text.as_str());
    let attachments = || {
        ["attach", "content", "msg"]
            .into_iter()
            .filter_map(|key| inner.get(key).or_else(|| item_object.get(key)))
            .chain([&content])
    };
    let picture = attachments()
        .map(|attachment| picture_url(&kind, attachment))
        .find(|url| !url.is_empty())
        .unwrap_or_default();
    let file = attachments().find_map(|attachment| attached_file(&kind, attachment));
    let quote = inner.get("quote").or_else(|| item_object.get("quote"));
    let footer = inner.get("footerv2").or_else(|| item_object.get("footerv2"));
    let card = Card {
        parts: attachments().map(|content| card_parts(&kind, content)).find(|parts| !parts.is_empty()).unwrap_or_default(),
        buttons: footer.map(card_buttons).unwrap_or_default(),
    };
    let sender_name = map_text(inner, &["fromD", "dName"])
        .or_else(|| map_text(item_object, &["fromD", "dName"]))
        .unwrap_or_default();
    let is_self = from_uid > 0 && from_uid == self_uid;
    let call = attachments().find_map(|content| call_label(&kind, content, is_self));
    let is_group = group_ids.contains(&to_id)
        || value_to_i64(inner.get("isGroup").unwrap_or(&Value::Null)).unwrap_or(0) == 1
        || item_object
            .get("isGroup")
            .and_then(value_to_i64)
            .unwrap_or(0)
            == 1
        || kind_lower.starts_with("group.");
    let thread_id = if is_group {
        to_id
    } else if is_self {
        if to_id > 0 { to_id } else { from_uid }
    } else {
        from_uid
    };
    if thread_id <= 0 || (id <= 0 && cli_id <= 0 && ts_ms <= 0) {
        return None;
    }
    Some(ChatMessage {
        id,
        cli_id,
        thread_id,
        is_group,
        is_self,
        ts_ms,
        sender_name: shown_name(&sender_name),
        text: call.map_or(text, str::to_string),
        kind,
        picture,
        file,
        sender_id: from_uid,
        quote: quote.and_then(|quote| parse_quote(quote, self_uid)),
        card,
    })
}

/// The text for what Zalo leaves in the conversation after a call, or `None` for any other message.
fn call_label(kind: &str, content: &Value, is_self: bool) -> Option<&'static str> {
    if !kind.eq_ignore_ascii_case("chat.recommended") {
        return None;
    }
    match json_object(content)?.get("action")?.as_str()? {
        "recommened.misscall" if is_self => Some("[Call not answered]"),
        "recommened.misscall" => Some("[Missed call]"),
        "recommened.calltime" => Some("[Call]"),
        "recommened.groupcall" => Some("[Group call]"),
        _ => None,
    }
}

/// The parts of a card in `content`, an object, a list or its JSON text. None for other kinds of message.
fn card_parts(kind: &str, content: &Value) -> Vec<CardItem> {
    let kind = kind.to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "chat.list.action" | "chat.webcontent" | "chat.webcontent.v2" | "chat.recommended" | "chat.link" | "link"
    ) {
        return Vec::new();
    }
    let parsed: Value = match content {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        other => other.clone(),
    };
    // The other things that are recommended are calls, and people with their phone numbers.
    if kind == "chat.recommended" && parsed["action"] != "recommened.link" {
        return Vec::new();
    }
    let items = parsed.as_array().map_or(std::slice::from_ref(&parsed), Vec::as_slice);
    items
        .iter()
        .filter_map(card_item)
        .map(|item| if item.title.is_empty() && item.text.is_empty() { CardItem { title: item.link.clone(), ..item } } else { item })
        .filter(|item| !item.title.is_empty() || !item.text.is_empty() || !item.picture.is_empty())
        .collect()
}

fn card_buttons(footer: &Value) -> Vec<CardItem> {
    let data = json_object(footer).and_then(|footer| footer.get("data").and_then(json_object)).unwrap_or_default();
    let buttons = data.get("footerList").and_then(Value::as_array);
    buttons.into_iter().flatten().filter_map(card_item).filter(|button| !button.title.is_empty()).collect()
}

fn card_item(item: &Value) -> Option<CardItem> {
    let item = item.as_object()?;
    let params = item.get("params").and_then(json_object).unwrap_or_default();
    let own = |key: &str| map_text(item, &[key]);
    let custom = |key: &str| params.get(key).and_then(card_text);
    let action = own("action").or_else(|| own("actionType")).unwrap_or_default();
    let data = item.get("actionData").or_else(|| params.get("data")).unwrap_or(&Value::Null);
    let address = action.starts_with("action.open.").then(|| match json_object(data) {
        Some(data) => map_text(&data, &["url"]),
        None => value_to_string(data),
    });
    let links = [address.flatten(), own("href")];
    Some(CardItem {
        title: custom("customTitle").or_else(|| own("title")).or_else(|| own("buttonTitle")).unwrap_or_default().trim().to_string(),
        text: custom("customDesc")
            .or_else(|| custom("customMsg"))
            .or_else(|| own("description"))
            .unwrap_or_default()
            .trim()
            .to_string(),
        picture: zalo_picture(&own("thumb").unwrap_or_default()),
        link: links.iter().flatten().map(|link| first_link(link)).find(|link| !link.is_empty()).unwrap_or("").to_string(),
        reply: Some(data).filter(|_| action == "action.query.show").and_then(value_to_string).unwrap_or_default(),
    })
}

/// A text in several languages, with names to put in place of `%s` or `%1$s`.
fn card_text(value: &Value) -> Option<String> {
    let object = json_object(value)?;
    let texts = object.get("msg").and_then(json_object)?;
    // shortcut: Vietnamese if there is one, tell the core the language of the interface if people miss English.
    let mut text = map_text(&texts, &["vi"]).or_else(|| map_text(&texts, &["en"]))?;
    let names = object.get("highLightsV2").and_then(Value::as_array);
    for (i, name) in names.into_iter().flatten().enumerate() {
        let name = shown_name(name["dpn"].as_str().unwrap_or(""));
        text = text.replace(&format!("%{}$s", i + 1), &name).replacen("%s", &name, 1);
    }
    Some(text)
}

/// `value`, or the object in its JSON text.
fn json_object(value: &Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(object) => Some(object.clone()),
        Value::String(text) => serde_json::from_str(text).ok(),
        _ => None,
    }
}

/// The file or video described by `attachment`, an object or its JSON text.
fn attached_file(kind: &str, attachment: &Value) -> Option<AttachedFile> {
    const FOLDER: i64 = 2;
    let is_video = match kind.to_ascii_lowercase().as_str() {
        "chat.video" | "chat.video.msg" | "video" => true,
        "chat.file" | "share.file" | "file" => false,
        _ => return None,
    };
    let attachment = json_object(attachment)?;
    let params = attachment.get("params").and_then(json_object).unwrap_or_default();
    if map_i64(&params, &["fType"]) == Some(FOLDER) {
        return None;
    }
    let link = map_text(&attachment, &["href"])?;
    let link = link.trim();
    Some(AttachedFile {
        url: link.strip_prefix("http://").map_or(link.to_string(), |rest| format!("https://{rest}")),
        // The title of a video is not a file name.
        name: if is_video {
            "video.mp4".to_string()
        } else {
            clean_file_name(&map_text(&attachment, &["title"]).unwrap_or_default())
        },
        size: map_i64(&params, &["fileSize"]).and_then(|size| size.try_into().ok()).unwrap_or(0),
        md5: map_text(&params, &["checksum"])
            .filter(|md5| md5.len() == 32 && !is_video)
            .unwrap_or_default()
            .to_ascii_lowercase(),
        is_video,
    })
}

/// A name from another person, without folders and without characters that hide or reorder part of it.
fn clean_file_name(name: &str) -> String {
    const MAX_BYTES: usize = 200; // Android allows 255
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ").replace(is_invisible, "");
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() {
        return "file".to_string();
    }
    let dot = name.rfind('.').filter(|dot| name.len() - dot <= 20).unwrap_or(name.len());
    let (stem, extension) = name.split_at(dot);
    let end = stem.floor_char_boundary(MAX_BYTES - extension.len());
    format!("{}{extension}", &stem[..end])
}

/// Address of the photo or sticker described by `attachment`, an object or its JSON text.
pub fn picture_url(kind: &str, attachment: &Value) -> String {
    let is_sticker = matches!(kind, "chat.sticker" | "sticker");
    if !is_sticker && !matches!(kind, "chat.photo" | "photo") {
        return String::new();
    }
    let Some(attachment) = json_object(attachment) else {
        return String::new();
    };
    let params = attachment.get("params").and_then(json_object).unwrap_or_default();
    let links = || {
        [&attachment, &params].into_iter().flat_map(|object| {
            ["href", "normalUrl", "url", "thumb", "thumbUrl"]
                .into_iter()
                .filter_map(|key| map_text(object, &[key]))
        })
    };
    // Stickers can also arrive as a photo that links to a strip of animation frames.
    let linked_sticker = || {
        links().filter(|link| link.contains("/emoticon/")).find_map(|link| {
            let id = link.split_once("eid=")?.1.split('&').next()?;
            id.parse::<i64>().ok()
        })
    };
    let sticker = is_sticker
        .then(|| map_i64(&attachment, &["id", "stickerId", "eid"]))
        .flatten()
        .or_else(linked_sticker)
        .filter(|id| *id > 0);
    if let Some(id) = sticker {
        let category = map_i64(&attachment, &["catId", "cateId"]).unwrap_or(0);
        return if category == 0 && is_sticker && id <= 30 {
            format!("https://stc-chat.zdn.vn/images/stickers/default/thumb/{id}.png")
        } else {
            format!("https://zalo-api.zadn.vn/api/emoticon/sticker/webpc?eid={id}&size=130")
        };
    }
    links()
        .map(|link| {
            let link = link.trim().replacen("http://", "https://", 1);
            // Group photos come with a path that Zalo's server does not have.
            if link.contains("zpg") { link.replacen(".zdn.vn/jpg/", ".zdn.vn/", 1) } else { link }
        })
        .find(|link| reqwest::Url::parse(link).is_ok_and(|url| is_zalo_url(&url)))
        .unwrap_or_default()
}

/// The sender chooses the link, and loading it from elsewhere would show them this phone's address.
pub fn is_zalo_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|host| {
            [".zdn.vn", ".zadn.vn", ".dlfl.vn", ".zalo.me", ".zaloapp.com"]
                .iter()
                .any(|domain| host.ends_with(domain))
        })
}

/// A redirect on a Zalo server must not lead a request, or a session key, elsewhere.
pub fn redirects_to(allowed: fn(&reqwest::Url) -> bool) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() <= 10 && allowed(attempt.url()) {
            attempt.follow()
        } else {
            log::warn!("Did not follow a redirect to {}", attempt.url().host_str().unwrap_or("?"));
            attempt.stop()
        }
    })
}

fn decrypt_chat_text(raw: &str, iv: Option<&str>, mcrypt: i64, crypt_key: &[u8]) -> String {
    let trimmed = raw.trim();
    if mcrypt != 1 || crypt_key.len() != 16 || trimmed.is_empty() {
        return raw.to_string();
    }
    if let Some(iv) = iv {
        if let (Some(iv_bytes), Some(ciphertext)) =
            (decode_base64_or_hex(iv), decode_base64_or_hex(trimmed))
        {
            if iv_bytes.len() == 16 && ciphertext.len() % 16 == 0 {
                if let Ok(plain) = aes128_cbc_decrypt_iv(&ciphertext, crypt_key, &iv_bytes) {
                    if let Ok(text) = String::from_utf8(plain) {
                        return text;
                    }
                }
            }
        }
    }
    if let Some(bytes) = decode_base64_or_hex(trimmed) {
        if bytes.len() >= 19 && bytes[0] == 1 {
            let cipher_len = u16::from_le_bytes([bytes[17], bytes[18]]) as usize;
            if bytes.len() >= 19 + cipher_len && cipher_len % 16 == 0 {
                if let Ok(plain) =
                    aes128_cbc_decrypt_iv(&bytes[19..19 + cipher_len], crypt_key, &bytes[1..17])
                {
                    if let Ok(text) = String::from_utf8(plain) {
                        return text;
                    }
                }
            }
        }
    }
    raw.to_string()
}

fn aes128_cbc_decrypt_iv(ciphertext: &[u8], key: &[u8], iv: &[u8]) -> Result<Vec<u8>, String> {
    let decryptor = cbc::Decryptor::<Aes128>::new_from_slices(key, iv)
        .map_err(|_| "Invalid AES-128 chat key or IV".to_string())?;
    decryptor
        .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
        .map_err(|_| "Invalid AES-128 chat ciphertext".to_string())
}

pub fn build_chat_previews(
    messages: Vec<ChatMessage>,
    groups: &[GroupInfo],
    limit: usize,
) -> Vec<ChatPreview> {
    let groups: HashMap<i64, &GroupInfo> = groups.iter().map(|group| (group.id, group)).collect();
    let mut by_thread: HashMap<i64, Vec<ChatMessage>> = HashMap::new();
    for message in messages {
        by_thread.entry(message.thread_id).or_default().push(message);
    }
    let mut previews = Vec::new();
    for (thread_id, messages) in by_thread {
        let mut unique: HashMap<i64, ChatMessage> = HashMap::new();
        for message in messages {
            let key = if message.id > 0 {
                message.id
            } else if message.cli_id > 0 {
                message.cli_id
            } else {
                message.ts_ms
            };
            unique.entry(key).or_insert(message);
        }
        let mut messages: Vec<ChatMessage> = unique.into_values().collect();
        messages.sort_by_key(|message| (message.ts_ms, message.id, message.cli_id));
        let Some(last) = messages.last() else {
            continue;
        };
        let group = groups.get(&thread_id).filter(|_| last.is_group);
        let title = if last.is_group {
            group.map_or_else(|| UNNAMED_GROUP.to_string(), |group| group.name.clone())
        } else {
            messages
                .iter()
                .rev()
                .find(|message| !message.is_self && !message.sender_name.trim().is_empty())
                .map(|message| message.sender_name.trim().to_string())
                .unwrap_or_else(|| UNKNOWN_CONTACT.to_string())
        };
        previews.push(ChatPreview {
            title,
            avatar: group.map(|group| group.avatar.clone()).unwrap_or_default(),
            preview: chat_preview_text(last),
            last_ts_ms: last.ts_ms,
            thread_id,
            is_group: last.is_group,
            messages,
        });
    }
    previews.sort_by(|left, right| {
        right
            .last_ts_ms
            .cmp(&left.last_ts_ms)
            .then_with(|| left.title.cmp(&right.title))
    });
    previews.truncate(limit);
    previews
}

fn chat_preview_text(message: &ChatMessage) -> String {
    chat_message_text(message)
        .chars()
        .take(160)
        .collect::<String>()
        .replace('\n', " ")
}

/// Read again from the text for a message that was saved before zrust knew cards.
pub fn message_card(message: &ChatMessage) -> Card {
    let mut card = message.card.clone();
    if card.parts.is_empty() {
        card.parts = card_parts(&message.kind, &Value::from(message.text.as_str()));
    }
    card
}

pub fn chat_message_text(message: &ChatMessage) -> String {
    let card = message_card(message);
    if !card.parts.is_empty() {
        let lines = card.parts.iter().flat_map(|part| [part.title.as_str(), part.text.as_str()]);
        return lines.filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n");
    }
    let text = message.text.trim();
    // Saved by a version that did not know calls.
    if let Some(call) = call_label(&message.kind, &Value::from(text), message.is_self) {
        return call.to_string();
    }
    let kind = message.kind.to_ascii_lowercase();
    // Attachments can carry their metadata as a JSON string in the text field.
    if !text.is_empty() && (kind == "webchat" || !text.starts_with('{')) {
        return text.to_string();
    }
    match kind.as_str() {
        RECALLED => "Message recalled",
        _ if message.file.as_ref().is_some_and(|file| file.is_video) => "[Video]",
        _ if message.file.is_some() => "[File]",
        "webchat" => "[Message]",
        "chat.photo" | "photo" => "[Photo]",
        "chat.sticker" | "sticker" => "[Sticker]",
        "chat.voice" | "voice" => "[Voice message] Can't be played here yet",
        "chat.video" | "chat.video.msg" | "video" => "[Video] Can't be played here yet",
        "chat.file" | "share.file" | "file" => "[File] Can't be opened here yet",
        "chat.link" | "link" => "[Link]",
        "chat.location" | "location" => "[Location]",
        "" => "[Message]",
        _ => "[Attachment]",
    }
    .to_string()
}

/// The address a message links to, or empty.
pub fn message_link(message: &ChatMessage) -> String {
    if let Some(header) = message_card(message).parts.first().filter(|header| !header.link.is_empty()) {
        return header.link.clone();
    }
    let kind = message.kind.to_ascii_lowercase();
    if message.text.trim().starts_with('{') && (kind.contains("link") || kind.contains("recommend")) {
        let card: Value = serde_json::from_str(message.text.trim()).unwrap_or_default();
        return first_link(card["href"].as_str().unwrap_or("")).to_string();
    }
    first_link(&chat_message_text(message)).to_string()
}

/// First web address in a text, or empty.
// shortcut: only the first address of a message, show them all if people miss the others.
pub fn first_link(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    let Some(start) = ["https://", "http://"].iter().filter_map(|scheme| lower.find(scheme)).min() else {
        return "";
    };
    let link = &text[start..];
    // An invisible character could make the shown address differ from the copied one.
    let end = link
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"') || is_invisible(c))
        .unwrap_or(link.len());
    let link = link[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
    let link = if link.contains('(') { link } else { link.trim_end_matches(')') };
    if link.ends_with("//") { "" } else { link }
}

/// Control, invisible and direction-changing characters.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}')
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
}

fn map_i64(object: &Map<String, Value>, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .find_map(|key| object.get(*key))
        .and_then(value_to_i64)
}

fn map_text(object: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| object.get(*key))
        .and_then(value_to_string)
        .filter(|text| !text.is_empty())
}

pub fn i64_field(value: &Value, keys: &[&str]) -> Option<i64> {
    let object = value.as_object()?;
    map_i64(object, keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_on_another_device_are_read() {
        let read = |cmd, body| {
            parse_reads(&Frame {
                cmd,
                sub_cmd: 0,
                seq: 0,
                code: 0,
                is_answer: false,
                is_receipt: false,
                from: 0,
                to: 0,
                id: 0,
                body,
            })
        };
        let up_to = |thread_id, is_group, id| ReadUpTo { thread_id, is_group, id };
        let seens = json!([{"id": 7, "msgId": 70}, {"id": "8", "msgId": "80"}, {"id": 9}, {"msgId": 90}, "x"]);
        for (kind, is_group) in [(1, false), (2, true)] {
            assert_eq!(
                read(135, json!({"type": kind, "seens": seens, "evict": 0})),
                Some(vec![up_to(7, is_group, Some(70)), up_to(8, is_group, Some(80))])
            );
        }
        assert_eq!(read(135, json!({"type": 3, "seens": [{"sct": 1, "id": 7, "msgId": 70}]})), Some(vec![]));
        assert_eq!(
            read(109, json!({"userIds": ["7"], "groupIds": [8]})),
            Some(vec![up_to(7, false, None), up_to(8, true, None)])
        );
        assert_eq!(read(109, json!({"groupIds": []})), Some(vec![]));
        for unknown in [json!({"type": 4, "seens": seens}), json!({"seens": seens}), json!({"type": 1}), Value::Null] {
            assert_eq!(read(135, unknown.clone()), None);
            assert_eq!(read(109, unknown), None);
        }
    }

    #[test]
    fn outgoing_text_can_be_read_back() {
        let key = b"0123456789abcdef";
        let single = outgoing_text("Xin chào 👋", false, None, key).unwrap();
        assert_eq!((single.cmd, single.sub_cmd, &single.body[..4]), (113, 41, &[41, 0, 0, 1][..]));
        let wire = base64::engine::general_purpose::STANDARD.encode(&single.body[3..]);
        assert_eq!(decrypt_chat_text(&wire, None, 1, key), "Xin chào 👋");
        assert!(outgoing_text(&"a".repeat(70_000), false, None, key).is_err());

        let group = outgoing_text("hi", true, None, key).unwrap();
        assert_eq!((group.cmd, group.sub_cmd, group.body), (201, 1, b"hi".to_vec()));
    }

    #[test]
    fn sticker_bodies_match_the_apk() {
        let sticker = Sticker { id: 0x0102_0304, pack: 10_425, kind: 7 };
        let fields = [4, 3, 2, 1, 0xB9, 0x28, 0, 0, 7, 0, 0, 0, 0];
        let single = outgoing_sticker(&sticker, false);
        assert_eq!((single.cmd, single.sub_cmd), (113, 36));
        assert_eq!(single.body, [&[36, 0, 0][..], &fields].concat());
        let group = outgoing_sticker(&sticker, true);
        assert_eq!((group.cmd, group.sub_cmd, group.body), (201, 36, fields.to_vec()));

        let packs = sticker_packs_request();
        assert_eq!((packs.cmd, packs.sub_cmd, packs.body), (1411, 0, vec![1, 0xDF, 0xA3, 0x91, 0x0F]));
        let stickers = stickers_request(10_425);
        assert_eq!((stickers.cmd, stickers.sub_cmd), (172, 4));
        assert_eq!(stickers.body, [0xB9, 0x28, 0, 0, 12, 0, 0, 0, 255, 255, 255, 255]);
        let pack = sticker_pack_request(10_425);
        assert_eq!((pack.cmd, pack.sub_cmd, pack.body), (175, 0, vec![0xB9, 0x28, 0, 0]));
    }

    #[test]
    fn mutes_are_asked_for_and_read_like_the_apk() {
        let request = mutes_request();
        assert_eq!((request.cmd, request.sub_cmd), (620, 0));
        assert_eq!(request.body, [1, 0xDF, 0xA3, 0x91, 0x0F, 1, 0]);

        let answer = |code, body| Frame {
            cmd: 620,
            sub_cmd: 0,
            seq: 2,
            code,
            is_answer: true,
            is_receipt: false,
            from: 0,
            to: 0,
            id: 0,
            body,
        };
        let lists = json!({
            "expiredDuration": 86400,
            "group": [
                {"id": "7", "start_time": 1_900_000_000, "duration": 3600, "mention": 1, "reminder": 1},
                {"id": 8, "start_time": 1_900_000_000, "duration": -1},
                {"start_time": 1_900_000_000, "duration": -1},
                "x",
            ],
            "chat": [{"id": 7, "start_time": "1900000000", "duration": "-1"}, {"id": 9}],
        });
        let mutes = HashMap::from([
            ((true, 7), 1_900_003_600_000),
            ((true, 8), i64::MAX),
            ((false, 7), i64::MAX),
            ((false, 9), 0),
        ]);
        assert_eq!(parse_mutes(&answer(0, lists.clone())), Ok(mutes.clone()));
        assert_eq!(parse_mutes(&answer(0, json!({"data": lists}))), Ok(mutes));
        assert_eq!(parse_mutes(&answer(0, json!({"data": {"chat": []}}))), Ok(HashMap::new()));
        assert!(parse_mutes(&answer(5, lists)).is_err());
        assert!(parse_mutes(&answer(0, json!({"error_code": 5, "data": {"chat": []}}))).is_err());
        assert!(parse_mutes(&answer(0, Value::Null)).is_err());
    }

    #[test]
    fn sticker_answers_are_read() {
        let answer = |code, body| Frame {
            cmd: 1411,
            sub_cmd: 0,
            seq: 2,
            code,
            is_answer: true,
            is_receipt: false,
            from: 0,
            to: 0,
            id: 0,
            body,
        };
        let packs = json!({"stickerCates": [50, 0, "7", 50, -3]});
        assert_eq!(parse_sticker_packs(&answer(0, packs.clone())), Ok(vec![50, 0, 7]));
        assert_eq!(parse_sticker_packs(&answer(0, json!({"data": packs}))), Ok(vec![50, 0, 7]));
        for no_list_yet in [answer(252, Value::Null), answer(0, json!({"error_code": 252}))] {
            assert_eq!(parse_sticker_packs(&no_list_yet), Ok(vec![0]));
        }
        assert!(parse_sticker_packs(&answer(5, packs)).is_err());
        assert!(parse_sticker_packs(&answer(0, Value::Null)).is_err());

        let list = json!({"data": {"list": [
            {"id": "900", "cateId": 50, "type": "7"},
            {"id": 901, "type": 3},
            {"id": "x", "type": 3},
            {"id": 902},
            {"id": 903, "type": 300},
        ]}});
        let stickers = parse_stickers(&answer(0, list), 50).unwrap();
        assert_eq!(
            stickers,
            [Sticker { id: 900, pack: 50, kind: 7 }, Sticker { id: 901, pack: 50, kind: 3 }]
        );
        assert!(parse_stickers(&answer(0, json!({})), 50).is_err());
        assert_eq!(
            stickers[0].picture_url(),
            "https://zalo-api.zadn.vn/api/emoticon/sticker/webpc?eid=900&size=130"
        );
        let built_in = built_in_stickers();
        assert_eq!(built_in.len(), 30);
        assert_eq!(
            built_in[29].picture_url(),
            "https://stc-chat.zdn.vn/images/stickers/default/thumb/30.png"
        );

        let name = json!({"data": {"cate": {"name": " Cat "}}});
        assert_eq!(parse_sticker_pack_name(&answer(0, name)), Ok("Cat".to_string()));
        assert!(parse_sticker_pack_name(&answer(0, json!({"cate": {}}))).is_err());
    }

    #[test]
    fn phone_normalization() {
        assert_eq!(normalize_phone("0912345678"), "+84912345678");
        assert_eq!(normalize_phone("+84 912 345 678"), "+84912345678");
        assert_eq!(normalize_phone("84912345678"), "+84912345678");
        assert_eq!(normalize_phone("0014155550123"), "+14155550123");
    }

    #[test]
    fn password_encryption_matches_reference_vector() {
        assert_eq!(
            encrypt_password("+84912345678", "secret").unwrap(),
            "dc583722d3ad7a68a58cf2d646d922ac"
        );
        assert_eq!(
            encrypt_password("+84912345678", "0123456789abcdef").unwrap(),
            "fd60f81fddbb8a0c7943b72b507c871f61e397c48609a9f06abe70d6e0070022"
        );
    }

    #[test]
    fn zcid_and_parameter_key_match_reference_vector() {
        let zcid = generate_zcid(
            "A1234567-89AB-4CDE-8F01-23456789ABCD",
            "SM-G998U",
            1798641752584,
        )
        .unwrap();
        assert_eq!(
            zcid,
            "1_48F06647EA10C2611DF3344EAA0DACDF075467D531DEC28F5039F47DE0242D5CD0CCD5BAB38FA9F44D4F6D92ABB857359BE74C6F4DBE23F21427255004881D01"
        );
        assert_eq!(
            derive_params_aes256_key(&zcid),
            b"4F64E1C61F34A0AD1D84057423EDFC7B"
        );
    }

    #[test]
    fn outer_signature_matches_reference_vector() {
        let mut params = Map::new();
        params.insert("data".into(), json!("ABC"));
        params.insert("encryptParams".into(), json!("1"));
        params.insert("api_key".into(), json!(ZALO_API_KEY));
        assert_eq!(generate_sig(&params), "b5b9841f1dd26e7f22e0b4b158245920");
    }

    #[test]
    fn log_out_request_is_encrypted_and_names_the_session() {
        let zcid = "1_48F06647EA10C2611DF3344EAA0DACDF075467D531DEC28F5039F47DE0242D5CD0CCD5BAB38FA9F44D4F6D92ABB857359BE74C6F4DBE23F21427255004881D01";
        let form = log_out_form("session", "+84912345678", "token", "sign", 1_767_000_000, zcid)
            .unwrap();
        let mut names: Vec<_> = form.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["api_key", "data", "sig"]);

        let data = hex::decode(form["data"].as_str().unwrap()).unwrap();
        let plain = aes256_cbc_decrypt(&data, &derive_params_aes256_key(zcid)).unwrap();
        let sent: Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(
            sent,
            json!({
                "phone_num": "+84912345678",
                "token": "token",
                "login_type": "0",
                "login_type_id": "+84912345678",
                "api_key": ZALO_API_KEY,
                "session_key": "session",
                "sign": "sign",
                "ts": "1767000000",
                "clientType": "1",
                "clientVersion": "261202911",
            })
        );
    }

    #[test]
    fn zdk_signature_matches_reference_vector() {
        let signature = zdk_signature(&[
            ("pl", "android"),
            ("ts", "1798641752584"),
            ("device", r#"{"mod":"SM-G998U","dId":"A1234567-89AB-4CDE-8F01-23456789ABCD"}"#),
            ("data", r#"{"adId":"A1234567-89AB-4CDE-8F01-23456789ABCD"}"#),
            ("appId", ""),
            ("viewer", ""),
            ("sdkId", ""),
        ]);
        assert_eq!(signature, "21e3bc079a414a7d8a34958e27c58dc0");
    }

    #[test]
    fn response_unwraps_json_data_string_and_question() {
        let response = MobileResponse::from_json(json!({
            "error_code": 2058,
            "error_message": "Security question",
            "data": {
                "pwd_token": "token",
                "question": {
                    "content": "Choose your friends",
                    "answer_type": 2,
                    "question_type": 3,
                    "questions": [
                        {"title": "An", "value": "101"},
                        {"title": "Binh", "value": "102"}
                    ]
                }
            }
        }));
        let question = parse_native_question(response.data.as_ref().unwrap()).unwrap();
        assert_eq!(question.content, "Choose your friends");
        assert_eq!(question.answer_type, 2);
        assert_eq!(question.choices[1].id, "102");

        let success = MobileResponse::from_json(json!({
            "error_code": 0,
            "data": "{\"user_id\":42,\"session_key\":\"key\"}"
        }));
        assert_eq!(
            extract_text(success.data.as_ref().unwrap(), &["user_id"]).as_deref(),
            Some("42")
        );
    }

    #[test]
    fn choices_keep_their_avatar() {
        let question = parse_h5_question(&json!({
            "data": {
                "question_type": 2,
                "choices": [
                    {"title": "An", "value": "1", "thumb": "https://cdn/a.jpg", "avatar": "https://cdn/x.jpg"},
                    {"title": "Binh", "value": "2", "thumb": "", "avatar": "http://cdn/b.jpg"},
                    {"title": "Chau", "value": "3", "thumb": null}
                ]
            }
        }))
        .unwrap();
        let urls: Vec<&str> = question.choices.iter().map(|c| c.avatar_url.as_str()).collect();
        assert_eq!(urls, ["https://cdn/a.jpg", "https://cdn/b.jpg", ""]);
    }

    #[test]
    fn two_step_check_is_read() {
        let url = |url: &str| two_step_url(&json!({"secureUrl": url, "sessionToken": ""}));
        assert!(url("https://zm-verification-center.zaloapp.com/2fa?session=a&lang=vi").is_some());
        for other in [
            "http://zm-verification-center.zaloapp.com/2fa?session=a",
            "https://zm-verification-center.zaloapp.com.example.com/2fa?session=a",
            "https://zm-verification-center.zaloapp.com@example.com/2fa?session=a",
            "https://zm-verification-center.zaloapp.com/other?session=a",
            "",
        ] {
            assert!(url(other).is_none(), "{other}");
        }

        let way = |id: &str, title: &str| {
            format!(
                r#"<div class="login-button recommend-button" {id} id="x"><img src="/a.svg" alt="">
                <div class="button-title">{title}</div><div class="fee-label">Tính phí</div>
                <div class="button-description"> Gửi đến a***@***.com </div></div>"#
            )
        };
        let page = [
            way(r#"method="1""#, "Thiết bị"),
            way(r#"method="2""#, "Email"),
            way(r#"method="6""#, "Tổng đài"),
            way(r#"data-bs-toggle="offcanvas""#, ""),
        ]
        .concat();
        let ways: Vec<_> = parse_two_step_ways(&page).into_iter().map(|way| (way.id, way.label)).collect();
        let expected = [("1", "Thiết bị"), ("2", "Email")]
            .map(|(id, title)| (id.to_string(), format!("{title}\nGửi đến a***@***.com")));
        assert_eq!(ways, expected);
        assert!(parse_two_step_ways("").is_empty());

        let token = |data: Value| two_step_token(&data);
        assert_eq!(token(json!({"verificationToken": "t", "verificationType": 1})), Ok(Some("t".to_string())));
        assert_eq!(token(json!({"verificationType": 2})), Ok(None));
        assert!(token(json!({"verificationToken": "", "verificationType": 1})).is_err());
        assert!(token(json!("")).is_err());
    }

    #[test]
    fn h5_rejection_explains_the_code() {
        let reason = |code: i64, message: &str| {
            h5_rejection(&json!({"error_code": code, "error_message": message}))
        };
        assert_eq!(reason(-1003, "").as_deref(), Some("Wrong answer."));
        assert_eq!(reason(-5, "Expired").as_deref(), Some("Expired"));
        assert_eq!(reason(-5, "").as_deref(), Some("Zalo did not accept the answer."));
        assert_eq!(reason(0, "Thành công"), None);
    }

    #[test]
    fn picture_decoding_shrinks_and_rejects_bad_images() {
        let png = |width, height| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbaImage::new(width, height)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        assert_eq!(decode_picture(&png(320, 320), 160).unwrap().dimensions(), (160, 160));
        assert_eq!(decode_picture(&png(130, 65), 160).unwrap().dimensions(), (130, 65));
        assert!(decode_picture(&png(MAX_PICTURE_SIDE + 1, 1), 160).is_err());
        assert!(decode_picture(b"<html>not a picture</html>", 160).is_err());
    }

    #[test]
    fn chat_messages_parse_group_threads_and_build_previews() {
        let data = json!({
            "msg": [
                {
                    "text": {
                        "type": "webchat",
                        "data": {
                            "id": 1, "cliMsgId": 11, "fromU": 200, "fromD": "An",
                            "to": 100, "ts": 1_700_000_000_000i64, "msg": "hello"
                        }
                    }
                },
                {
                    "text": {
                        "type": "webchat",
                        "data": {
                            "id": 2, "cliMsgId": 12, "fromU": 201, "fromD": "Binh",
                            "to": 900, "ts": 1_700_000_001_000i64, "msg": "group hello"
                        }
                    }
                },
                {
                    "text": {
                        "type": "webchat",
                        "data": {
                            "id": 3, "cliMsgId": 13, "fromU": 100,
                            "to": 200, "ts": 1_700_000_002_000i64, "msg": "my reply"
                        }
                    }
                }
            ]
        });
        let group_ids: HashSet<i64> = [900].into_iter().collect();
        let messages = parse_chat_messages(&data, 100, &group_ids, &[]);
        assert_eq!(messages.len(), 3);
        assert!(messages.iter().any(|message| message.thread_id == 900 && message.is_group));
        assert!(messages.iter().any(|message| message.thread_id == 200 && message.is_self));

        let unnamed = messages.iter().filter(|message| message.is_group || message.is_self);
        let unnamed = build_chat_previews(unnamed.cloned().collect(), &[], 50);
        assert_eq!([&unnamed[0].title, &unnamed[1].title], [UNKNOWN_CONTACT, UNNAMED_GROUP]);

        let previews = build_chat_previews(
            messages,
            &[GroupInfo {
                id: 900,
                name: "Team".to_string(),
                avatar: "https://s120-ava-grp-talk.zadn.vn/a.jpg".to_string(),
            }],
            50,
        );
        assert_eq!(previews.len(), 2);
        let direct = previews
            .iter()
            .find(|preview| preview.thread_id == 200)
            .unwrap();
        assert_eq!(direct.title, "An");
        assert_eq!(direct.avatar, "");
        assert_eq!(direct.preview, "my reply");
        let texts: Vec<String> = direct.messages.iter().map(chat_message_text).collect();
        assert_eq!(texts, ["hello", "my reply"]);
        let group = previews
            .iter()
            .find(|preview| preview.thread_id == 900)
            .unwrap();
        assert_eq!(group.title, "Team");
        assert_eq!(group.avatar, "https://s120-ava-grp-talk.zadn.vn/a.jpg");
        assert_eq!(group.preview, "group hello");
    }

    #[test]
    fn group_pictures_come_only_from_zalo() {
        let groups = parse_group_infos(&json!([
            { "groupId": 1, "name": "A", "avt": "", "fullAvt": "http://s120-ava-grp-talk.zadn.vn/a.jpg" },
            { "groupId": 2, "name": "B", "avatar": "https://example.com/b.jpg" },
            { "groupId": 3, "name": "C", "avt": null },
        ]));
        let avatars: Vec<_> = groups.iter().map(|group| group.avatar.as_str()).collect();
        assert_eq!(avatars, ["https://s120-ava-grp-talk.zadn.vn/a.jpg", "", ""]);
    }

    #[test]
    fn older_group_page_uses_its_own_group_and_counts_hidden_items() {
        let data = json!({"groupMessages": [
            {"gid": "8", "messages": [{"msgId": "1", "uidFrom": "5", "content": "other group"}]},
            {"gid": "7", "hasMore": 1, "messages": [
                {"msgId": "31", "uidFrom": "5", "dName": "An", "content": "hi", "ts": "1700000000001"},
                {"msgId": "32", "uidFrom": "42", "content": "mine", "ts": "1700000000002"},
                {"msgId": "30", "uidFrom": "5", "msgType": "chat.reaction", "content": "x"},
            ]},
        ]});
        let page = parse_older_page(&data, 7, true, 42, &[]).unwrap();
        let ids: Vec<i64> = page.messages.iter().map(|message| message.id).collect();
        assert_eq!(ids, [31, 32]);
        assert!(page.messages.iter().all(|message| message.is_group && message.thread_id == 7));
        assert!(page.messages[1].is_self);
        assert_eq!((page.oldest_id, page.has_more), (Some(30), true));

        let end = parse_older_page(&Value::Null, 7, true, 42, &[]).unwrap();
        assert!(end.messages.is_empty() && end.oldest_id.is_none());
        assert!(parse_older_page(&json!({"other": []}), 7, true, 42, &[]).is_err());
    }

    fn answer(cmd: u16, code: i32, body: Value) -> Frame {
        Frame { cmd, sub_cmd: 0, seq: 1, code, is_answer: true, is_receipt: false, from: 0, to: 0, id: 0, body }
    }

    #[test]
    fn a_reply_has_the_layout_of_the_apk() {
        let key = b"0123456789abcdef";
        let message = ChatMessage {
            id: 5,
            cli_id: 6,
            thread_id: 7,
            is_group: true,
            is_self: false,
            ts_ms: 8,
            sender_name: " An ".to_string(),
            text: "gốc".to_string(),
            kind: "webchat".to_string(),
            picture: String::new(),
            file: None,
            sender_id: 9,
            quote: None,
            card: Card::default(),
        };
        let property = |author: u8, kind: u8, text: &[u8]| {
            let mut bytes = vec![2, author, 0, 0, 0];
            for number in [6, 5, 8] {
                bytes.extend([number, 0, 0, 0, 0, 0, 0, 0]);
            }
            bytes.extend([kind, 0, text.len() as u8, 0]);
            bytes.extend(text);
            bytes.extend([0; 10]);
            bytes
        };
        let quote = quote_property(&message, 42).unwrap();
        assert_eq!(quote, property(9, 1, "gốc".as_bytes()));
        let own = ChatMessage { is_self: true, kind: "chat.photo".to_string(), ..message.clone() };
        assert_eq!(quote_property(&own, 42).unwrap(), property(42, 32, b""));
        let person = ChatMessage { is_group: false, sender_id: 0, ..message.clone() };
        assert_eq!(quote_property(&person, 42).unwrap(), property(7, 1, "gốc".as_bytes()));
        for other in [
            ChatMessage { sender_id: 0, ..message.clone() },
            ChatMessage { id: 0, ..message.clone() },
            ChatMessage { kind: RECALLED.to_string(), ..message.clone() },
        ] {
            assert!(!can_reply(&other));
        }

        let group = outgoing_text("hi", true, Some(&quote), key).unwrap();
        assert_eq!((group.cmd, group.sub_cmd), (207, 1));
        assert_eq!(group.body, [&[1, 0, 1][..], &quote, b"hi"].concat());
        let single = outgoing_text("hi", false, Some(&quote), key).unwrap();
        assert_eq!((single.cmd, single.sub_cmd, &single.body[..3]), (113, 41, &[41, 0, 1][..]));
        assert_eq!(&single.body[3..3 + quote.len()], quote);
        let wire = base64::engine::general_purpose::STANDARD.encode(&single.body[3 + quote.len()..]);
        assert_eq!(decrypt_chat_text(&wire, None, 1, key), "hi");
    }

    #[test]
    fn a_quote_is_short_and_has_no_address() {
        let read = |quote: Value| {
            let item = json!({"id": 1, "fromU": 5, "to": 42, "ts": 1, "msg": "trả lời", "quote": quote});
            parse_chat_messages(&json!({"msg": [item]}), 42, &HashSet::new(), &[]).remove(0)
        };
        let quote = json!({
            "ownerId": "42", "fromD": "An", "cliMsgId": "6", "globalMsgId": 5, "cliMsgType": 1,
            "ts": 1, "msg": "dòng 1\n dòng 2", "attach": "", "ttl": 0,
        });
        let message = read(quote.clone());
        let expected = Quote {
            id: 5, cli_id: 6, is_self: true, sender_name: "An".to_string(), text: "dòng 1 dòng 2".to_string(),
        };
        assert_eq!((message.text.as_str(), message.sender_id), ("trả lời", 5));
        assert_eq!(message.quote, Some(expected.clone()));
        assert_eq!(read(quote.to_string().into()).quote, Some(expected));
        assert_eq!(read(Value::Null).quote, None);

        let photo = json!({"cliMsgType": 32, "msg": "", "attach": {"href": "https://a.zdn.vn/1", "thumb": "https://a.zdn.vn/2"}});
        let message = read(photo);
        assert_eq!((message.quote.unwrap().text.as_str(), message.picture.as_str()), ("[Photo]", ""));
        assert_eq!(quoted_text(1, &"ế".repeat(300)), format!("{}…", "ế".repeat(100)));
        assert_eq!((quoted_text(41, " ").as_str(), quoted_text(99, "").as_str()), ("[Message]", "[Attachment]"));
    }

    #[test]
    fn a_recall_has_the_layout_of_the_apk_and_needs_a_clear_answer() {
        let message = ChatMessage {
            id: 0x1112131415161718,
            cli_id: 0x0102030405060708,
            thread_id: 100,
            is_group: false,
            is_self: true,
            ts_ms: 1,
            sender_name: String::new(),
            text: "hi".to_string(),
            kind: "webchat".to_string(),
            picture: String::new(),
            file: None,
            sender_id: 0,
            quote: None,
            card: Card::default(),
        };
        let request = outgoing_recall(&message, 42).unwrap();
        assert_eq!((request.cmd, request.sub_cmd), (114, 2));
        // The vector of ZolaKit's own test.
        assert_eq!(
            request.body,
            [100, 0, 0, 0, 8, 7, 6, 5, 4, 3, 2, 1, 24, 23, 22, 21, 20, 19, 18, 17, 1, 0, 0, 0, 42, 0, 0, 0]
        );
        assert_eq!(outgoing_recall(&ChatMessage { is_group: true, ..message.clone() }, 42).unwrap().cmd, 204);
        for refused in [
            ChatMessage { is_self: false, ..message.clone() },
            ChatMessage { id: 0, ..message.clone() },
            ChatMessage { cli_id: 0, ..message.clone() },
            ChatMessage { kind: RECALLED.to_string(), ..message.clone() },
        ] {
            assert!(!can_recall(&refused) && outgoing_recall(&refused, 42).is_none());
        }

        let confirmed = |cmd, code, body| recall_confirmed(&answer(cmd, code, body), 114);
        assert_eq!(confirmed(114, 0, json!({"error_code": 0})), Ok(true));
        assert_eq!(confirmed(114, 0, Value::Null), Ok(false));
        assert_eq!(confirmed(114, 0, json!({"data": {}})), Ok(false));
        assert_eq!(confirmed(204, 0, json!({"error_code": 0})), Ok(false));
        assert!(confirmed(114, 0, json!({"error_code": -105})).unwrap_err().contains("support"));
        assert!(confirmed(114, 5, json!({"error_code": 0})).unwrap_err().contains("refused"));
    }

    #[test]
    fn reactions_are_read_from_loads_and_pushes() {
        let item = |from: i64, to: i64, params: Value| {
            let attach = json!({"params": params.to_string()});
            json!({"text": {"type": "chat.reaction", "data":
                {"id": "90", "cliMsgId": "91", "fromU": from.to_string(), "to": to.to_string(), "ts": "1700000000000", "attach": attach}}})
        };
        let params = |icon: &str, number: i64| {
            json!({"rType": number, "rIcon": icon, "msgSender": "42", "rMsg": [{"cMsgID": 6, "gMsgID": 5, "msgType": 1}]})
        };
        let groups = HashSet::from([900]);
        let read = |item: Value| {
            let data = json!({"msg": [item]});
            assert!(parse_chat_messages(&data, 42, &groups, &[]).is_empty());
            parse_reactions(&data, 42, &groups)
        };
        let reaction = |thread_id, uid, emoji: &str, on| {
            vec![Reaction { thread_id, message_id: 5, uid, emoji: emoji.to_string(), on, ts_ms: 1_700_000_000_000 }]
        };
        assert_eq!(read(item(7, 42, params("/-heart", 5))), reaction(7, 7, "❤️", true));
        assert_eq!(read(item(42, 7, params("❤", 5))), reaction(7, 42, "❤️", true)); // on another device
        assert_eq!(read(item(7, 900, params("🧑🏽‍💻", 9))), reaction(900, 7, "🧑🏽‍💻", true));
        assert_eq!(read(item(7, 42, params("/-heart", -1))), reaction(7, 7, "❤️", false));
        assert_eq!(read(item(7, 42, params("", -1))), reaction(7, 7, "", false));
        for bad in ["", "hello", "xin chào", "1", &"❤️".repeat(20)] {
            assert_eq!(read(item(7, 42, params(bad, 5))), []);
        }
        assert_eq!(read(item(7, 42, json!({"rIcon": ":>", "rMsg": [{"cMsgID": 6}]}))), []);

        for (cmd, is_group, to) in [(1780, false, 42), (1787, true, 900)] {
            let body = json!({"msg": [item(7, to, params(":-o", 32))], "hasMore": 1});
            let frame = Frame { is_answer: false, ..answer(cmd, 0, body) };
            let pushed = parse_pushed(&frame, is_group, 42, &[]);
            assert_eq!(pushed.reactions, reaction(if is_group { 900 } else { 7 }, 7, "😮", true));
            assert_eq!((pushed.messages.len(), pushed.newest_id), (0, 90));
        }
    }

    #[test]
    fn a_reaction_has_the_layout_of_the_apk_without_tracking() {
        let data = json!({"msg": [{"id": 5, "cliMsgId": 6, "fromU": 8, "to": 900, "ts": 1, "msg": "hi"}]});
        let message = parse_chat_messages(&data, 42, &HashSet::from([900]), &[]).remove(0);
        let sent = |message: &ChatMessage, on| {
            let out = outgoing_reaction(message, 42, "❤️", on).unwrap();
            assert_eq!(out.body[..15], [55, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            assert_eq!(u16::from_le_bytes([out.body[15], out.body[16]]) as usize, out.body.len() - 17);
            (out.cmd, out.sub_cmd, serde_json::from_slice::<Value>(&out.body[17..]).unwrap())
        };
        let params = |number: i64, author: &str| {
            json!({"rType": number, "rIcon": "/-heart", "msgSender": author, "rMsg": [{"cMsgID": 6, "gMsgID": 5, "msgType": 1}]})
        };
        assert_eq!(sent(&message, true), (1785, 0, params(5, "8")));
        assert_eq!(sent(&message, false), (1785, 0, params(-1, "8")));
        let own = ChatMessage { thread_id: 7, is_group: false, is_self: true, ..message.clone() };
        assert_eq!(sent(&own, true), (1780, 0, params(5, "42")));
        assert!(outgoing_reaction(&message, 42, "🎉", true).is_none());
        assert!(outgoing_reaction(&ChatMessage { id: 0, ..own }, 42, "❤️", true).is_none());
    }

    #[test]
    fn recalls_and_deletions_are_read_only_from_those_who_may() {
        let undo = |from: i64, to: i64, attach: Value| {
            json!({"text": {"type": "chat.undo", "data": {"id": 90, "fromU": from, "to": to, "ts": 1, "attach": attach}}})
        };
        let target = |author: i64| json!({"globalMsgId": "5", "cliMsgId": "6", "srcId": author, "deleteMsg": 0});
        let groups = HashSet::from([900]);
        let read = |item: Value| {
            let data = json!({"msg": [item]});
            assert!(parse_chat_messages(&data, 42, &groups, &[]).is_empty());
            parse_recalls(&data, 42, &groups)
        };
        let recall = |thread_id, is_self, gone| vec![Recall { thread_id, id: 5, cli_id: 6, is_self, gone }];
        assert_eq!(read(undo(7, 42, target(7))), recall(7, false, false));
        assert_eq!(read(undo(42, 7, target(42))), recall(7, true, false));
        assert_eq!(read(undo(7, 900, target(7).to_string().into())), recall(900, false, false));
        let mut without_trace = target(7);
        without_trace["deleteMsg"] = 1.into();
        assert_eq!(read(undo(7, 42, without_trace)), recall(7, false, true));
        for bad in [target(8), json!({"globalMsgId": 5}), json!({"srcId": 7}), Value::Null] {
            assert_eq!(read(undo(7, 42, bad)), []);
        }

        let delete = |from: i64, to: i64, everyone: i64, kind: i64, author: i64, chat: i64| {
            let content = json!({"type": kind, "uidFrom": author, "uidTo": chat, "clientDelMsgId": 6, "globalDelMsgId": "5"});
            let mut item = undo(from, to, json!({"type": everyone, "contents": [content]}));
            item["text"]["type"] = "chat.delete".into();
            read(item)
        };
        assert_eq!(delete(42, 42, 0, 1, 7, 42), recall(7, false, true)); // on another device, only for me
        assert_eq!(delete(42, 42, 0, 1, 42, 7), recall(7, true, true));
        assert_eq!(delete(7, 42, 1, 1, 7, 42), recall(7, false, true));
        assert_eq!(delete(7, 900, 1, 3, 8, 900), recall(900, false, true)); // by an admin
        assert_eq!(delete(7, 42, 0, 1, 7, 42), []);
        assert_eq!(delete(7, 42, 1, 1, 42, 7), []); // the user's message, by the other person
        assert_eq!(delete(7, 900, 1, 3, 8, 901), []); // in another group
        assert_eq!(delete(42, 42, 0, 2, 7, 42), []); // the whole conversation
        assert_eq!(delete(42, 900, 1, 4, 42, 900), []);

        let page = json!({"groupMessages": [{"gid": 900, "messages": [undo(7, 900, target(7))]}]});
        let page = parse_older_page(&page, 900, true, 42, &[]).unwrap();
        assert_eq!((page.messages.len(), page.recalls, page.oldest_id), (0, recall(900, false, false), Some(90)));

        // A group push, whose item leaves its sender and group to the header.
        let mut item = undo(7, 900, target(7));
        item["text"]["data"].as_object_mut().unwrap().retain(|key, _| key == "attach");
        let frame = Frame { is_answer: false, from: 7, to: 900, id: 91, ..answer(201, 0, json!({"msgs": [item]})) };
        let pushed = parse_pushed(&frame, true, 42, &[]);
        assert_eq!((pushed.messages.len(), pushed.recalls), (0, recall(900, false, false)));
        assert_eq!((pushed.newest_id, pushed.count), (91, 1));
    }

    #[test]
    fn message_text_keeps_lines_and_hides_attachment_json() {
        let message = |kind: &str, text: &str| ChatMessage {
            id: 1,
            cli_id: 1,
            thread_id: 200,
            is_group: false,
            is_self: false,
            ts_ms: 1,
            sender_name: String::new(),
            text: text.to_string(),
            kind: kind.to_string(),
            picture: String::new(),
            file: None,
            sender_id: 0,
            quote: None,
            card: Card::default(),
        };
        assert_eq!(chat_message_text(&message("webchat", "a\nb")), "a\nb");
        assert_eq!(chat_preview_text(&message("webchat", "a\nb")), "a b");
        assert_eq!(chat_message_text(&message("webchat", "{x}")), "{x}");
        assert_eq!(chat_message_text(&message("chat.photo", "{\"href\":1}")), "[Photo]");
        assert_eq!(chat_message_text(&message("chat.sticker", "")), "[Sticker]");
        assert_eq!(chat_message_text(&message(RECALLED, "")), "Message recalled");
        let data = "{\"href\":\"https:\\/\\/a.vn\"}";
        assert_eq!(message_link(&message("chat.link", data)), "https://a.vn");
        assert_eq!(message_link(&message("chat.photo", data)), "");
        assert_eq!(message_link(&message("webchat", "xem https://a.vn")), "https://a.vn");
        assert_eq!(chat_message_text(&message("chat.voice", "{}")), "[Voice message] Can't be played here yet");
    }

    #[test]
    fn a_card_shows_its_parts_and_buttons() {
        // As in the APK: the list, the parameters and the footer can each be JSON text.
        let list = json!([
            {"type": "l.a.header.full", "title": "Đơn 1", "description": "Đang giao", "thumb": "http://a.zdn.vn/1.jpg",
             "action": "action.open.inapp", "href": "https://a.vn/1", "params": ""},
            {"type": "", "title": "old", "description": "", "thumb": "https://evil.example/1.jpg", "action": "action.open.inapp",
             "href": "", "params": json!({"data": "{\"url\":\"https:\\/\\/a.vn\\/2\"}", "customTitle": {"msg": {"vi": "Chào %1$s", "en": "Hi"},
             "highLightsV2": [{"uid": 1, "dpn": "Bạn"}]}}).to_string()},
        ]);
        let footer = json!({"type": 0, "data": {"footerList": [
            {"type": 2, "title": "Theo dõi", "actionType": "action.query.show", "actionData": "#theo https://a.vn"},
            {"type": 2, "title": "Gọi", "actionType": "action.open.phone", "actionData": "{\"phoneCode\":\"1900\"}"},
            {"type": 2, "title": "", "actionType": "action.open.outapp", "actionData": "https://a.vn/3"},
        ]}});
        let read = |kind: &str, content: Value| {
            let item = json!({"fromU": "7", "idTo": "42", "ts": "1", "msgId": "5", "msgType": kind, "content": content, "footerv2": footer});
            parse_chat_item(&item, 42, &HashSet::new(), &[]).unwrap()
        };
        let message = read("chat.list.action", Value::from(list.to_string()));
        let [header, row] = &message.card.parts[..] else { panic!("{:?}", message.card) };
        assert_eq!((header.picture.as_str(), header.link.as_str()), ("https://a.zdn.vn/1.jpg", "https://a.vn/1"));
        assert_eq!((row.title.as_str(), row.picture.as_str(), row.link.as_str()), ("Chào Bạn", "", "https://a.vn/2"));
        assert_eq!((chat_message_text(&message).as_str(), message_link(&message).as_str()), ("Đơn 1\nĐang giao\nChào Bạn", "https://a.vn/1"));
        let [follow, call] = &message.card.buttons[..] else { panic!("{:?}", message.card) };
        assert_eq!((follow.reply.as_str(), follow.link.as_str()), ("#theo https://a.vn", ""));
        assert_eq!((call.title.as_str(), call.reply.as_str(), call.link.as_str()), ("Gọi", "", ""));
        // Saved before zrust knew cards.
        let old = ChatMessage { card: Card::default(), ..message.clone() };
        assert_eq!(message_card(&old).parts, message.card.parts);

        let plain = read("webchat", Value::from("[1]"));
        assert_eq!((plain.card.parts.len(), plain.card.buttons.len(), chat_message_text(&plain).as_str()), (0, 2, "[1]"));
        let layout = read("chat.webcontent", json!({"title": "", "params": {"customMsg": {"msg": {"vi": "Mã của bạn"}}}}));
        assert_eq!(chat_message_text(&layout), "Mã của bạn");
        let link = json!({"action": "recommened.link", "title": "", "href": "https://a.vn", "thumb": ""});
        assert_eq!(chat_message_text(&read("chat.recommended", link)), "https://a.vn");
        // A contact, whose phone number must not get out.
        let person = json!({"action": "recommened.user", "title": "Bạn", "description": "{\"phone\":\"0900\"}"});
        assert_eq!(chat_message_text(&read("chat.recommended", person)), "[Attachment]");

        for (action, label) in [("misscall", "[Missed call]"), ("calltime", "[Call]"), ("groupcall", "[Group call]")] {
            let call = json!({"action": format!("recommened.{action}"), "title": "", "description": "", "params": "{}"});
            assert_eq!(chat_message_text(&read("chat.recommended", Value::from(call.to_string()))), label);
            // As on the chat socket.
            let pushed = json!({"text": {"type": "chat.recommended", "data": {"fromU": 42, "to": 7, "id": 5, "ts": 1, "msg": "", "attach": call}}});
            let own = parse_chat_item(&pushed, 42, &HashSet::new(), &[]).unwrap();
            assert_eq!(chat_message_text(&own), label.replace("[Missed call]", "[Call not answered]"));
            let theirs = parse_chat_item(&pushed, 7, &HashSet::new(), &[]).unwrap();
            assert_eq!(chat_message_text(&theirs), label);
            assert_eq!(chat_message_text(&ChatMessage { text: call.to_string(), ..theirs }), label);
        }
    }

    #[test]
    fn first_link_ends_where_the_address_does() {
        assert_eq!(first_link("no link, http:// alone"), "");
        assert_eq!(first_link("Xem (HTTPS://a.vn/b?c=1&d=ế). Rồi http://b.vn"), "HTTPS://a.vn/b?c=1&d=ế");
        assert_eq!(first_link("http://a.vn/x_(y)"), "http://a.vn/x_(y)");
        assert_eq!(first_link("http://a.vn\nhttps://b.vn"), "http://a.vn");
        assert_eq!(first_link("https://a.vn/\u{202e}nv.b"), "https://a.vn/");
    }

    #[tokio::test]
    async fn redirects_away_from_zalo_are_not_followed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        install_rustls_provider();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 1024]).await.unwrap();
            let answer = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{address}/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(answer.as_bytes()).await.unwrap();
        });
        let client = reqwest::Client::builder().no_proxy().redirect(redirects_to(is_zalo_url)).build().unwrap();
        let response = client.get(format!("http://{address}/")).send().await.unwrap();
        assert_eq!((response.status().as_u16(), response.url().path()), (302, "/"));
        server.await.unwrap();
    }

    #[test]
    fn pictures_come_only_from_zalo() {
        let sticker = |id: i64| {
            format!("https://zalo-api.zadn.vn/api/emoticon/sticker/webpc?eid={id}&size=130")
        };
        let photo = |link: &str| picture_url("chat.photo", &json!({"href": link}));
        assert_eq!(photo("http://a.zdn.vn/1.jpg"), "https://a.zdn.vn/1.jpg");
        assert_eq!(photo("https://f64-zpg-r.zdn.vn/jpg/1/a.jpg"), "https://f64-zpg-r.zdn.vn/1/a.jpg");
        assert_eq!(photo("https://zalo-api.zadn.vn/api/emoticon/sprite?eid=5&size=130"), sticker(5));
        for link in ["https://evil.test/a.zdn.vn", "https://a.zdn.vn@evil.test/", "https://evilzdn.vn/", "https://zdn.vn.evil.test/", "x"] {
            assert_eq!(photo(link), "");
        }
        let params = json!({"href": "", "params": "{\"normalUrl\":\"https://a.zdn.vn/2.jpg\"}"});
        assert_eq!(picture_url("chat.photo", &params), "https://a.zdn.vn/2.jpg");
        assert_eq!(picture_url("webchat", &json!({"href": "https://a.zdn.vn/1.jpg"})), "");
        assert_eq!(
            picture_url("chat.sticker", &json!({"id": 12, "catId": 0})),
            "https://stc-chat.zdn.vn/images/stickers/default/thumb/12.png"
        );

        let messages = parse_chat_messages(
            &json!({"msg": [{"text": {"type": "chat.sticker", "data": {
                "id": 1, "fromU": 5, "to": 42, "ts": 1, "attach": "", "msg": "{\"id\":23456,\"catId\":102}"
            }}}]}),
            42,
            &HashSet::new(),
            &[],
        );
        assert_eq!(messages[0].picture, sticker(23456));
    }

    #[test]
    fn files_and_videos_of_a_message_are_found() {
        let file = |kind: &str, attach: Value| {
            let item = json!({"msg": [{"text": {"type": kind, "data": {
                "id": 1, "fromU": 5, "to": 42, "ts": 1, "attach": attach, "msg": ""
            }}}]});
            parse_chat_messages(&item, 42, &HashSet::new(), &[]).remove(0)
        };
        let md5 = "0123456789ABCDEF0123456789ABCDEF";
        let params = |kind: i64| {
            json!({"fileSize": "2048", "checksum": md5, "fileExt": "pdf", "fType": kind}).to_string()
        };
        let link = "http://f1.zdn.vn/a?next=http://b";
        let sent = json!({"href": link, "title": "../Bản thảo.pdf", "params": params(1)});
        let expected = AttachedFile {
            url: "https://f1.zdn.vn/a?next=http://b".to_string(),
            name: "Bản thảo.pdf".to_string(),
            size: 2048,
            md5: md5.to_lowercase(),
            is_video: false,
        };
        for attach in [sent.clone(), sent.to_string().into()] {
            let message = file("share.file", attach);
            assert_eq!(message.file.as_ref(), Some(&expected));
            assert_eq!((chat_message_text(&message).as_str(), message.picture.as_str()), ("[File]", ""));
        }
        let video = json!({"href": link, "title": "Hi", "params": {"fileSize": 4096, "duration": 1000}});
        let message = file("chat.video.msg", video);
        assert_eq!(chat_message_text(&message), "[Video]");
        let video = AttachedFile { name: "video.mp4".into(), size: 4096, md5: String::new(), is_video: true, ..expected };
        assert_eq!(message.file, Some(video));

        // A folder, a photo, and no address.
        assert_eq!(file("share.file", json!({"href": link, "params": params(2)})).file, None);
        assert_eq!(file("chat.photo", sent).file, None);
        let message = file("share.file", json!({"title": "a.pdf"}));
        assert_eq!(message.file, None);
        assert_eq!(chat_message_text(&message), "[File] Can't be opened here yet");
        let odd = file("share.file", json!({"href": link, "params": {"fileSize": -1, "checksum": "x"}})).file.unwrap();
        assert_eq!((odd.name.as_str(), odd.size, odd.md5.as_str()), ("file", 0, ""));
    }

    #[test]
    fn a_received_file_name_is_only_a_name() {
        for (sent, clean) in [
            ("Báo cáo 1.pdf", "Báo cáo 1.pdf"),
            ("/data/x/../a.apk", "a.apk"),
            ("..\\..\\b.txt", "b.txt"),
            (" ...hidden.txt. ", "hidden.txt"),
            ("a\u{202e}fdp.apk", "afdp.apk"),
            ("a.pdf\n    \t   \0.apk", "a.pdf .apk"),
            ("..", "file"),
            ("dir/", "file"),
            ("\u{200b}", "file"),
        ] {
            assert_eq!(clean_file_name(sent), clean, "{sent:?}");
        }
        let long = clean_file_name(&format!("{}.docx", "ế".repeat(300)));
        assert!(long.len() <= 200 && long.starts_with("ếế") && long.ends_with("ế.docx"), "{long}");
        assert_eq!(clean_file_name(&format!("a.{}", "b".repeat(300))).len(), 200);
    }

    #[test]
    fn chat_encrypted_text_envelope_decrypts() {
        let messages = parse_chat_messages(
            &json!({
                "msg": [{
                    "text": {
                        "type": "webchat",
                        "data": {
                            "id": 1, "cliMsgId": 2, "fromU": 200, "to": 100,
                            "ts": 1_700_000_000_000i64, "mcrypt": 1,
                            "msg": "AWFiY2RlZmdoaWprbG1ub3AQAInC1xuHOcWnwChoC0YSnXU="
                        }
                    }
                }]
            }),
            100,
            &HashSet::new(),
            b"0123456789abcdef",
        );
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text, "secret message");
    }

    #[test]
    fn chat_response_data_decrypts_with_zcid() {
        let zcid = generate_zcid(
            "A1234567-89AB-4CDE-8F01-23456789ABCD",
            "SM-G998U",
            1798641752584,
        )
        .unwrap();
        let mut params = Map::new();
        params.insert("msg".into(), json!([{"hello": "world"}]));
        let encrypted = encrypt_params(&params, &zcid).unwrap();
        let decoded = decode_chat_data(Value::String(encrypted), &zcid).unwrap();
        assert_eq!(decoded.pointer("/msg/0/hello").and_then(Value::as_str), Some("world"));
    }

    #[test]
    fn a_phone_number_is_not_a_name() {
        for number in [
            "0900000001", "+84900000001", "84900000001", "0900 000 001", "0900.000.001", "0900-000-001",
            "(+84) 90 000 00 01", "024 0000 0001", "900000001", "0900\u{a0}000\u{a0}001", "0900–000–001",
            "\u{202a}+84 900 000 001\u{202c}", " 0900000001 ❤️",
        ] {
            assert_eq!(shown_name(number), UNKNOWN_CONTACT, "{number}");
        }
        for name in ["An 123", "Trần Ví Dụ 1995", "Shop 0900", "2000", "12/08", "7 ❤️", "Lớp 12A1 - 2010-2013", "李 88888888", ""] {
            assert_eq!(shown_name(&format!(" {name} ")), name);
        }

        let number = "+84 900 000 001";
        let messages = parse_chat_messages(
            &json!({ "msgs": [
                { "msgId": "1", "uidFrom": "5", "idTo": "1", "dName": number, "content": "hi", "ts": "1700000000001" },
                { "msgId": "2", "uidFrom": "6", "idTo": "900", "dName": number, "content": "hi", "ts": "1700000000002",
                  "quote": { "ownerId": 5, "fromD": number, "msg": "a", "cliMsgType": 1 } },
            ] }),
            1,
            &HashSet::from([900]),
            &[],
        );
        assert_eq!(messages.len(), 2);
        let title = &build_chat_previews(messages.clone(), &[], 50)[1].title;
        let members = parse_group_members(&json!({ "currentMems": [{ "id": 6, "dName": number }] }), 1).unwrap();
        let profile = |is_self| parse_profile(&json!({ "dpn": number }), is_self).unwrap().name;
        let quote = messages.iter().find_map(|message| message.quote.as_ref()).unwrap();
        let names = [title, &quote.sender_name, &members.members[0].name, &profile(false)];
        assert_eq!(names, [UNKNOWN_CONTACT; 4]);
        assert!(messages.iter().all(|message| message.sender_name == UNKNOWN_CONTACT));
        assert_eq!(profile(true), number);
    }

    #[test]
    fn friends_keep_only_their_name_and_picture() {
        let personal = json!({
            "userId": "7", "displayName": " Bạn Thử ", "avatar": "http://s160-ava-talk.zadn.vn/a.jpg",
            "phoneNumber": "84900000001", "username": "84900000002", "uname": "madeup", "dob": 946684800,
            "sdob": "01/02/2000", "gender": 1, "lastActionTime": 1900000000123i64, "isActive": 1,
            "globalId": "MADEUPGLOBAL",
        });
        let list = json!([
            personal,
            { "userId": 8, "displayName": "+84 900 000 003", "avatar": "https://example.com/b.jpg" },
            { "userId": 9, "displayName": "an ví dụ" },
            { "userId": 9, "displayName": "Twice" },
            { "userId": 1, "displayName": "The user" },
            { "userId": MY_CLOUD, "displayName": "My Cloud" },
            { "displayName": "No ID" },
        ]);
        let friend = |id, name: &str, avatar: &str| Friend { id, name: name.to_string(), avatar: avatar.to_string() };
        let expected = vec![
            friend(9, "an ví dụ", ""),
            friend(7, "Bạn Thử", "https://s160-ava-talk.zadn.vn/a.jpg"),
            friend(8, UNKNOWN_CONTACT, ""),
        ];
        let friends = parse_friends(&list, 1).unwrap();
        assert_eq!(friends, expected);
        assert_eq!(parse_friends(&json!({ "friends": list }), 1), Some(expected));
        assert_eq!(parse_friends(&json!([]), 1), Some(Vec::new()));
        assert_eq!(parse_friends(&json!({ "7": {} }), 1), None);

        // Nor does anything else reach the interface, the disk or the log.
        let event = crate::events::encode(crate::app_core::UiEvent::Friends { friends: friends.clone(), error: None }).0;
        let mut history = crate::history::History::default();
        for friend in &friends {
            history.keep_name(friend);
        }
        let saved = serde_json::to_string(&history).unwrap();
        let shape = friends_shape(&list);
        assert!(event.contains("Bạn Thử") && saved.contains("Bạn Thử") && !shape.contains("Bạn Thử"), "{shape}");
        for (key, value) in personal.as_object().unwrap() {
            if !["userId", "displayName", "avatar", "gender", "isActive"].contains(&key.as_str()) {
                let value = value_to_string(value).unwrap();
                assert!(![&event, &saved, &shape].iter().any(|text| text.contains(&value)), "{key}");
            }
            assert!(shape.contains(key.as_str()), "{key}");
            assert!(key == "avatar" || !event.contains(&format!("\"{key}\"")) && !saved.contains(&format!("\"{key}\"")), "{key}");
        }
        assert!(!saved.contains("zadn.vn") && !saved.contains(UNKNOWN_CONTACT) && !saved.contains("0000003"));
        assert_eq!(friends_shape(&json!({ "7": {}, "code": 1 })), "Friends answer: count=None keys=[\"code\"]");
    }

    #[test]
    fn a_profile_shows_only_what_is_shared() {
        let mut answer = json!({
            "uid": 7, "dpn": " Bạn Thử ", "usr": "banthu", "stt": "Xin chào", "ged": "1", "sdob": "12/08",
            "avt": "http://s240-ava-talk.zadn.vn/a.jpg", "cover": "https://cover-talk.zadn.vn/c.jpg",
            "phone": "84900000000", "phone_status": 1, "type": 9, "account_type": 2,
        });
        let own = parse_profile(&json!({ "profile": answer }), true).unwrap();
        let expected = Profile {
            name: "Bạn Thử".to_string(),
            username: "banthu".to_string(),
            bio: "Xin chào".to_string(),
            gender: "Female",
            birthday: "12/08".to_string(),
            phone: "84900000000".to_string(),
            avatar: "https://s240-ava-talk.zadn.vn/a.jpg".to_string(),
            cover: "https://cover-talk.zadn.vn/c.jpg".to_string(),
            official: true,
            business: true,
        };
        assert_eq!(own, expected);
        // Another person's number never leaves the parser, nor the log line for anyone.
        assert_eq!(parse_profile(&answer, false), Some(Profile { phone: String::new(), ..expected }));
        answer["usr"] = json!("+84 900 000 000");
        assert_eq!(parse_profile(&answer, false).unwrap().username, "");
        let shape = profile_shape(&answer, false);
        assert!(shape.contains("own=false phone=sent phone_status=Some(1) keys=[\"account_type\""), "{shape}");
        assert!(!shape.contains("8490") && !shape.contains("Thử"), "{shape}");

        let bare = json!({
            "dpn": "A", "usr": "null", "stt": 1, "sdob": 0, "phone": "", "cover": "https://example.com/c.jpg",
        });
        let bare_profile = parse_profile(&bare, true).unwrap();
        let shared = [bare_profile.username, bare_profile.bio, bare_profile.birthday, bare_profile.cover];
        assert_eq!(shared.concat() + bare_profile.gender + &bare_profile.phone, "");
        assert!(!bare_profile.official && profile_shape(&bare, true).contains("phone=empty"));
        for (ged, gender) in [(json!(0), "Male"), (json!(2), ""), (Value::Null, "")] {
            assert_eq!(parse_profile(&json!({ "dpn": "A", "ged": ged }), false).unwrap().gender, gender);
        }
        assert_eq!(parse_profile(&json!({ "error": 1 }), true), None);
    }

    #[test]
    fn only_code_102_means_the_session_is_over() {
        let text = |code| refused("test", &MobileResponse { code, message: "No".into(), data: None });
        assert_eq!(text(102), SESSION_OVER);
        assert!([-96, -67, -1, 1].into_iter().all(|code| text(code) == "No"));
    }

    #[test]
    fn wrong_backup_code_shows_the_tries_left() {
        assert_eq!(profile_name(&json!({"uid": 7, "dpn": "Friend"})), "Friend");
        let answer = |code, data| {
            let answer = MobileResponse { code, message: String::new(), data: None };
            backup_key_answer(&answer, Ok(data))
        };
        assert_eq!(answer(0, json!({"backup_key": {"version": 1}})).unwrap()["version"], 1);
        assert!(answer(-210, json!({"attempt_left": 4})).unwrap_err().contains("left: 4"));
        assert!(answer(-210, Value::Null).unwrap_err().ends_with("wrong."));
        assert!(answer(-212, Value::Null).is_err());
        assert!(!answer(-999, Value::Null).unwrap_err().contains("999"));
    }

    #[test]
    fn noised_group_list_decrypts() {
        let uid = 100i64;
        let public_key = 123456789i64;
        let payload = json!({"data": [{"groupId": 900, "name": "Team"}], "hasMoreList": 0});
        let key = md5_hex(format!("{uid}{public_key}").as_bytes());
        let encrypted =
            aes256_cbc_encrypt(serde_json::to_string(&payload).unwrap().as_bytes(), key.as_bytes())
                .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
        let decoded = decrypt_noised_group_data(&encoded, uid, &public_key.to_string()).unwrap();
        let groups = parse_group_infos(&decoded);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "Team");
    }

    #[test]
    fn group_members_are_merged_ordered_and_hidden() {
        let group = |lock: Value| {
            json!({
                "groupId": 900, "creatorId": "3", "totalMembers": 5,
                "admins": [{"id": 2, "dName": "Binh"}, {"id": 3, "dName": "Chi"}],
                "currentMems": [
                    {"id": 1, "dName": "An", "avatar": "https://example.com/a.jpg"},
                    {"id": "2", "dName": "Binh"},
                    {"id": 4, "dName": "", "avatar": "http://s120-ava-talk.zadn.vn/a.jpg"}
                ],
                "setting": lock
            })
        };
        let rows = |list: &GroupMembers| -> Vec<(i64, &'static str)> {
            list.members.iter().map(|member| (member.id, member.role)).collect()
        };

        let open = parse_group_members(&group(json!({"lockViewMember": 0})), 1).unwrap();
        assert_eq!(rows(&open), [(3, "Owner"), (2, "Admin"), (1, ""), (4, "")]);
        assert_eq!((open.received, open.total, open.hidden), (4, 5, false));
        assert_eq!(open.members[3].name, "Unknown contact");

        for lock in [json!({"lockViewMember": 1}), json!("{\"lockViewMember\":1}")] {
            let member = parse_group_members(&group(lock.clone()), 1).unwrap();
            assert_eq!(rows(&member), [(3, "Owner"), (2, "Admin"), (1, "")]);
            assert_eq!((member.received, member.hidden), (4, true));
            let picture = "https://s120-ava-talk.zadn.vn/a.jpg".to_string();
            assert_eq!(member.pictures, HashMap::from([(4, picture)]));
            assert_eq!(parse_group_members(&group(lock.clone()), 2).unwrap().members.len(), 4);
            assert_eq!(parse_group_members(&group(lock), 3).unwrap().members.len(), 4);
        }
        assert!(parse_group_members(&json!({"groupId": 900}), 1).is_none());
    }

    #[test]
    fn noised_group_info_key_includes_the_group_id() {
        let key = md5_hex(b"100900123456789");
        let encrypted = aes256_cbc_encrypt(br#"{"groupId":900}"#, key.as_bytes()).unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
        let decoded = decrypt_noised_group_data(&encoded, 100, "900123456789").unwrap();
        assert_eq!(decoded["groupId"], 900);
    }
}
