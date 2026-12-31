//! The relay of a voice call: signing in to it, its packets, and the SRTP that carries the sound.
//!
//! Read from the APK. Only signing in was tried against Zalo, not sound. Only the relay is supported: a direct connection
//! would show this phone's IP address to the other person.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    time::Duration,
};

use aws_lc_rs::{
    cipher::{AES_128, EncryptingKey, EncryptionContext, UnboundCipherKey},
    constant_time::verify_slices_are_equal,
    hmac,
    iv::FixedLength,
};
use tokio::{
    net::UdpSocket,
    sync::oneshot,
    time::{interval, sleep},
};

const REQUEST: u8 = 1;
const RESPONSE: u8 = 2;
const AUDIO_OUT: u8 = 3;
const AUDIO_IN: u8 = 4;
const PACKET_VERSION: u8 = 1;
const CMD_END: u16 = 3;
const CMD_SIGN_IN_CALLER: u16 = 11;
const CMD_SIGN_IN_CALLEE: u16 = 12;
const HEADER_LEN: usize = 21;
/// Version 2, no relay statistics, ping level 0 and, last, no recording: `enableVoiceRecord` sets that
/// byte in Zalo's app, and zrust never does.
const SIGN_IN_EXTRA: [u8; 5] = [2, 0, 0, 0, 0];

const SIGN_IN_GAP: Duration = Duration::from_secs(1);

const RTP_HEADER_LEN: usize = 12;
const OPUS_PAYLOAD: u8 = 112;
const AES_KEY_LEN: usize = 16;
const SALT_LEN: usize = 14;
pub const MASTER_LEN: usize = AES_KEY_LEN + SALT_LEN;
const REPLAY_WINDOW: u64 = 64;

/// Who is in a call, as the relay knows them.
pub struct Party {
    pub own_id: u32,
    pub partner_id: u32,
    pub call_id: i32,
    pub is_caller: bool,
}

/// No `Debug`: it can hold sound or a token.
#[derive(PartialEq)]
pub enum FromRelay<'a> {
    SignedIn { call_id: i32, token: u32 },
    Refused(i32),
    /// One SRTP packet. With one key for both directions, drop one that has this phone's own SSRC.
    #[allow(dead_code)] // until there is sound
    Audio(&'a [u8]),
}

fn request(cmd: u16, seq: u32, own_id: u32, token: u32) -> Vec<u8> {
    let mut packet = vec![REQUEST, PACKET_VERSION];
    for field in [0, seq, own_id, token] {
        packet.extend(field.to_le_bytes());
    }
    packet.extend(cmd.to_le_bytes());
    packet
}

/// A length and the text, as both the relay and the call commands write it.
pub fn push_text(body: &mut Vec<u8>, text: &str) {
    let len = u16::try_from(text.len()).expect("call texts are short");
    body.extend(len.to_le_bytes());
    body.extend(text.as_bytes());
}

/// Zalo's app sends this once a second until the relay answers.
pub fn sign_in_packet(party: &Party, session: &str, seq: u32) -> Vec<u8> {
    let cmd = if party.is_caller { CMD_SIGN_IN_CALLER } else { CMD_SIGN_IN_CALLEE };
    let mut packet = request(cmd, seq, party.own_id, 0);
    packet.push(1);
    packet.extend(party.call_id.to_le_bytes());
    packet.extend(party.partner_id.to_le_bytes());
    push_text(&mut packet, session);
    packet.extend((SIGN_IN_EXTRA.len() as u16).to_le_bytes());
    packet.extend(SIGN_IN_EXTRA);
    packet
}

pub fn end_packet(party: &Party, token: u32, seq: u32) -> Vec<u8> {
    let mut packet = request(CMD_END, seq, party.own_id, token);
    packet.push(0);
    packet.extend(party.call_id.to_le_bytes());
    packet
}

#[allow(dead_code)] // until there is sound
pub fn audio_packet(token: u32, srtp: &[u8]) -> Vec<u8> {
    let mut packet = vec![AUDIO_OUT];
    packet.extend(token.to_le_bytes());
    packet.extend(srtp);
    packet
}

/// `None` for anything a voice call does not need.
pub fn parse_packet(packet: &[u8]) -> Option<FromRelay<'_>> {
    match *packet.first()? {
        AUDIO_IN => Some(FromRelay::Audio(&packet[1..])),
        RESPONSE => {
            let (header, body) = packet.split_at_checked(HEADER_LEN)?;
            let field = |at: usize| Some(i32::from_le_bytes(body.get(at..at + 4)?.try_into().ok()?));
            if !matches!(
                u16::from_le_bytes([header[18], header[19]]),
                CMD_SIGN_IN_CALLER | CMD_SIGN_IN_CALLEE
            ) {
                return None;
            }
            Some(match field(0)? {
                0 => FromRelay::SignedIn { call_id: field(4)?, token: field(8)? as u32 },
                code => FromRelay::Refused(code),
            })
        }
        _ => None,
    }
}

/// Signs in to the first of `relays` that accepts, reports its address, and stays until `leave` is
/// dropped. It drops `joined` if none of them lets this phone in.
pub async fn join(
    party: Party,
    session: String,
    mut relays: Vec<SocketAddr>,
    joined: oneshot::Sender<SocketAddr>,
    mut leave: oneshot::Receiver<()>,
) {
    // shortcut: IPv4 only, open a second socket if Zalo is seen to offer an IPv6 relay.
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await else { return };
    let mut again = interval(SIGN_IN_GAP);
    let mut buffer = [0; 1500];
    let mut seq = 0;
    let (relay, token) = loop {
        if relays.is_empty() {
            return;
        }
        let received = tokio::select! {
            _ = &mut leave => return,
            _ = again.tick() => {
                seq += 1;
                let packet = sign_in_packet(&party, &session, seq);
                for relay in &relays {
                    let _ = socket.send_to(&packet, relay).await;
                }
                continue;
            }
            received = socket.recv_from(&mut buffer) => received,
        };
        let Ok((len, from)) = received else {
            // Windows reports a closed port here. Without a pause, a lasting error would spin.
            sleep(SIGN_IN_GAP / 10).await;
            continue;
        };
        if !relays.contains(&from) {
            continue;
        }
        match parse_packet(&buffer[..len]) {
            Some(FromRelay::SignedIn { call_id, token }) if call_id == party.call_id => break (from, token),
            Some(FromRelay::Refused(code)) => {
                log::warn!("A relay refused the call: code={code}");
                relays.retain(|relay| *relay != from);
            }
            _ => {}
        }
    };
    log::info!("A relay let this phone in after {seq} tries");
    let _ = joined.send(relay);
    // Sound will go through `socket` here.
    let _ = leave.await;
    let _ = socket.send_to(&end_packet(&party, token, seq + 1), relay).await;
}

/// `timestamp` counts samples. `ssrc` must be random: both directions can have the same key, and two
/// equal SSRCs then repeat the keystream.
#[allow(dead_code)] // until there is sound
pub fn opus_packet(sequence: u16, timestamp: u32, ssrc: u32, opus: &[u8]) -> Vec<u8> {
    let mut packet = vec![0x80, OPUS_PAYLOAD];
    packet.extend(sequence.to_be_bytes());
    packet.extend(timestamp.to_be_bytes());
    packet.extend(ssrc.to_be_bytes());
    packet.extend(opus);
    packet
}

fn rtp_header_len(packet: &[u8]) -> Option<usize> {
    let first = *packet.first()?;
    let mut len = RTP_HEADER_LEN + 4 * usize::from(first & 0x0f);
    if first & 0x10 != 0 {
        let words = packet.get(len + 2..len + 4)?;
        len += 4 + 4 * usize::from(u16::from_be_bytes([words[0], words[1]]));
    }
    (first >> 6 == 2 && len <= packet.len()).then_some(len)
}

/// HKDF-Expand with SHA-1, as Zalo makes one key for each direction.
pub fn expand_key(secret: &[u8], label: &[u8]) -> [u8; MASTER_LEN] {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let first = hmac::sign(&key, &[label, &[1]].concat());
    let second = hmac::sign(&key, &[first.as_ref(), label, &[2]].concat());
    let mut master = [0; MASTER_LEN];
    master.copy_from_slice(&[first.as_ref(), second.as_ref()].concat()[..MASTER_LEN]);
    master
}

fn cipher(key: &[u8]) -> EncryptingKey {
    UnboundCipherKey::new(&AES_128, key).and_then(EncryptingKey::ctr).expect("the key is 16 bytes")
}

/// AES in counter mode: the same call encrypts and decrypts.
fn apply_keystream(key: &EncryptingKey, counter: [u8; 16], data: &mut [u8]) {
    key.less_safe_encrypt(data, EncryptionContext::Iv128(FixedLength::from(counter)))
        .expect("counter mode takes any length");
}

fn session_key<const N: usize>(master: &[u8; MASTER_LEN], label: u8) -> [u8; N] {
    let mut counter = [0; 16];
    counter[..SALT_LEN].copy_from_slice(&master[AES_KEY_LEN..]);
    counter[7] ^= label;
    let mut key = [0; N];
    apply_keystream(&cipher(&master[..AES_KEY_LEN]), counter, &mut key);
    key
}

/// The highest packet number accepted from one source, and which of the ones before it were.
#[derive(Clone, Copy)]
struct Received {
    highest: u64,
    seen: u64,
}

/// SRTP (RFC 3711) for one direction. No `Debug`: it holds keys.
pub struct Srtp {
    cipher: EncryptingKey,
    salt: [u8; SALT_LEN],
    auth: hmac::Key,
    tag_len: usize,
    /// By SSRC.
    sources: HashMap<u32, Received>,
}

impl Srtp {
    pub fn new(master: &[u8; MASTER_LEN], tag_len: usize) -> Self {
        Self {
            cipher: cipher(&session_key::<AES_KEY_LEN>(master, 0)),
            salt: session_key(master, 2),
            auth: hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &session_key::<20>(master, 1)),
            tag_len,
            sources: HashMap::new(),
        }
    }

    /// `None` if `packet` is not RTP, or if its number was used before: that would repeat the keystream.
    #[allow(dead_code)] // until there is sound
    pub fn protect(&mut self, mut packet: Vec<u8>) -> Option<Vec<u8>> {
        let header = rtp_header_len(&packet)?;
        let (ssrc, index) = self.fresh_index(&packet)?;
        self.crypt(ssrc, index, &mut packet[header..]);
        let tag = self.tag(&packet, index);
        packet.extend(&tag.as_ref()[..self.tag_len]);
        self.accept(ssrc, index);
        Some(packet)
    }

    /// `None` if the packet is damaged, forged or repeated.
    #[allow(dead_code)] // until there is sound
    pub fn unprotect(&mut self, mut packet: Vec<u8>) -> Option<Vec<u8>> {
        let tag = packet.split_off(packet.len().checked_sub(self.tag_len)?);
        let header = rtp_header_len(&packet)?;
        let (ssrc, index) = self.fresh_index(&packet)?;
        verify_slices_are_equal(&self.tag(&packet, index).as_ref()[..self.tag_len], &tag).ok()?;
        self.crypt(ssrc, index, &mut packet[header..]);
        self.accept(ssrc, index);
        Some(packet)
    }

    /// The packet's 48-bit number, guessed from its 16-bit one, unless it was seen or is too old.
    fn fresh_index(&self, packet: &[u8]) -> Option<(u32, u64)> {
        let sequence = u64::from(u16::from_be_bytes([packet[2], packet[3]]));
        let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);
        let Some(received) = self.sources.get(&ssrc) else { return Some((ssrc, sequence)) };
        let mut index = (received.highest & !0xffff) | sequence;
        if index + 0x8000 < received.highest {
            index += 0x1_0000;
        } else if index > received.highest + 0x8000 && index >= 0x1_0000 {
            index -= 0x1_0000;
        }
        let is_fresh = index > received.highest
            || (received.highest - index < REPLAY_WINDOW
                && received.seen >> (received.highest - index) & 1 == 0);
        is_fresh.then_some((ssrc, index))
    }

    fn accept(&mut self, ssrc: u32, index: u64) {
        let received = self.sources.entry(ssrc).or_insert(Received { highest: index, seen: 0 });
        if index > received.highest {
            let shift = (index - received.highest).try_into().unwrap_or(u32::MAX);
            received.seen = received.seen.checked_shl(shift).unwrap_or(0);
            received.highest = index;
        }
        received.seen |= 1 << (received.highest - index);
    }

    fn crypt(&self, ssrc: u32, index: u64, data: &mut [u8]) {
        let mut counter = [0; 16];
        counter[4..8].copy_from_slice(&ssrc.to_be_bytes());
        counter[8..14].copy_from_slice(&index.to_be_bytes()[2..]);
        counter.iter_mut().zip(self.salt).for_each(|(byte, salt)| *byte ^= salt);
        apply_keystream(&self.cipher, counter, data);
    }

    fn tag(&self, packet: &[u8], index: u64) -> hmac::Tag {
        let mut tag = hmac::Context::with_key(&self.auth);
        tag.update(packet);
        tag.update(&((index >> 16) as u32).to_be_bytes());
        tag.sign()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key of RFC 3711 B.3.
    fn rfc_master() -> [u8; MASTER_LEN] {
        hex::decode("e1f97a0d3e018be0d64fa32c06de41390ec675ad498afeebb6960b3aabe6")
            .unwrap()
            .try_into()
            .unwrap()
    }

    #[test]
    fn session_keys_match_rfc_3711() {
        let master = rfc_master();
        assert_eq!(hex::encode(session_key::<16>(&master, 0)), "c61e7a93744f39ee10734afe3ff7a087");
        assert_eq!(hex::encode(session_key::<14>(&master, 2)), "30cbbc08863d8c85d49db34a9ae1");
        assert_eq!(
            hex::encode(session_key::<20>(&master, 1)),
            "cebe321f6ff7716b6fd4ab49af256a156d38baa4"
        );
    }

    #[test]
    fn srtp_matches_the_libsrtp_vector() {
        let plain = hex::decode(format!("800f1234decafbadcafebabe{}", "ab".repeat(16))).unwrap();
        let sealed = Srtp::new(&rfc_master(), 10).protect(plain.clone()).unwrap();
        assert_eq!(
            hex::encode(&sealed),
            "800f1234decafbadcafebabe4e55dc4ce79978d88ca4d215949d2402b78d6acc99ea179b8dbb"
        );
        assert!(Srtp::new(&rfc_master(), 10).unprotect(sealed).unwrap() == plain);
    }

    #[test]
    fn direction_keys_match_rfc_5869() {
        let secret = hex::decode("9b6c18c432a7bf8f0e71c8eb88f4b30baa2ba243").unwrap();
        let info: Vec<u8> = (0xf0..=0xf9).collect();
        assert_eq!(
            hex::encode(expand_key(&secret, &info)),
            "085a01ea1b10f36933068b56efa5ad81a4f14b822f5b091568a9cdd4f155"
        );
    }

    #[test]
    fn srtp_survives_loss_and_wrapping_but_not_replay_or_changes() {
        let (mut from, mut to) = (Srtp::new(&rfc_master(), 4), Srtp::new(&rfc_master(), 4));
        let mut sealed: Vec<_> = (0..5u16)
            .map(|n| from.protect(opus_packet(0xfffe_u16.wrapping_add(n), 0, 7, &[n as u8; 9])).unwrap())
            .collect();
        // The third packet starts the count again at 0 and comes late.
        sealed.swap(2, 3);
        for packet in &sealed {
            assert!(to.unprotect(packet.clone()).is_some());
            assert!(to.unprotect(packet.clone()).is_none());
        }
        assert!(from.protect(opus_packet(0, 0, 7, &[1])).is_none());

        let mut changed = from.protect(opus_packet(50, 0, 7, &[1; 9])).unwrap();
        changed[15] ^= 1;
        assert!(to.unprotect(changed.clone()).is_none());
        changed[15] ^= 1;
        assert!(to.unprotect(changed).is_some());
        for len in 0..RTP_HEADER_LEN + 4 {
            assert!(to.unprotect(vec![0xff; len]).is_none());
        }
    }

    #[test]
    fn relay_packets_have_the_layout_of_the_apk() {
        let party = Party { own_id: 0x0102_0304, partner_id: 5, call_id: 6, is_caller: true };
        assert_eq!(
            hex::encode(sign_in_packet(&party, "ab", 9)),
            "0101000000000900000004030201000000000b000106000000050000000200616205000200000000"
        );
        assert_eq!(
            hex::encode(end_packet(&party, 8, 10)),
            "0101000000000a000000040302010800000003000006000000"
        );
        assert_eq!(audio_packet(8, &[1, 2]), [3, 8, 0, 0, 0, 1, 2]);
        let callee = Party { is_caller: false, ..party };
        assert_eq!(sign_in_packet(&callee, "ab", 9)[18], 12);
    }

    #[tokio::test]
    async fn the_first_relay_that_accepts_is_used_and_told_when_the_call_ends() {
        let listen = || UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
        let (refusing, relay, stranger) = (listen().await.unwrap(), listen().await.unwrap(), listen().await.unwrap());
        let party = Party { own_id: 1, partner_id: 5, call_id: 6, is_caller: true };
        let relays = vec![refusing.local_addr().unwrap(), relay.local_addr().unwrap()];
        let (sender, mut joined) = oneshot::channel();
        let (leave, left) = oneshot::channel();
        let task = tokio::spawn(join(party, "ab".to_string(), relays, sender, left));

        let answer = |code: i32, call: u32, token: u32| {
            let mut answer = request(CMD_SIGN_IN_CALLER, 1, 1, 0);
            answer[0] = RESPONSE;
            answer.push(1);
            answer.extend(code.to_le_bytes());
            answer.extend(call.to_le_bytes());
            answer.extend(token.to_le_bytes());
            answer
        };
        let mut buffer = [0; 1500];
        let (_, phone) = refusing.recv_from(&mut buffer).await.unwrap();
        refusing.send_to(&answer(-5, 6, 0), phone).await.unwrap();
        let (len, _) = relay.recv_from(&mut buffer).await.unwrap();
        assert_eq!((buffer[0], buffer[18], len), (REQUEST, 11, 40));
        // Neither someone else nor an answer for another call lets the phone in.
        stranger.send_to(&answer(0, 6, 66), phone).await.unwrap();
        relay.send_to(&answer(0, 7, 66), phone).await.unwrap();
        let (len, _) = relay.recv_from(&mut buffer).await.unwrap();
        assert_eq!((buffer[6], len), (2, 40)); // the second try
        assert!(joined.try_recv().is_err());
        relay.send_to(&answer(0, 6, 77), phone).await.unwrap();
        assert_eq!(joined.await.unwrap(), relay.local_addr().unwrap());

        drop(leave);
        task.await.unwrap();
        let (len, _) = relay.recv_from(&mut buffer).await.unwrap();
        assert_eq!((buffer[14], buffer[18], len), (77, 3, 25));
        assert!(refusing.try_recv_from(&mut buffer).is_err()); // not asked again

        // Without a relay left, the sender is dropped.
        let (sender, joined) = oneshot::channel();
        let (_leave, left) = oneshot::channel();
        let party = Party { own_id: 1, partner_id: 5, call_id: 6, is_caller: true };
        tokio::spawn(join(party, "ab".to_string(), vec![refusing.local_addr().unwrap()], sender, left));
        let (_, phone) = refusing.recv_from(&mut buffer).await.unwrap();
        refusing.send_to(&answer(-5, 6, 0), phone).await.unwrap();
        assert!(joined.await.is_err());
    }

    #[test]
    fn relay_answers_are_read() {
        let mut answer = request(CMD_SIGN_IN_CALLER, 9, 1, 0);
        answer[0] = RESPONSE;
        answer.push(1);
        let mut refused = answer.clone();
        refused.extend((-5i32).to_le_bytes());
        assert!(parse_packet(&refused) == Some(FromRelay::Refused(-5)));
        for field in [0u32, 6, 77] {
            assert!(parse_packet(&answer).is_none());
            answer.extend(field.to_le_bytes());
        }
        assert!(parse_packet(&answer) == Some(FromRelay::SignedIn { call_id: 6, token: 77 }));
        assert!(parse_packet(&[4, 1, 2]) == Some(FromRelay::Audio(&[1, 2])));
        assert!(parse_packet(&[]).is_none());
        // A packet for a direct connection.
        assert!(parse_packet(&[0x7f; 40]).is_none());
    }
}
