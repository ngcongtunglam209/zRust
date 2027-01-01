//! Zalo's chat socket: tells the app that something new arrived, and carries one-to-one messages.

use std::time::Duration;

use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral},
    rand::SystemRandom,
};
use base64::Engine as _;
use serde_json::Value;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, sleep_until, timeout},
};

use crate::mobile::{ANDROID_MODEL, CLIENT_TYPE, ZALO_APP_VERSION, i64_field, value_from_bytes};

const BODY_KEY: &[u8; 32] = b"P1BL2G5I7NJD2H3JAUD554G7645PH54F";
const CHECKSUM_MAGIC: u32 = 0x6CE7_DAA0;
const HEADER_LEN: usize = 23;
const NONCE_LEN: usize = 12;
/// AES-GCM tag plus nonce, both sent after the ciphertext.
const SEAL_LEN: usize = 16 + NONCE_LEN;
const MAX_FRAME: usize = 1024 * 1024;
const NETWORK_TIMEOUT: Duration = Duration::from_secs(8);
const PING_EVERY: Duration = Duration::from_secs(25);
const IDLE_LIMIT: Duration = Duration::from_secs(60);

const CMD_AUTH: u16 = 1;
const CMD_PING: u16 = 2;
pub const CMD_MISSED: u16 = 121;
const CMD_REACTION: u16 = 1780;
const CMD_MISSED_REACTIONS: u16 = 1782;
const CMD_GROUP_REACTION: u16 = 1785;
const CMD_MISSED_GROUP_REACTIONS: u16 = 1787;
/// Most messages Zalo puts in one `CMD_MISSED` answer, and reactions in one frame.
pub const MISSED_PAGE: usize = 50;

#[derive(Clone)]
pub struct SocketConfig {
    key_id: String,
    key: [u8; 32],
    servers: Vec<Server>,
}

#[derive(Clone)]
struct Server {
    host: String,
    port: u16,
    public_key: [u8; 32],
}

impl SocketConfig {
    /// Reads `keySet` and `socketServers` from the login response.
    pub fn from_session(data: &Value) -> Option<Self> {
        let key_set = data.get("keySet")?;
        let key_id = key_set.get("keySetId")?.as_str()?.trim().to_string();
        let key = decode_key(key_set.get("keySetValue")?)?;
        let servers: Vec<Server> = data
            .get("socketServers")?
            .as_array()?
            .iter()
            .filter_map(|server| {
                let port = server.get("port")?;
                Some(Server {
                    host: server.get("host")?.as_str()?.to_string(),
                    port: port
                        .as_u64()
                        .or_else(|| port.as_str()?.parse().ok())
                        .and_then(|port| u16::try_from(port).ok())?,
                    public_key: decode_key(server.get("pubKey")?)?,
                })
            })
            .collect();
        (!servers.is_empty() && (1..=255).contains(&key_id.len())).then_some(Self {
            key_id,
            key,
            servers,
        })
    }
}

fn decode_key(value: &Value) -> Option<[u8; 32]> {
    base64::engine::general_purpose::STANDARD
        .decode(value.as_str()?.trim())
        .ok()?
        .try_into()
        .ok()
}

#[derive(Debug, PartialEq)]
pub enum SocketError {
    /// Zalo refused this session; retrying the same credentials will not help.
    Rejected(i32),
    Lost(String),
}

fn lost(context: &str) -> impl FnOnce(std::io::Error) -> SocketError + '_ {
    move |error| SocketError::Lost(format!("{context}: {error}"))
}

pub struct ChatSocket {
    stream: TcpStream,
    key: [u8; 32],
    /// Shared with this server for signing in.
    sign_in_key: [u8; 32],
    uid: u32,
    seq: u32,
    next_ping: Instant,
    last_inbound: Instant,
}

impl ChatSocket {
    /// `attempt` rotates the server list so one bad server cannot block every retry.
    pub async fn connect(
        config: &SocketConfig,
        uid: i64,
        session_key: &str,
        imei: &str,
        attempt: usize,
    ) -> Result<Self, SocketError> {
        let mut last_error = String::new();
        for index in 0..config.servers.len().min(5) {
            let server = &config.servers[(attempt + index) % config.servers.len()];
            let connecting = TcpStream::connect((server.host.as_str(), server.port));
            match timeout(NETWORK_TIMEOUT, connecting).await {
                Ok(Ok(stream)) => {
                    let mut socket = Self {
                        stream,
                        key: config.key,
                        sign_in_key: [0; 32],
                        uid: uid as u32,
                        seq: 1,
                        next_ping: Instant::now() + PING_EVERY,
                        last_inbound: Instant::now(),
                    };
                    timeout(
                        NETWORK_TIMEOUT,
                        socket.authenticate(config, server, session_key, imei),
                    )
                    .await
                    .map_err(|_| SocketError::Lost("Zalo did not answer sign-in".into()))??;
                    return Ok(socket);
                }
                Ok(Err(error)) => last_error = error.to_string(),
                Err(_) => last_error = "timed out".into(),
            }
        }
        Err(SocketError::Lost(format!("could not connect: {last_error}")))
    }

    async fn authenticate(
        &mut self,
        config: &SocketConfig,
        server: &Server,
        session_key: &str,
        imei: &str,
    ) -> Result<(), SocketError> {
        let frame = build_frame(CMD_AUTH, 5, 1, None, self.seq, self.uid, &auth_body(session_key, imei));
        let mut wire = format!(
            "GET/HTTP/1.1\r\nHost: {}\r\nUser-Agent: Mozilla/5.0\r\n\r\n",
            server.host
        )
        .into_bytes();
        let (sealed, sign_in_key) =
            seal_auth(&frame, config, &server.public_key).map_err(SocketError::Lost)?;
        wire.extend(sealed);
        self.sign_in_key = sign_in_key;
        self.stream.write_all(&wire).await.map_err(lost("sign-in"))?;
        loop {
            let frame = self.read_frame().await?;
            if frame.cmd == CMD_AUTH {
                return match frame.code {
                    0 => Ok(()),
                    code => Err(SocketError::Rejected(code)),
                };
            }
        }
    }

    /// The next frame, or the value of `wake` once it is ready. Sends pings while it waits.
    pub async fn next<T>(
        &mut self,
        wake: impl Future<Output = T>,
    ) -> Result<Event<T>, SocketError> {
        tokio::pin!(wake);
        loop {
            let mut probe = [0];
            // Only the peek is cancelled by the other branches, so a frame is never left half-read.
            tokio::select! {
                ready = self.stream.peek(&mut probe) => {
                    ready.map_err(lost("read"))?;
                    let frame = timeout(NETWORK_TIMEOUT, self.read_frame())
                        .await
                        .map_err(|_| SocketError::Lost("a message stalled".into()))??;
                    self.last_inbound = Instant::now();
                    if frame.cmd != CMD_PING {
                        return Ok(Event::Frame(frame));
                    }
                }
                value = &mut wake => return Ok(Event::Woken(value)),
                _ = sleep_until(self.next_ping) => {}
            }
            if self.next_ping <= Instant::now() {
                self.ping().await?;
            }
        }
    }

    async fn ping(&mut self) -> Result<(), SocketError> {
        if self.last_inbound.elapsed() > IDLE_LIMIT {
            return Err(SocketError::Lost("Zalo stopped answering".into()));
        }
        let mut body = vec![1, 2];
        body.extend(((crate::mobile::unix_ms() / 1000) as u32).to_le_bytes());
        self.send(CMD_PING, 2, 1, None, &body).await?;
        self.next_ping = Instant::now() + PING_EVERY;
        Ok(())
    }

    /// Asks for what is newer than `after_id`; the answer is pushed with the same `cmd`. One-to-one
    /// messages are `CMD_MISSED`, with the `sub_cmd` 1 for the first request and then 0.
    pub async fn request_missed(&mut self, cmd: u16, sub_cmd: u8, after_id: i64) -> Result<(), SocketError> {
        let mut body = after_id.to_le_bytes().to_vec();
        body.push(MISSED_PAGE as u8);
        self.send(cmd, sub_cmd, 0, None, &body).await
    }

    /// Sends a message; Zalo's receipt for it carries the returned sequence number.
    pub async fn send_message(
        &mut self,
        to: Recipient,
        message: &OutgoingBody,
    ) -> Result<u32, SocketError> {
        self.send(message.cmd, message.sub_cmd, 1, Some(to), &message.body).await?;
        Ok(self.seq)
    }

    /// Asks Zalo something about the account, or about a message in the chat `to`; the answer carries
    /// the returned sequence number.
    pub async fn request(
        &mut self,
        to: Option<Recipient>,
        request: &OutgoingBody,
    ) -> Result<u32, SocketError> {
        self.send(request.cmd, request.sub_cmd, 0, to, &request.body).await?;
        Ok(self.seq)
    }

    async fn send(
        &mut self,
        cmd: u16,
        sub_cmd: u8,
        need_ack: u8,
        to: Option<Recipient>,
        body: &[u8],
    ) -> Result<(), SocketError> {
        self.seq += 1;
        let frame = build_frame(cmd, sub_cmd, need_ack, to, self.seq, self.uid, body);
        let sealed = seal(&self.key, &frame[5..]).map_err(SocketError::Lost)?;
        let mut wire = ((5 + sealed.len()) as u32).to_le_bytes().to_vec();
        wire.push(4);
        wire.extend(sealed);
        timeout(NETWORK_TIMEOUT, self.stream.write_all(&wire))
            .await
            .map_err(|_| SocketError::Lost("sending timed out".into()))?
            .map_err(lost("send"))
    }

    async fn read_frame(&mut self) -> Result<Frame, SocketError> {
        let mut header = [0; 5];
        self.stream.read_exact(&mut header).await.map_err(lost("read"))?;
        // Zalo may answer the HTTP-looking preamble before the first real frame.
        if header.starts_with(b"HTTP") {
            let mut reply = header.to_vec();
            while !reply.ends_with(b"\r\n\r\n") {
                if reply.len() > 16 * 1024 {
                    return Err(SocketError::Lost("unexpected HTTP reply".into()));
                }
                reply.push(self.stream.read_u8().await.map_err(lost("read"))?);
            }
            self.stream.read_exact(&mut header).await.map_err(lost("read"))?;
        }
        let len = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        if !(HEADER_LEN + SEAL_LEN..=MAX_FRAME).contains(&len) {
            return Err(SocketError::Lost(format!("bad frame length {len}")));
        }
        let mut body = vec![0; len - header.len()];
        self.stream.read_exact(&mut body).await.map_err(lost("read"))?;
        // Types 5 and 6 are 3 and 4 under the sign-in key: Zalo refuses a key set it cannot use that way.
        let (wire_type, key) = match header[4] {
            wire_type @ 5..=6 => (wire_type - 2, &self.sign_in_key),
            wire_type => (wire_type, &self.key),
        };
        open_frame(wire_type, body, key).map_err(SocketError::Lost)
    }
}

pub enum Event<T> {
    Frame(Frame),
    Woken(T),
}

#[derive(Clone, Copy)]
pub struct Recipient {
    pub id: u32,
    pub is_group: bool,
    /// Chosen by the sender.
    pub message_id: i64,
}

pub struct OutgoingBody {
    pub cmd: u16,
    pub sub_cmd: u8,
    pub body: Vec<u8>,
}

/// No `Debug`: `body` can hold message text.
pub struct Frame {
    pub cmd: u16,
    pub sub_cmd: u8,
    pub seq: u32,
    pub code: i32,
    /// Answers one of our own frames, which has the same `seq`.
    pub is_answer: bool,
    /// The answer that confirms a sent message.
    pub is_receipt: bool,
    /// Sender, recipient and message ID, or 0 when the header has none.
    pub from: i64,
    pub to: i64,
    pub id: i64,
    /// `Null` when it is not JSON.
    pub body: Value,
}

fn build_frame(
    cmd: u16,
    sub_cmd: u8,
    need_ack: u8,
    to: Option<Recipient>,
    seq: u32,
    uid: u32,
    body: &[u8],
) -> Vec<u8> {
    const SOURCE_TYPE: u8 = 3;
    let msg_type = if to.is_some() { 2 } else { 1 };
    let to = to.map(|to| (to.id, if to.is_group { 4u8 } else { 3 }, to.message_id));
    let len = (HEADER_LEN + if to.is_some() { 13 } else { 0 } + body.len()) as u32;
    let (to_id, to_type, message_id) = to.unwrap_or_default();
    let checksum = [
        need_ack as u32,
        msg_type as u32,
        seq,
        uid,
        SOURCE_TYPE as u32,
        cmd as u32,
        sub_cmd as u32,
        to_id,
        to_type as u32,
        message_id as u32,
    ]
    .into_iter()
    .fold(0u32, u32::wrapping_add)
        ^ CHECKSUM_MAGIC;
    let mut frame = Vec::with_capacity(len as usize);
    frame.extend(len.to_le_bytes());
    frame.push(2);
    frame.extend(checksum.to_le_bytes());
    frame.extend([need_ack, msg_type]);
    frame.extend(seq.to_le_bytes());
    frame.extend(uid.to_le_bytes());
    frame.push(SOURCE_TYPE);
    frame.extend(cmd.to_le_bytes());
    frame.push(sub_cmd);
    if to.is_some() {
        frame.extend(to_id.to_le_bytes());
        frame.push(to_type);
        frame.extend(message_id.to_le_bytes());
    }
    frame.extend(mask_body(body, len, uid));
    frame
}

/// Masks or unmasks a body; `len` is the whole frame's length.
fn mask_body(body: &[u8], len: u32, uid: u32) -> Vec<u8> {
    let (len, uid) = (len.to_le_bytes(), uid.to_le_bytes());
    body.iter()
        .enumerate()
        .map(|(index, byte)| {
            let index = index % BODY_KEY.len();
            byte ^ BODY_KEY[index] ^ len[index % 4] ^ uid[index % 4]
        })
        .collect()
}

fn auth_body(session_key: &str, imei: &str) -> Vec<u8> {
    let mut body = vec![CLIENT_TYPE as u8];
    body.extend(0u32.to_le_bytes());
    body.extend(1u16.to_le_bytes()); // network type: Wi-Fi
    body.extend((ZALO_APP_VERSION as u32).to_le_bytes());
    body.push(1);
    let mut text = |value: &str, gap: usize| {
        body.extend((value.len() as u16).to_le_bytes());
        body.extend(value.as_bytes());
        body.extend(std::iter::repeat_n(0, gap));
    };
    text(ANDROID_MODEL, 0);
    text(imei, 6);
    text(session_key, 0);
    body
}

/// Ciphertext, tag, then nonce.
fn seal(key: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    let nonce: [u8; NONCE_LEN] = rand::random();
    let mut data = plain.to_vec();
    aead_key(key)?
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data)
        .map_err(|_| "could not encrypt a frame".to_string())?;
    data.extend(nonce);
    Ok(data)
}

fn aead_key(key: &[u8]) -> Result<LessSafeKey, String> {
    UnboundKey::new(&AES_256_GCM, key)
        .map(LessSafeKey::new)
        .map_err(|_| "invalid socket key".to_string())
}

/// AES-256-GCM with the nonce after the ciphertext and tag.
pub fn open(key: &[u8], mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    let split = data
        .len()
        .checked_sub(NONCE_LEN)
        .ok_or_else(|| "short frame".to_string())?;
    let nonce = Nonce::try_assume_unique_for_key(&data.split_off(split))
        .map_err(|_| "bad nonce".to_string())?;
    let len = aead_key(key)?
        .open_in_place(nonce, Aad::empty(), &mut data)
        .map_err(|_| "could not decrypt a frame".to_string())?
        .len();
    data.truncate(len);
    Ok(data)
}

/// Sign-in is sealed twice: with the session's key set, then with an X25519 key shared with the server,
/// which is returned too.
fn seal_auth(
    frame: &[u8],
    config: &SocketConfig,
    server_key: &[u8; 32],
) -> Result<(Vec<u8>, [u8; 32]), String> {
    let mut inner = seal(&config.key, &frame[5..])?;
    inner.extend(config.key_id.as_bytes());
    inner.push(config.key_id.len() as u8);

    let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new())
        .map_err(|_| "could not create a socket key".to_string())?;
    let public = private
        .compute_public_key()
        .map_err(|_| "could not create a socket key".to_string())?;
    let (sealed, shared) = agree_ephemeral(
        private,
        UnparsedPublicKey::new(&X25519, server_key),
        "invalid server key".to_string(),
        |shared| {
            let key = shared.try_into().map_err(|_| "invalid shared key".to_string())?;
            Ok((seal(shared, &inner)?, key))
        },
    )?;
    let mut wire = ((5 + sealed.len() + 64) as u32).to_le_bytes().to_vec();
    wire.push(8);
    wire.extend(sealed);
    wire.extend(public.as_ref());
    wire.extend(server_key);
    Ok((wire, shared))
}

fn open_frame(wire_type: u8, body: Vec<u8>, key: &[u8]) -> Result<Frame, String> {
    if !matches!(wire_type, 3 | 4) {
        return Err(format!("unexpected frame type {wire_type}"));
    }
    // Offsets are 5 lower than in `build_frame`: length and version stay outside the encryption.
    let plain = open(key, body)?;
    let msg_type = *plain.get(5).ok_or("short frame")?;
    let cmd = plain.get(15..17).ok_or("short frame")?;
    let u32_at = |at: usize| {
        let bytes = plain.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let uid = u32_at(10).ok_or("short frame")?;
    let is_answer = matches!(msg_type, 3 | 4);
    let is_message = msg_type == 2;
    let body = plain.get(if is_message { 31 } else if is_answer { 22 } else { 18 }..).unwrap_or(&[]);
    let body = if wire_type == 4 {
        value_from_bytes(&mask_body(body, (5 + plain.len()) as u32, uid))
    } else {
        value_from_bytes(body)
    };
    let id = plain.get(23..31).filter(|_| is_message).and_then(|id| id.try_into().ok());
    Ok(Frame {
        cmd: u16::from_le_bytes([cmd[0], cmd[1]]),
        sub_cmd: plain.get(17).copied().unwrap_or(0),
        seq: u32_at(6).ok_or("short frame")?,
        code: u32_at(18).filter(|_| is_answer).unwrap_or(0) as i32,
        is_answer,
        is_receipt: msg_type == 4,
        from: if is_answer { 0 } else { uid as i64 },
        to: u32_at(18).filter(|_| is_message).unwrap_or(0) as i64,
        id: id.map_or(0, i64::from_le_bytes),
        body: body.unwrap_or(Value::Null),
    })
}

/// Reads the frame that Zalo sent through Firebase because no chat socket was open.
pub fn frame_from_push(content: &str, own_id: i64) -> Option<Frame> {
    let push: Value = serde_json::from_str(content).ok()?;
    let number = |key: &str| i64_field(&push, &[key]);
    if number("userId")? != own_id {
        return None;
    }
    let from = u32::try_from(number("sourceId")?).ok()?;
    let body = base64::engine::general_purpose::STANDARD
        .decode(push["data"].as_str()?.split_whitespace().collect::<String>())
        .ok()?;
    Some(Frame {
        cmd: number("cmd")?.try_into().ok()?,
        sub_cmd: 0,
        seq: 0,
        code: 0,
        is_answer: false,
        is_receipt: false,
        from: from.into(),
        to: number("destId").unwrap_or(0),
        id: 0,
        body: value_from_bytes(&mask_body(&body, number("sizeFrame")?.try_into().ok()?, from))?,
    })
}

/// Commands that mean a conversation changed; typing, seen and delivery updates are not here.
pub fn is_message_command(cmd: u16) -> bool {
    matches!(
        cmd,
        101 | 113
            | 201
            | 207
            | 224
            | 245
            | 501
            | 504
            | 521
            | 600
            | 602..=605
            | CMD_REACTION
            | CMD_MISSED_REACTIONS
            | CMD_GROUP_REACTION
            | CMD_MISSED_GROUP_REACTIONS
            | 1991..=1993
            | 10109
            | 10207
            | 10209
    )
}

/// Commands that tell what the user read on another device.
pub fn is_read_command(cmd: u16) -> bool {
    matches!(cmd, 109 | 135)
}

/// Our own recalls, and so the answers to them.
pub fn is_recall_command(cmd: u16) -> bool {
    matches!(cmd, 114 | 204)
}

/// Commands that carry one-to-one messages. Zalo leaves these messages out of the inbox reload.
pub fn is_one_to_one_command(cmd: u16) -> bool {
    matches!(cmd, 101 | 113 | CMD_MISSED | CMD_REACTION | CMD_MISSED_REACTIONS | 10109)
}

/// Commands that bring what was missed, a page at a time.
pub fn has_missed_pages(cmd: u16) -> bool {
    matches!(cmd, CMD_MISSED | CMD_MISSED_REACTIONS | CMD_MISSED_GROUP_REACTIONS)
}

/// Commands that carry only reactions.
pub fn is_reaction_command(cmd: u16) -> bool {
    matches!(cmd, CMD_REACTION | CMD_MISSED_REACTIONS | CMD_GROUP_REACTION | CMD_MISSED_GROUP_REACTIONS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::agreement::{PrivateKey, agree};
    use serde_json::json;
    use tokio::net::TcpListener;

    const UID: u32 = 462_000_123;

    #[test]
    fn frame_matches_reference_vector() {
        let mut body = vec![1, 2];
        body.extend(1_700_000_000u32.to_le_bytes());
        assert_eq!(
            hex::encode(build_frame(2, 2, 1, None, 7, UID, &body)),
            "1d00000002ab4a6e77010107000000fb8f891b03020002b7bccba687ad"
        );
    }

    #[test]
    fn reads_a_push_only_for_its_own_account() {
        let masked = mask_body(br#"{"data":{"id":5}}"#, 40, 77);
        let push = |user: &str| {
            let data = base64::engine::general_purpose::STANDARD.encode(&masked);
            json!({"cmd": 402, "sourceId": 77, "destId": UID, "sizeFrame": 40, "userId": user, "data": data}).to_string()
        };
        let frame = frame_from_push(&push(&UID.to_string()), UID.into()).unwrap();
        assert_eq!((frame.cmd, frame.from, frame.to), (402, 77, UID.into()));
        assert_eq!(frame.body["data"]["id"], 5);
        assert!(frame_from_push(&push("1"), UID.into()).is_none());
        assert!(frame_from_push("{}", UID.into()).is_none());
    }

    #[test]
    fn message_frame_matches_reference_vector() {
        let to = |is_group| Some(Recipient { id: 77, is_group, message_id: 1_700_000_000_123 });
        assert_eq!(
            hex::encode(build_frame(201, 1, 1, to(true), 7, UID, b"hi")),
            "26000000023e238987010207000000fb8f891b03c900014d000000047b68e5cf8b010000e5d7"
        );
        assert_eq!(
            hex::encode(build_frame(113, 41, 1, to(false), 7, UID, b"hi")),
            "2600000002cd238987010207000000fb8f891b037100294d000000037b68e5cf8b010000e5d7"
        );
        // A recall names a chat too, but asks for no receipt.
        let recall = build_frame(114, 2, 0, to(false), 7, UID, b"hi");
        assert_eq!((recall[9], recall[10], recall[23]), (0, 2, 77));
    }

    #[test]
    fn config_skips_servers_without_a_usable_key() {
        let key = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        let data = json!({
            "keySet": {"keySetId": "abc", "keySetValue": key},
            "socketServers": [
                {"host": "a", "port": 443, "pubKey": ""},
                {"host": "b", "port": "8443", "pubKey": key},
            ]
        });
        let config = SocketConfig::from_session(&data).unwrap();
        assert_eq!(config.servers.len(), 1);
        assert_eq!((config.servers[0].host.as_str(), config.servers[0].port), ("b", 8443));
        assert!(SocketConfig::from_session(&json!({"socketServers": []})).is_none());
    }

    /// A frame as the server sends it.
    fn server_frame(cmd: u16, msg_type: u8, code: i32, key: &[u8]) -> Vec<u8> {
        let mut frame = build_frame(cmd, 0, 1, None, 1, UID, &[]);
        frame[10] = msg_type;
        frame.extend(code.to_le_bytes());
        server_wire(&frame, key)
    }

    fn server_message(body: &[u8], key: &[u8]) -> Vec<u8> {
        let to = Recipient { id: 77, is_group: false, message_id: 9_000_000_001 };
        server_wire(&build_frame(101, 0, 1, Some(to), 1, UID, body), key)
    }

    fn server_wire(frame: &[u8], key: &[u8]) -> Vec<u8> {
        let sealed = seal(key, &frame[5..]).unwrap();
        let mut wire = ((5 + sealed.len()) as u32).to_le_bytes().to_vec();
        wire.push(4);
        wire.extend(sealed);
        wire
    }

    async fn next_frame(socket: &mut ChatSocket) -> Result<Frame, SocketError> {
        match socket.next(std::future::pending::<()>()).await? {
            Event::Frame(frame) => Ok(frame),
            Event::Woken(()) => unreachable!(),
        }
    }

    /// With `knows_keys` false the server answers the sign-in as if it could not use the key set.
    async fn talk_to_server(auth_code: i32, knows_keys: bool) -> Result<u16, SocketError> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_key = PrivateKey::generate(&X25519).unwrap();
        let public_key: [u8; 32] =
            server_key.compute_public_key().unwrap().as_ref().try_into().unwrap();
        let config = SocketConfig {
            key_id: "key-set".into(),
            key: [9; 32],
            servers: vec![Server {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                public_key,
            }],
        };
        let key = config.key;
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = Vec::new();
            while !preamble.ends_with(b"\r\n\r\n") {
                preamble.push(stream.read_u8().await.unwrap());
            }
            let len = stream.read_u32_le().await.unwrap() as usize;
            let mut wire = vec![0; len - 4];
            stream.read_exact(&mut wire).await.unwrap();
            assert_eq!(wire.remove(0), 8);
            assert_eq!(wire.split_off(wire.len() - 32), public_key);
            let client_key = wire.split_off(wire.len() - 32);
            let (mut inner, shared) = agree(
                &server_key,
                UnparsedPublicKey::new(&X25519, client_key),
                String::new(),
                |shared| Ok((open(shared, wire)?, shared.to_vec())),
            )
            .unwrap();
            assert_eq!(inner.pop(), Some(7));
            assert_eq!(inner.split_off(inner.len() - 7), b"key-set");
            assert_eq!(
                open(&key, inner).unwrap(),
                build_frame(CMD_AUTH, 5, 1, None, 1, UID, &auth_body("session", "imei"))[5..]
            );

            let mut reply = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
            let mut answer = server_frame(CMD_AUTH, 3, auth_code, if knows_keys { &key } else { &shared });
            answer[4] = if knows_keys { 4 } else { 6 };
            reply.extend(answer);
            reply.extend(server_frame(CMD_PING, 1, 0, &key));
            reply.extend(server_frame(201, 4, 0, &key));
            reply.extend(server_frame(501, 1, 0, &key));
            reply.extend(server_message(br#"{"msg":"hi"}"#, &key));
            stream.write_all(&reply).await.unwrap();
            stream // keeps the connection open
        });
        let mut socket =
            ChatSocket::connect(&config, UID as i64, "session", "imei", 0).await?;
        let receipt = next_frame(&mut socket).await?;
        assert_eq!((receipt.cmd, receipt.seq, receipt.is_receipt), (201, 1, true));
        let first = next_frame(&mut socket).await?.cmd;
        let message = next_frame(&mut socket).await?;
        assert!(!message.is_answer);
        assert_eq!((message.from, message.to, message.id), (UID as i64, 77, 9_000_000_001));
        assert_eq!(message.body, json!({"msg": "hi"}));
        let woken = socket.next(tokio::time::sleep(Duration::from_millis(20))).await?;
        assert!(matches!(woken, Event::Woken(())));
        drop(server.await.unwrap());
        assert!(next_frame(&mut socket).await.is_err());
        Ok(first)
    }

    #[test]
    fn socket_signs_in_and_reports_pushes() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        assert_eq!(runtime.block_on(talk_to_server(0, true)), Ok(501));
        assert_eq!(runtime.block_on(talk_to_server(102, true)), Err(SocketError::Rejected(102)));
        assert_eq!(runtime.block_on(talk_to_server(-67, false)), Err(SocketError::Rejected(-67)));
    }
}
