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
use serde_json::{Map, Value, json};

const HOST_REGISTER: &str = "https://register.zaloapp.com";
const HOST_CENTRALIZED: &str = "https://centralized.zaloapp.com";
const HOST_CHAT_FEMC: &str = "https://fe-mc.chat.zalo.me";
const HOST_CHAT_PRELOAD: &str = "https://fe-gr-chat.zalo.me";
const HOST_GROUP_API: &str = "https://group.api.zaloapp.com";
const HOST_TAPI: &str = "https://tapi.api.zaloapp.com";
const ZALO_API_KEY: &str = "3bb9d514148ca6dd16ba88d6bff387bf";
const ZALO_API_SECRET: &str = "ab7df2c3573d7f5d3727126670aad414";
const PWD_KEY_PREFIX: &str = "2c55197a0a52c30a16def06d5681b7b3";
const ZCID_AES256_KEY: &[u8; 32] = b"IXX3RM3GABH3NS0AED3VV04N9ABCDA1D";
const ZDK_SECRET: &str = "@#centralize#@";
const ZALO_APP_TYPE: i64 = 2;
const CLIENT_TYPE: i64 = 1;
const ZALO_APP_VERSION: i64 = 261202911;
const DISTRIBUTOR: &str = "GOO";
const ANDROID_MODEL: &str = "SM-G998U";
const ANDROID_NAME: &str = "Samsung SM-G998U";
const ANDROID_OS: &str = "15";
const LANGUAGE: &str = "vi";
const COUNTRY: &str = "VN";
const TIME_ZONE: &str = "+07:00";
const LOG_DISK: &str = r#"{"total_MB":60918,"free_MB":41200}"#;
const MAX_AVATAR_BYTES: usize = 2 * 1024 * 1024;
const MAX_AVATAR_SIDE: u32 = 2048;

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

#[derive(Clone, Debug)]
pub struct ChatSession {
    pub uid: i64,
    pub session_key: String,
    pub zcid: String,
    pub crypt_key: Vec<u8>,
    pub user_agent: String,
}

#[derive(Clone, Debug)]
pub struct GroupInfo {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug)]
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
}

#[derive(Clone, Debug)]
pub struct ChatPreview {
    pub title: String,
    pub preview: String,
    pub last_ts_ms: i64,
    pub thread_id: i64,
    pub is_group: bool,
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
    client: reqwest::Client,
}

impl MobileClient {
    pub fn new() -> Result<Self, String> {
        install_rustls_provider();
        let mut builder = reqwest::Client::builder()
            .https_only(true)
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(35));
        // Shortcut: use bundled Mozilla roots on Android instead of the JVM verifier.
        // Upgrade to system roots if enterprise or user-installed CAs must be trusted.
        builder = builder.tls_certs_only(
            webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .filter_map(|cert| reqwest::Certificate::from_der(cert.as_ref()).ok()),
        );
        Ok(Self {
            client: builder.build().map_err(|e| e.to_string())?,
        })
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
        let response = self
            .client
            .post(format!("{HOST_CENTRALIZED}/id/mobile/android"))
            .header("User-Agent", android_user_agent())
            .form(&body)
            .send()
            .await
            .map_err(|e| format!("Could not register mobile device: {e}"))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| format!("Could not read device response: {e}"))?;
        if !status.is_success() {
            return Err(format!("Zalo device service returned HTTP {status}."));
        }
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Zalo device service returned invalid JSON: {e}"))?;
        let error = parsed.get("error").and_then(Value::as_i64).unwrap_or(-1);
        if error != 0 {
            let message = parsed
                .get("errorMsg")
                .and_then(Value::as_str)
                .unwrap_or("device registration failed");
            return Err(format!("Could not register mobile device: {message}"));
        }
        parsed
            .pointer("/data/deviceId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .ok_or_else(|| "Zalo device service did not return a device ID.".to_string())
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

    pub async fn h5_question(
        &self,
        user_agent: &str,
        secure_url: &str,
        session_token: &str,
    ) -> Result<Value, String> {
        let url = Url::parse(secure_url).map_err(|e| format!("Invalid security-check URL: {e}"))?;
        let host = url
            .host_str()
            .ok_or_else(|| "Security-check URL has no host.".to_string())?;
        let session = url
            .query_pairs()
            .find(|(key, _)| key == "session")
            .map(|(_, value)| value.into_owned())
            .ok_or_else(|| "Security-check URL has no session.".to_string())?;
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
        .await
        .map_err(|e| format!("Security check failed: {e}"))?;
        let text = self
            .h5_post_raw(
                host,
                "/verify/v3/api/seq/get-question",
                user_agent,
                secure_url,
                &cookie,
                &[("session", session.as_str())],
            )
            .await
            .map_err(|e| format!("Could not load security question: {e}"))?;
        serde_json::from_str(&text)
            .map_err(|e| format!("Security question was not valid JSON: {e}"))
    }

    pub async fn h5_answer(
        &self,
        user_agent: &str,
        secure_url: &str,
        session_token: &str,
        question_type: &str,
        answers: &[String],
    ) -> Result<Value, String> {
        let url = Url::parse(secure_url).map_err(|e| format!("Invalid security-check URL: {e}"))?;
        let host = url
            .host_str()
            .ok_or_else(|| "Security-check URL has no host.".to_string())?;
        let session = url
            .query_pairs()
            .find(|(key, _)| key == "session")
            .map(|(_, value)| value.into_owned())
            .ok_or_else(|| "Security-check URL has no session.".to_string())?;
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
            .await
            .map_err(|e| format!("Could not submit security answer: {e}"))?;
        serde_json::from_str(&text)
            .map_err(|e| format!("Security answer was not valid JSON: {e}"))
    }

    /// Sends no cookies, tokens or device headers: the URL comes from server data and may be any host.
    pub async fn fetch_avatar(&self, url: &str) -> Result<image::RgbaImage, String> {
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
            if bytes.len() + chunk.len() > MAX_AVATAR_BYTES {
                return Err("picture is too large".to_string());
            }
            bytes.extend_from_slice(&chunk);
        }
        decode_avatar(&bytes)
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
        let response = self
            .client
            .post(format!("https://{host}{path}"))
            .header("User-Agent", user_agent)
            .header("Referer", referer)
            .header("Cookie", cookie)
            .form(form)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let text = response.text().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}"));
        }
        Ok(text)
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
                .chat_plain_get(chat, HOST_GROUP_API, "/group/list", params, Some(public_key))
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

    pub async fn chat_profile_name(
        &self,
        chat: &ChatSession,
        uid: i64,
    ) -> Result<String, String> {
        let mut params = Map::new();
        params.insert("session_key".into(), json!(chat.session_key));
        params.insert("id".into(), json!(uid.to_string()));
        params.insert("avatarSize".into(), json!("120"));
        params.insert("method".into(), json!("getProfile"));
        let data = self
            .chat_plain_get(chat, HOST_TAPI, "/api/contact/getProfile", params, None)
            .await?;
        let profile = data.get("profile").unwrap_or(&data);
        Ok(text_field(profile, &["displayName", "zaloName", "name"]).unwrap_or_default())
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
        let response = self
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
            .form(&secured)
            .send()
            .await
            .map_err(|e| format!("Chat network error: {e}"))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| format!("Could not read chat response: {e}"))?;
        if !status.is_success() {
            return Err(format!("Zalo chat returned HTTP {status}."));
        }
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Zalo chat returned invalid JSON: {e}"))?;
        let response = MobileResponse::from_json(parsed);
        if response.code != 0 {
            return Err(format!(
                "Zalo chat error {}: {}",
                response.code,
                response.error_text()
            ));
        }
        decode_chat_data(response.data.unwrap_or(Value::Null), &chat.zcid)
    }

    async fn chat_plain_get(
        &self,
        chat: &ChatSession,
        host: &str,
        path: &str,
        params: Map<String, Value>,
        noised_public_key: Option<i64>,
    ) -> Result<Value, String> {
        let secured = apply_api_security(params, &chat.zcid)?;
        let signature = secured
            .get("sig")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let response = self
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
            )
            .send()
            .await
            .map_err(|e| format!("Chat directory network error: {e}"))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| format!("Could not read chat directory response: {e}"))?;
        if !status.is_success() {
            return Err(format!("Zalo chat directory returned HTTP {status}."));
        }
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Zalo chat directory returned invalid JSON: {e}"))?;
        let noised = parsed.get("isNoised").and_then(value_to_i64).unwrap_or(0) == 1;
        let response = MobileResponse::from_json(parsed);
        if response.code != 0 {
            return Err(format!(
                "Zalo chat directory error {}: {}",
                response.code,
                response.error_text()
            ));
        }
        let data = response.data.unwrap_or(Value::Null);
        if noised {
            let public_key = noised_public_key.ok_or_else(|| {
                "Zalo returned a noised directory without a public key.".to_string()
            })?;
            let encoded = data.as_str().ok_or_else(|| {
                "Zalo returned a noised directory in an unexpected shape.".to_string()
            })?;
            return decrypt_noised_group_data(encoded, chat.uid, public_key);
        }
        decode_chat_data(data, &chat.zcid)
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
        let response = request
            .header("User-Agent", &device.user_agent)
            .header("Accept", "*/*")
            .header("Accept-Language", "vi-VN,vi;q=0.9")
            .header("zcid", zcid_without_prefix(&device.zcid))
            .header("v", "v2")
            .header("retry", "0")
            .send()
            .await
            .map_err(|e| format!("Network error while contacting Zalo: {e}"))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| format!("Could not read Zalo response: {e}"))?;
        if !status.is_success() {
            return Err(format!("Zalo returned HTTP {status}."));
        }
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|e| format!("Zalo returned invalid JSON: {e}"))?;
        Ok(MobileResponse::from_json(parsed))
    }
}

impl MobileResponse {
    fn from_json(value: Value) -> Self {
        let code = value
            .get("error_code")
            .or_else(|| value.get("errorCode"))
            .or_else(|| value.get("e"))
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

    pub fn error_text(&self) -> String {
        if self.message.is_empty() {
            format!("Zalo returned error {}.", self.code)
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
        code => Some(text_field(value, &["error_message"]).unwrap_or_else(|| match code {
            Some(code) => format!("Zalo rejected the answer (code {code})."),
            None => "Zalo rejected the answer.".to_string(),
        })),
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
fn decode_avatar(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_AVATAR_SIDE);
    limits.max_image_height = Some(MAX_AVATAR_SIDE);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| e.to_string())?;
    Ok(picture.thumbnail(160, 160).to_rgba8())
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

pub fn normalize_phone(phone: &str) -> String {
    let trimmed = phone.trim();
    let digits: String = trimmed
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .collect();
    if trimmed.starts_with('+') {
        return format!("+{digits}");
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

fn unix_ms() -> u64 {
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

fn zcid_without_prefix(zcid: &str) -> &str {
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

fn encrypt_params(params: &Map<String, Value>, zcid: &str) -> Result<String, String> {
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

fn generate_sig(params: &Map<String, Value>) -> String {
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

fn md5_hex(data: &[u8]) -> String {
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

fn value_to_i64(value: &Value) -> Option<i64> {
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

fn decode_chat_data(data: Value, zcid: &str) -> Result<Value, String> {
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

fn decrypt_noised_group_data(encoded: &str, uid: i64, public_key: i64) -> Result<Value, String> {
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| "Zalo group list was not valid Base64.".to_string())?;
    let key = md5_hex(format!("{uid}{public_key}").as_bytes());
    let plain = aes256_cbc_decrypt(&ciphertext, key.as_bytes())?;
    value_from_bytes(&plain)
        .ok_or_else(|| "Could not decode the Zalo group list.".to_string())
}

fn value_from_bytes(bytes: &[u8]) -> Option<Value> {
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
    raw.into_iter()
        .filter_map(|item| {
            let id = i64_field(item, &["groupId", "group_id", "grid", "id"])?;
            let name = text_field(item, &["name", "groupName", "displayName"])
                .unwrap_or_else(|| format!("Group {id}"));
            (id > 0).then_some(GroupInfo { id, name })
        })
        .collect()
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
                || object.contains_key("dName");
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

fn parse_chat_item(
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
    if kind_lower.contains("reaction")
        || kind_lower.contains("typing")
        || kind_lower.contains("delivered")
        || kind_lower.contains("seen")
    {
        return None;
    }
    let from_uid = map_i64(inner, &["fromU", "uidFrom", "src", "si"])
        .or_else(|| map_i64(item_object, &["fromU", "uidFrom", "src", "si"]))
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
    let id = map_i64(inner, &["id", "msgId", "globalMsgId", "gmi"])
        .or_else(|| map_i64(item_object, &["id", "msgId", "globalMsgId", "gmi"]))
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
    let sender_name = map_text(inner, &["fromD", "dName"])
        .or_else(|| map_text(item_object, &["fromD", "dName"]))
        .unwrap_or_default();
    let is_self = from_uid > 0 && from_uid == self_uid;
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
        sender_name,
        text,
        kind,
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
    let group_names: HashMap<i64, String> =
        groups.iter().map(|group| (group.id, group.name.clone())).collect();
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
        let title = if last.is_group {
            group_names
                .get(&thread_id)
                .cloned()
                .unwrap_or_else(|| format!("Group {thread_id}"))
        } else {
            messages
                .iter()
                .rev()
                .find(|message| !message.is_self && !message.sender_name.trim().is_empty())
                .map(|message| message.sender_name.trim().to_string())
                .unwrap_or_else(|| format!("UID {thread_id}"))
        };
        previews.push(ChatPreview {
            title,
            preview: chat_preview_text(last),
            last_ts_ms: last.ts_ms,
            thread_id,
            is_group: last.is_group,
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
    let text = message.text.trim();
    if !text.is_empty() {
        return text.chars().take(160).collect::<String>().replace('\n', " ");
    }
    let kind = message.kind.to_ascii_lowercase();
    match kind.as_str() {
        "webchat" => "[Message]",
        "chat.photo" | "photo" => "[Photo]",
        "chat.sticker" | "sticker" => "[Sticker]",
        "chat.voice" | "voice" => "[Voice message]",
        "chat.video" | "video" => "[Video]",
        "chat.file" | "file" => "[File]",
        "chat.link" | "link" => "[Link]",
        "chat.location" | "location" => "[Location]",
        "" => "[Message]",
        _ => "[Attachment]",
    }
    .to_string()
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

fn i64_field(value: &Value, keys: &[&str]) -> Option<i64> {
    let object = value.as_object()?;
    map_i64(object, keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_normalization() {
        assert_eq!(normalize_phone("0912345678"), "+84912345678");
        assert_eq!(normalize_phone("+84 912 345 678"), "+84912345678");
        assert_eq!(normalize_phone("84912345678"), "+84912345678");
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
    fn h5_rejection_explains_the_code() {
        let reason = |code: i64, message: &str| {
            h5_rejection(&json!({"error_code": code, "error_message": message}))
        };
        assert_eq!(reason(-1003, "").as_deref(), Some("Wrong answer."));
        assert_eq!(reason(-5, "Expired").as_deref(), Some("Expired"));
        assert_eq!(reason(-5, "").as_deref(), Some("Zalo rejected the answer (code -5)."));
        assert_eq!(reason(0, "Thành công"), None);
    }

    #[test]
    fn avatar_decoding_shrinks_and_rejects_bad_images() {
        let png = |width, height| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            image::RgbaImage::new(width, height)
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            bytes.into_inner()
        };
        assert_eq!(decode_avatar(&png(320, 320)).unwrap().dimensions(), (160, 160));
        assert!(decode_avatar(&png(MAX_AVATAR_SIDE + 1, 1)).is_err());
        assert!(decode_avatar(b"<html>not a picture</html>").is_err());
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

        let previews = build_chat_previews(
            messages,
            &[GroupInfo {
                id: 900,
                name: "Team".to_string(),
            }],
            50,
        );
        assert_eq!(previews.len(), 2);
        let direct = previews
            .iter()
            .find(|preview| preview.thread_id == 200)
            .unwrap();
        assert_eq!(direct.title, "An");
        assert_eq!(direct.preview, "my reply");
        let group = previews
            .iter()
            .find(|preview| preview.thread_id == 900)
            .unwrap();
        assert_eq!(group.title, "Team");
        assert_eq!(group.preview, "group hello");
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
    fn noised_group_list_decrypts() {
        let uid = 100i64;
        let public_key = 123456789i64;
        let payload = json!({"data": [{"groupId": 900, "name": "Team"}], "hasMoreList": 0});
        let key = md5_hex(format!("{uid}{public_key}").as_bytes());
        let encrypted =
            aes256_cbc_encrypt(serde_json::to_string(&payload).unwrap().as_bytes(), key.as_bytes())
                .unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(encrypted);
        let decoded = decrypt_noised_group_data(&encoded, uid, public_key).unwrap();
        let groups = parse_group_infos(&decoded);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "Team");
    }
}
