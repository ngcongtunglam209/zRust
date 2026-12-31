//! One-to-one voice calls: the commands on the chat socket and the state of one call.
//!
//! Read from the APK. Only outgoing calls were tried against Zalo; APK_ANALYSIS.md says what is proven. Nothing here
//! opens a connection. `Line` in `app_core.rs` drives a `Call`: it sends the bodies the call returns and
//! signs in to the relay while it is `SigningIn`.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::mobile::i64_field;
use crate::relay::{MASTER_LEN, Party, Srtp, expand_key, push_text};
use crate::socket::{Frame, OutgoingBody};

const CMD_REQUEST: u16 = 401;
/// The callee's answer when sent, a new call when received.
const CMD_ANSWER: u16 = 402;
/// The callee's answer, as the caller receives it.
const CMD_ANSWERED: u16 = 403;
const CMD_CANCEL: u16 = 405;
const CMD_RINGING: u16 = 407;
const CMD_CONFIRM: u16 = 408;
const CMD_END: u16 = 409;
/// The call reached the other phone.
const CMD_REACHED: u16 = 415;
const CMD_OFFER: u16 = 416;

const ANSWER_ACCEPT: u8 = 0;
const ANSWER_BUSY: u8 = 1;
const ANSWER_DECLINE: u8 = 3;
const ANSWER_NO_RELAY: u8 = 5;

const AUDIO: u8 = 1;
const PROTOCOL: i64 = 3;
/// The only codec zrust offers: Opus at 16 kHz, one channel, 20 ms in each packet.
const CODEC: &str = "opus/16000/1";
const CODECS: &str = r#"[{"dynamicFptime":0,"frmPtime":20,"name":"opus/16000/1","payload":112}]"#;

/// Zalo's defaults, for a phone that does not ring and for one that nobody answers.
const REACH_LIMIT: Duration = Duration::from_secs(20);
const RING_LIMIT: Duration = Duration::from_secs(35);
/// zrust's own limits: the official app counts retries instead.
const STEP_LIMIT: Duration = Duration::from_secs(20);
const INCOMING_LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// Zalo was asked for a relay.
    Requested,
    SigningIn,
    /// The other person was called, but their phone has not said so yet.
    Offered,
    /// Their phone, or this one, is ringing.
    Ringing,
    /// The user accepted; the caller has not confirmed yet.
    Accepted,
    Active,
    Ended(End),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// By the user.
    HungUp,
    /// By the other person, before or after the answer.
    TheyHungUp,
    Declined,
    Busy,
    NoAnswer,
    /// Nothing came from the other phone any more.
    Lost,
    /// A relay, key or codec zrust cannot use, or no agreement on encryption.
    Unusable(&'static str),
    /// Zalo's own code.
    Refused(i64),
    /// The chat socket closed.
    Disconnected,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relay {
    pub rtp: SocketAddr,
    pub rtcp: SocketAddr,
}

/// No `Debug`: it holds the key.
struct Security {
    mode: i64,
    /// One key for each direction.
    directional: bool,
    required: bool,
    key: String,
}

/// What Zalo hands out for one call. No `Debug`: it holds the key.
struct Setup {
    session: String,
    relays: Vec<Relay>,
    security: Security,
}

/// No `Debug`: it holds the key.
pub struct Call {
    pub state: State,
    pub peer: i64,
    pub is_outgoing: bool,
    id: i32,
    setup: Option<Setup>,
    relay: Option<Relay>,
    directional: bool,
    /// When to call `check_time`.
    pub deadline: Option<Instant>,
    /// Zalo's own words to the user when it refuses the call. It can name a person: never log it.
    pub refusal: String,
}

/// JSON that Zalo sends either as it is or as text.
fn nested(data: &Value, key: &str) -> Value {
    match data.get(key) {
        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_default(),
        Some(value) => value.clone(),
        None => Value::Null,
    }
}

fn text<'a>(data: &'a Value, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Zalo writes a switch as `true` or as 1.
fn is_on(data: &Value, key: &str) -> bool {
    data.get(key).is_some_and(|value| value.as_bool().unwrap_or(value.as_i64() == Some(1)))
}

impl Relay {
    fn from_entry(entry: &Value) -> Option<Self> {
        let address = |keys: [&str; 2]| keys.iter().map(|key| text(entry, key)).find(|text| !text.is_empty());
        let rtp = address(["rtp", "rtpaddr"])?;
        let rtcp = address(["rtcp", "rtcpaddr"]).unwrap_or(rtp);
        Some(Self { rtp: rtp.parse().ok()?, rtcp: rtcp.parse().ok()? })
    }
}

impl Security {
    fn from_config(config: &Value) -> Result<Self, End> {
        let mode = i64_field(config, &["srtpMode"]).unwrap_or(0);
        // shortcut: AES-GCM (7 and 8) is not supported, add it when Zalo is seen to choose it.
        // 3 has no protection against changes, and 0 is no encryption at all.
        if !matches!(mode, 1 | 2) {
            return Err(End::Unusable("encryption mode"));
        }
        // Zalo's app then numbers every packet 0, which repeats the keystream and gives the sound away.
        if i64_field(config, &["srtpNoSeq"]).unwrap_or(0) != 0 {
            return Err(End::Unusable("encryption without packet numbers"));
        }
        let required = text(config, "securePolicy") == "required";
        Ok(Self {
            mode,
            directional: required || is_on(config, "srtpDirectionalKey"),
            required,
            key: text(config, "srtpKey").to_string(),
        })
    }

    fn tag_len(&self) -> usize {
        if self.mode == 1 { 10 } else { 4 }
    }
}

impl Setup {
    fn from_data(data: &Value) -> Result<Self, End> {
        let config = nested(data, "zrtc_config");
        log::info!(
            "Call setup: protocol={:?}, srtpMode={:?}, srtpNoSeq={:?}, directional={}, required={}, own key={}",
            i64_field(data, &["protocol"]),
            i64_field(&config, &["srtpMode"]),
            i64_field(&config, &["srtpNoSeq"]),
            is_on(&config, "srtpDirectionalKey"),
            text(&config, "securePolicy") == "required",
            !text(&config, "srtpKey").is_empty(),
        );
        if i64_field(data, &["protocol"]) != Some(PROTOCOL) {
            return Err(End::Unusable("protocol"));
        }
        let mut security = Security::from_config(&config)?;
        let session = text(data, "sessId");
        if session.is_empty() || session.len() > 1000 {
            return Err(End::Unusable("session"));
        }
        if security.key.is_empty() {
            security.key = session.get(..MASTER_LEN).ok_or(End::Unusable("key"))?.to_string();
        } else if !security.directional && security.key.len() != MASTER_LEN {
            return Err(End::Unusable("key"));
        }
        let relays: Vec<_> = nested(data, "servers")
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Relay::from_entry)
            .collect();
        if relays.is_empty() {
            return Err(End::Unusable("relay"));
        }
        Ok(Self { session: session.to_string(), relays, security })
    }

    /// What the other side must agree to. It never offers a direct connection (`p2p`, `sP2P`).
    fn terms(&self) -> String {
        json!({
            "callType": 0,
            "srtpMode": self.security.mode,
            "srtpDirectionalKey": i32::from(self.security.directional),
            "srtcp": 0,
            "sP2P": 0,
        })
        .to_string()
    }

    /// Whether both use one key for each direction. Zalo's app goes on without encryption when the
    /// modes differ; zrust ends the call.
    fn agree(&self, data: &Value) -> Result<bool, End> {
        let codecs = nested(data, "codec");
        if !codecs.as_array().is_some_and(|codecs| codecs.iter().any(|codec| text(codec, "name") == CODEC)) {
            return Err(End::Unusable("codec"));
        }
        let terms = nested(data, "extendData");
        if i64_field(&terms, &["callType"]) == Some(1) {
            return Err(End::Unusable("video call"));
        }
        let directional = self.security.directional && is_on(&terms, "srtpDirectionalKey");
        if i64_field(&terms, &["srtpMode"]) != Some(self.security.mode)
            || (self.security.required && !directional)
        {
            return Err(End::Unusable("no agreement on encryption"));
        }
        Ok(directional)
    }
}

pub fn is_call_command(cmd: u16) -> bool {
    matches!(cmd, CMD_REQUEST..=CMD_END | CMD_REACHED | CMD_OFFER)
}

/// The ID of the call if the frame is a new one.
pub fn new_call_id(frame: &Frame) -> Option<i32> {
    let is_new = frame.cmd == CMD_ANSWER && !frame.is_answer;
    is_new.then(|| i64_field(&frame.body["data"], &["id"])?.try_into().ok()).flatten()
}

/// Whether a pushed call may still ring. Zalo's app also takes one without `checkExpire`; zrust does not.
// shortcut: `now_ms` is this phone's clock, so a wrong one stops every call; keep Zalo's time if that happens.
pub fn is_recent(frame: &Frame, now_ms: i64) -> bool {
    let field = |key| i64_field(&frame.body["data"], &[key]);
    let (Some(sent_at), Some(limit)) = (field("ts"), field("checkExpire")) else { return false };
    limit > 0 && now_ms.abs_diff(sent_at) <= limit as u64
}

fn is_about(frame: &Frame, peer: i64, id: i32) -> bool {
    frame.from == peer && i64_field(&frame.body["data"], &["id"]) == Some(id.into())
}

impl Call {
    /// `id` is Zalo's time in milliseconds, cut to 31 bits.
    pub fn start(peer: i64, id: i32, now: Instant) -> (Self, OutgoingBody) {
        let mut body = vec![AUDIO, 4];
        body.extend((peer as i32).to_le_bytes());
        body.extend(id.to_le_bytes());
        push_text(&mut body, CODECS);
        body.extend(0i32.to_le_bytes());
        push_text(&mut body, "");
        push_text(&mut body, "");
        let call = Self {
            state: State::Requested,
            peer,
            id,
            is_outgoing: true,
            setup: None,
            relay: None,
            directional: false,
            deadline: Some(now + STEP_LIMIT),
            refusal: String::new(),
        };
        (call, OutgoingBody { cmd: CMD_REQUEST, sub_cmd: 4, body })
    }

    /// Reads a new call. An error is one zrust cannot take; nothing is sent for it, so it keeps
    /// ringing for the caller.
    pub fn incoming(frame: &Frame, now: Instant) -> Result<Self, End> {
        let id = new_call_id(frame).ok_or(End::Unusable("call"))?;
        let data = &frame.body["data"];
        let setup = Setup::from_data(data)?;
        let directional = setup.agree(data)?;
        // The caller writes this address. Only Zalo's own list shows that it is a relay and not
        // a computer that would learn this phone's IP address.
        let address = text(data, "rtpIP").parse().ok();
        let relay = setup.relays.iter().find(|relay| Some(relay.rtp) == address).copied();
        Ok(Self {
            state: State::SigningIn,
            peer: frame.from,
            id,
            is_outgoing: false,
            relay: Some(relay.ok_or(End::Unusable("relay"))?),
            setup: Some(setup),
            directional,
            deadline: Some(now + STEP_LIMIT),
            refusal: String::new(),
        })
    }

    /// The answer to a call that comes during another one.
    pub fn busy(&self, with_same_person: bool) -> OutgoingBody {
        let mut body = self.with_status(ANSWER_BUSY);
        push_text(&mut body, "");
        push_text(&mut body, &json!({ "reason": if with_same_person { 4 } else { 3 } }).to_string());
        OutgoingBody { cmd: CMD_ANSWER, sub_cmd: 3, body }
    }

    /// Where to sign in: an outgoing call may use any of them, and the first that accepts is taken.
    pub fn relays(&self) -> &[Relay] {
        match (&self.relay, &self.setup) {
            (Some(relay), _) => std::slice::from_ref(relay),
            (None, Some(setup)) => &setup.relays,
            (None, None) => &[],
        }
    }

    pub fn party(&self, own_id: u32) -> Party {
        Party { own_id, partner_id: self.peer as u32, call_id: self.id, is_caller: self.is_outgoing }
    }

    pub fn session(&self) -> &str {
        self.setup.as_ref().map_or("", |setup| &setup.session)
    }

    /// The keys for sending and for receiving, once the call is active. Only the first call returns
    /// them: a second `Srtp` would number its packets from the start and repeat the keystream.
    pub fn srtp(&mut self) -> Option<(Srtp, Srtp)> {
        let security = &mut self.setup.as_mut().filter(|_| self.state == State::Active)?.security;
        let secret = std::mem::take(&mut security.key);
        if secret.is_empty() {
            return None;
        }
        let key = |label: &str| {
            let master = if self.directional {
                expand_key(secret.as_bytes(), label.as_bytes())
            } else {
                secret.as_bytes().try_into().ok()?
            };
            Some(Srtp::new(&master, security.tag_len()))
        };
        let (caller, callee) = (key("zrtc-srtp-client-aud")?, key("zrtc-srtp-server-aud")?);
        Some(if self.is_outgoing { (caller, callee) } else { (callee, caller) })
    }

    /// The relay at `rtp` let this phone in.
    pub fn relay_ready(&mut self, rtp: SocketAddr, now: Instant) -> Option<OutgoingBody> {
        if self.state != State::SigningIn {
            return None;
        }
        let relay = *self.relays().iter().find(|relay| relay.rtp == rtp)?;
        self.relay = Some(relay);
        if !self.is_outgoing {
            self.wait(State::Ringing, now + INCOMING_LIMIT);
            return Some(self.command(CMD_RINGING, |body| {
                body.extend([0; 8]);
                push_text(body, "");
            }));
        }
        self.wait(State::Offered, now + REACH_LIMIT);
        let setup = self.setup.as_ref()?;
        let mut offer = self.command(CMD_OFFER, |body| {
            for part in [CODECS, &relay.rtp.to_string(), &relay.rtcp.to_string(), &setup.session, "", ""] {
                push_text(body, part);
            }
            push_text(body, &setup.terms());
            body.extend(0i32.to_le_bytes());
        });
        offer.sub_cmd = 2;
        Some(offer)
    }

    /// No relay let this phone in.
    pub fn relay_failed(&mut self) -> Option<OutgoingBody> {
        if self.state != State::SigningIn {
            return None;
        }
        self.finish(End::Unusable("relay"));
        (!self.is_outgoing).then(|| self.answer(ANSWER_NO_RELAY))
    }

    /// The user takes the call.
    pub fn accept(&mut self, now: Instant) -> Option<OutgoingBody> {
        if self.is_outgoing || self.state != State::Ringing {
            return None;
        }
        self.wait(State::Accepted, now + STEP_LIMIT);
        Some(self.answer(ANSWER_ACCEPT))
    }

    /// The user declines, cancels or ends the call.
    pub fn hang_up(&mut self) -> Option<OutgoingBody> {
        self.leave(End::HungUp, [5, 4])
    }

    /// The other phone went silent without hanging up. It may only have lost its way back, so it is told.
    pub fn lost(&mut self) -> Option<OutgoingBody> {
        self.leave(End::Lost, [5, 4])
    }

    /// Ends a call that waited too long for its next step.
    pub fn check_time(&mut self, now: Instant) -> Option<OutgoingBody> {
        if self.deadline.is_none_or(|deadline| now < deadline) {
            return None;
        }
        match self.state {
            State::SigningIn => self.relay_failed(),
            // The caller's phone stops by itself.
            State::Ringing if !self.is_outgoing => {
                self.finish(End::NoAnswer);
                None
            }
            _ => self.leave(End::NoAnswer, [6, 2]),
        }
    }

    /// Reads Zalo's answer to the request and what the other side does.
    pub fn on_frame(&mut self, frame: &Frame, now: Instant) -> Option<OutgoingBody> {
        let data = &frame.body["data"];
        if frame.is_answer {
            if frame.cmd == CMD_REQUEST && self.state == State::Requested {
                match self.read_setup(frame) {
                    Ok(setup) => {
                        self.setup = Some(setup);
                        self.wait(State::SigningIn, now + STEP_LIMIT);
                    }
                    Err(end) => {
                        if matches!(end, End::Refused(_)) {
                            self.refusal = text(data, "msg").trim().to_string();
                        }
                        self.finish(end);
                    }
                }
            }
            return None;
        }
        if matches!(self.state, State::Ended(_)) || !is_about(frame, self.peer, self.id) {
            return None;
        }
        match (frame.cmd, self.state) {
            (CMD_REACHED | CMD_RINGING, State::Offered) => self.wait(State::Ringing, now + RING_LIMIT),
            (CMD_ANSWERED, State::Offered | State::Ringing) if self.is_outgoing => {
                match i64_field(data, &["status"]) {
                    Some(0) => match self.setup.as_ref()?.agree(data) {
                        Ok(directional) => {
                            self.directional = directional;
                            self.state = State::Active;
                            self.deadline = None;
                            return Some(self.command(CMD_CONFIRM, |body| body.extend([0; 4])));
                        }
                        Err(end) => {
                            let message = self.end();
                            self.finish(end);
                            return Some(message);
                        }
                    },
                    Some(1) => self.finish(End::Busy),
                    Some(3) => self.finish(End::Declined),
                    Some(5) => self.finish(End::Unusable("relay")),
                    Some(6) => self.finish(End::NoAnswer),
                    _ => {}
                }
            }
            (CMD_CONFIRM, State::Accepted) => {
                self.state = State::Active;
                self.deadline = None;
            }
            (CMD_CANCEL | CMD_END, _) => self.finish(End::TheyHungUp),
            _ => {}
        }
        None
    }

    fn read_setup(&self, frame: &Frame) -> Result<Setup, End> {
        let data = &frame.body["data"];
        let code = i64_field(&frame.body, &["error_code"]).unwrap_or(frame.code.into());
        if code != 0 {
            return Err(End::Refused(code));
        }
        match i64_field(data, &["status"]).unwrap_or(0) {
            0 | 3 | 4 => {}
            status => return Err(End::Refused(status)),
        }
        if i64_field(data, &["id"]) != Some(self.id.into()) || i64_field(data, &["toId"]) != Some(self.peer) {
            return Err(End::Unusable("answer for another call"));
        }
        Setup::from_data(data)
    }

    /// `cancel` holds Zalo's codes for a call whose phone did not ring yet, and for one that did.
    fn leave(&mut self, end: End, cancel: [i32; 2]) -> Option<OutgoingBody> {
        let message = match (self.state, self.is_outgoing) {
            (State::Ended(_), _) => return None,
            // The other phone has heard nothing yet.
            (State::Requested | State::SigningIn, true) => None,
            (State::Offered | State::Ringing, _) if self.is_outgoing => {
                let code = cancel[usize::from(self.state == State::Ringing)];
                Some(self.command(CMD_CANCEL, |body| {
                    body.extend(code.to_le_bytes());
                    body.extend(0i32.to_le_bytes());
                }))
            }
            (State::Accepted | State::Active, _) => Some(self.end()),
            _ => Some(self.answer(ANSWER_DECLINE)),
        };
        self.finish(end);
        message
    }

    fn wait(&mut self, state: State, deadline: Instant) {
        self.state = state;
        self.deadline = Some(deadline);
    }

    fn finish(&mut self, end: End) {
        self.state = State::Ended(end);
        self.deadline = None;
    }

    /// A command that starts with the other person and the call.
    fn command(&self, cmd: u16, rest: impl FnOnce(&mut Vec<u8>)) -> OutgoingBody {
        let mut body = (self.peer as i32).to_le_bytes().to_vec();
        body.extend(self.id.to_le_bytes());
        rest(&mut body);
        OutgoingBody { cmd, sub_cmd: 0, body }
    }

    /// The same with a status between them, and the relay after them.
    fn with_status(&self, status: u8) -> Vec<u8> {
        let mut body = (self.peer as i32).to_le_bytes().to_vec();
        body.push(status);
        body.extend(self.id.to_le_bytes());
        push_text(&mut body, self.session());
        push_text(&mut body, &self.relay.map(|relay| relay.rtp.to_string()).unwrap_or_default());
        push_text(&mut body, "");
        body
    }

    fn answer(&self, status: u8) -> OutgoingBody {
        let mut body = self.with_status(status);
        push_text(&mut body, CODECS);
        let terms = self.setup.as_ref().filter(|_| status == ANSWER_ACCEPT).map(Setup::terms);
        push_text(&mut body, &terms.unwrap_or_default());
        OutgoingBody { cmd: CMD_ANSWER, sub_cmd: 3, body }
    }

    fn end(&self) -> OutgoingBody {
        let mut body = self.with_status(0);
        body.extend(0i32.to_le_bytes());
        OutgoingBody { cmd: CMD_END, sub_cmd: 0, body }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: i64 = 462_000_123;
    const BOB: i64 = 462_000_456;
    const ID: i32 = 1_000_001;
    const RELAY: &str = "192.0.2.10:3478";

    fn frame(cmd: u16, from: i64, data: Value) -> Frame {
        let body = json!({"error_code": 0, "error_message": "", "data": data});
        Frame { cmd, sub_cmd: 0, seq: 1, code: 0, is_answer: false, is_receipt: false, from, to: 0, id: 0, body }
    }

    fn setup(config: Value) -> Value {
        json!({
            "id": ID, "toId": BOB, "status": 0, "protocol": 3,
            "sessId": "an-invented-session-with-more-than-thirty-characters",
            "servers": json!([{"rtp": RELAY, "rtcp": ""}, {"rtpaddr": "192.0.2.11:3478"}, {"rtp": "bad"}]).to_string(),
            "zrtc_config": config,
        })
    }

    fn config() -> Value {
        json!({"srtpMode": 1, "srtpDirectionalKey": true, "srtpKey": "0123456789abcdef0123456789abcd"})
    }

    fn requested(config: Value, now: Instant) -> Call {
        let (mut call, _) = Call::start(BOB, ID, now);
        let answer = Frame { is_answer: true, ..frame(CMD_REQUEST, 0, setup(config)) };
        assert!(call.on_frame(&answer, now).is_none());
        call
    }

    /// The push Bob gets for Alice's offer.
    fn push(config: Value, terms: &str) -> Value {
        let mut data = setup(config);
        data["rtpIP"] = RELAY.into();
        data["codec"] = CODECS.into();
        data["extendData"] = terms.into();
        data
    }

    fn offered(now: Instant) -> Call {
        let mut call = requested(config(), now);
        let relay = call.relays()[0];
        assert_eq!(call.relay_ready(relay.rtp, now).unwrap().cmd, CMD_OFFER);
        call
    }

    /// The last text of a body, which ends with `after` more bytes.
    fn terms_of(message: &OutgoingBody, after: usize) -> String {
        let body = &message.body[..message.body.len() - after];
        let start = body.iter().rposition(|byte| *byte == b'{').unwrap();
        String::from_utf8(body[start..].to_vec()).unwrap()
    }

    #[test]
    fn a_call_connects_and_both_sides_hear_each_other() {
        let now = Instant::now();
        let (_, request) = Call::start(BOB, ID, now);
        assert_eq!((request.cmd, request.sub_cmd, &request.body[..2]), (401, 4, &[1, 4][..]));
        assert_eq!(request.body.len(), 10 + 2 + CODECS.len() + 8);

        let mut alice = requested(config(), now);
        assert_eq!((alice.state, alice.relays().len()), (State::SigningIn, 2));
        let relay = alice.relays()[0];
        let offer = alice.relay_ready(relay.rtp, now).unwrap();
        assert_eq!((offer.cmd, offer.sub_cmd), (416, 2));
        let terms = terms_of(&offer, 4);

        let mut bob = Call::incoming(&frame(402, ALICE, push(config(), &terms)), now).ok().unwrap();
        assert_eq!(bob.relays(), [relay]);
        assert!(bob.accept(now).is_none());
        assert_eq!(bob.relay_ready(relay.rtp, now).unwrap().cmd, 407);
        alice.on_frame(&frame(407, BOB, json!({"id": ID})), now);
        assert_eq!((alice.state, bob.state), (State::Ringing, State::Ringing));

        let accept = bob.accept(now).unwrap();
        assert_eq!((accept.cmd, accept.sub_cmd, accept.body[4]), (402, 3, 0));
        assert!(alice.srtp().is_none());
        let answered = json!({"id": ID, "status": 0, "codec": CODECS, "extendData": terms_of(&accept, 0)});
        assert_eq!(alice.on_frame(&frame(403, BOB, answered), now).unwrap().cmd, 408);
        bob.on_frame(&frame(408, ALICE, json!({"id": ID})), now);
        assert_eq!((alice.state, bob.state), (State::Active, State::Active));
        assert!(alice.check_time(now + INCOMING_LIMIT * 100).is_none());

        let ((mut a_out, mut a_in), (mut b_out, mut b_in)) = (alice.srtp().unwrap(), bob.srtp().unwrap());
        assert!(alice.srtp().is_none());
        let packet = crate::relay::opus_packet(1, 320, 7, b"sound");
        let sealed = a_out.protect(packet.clone()).unwrap();
        assert!(a_in.unprotect(sealed.clone()).is_none());
        assert!(b_in.unprotect(sealed).unwrap() == packet);
        assert!(a_in.unprotect(b_out.protect(packet.clone()).unwrap()).unwrap() == packet);

        assert_eq!(alice.lost().unwrap().cmd, 409);
        assert!(alice.hang_up().is_none());
        bob.on_frame(&frame(409, ALICE, json!({"id": ID})), now);
        assert_eq!((alice.state, bob.state), (State::Ended(End::Lost), State::Ended(End::TheyHungUp)));
    }

    #[test]
    fn leaving_early_sends_what_the_other_phone_needs_to_stop_ringing() {
        let now = Instant::now();
        // Nobody was called yet.
        assert!(requested(config(), now).hang_up().is_none());

        let cancel_code = |message: Option<OutgoingBody>| {
            let message = message.unwrap();
            assert_eq!((message.cmd, message.body.len()), (405, 16));
            message.body[8]
        };
        assert_eq!(cancel_code(offered(now).hang_up()), 5);
        assert!(offered(now).check_time(now + REACH_LIMIT / 2).is_none());
        assert_eq!(cancel_code(offered(now).check_time(now + REACH_LIMIT)), 6);
        let mut ringing = offered(now);
        ringing.on_frame(&frame(415, BOB, json!({"id": ID})), now);
        assert!(ringing.check_time(now + REACH_LIMIT).is_none());
        assert_eq!(cancel_code(ringing.check_time(now + RING_LIMIT)), 2);
        assert_eq!(ringing.state, State::Ended(End::NoAnswer));

        let terms = offered(now).setup.unwrap().terms();
        let bob = || Call::incoming(&frame(402, ALICE, push(config(), &terms)), now).ok().unwrap();
        assert_eq!(bob().hang_up().unwrap().body[4], ANSWER_DECLINE);
        let busy = bob().busy(false).body;
        assert_eq!((busy[4], &busy[busy.len() - 14..]), (ANSWER_BUSY, &b"\x0c\0{\"reason\":3}"[..]));
        assert_eq!(bob().check_time(now + STEP_LIMIT).unwrap().body[4], ANSWER_NO_RELAY);
        let mut unanswered = bob();
        unanswered.relay_ready(unanswered.relays()[0].rtp, now);
        assert!(unanswered.check_time(now + INCOMING_LIMIT).is_none());
        assert_eq!(unanswered.state, State::Ended(End::NoAnswer));
    }

    #[test]
    fn frames_of_other_calls_change_nothing() {
        let now = Instant::now();
        for (status, end) in [(1, End::Busy), (3, End::Declined), (6, End::NoAnswer)] {
            let mut call = offered(now);
            call.on_frame(&frame(403, BOB, json!({"id": ID + 1, "status": status})), now);
            call.on_frame(&frame(403, ALICE, json!({"id": ID, "status": status})), now);
            // Zalo's answer to a command of this phone has the same number as a push.
            call.on_frame(&Frame { is_answer: true, ..frame(409, BOB, json!({"id": ID})) }, now);
            assert_eq!(call.state, State::Offered);
            call.on_frame(&frame(403, BOB, json!({"id": ID, "status": status})), now);
            assert_eq!(call.state, State::Ended(end));
        }
        assert!(new_call_id(&frame(403, ALICE, setup(config()))).is_none());
    }

    #[test]
    fn only_a_recent_call_rings() {
        let recent = |data: Value| is_recent(&frame(402, ALICE, data), 1_900_000_000_000);
        assert!(recent(json!({"ts": 1_899_999_970_000i64, "checkExpire": 30_000})));
        assert!(recent(json!({"ts": "1900000000900", "checkExpire": "30000"})));
        for data in [
            json!({"ts": 1_899_999_969_999i64, "checkExpire": 30_000}),
            json!({"ts": 1_900_000_000_000i64}),
            json!({"ts": 1_900_000_000_000i64, "checkExpire": 0}),
            json!({"checkExpire": 30_000}),
            json!({"ts": i64::MIN, "checkExpire": i64::MAX}),
        ] {
            assert!(!recent(data));
        }
    }

    #[test]
    fn a_call_without_encryption_never_connects() {
        let now = Instant::now();
        for config in [
            json!({}),
            json!({"srtpMode": 0}),
            json!({"srtpMode": 3}),
            json!({"srtpMode": 1, "srtpNoSeq": 1}),
            json!({"srtpMode": 1, "srtpKey": "short"}),
        ] {
            assert!(matches!(requested(config, now).state, State::Ended(End::Unusable(_))));
        }
        // Without a key of its own, the call uses the start of the session.
        assert_eq!(requested(json!({"srtpMode": 2}), now).setup.unwrap().security.key.len(), MASTER_LEN);

        // Zalo can refuse a call and say why.
        let (mut refused, _) = Call::start(BOB, ID, now);
        let data = json!({"id": ID, "toId": BOB, "status": 1, "protocol": 3, "msg": " Not now "});
        refused.on_frame(&Frame { is_answer: true, ..frame(CMD_REQUEST, 0, data) }, now);
        assert!(refused.state == State::Ended(End::Refused(1)) && refused.refusal == "Not now");

        let mut call = offered(now);
        let answer = json!({"id": ID, "status": 0, "codec": CODECS, "extendData": "{\"srtpMode\":0}"});
        assert_eq!(call.on_frame(&frame(403, BOB, answer), now).unwrap().cmd, 409);
        assert!(matches!(call.state, State::Ended(End::Unusable(_))) && call.srtp().is_none());
    }

    #[test]
    fn a_caller_cannot_choose_where_this_phone_connects() {
        let now = Instant::now();
        let terms = offered(now).setup.unwrap().terms();
        let mut data = push(config(), &terms);
        data["rtpIP"] = "203.0.113.9:3478".into();
        assert!(Call::incoming(&frame(402, ALICE, data), now).err() == Some(End::Unusable("relay")));
        assert!(!terms.contains("p2p") && terms.contains(r#""sP2P":0"#));
    }
}
