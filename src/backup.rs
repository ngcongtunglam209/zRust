//! Reads the message backup made by the official Zalo Android app.
//!
//! The file is AES-256-CBC with a zero IV, which starts again every 64 KiB. Inside are a signature (`ZDB4.0` or `ZDB4.1`), a small
//! list of files, and one xz stream holding those files one after another: a SQLite database per
//! conversation.

use std::collections::HashSet;
use std::io::{self, Read};
use std::num::NonZeroU32;

use aes::cipher::{BlockDecryptMut, KeyIvInit, block_padding::NoPadding};
use aws_lc_rs::{digest, pbkdf2};
use base64::Engine as _;
use rusqlite::{Connection, MAIN_DB};
use serde_json::Value;

use crate::history::loads_older;
use crate::mobile::{Card, ChatMessage, md5_hex, picture_url};
use crate::socket::open;

// shortcut: every chat is unpacked in memory, use a file on disk when a real backup needs more.
const MAX_DATABASE_BYTES: u64 = 128 << 20;
const MAX_UNPACKED_BYTES: u64 = 1 << 30;
/// Zalo encrypts each piece of this size on its own.
const CIPHER_CHUNK: usize = 64 << 10;

/// The code Zalo's app uses for people who let their Zalo account protect the backup.
pub fn account_code(uid: i64) -> String {
    // Fixed text from the APK (`mtz.a`), the same for every user; not a secret.
    format!("{uid}b6ecddf3d8073d1205aa30fa4889be288d64a710e9e119bcd60347ec94bfe699") // betterleaks:allow
}

/// Which data access code locks the backup, as Zalo's `encrypt_type` number and the code itself.
/// `account_type` is what Zalo said at sign-in. A wrong guess would use up one of the user's tries.
pub fn access_code(typed: &str, account_type: Option<i64>, uid: i64) -> Result<(i64, String), &'static str> {
    match (typed.len(), account_type) {
        (0, Some(4)) => Ok((4, account_code(uid))),
        (0, Some(6)) => Err("This backup is locked with your Google account, which zrust cannot use. In Zalo, change to a 6-digit PIN, make a new backup, then sign in to zrust again."),
        (6, _) if typed.bytes().all(|byte| byte.is_ascii_digit()) => Ok((2, typed.to_string())),
        (64, _) => Ok((3, typed.to_string())),
        _ => Err("Enter the 6-digit PIN or the 64-character code from Zalo."),
    }
}

/// Key made from the user's data access code, which unlocks the backup key kept by Zalo.
pub fn protection_key(code: &str, uid: i64) -> [u8; 32] {
    let salt = format!("{}_5b!B*2AX@", md5_hex(uid.to_string().as_bytes()));
    let mut key = [0; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(10_000).expect("not zero"),
        salt.as_bytes(),
        code.as_bytes(),
        &mut key,
    );
    key
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(digest::digest(&digest::SHA256, data))
}

/// Opens the `backup_key` that Zalo returned. `encrypted_secret_key` is ciphertext, nonce, tag.
pub fn unlock_key(backup_key: &Value, protection_key: &[u8; 32]) -> Option<[u8; 32]> {
    let mut data = decode_base64(backup_key["encrypted_secret_key"].as_str()?)?;
    let tail = data.len().checked_sub(12 + 16)?;
    data[tail..].rotate_left(12);
    let key = open(protection_key, data).ok()?;
    let matches = backup_key["secret_key_sha256"]
        .as_str()
        .is_some_and(|sum| sum.eq_ignore_ascii_case(&sha256_hex(&key)));
    key.try_into().ok().filter(|_| matches)
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let text: String = text.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// Chats and groups the user hid behind a PIN in the official app, from `hidden_chat`.
pub fn hidden_chats(encoded: &str, key: &[u8; 32]) -> Result<HashSet<i64>, String> {
    if encoded.is_empty() {
        return Ok(HashSet::new());
    }
    let unreadable = || "the list of hidden chats could not be read".to_string();
    let mut data = decode_base64(encoded).filter(|data| data.len() > 12).ok_or_else(unreadable)?;
    data.rotate_left(12); // The nonce comes first here.
    let data = open(key, data).map_err(|_| unreadable())?;
    let list: Value = serde_json::from_reader(flate2::read::GzDecoder::new(&data[..]))
        .map_err(|_| unreadable())?;
    // Zalo writes `{}` when the user has never set a PIN to hide chats.
    if list.as_object().is_some_and(|list| list.is_empty()) {
        return Ok(HashSet::new());
    }
    list["threads"]
        .as_array()
        .ok_or_else(unreadable)?
        .iter()
        .map(|thread| match &thread["id"] {
            Value::String(id) => id.parse().map_err(|_| unreadable()),
            id => id.as_i64().ok_or_else(unreadable),
        })
        .collect()
}

/// Returns the one-to-one messages. Groups and My Cloud are left out: Zalo still serves those.
pub fn read_messages(
    mut file: Vec<u8>,
    key: &[u8; 32],
    uid: i64,
    hidden: &HashSet<i64>,
) -> Result<Vec<ChatMessage>, String> {
    // Zalo adds an unencrypted note after the last block.
    file.truncate(file.len() / 16 * 16);
    for chunk in file.chunks_mut(CIPHER_CHUNK) {
        cbc::Decryptor::<aes::Aes256>::new(key.into(), &[0; 16].into())
            .decrypt_padded_mut::<NoPadding>(chunk)
            .map_err(|_| "the backup file could not be decrypted")?;
    }
    let mut rest = &file[..];
    let signature = take(&mut rest, 6)?;
    let wide_sizes = match signature {
        b"ZDB4.0" => false,
        b"ZDB4.1" => true,
        _ => return Err("the backup is locked with another key".to_string()),
    };
    take(&mut rest, 8)?; // Size and xxHash; the xz stream has its own checksum.
    let count = take_u32(&mut rest)?;
    let mut entries = Vec::new();
    let mut unpacked: u64 = 0;
    for _ in 0..count {
        let length = take_u32(&mut rest)?;
        let name = String::from_utf8_lossy(take(&mut rest, length as usize)?).into_owned();
        let size = if wide_sizes {
            u64::from_le_bytes(take(&mut rest, 8)?.try_into().expect("8 bytes"))
        } else {
            u64::from(take_u32(&mut rest)?)
        };
        unpacked = unpacked.saturating_add(size);
        if size > MAX_DATABASE_BYTES || unpacked > MAX_UNPACKED_BYTES {
            return Err("the backup is too large for this version".to_string());
        }
        entries.push((name, size));
    }

    let mut stream = liblzma::read::XzDecoder::new(rest);
    let mut messages = Vec::new();
    for (name, size) in entries {
        let mut entry = stream.by_ref().take(size);
        let thread_id = one_to_one_id(&name).filter(|id| !hidden.contains(id));
        let Some(thread_id) = thread_id else {
            io::copy(&mut entry, &mut io::sink()).map_err(|e| damaged(&e))?;
            continue;
        };
        let mut database = Vec::new();
        entry.read_to_end(&mut database).map_err(|e| damaged(&e))?;
        if database.len() as u64 != size {
            return Err("the backup file is incomplete".to_string());
        }
        read_conversation(database, thread_id, uid, &mut messages)
            .map_err(|e| damaged(&e))?;
    }
    Ok(messages)
}

fn damaged(error: &dyn std::fmt::Display) -> String {
    log::warn!("Backup: {error}");
    "the backup file is damaged".to_string()
}

fn take<'a>(rest: &mut &'a [u8], length: usize) -> Result<&'a [u8], String> {
    let (taken, after) = rest.split_at_checked(length).ok_or("the backup file is incomplete")?;
    *rest = after;
    Ok(taken)
}

fn take_u32(rest: &mut &[u8]) -> Result<u32, String> {
    Ok(u32::from_be_bytes(take(rest, 4)?.try_into().expect("4 bytes")))
}

/// `<uid>.db` is a one-to-one conversation; group files have a prefix.
fn one_to_one_id(name: &str) -> Option<i64> {
    let id = name.strip_suffix(".db")?.parse().ok()?;
    (!loads_older(id, false)).then_some(id)
}

fn read_conversation(
    mut database: Vec<u8>,
    thread_id: i64,
    uid: i64,
    messages: &mut Vec<ChatMessage>,
) -> rusqlite::Result<()> {
    // A database in memory has no write-ahead log, so mark it as not using one.
    if let Some(versions) = database.get_mut(18..20) {
        versions.fill(1);
    }
    let mut connection = Connection::open_in_memory()?;
    connection.deserialize_read_exact(MAIN_DB, &database[..], database.len(), true)?;
    drop(database);
    let mut statement = connection.prepare(
        // Some of these numbers are stored as text.
        "SELECT CAST(SenderId AS INTEGER), CAST(CliMsgId AS INTEGER), CAST(GlbMsgId AS INTEGER),
         CAST(MsgType AS INTEGER), CAST(TimeStamp AS INTEGER), CAST(MsgContent AS TEXT)
         FROM ChatContent",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let number = |column| Ok::<i64, rusqlite::Error>(row.get::<_, Option<i64>>(column)?.unwrap_or(0));
        let text = row.get::<_, Option<String>>(5)?.unwrap_or_default();
        let kind = kind(number(3)?);
        messages.push(ChatMessage {
            id: number(2)?,
            cli_id: number(1)?,
            thread_id,
            is_group: false,
            is_self: number(0)? == uid,
            ts_ms: number(4)?,
            sender_name: String::new(),
            picture: picture_url(kind, &Value::from(text.as_str())),
            text,
            kind: kind.to_string(),
            file: None,
            sender_id: number(0)?,
            quote: None,
            card: Card::default(),
        });
    }
    Ok(())
}

/// Names that `chat_message_text` knows, for Zalo's stored type numbers.
fn kind(number: i64) -> &'static str {
    match number {
        0 | 1 => "webchat",
        3 | 4 | 31 => "chat.photo",
        6 => "chat.voice",
        10 => "chat.sticker",
        18 => "chat.location",
        19 | 28 => "chat.video",
        22 => "chat.file",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use aes::cipher::BlockEncryptMut;
    use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};

    use super::*;

    const UID: i64 = 100;
    const KEY: [u8; 32] = [7; 32];
    const NONCE: [u8; 12] = [9; 12];

    /// Ciphertext followed by its tag.
    fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
        let mut data = plain.to_vec();
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).unwrap())
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(NONCE),
                Aad::empty(),
                &mut data,
            )
            .unwrap();
        data
    }

    fn base64(data: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(data)
    }

    fn database(sender: i64, text: &str) -> Vec<u8> {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE ChatContent (SenderId INTEGER, CliMsgId INTEGER, GlbMsgId INTEGER,
                 MsgType INTEGER, TimeStamp TEXT, MsgContent TEXT)",
            )
            .unwrap();
        connection
            .execute("INSERT INTO ChatContent VALUES (?, 5, 6, 0, 7, ?)", (sender, text))
            .unwrap();
        connection.serialize(MAIN_DB).unwrap().to_vec()
    }

    fn encrypt(mut plain: Vec<u8>) -> Vec<u8> {
        plain.resize(plain.len().next_multiple_of(16), 0);
        for chunk in plain.chunks_mut(CIPHER_CHUNK) {
            let length = chunk.len();
            cbc::Encryptor::<aes::Aes256>::new(&KEY.into(), &[0; 16].into())
                .encrypt_padded_mut::<NoPadding>(chunk, length)
                .unwrap();
        }
        plain
    }

    fn backup(signature: &[u8], files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut plain = [signature, &[0; 8], &(files.len() as u32).to_be_bytes()].concat();
        let mut xz = liblzma::write::XzEncoder::new(Vec::new(), 1);
        for (name, data) in files {
            plain.extend((name.len() as u32).to_be_bytes());
            plain.extend(name.as_bytes());
            if signature == b"ZDB4.1" {
                plain.extend((data.len() as u64).to_le_bytes());
            } else {
                plain.extend((data.len() as u32).to_be_bytes());
            }
            xz.write_all(data).unwrap();
        }
        plain.extend(xz.finish().unwrap());
        [encrypt(plain), b"note".to_vec()].concat()
    }

    #[test]
    fn reads_only_visible_one_to_one_conversations() {
        // Hashes do not compress, so the file is longer than one encrypted piece.
        let group = (0..5000).flat_map(|n: u32| sha256_hex(&n.to_be_bytes()).into_bytes()).collect();
        for signature in [b"ZDB4.0", b"ZDB4.1"] {
            let file = backup(
                signature,
                &[
                    ("group_300.db", Vec::clone(&group)),
                    ("200.db", database(200, "hello")),
                    ("201.db", database(UID, "hidden")),
                    ("204278670.db", database(UID, "cloud")),
                    ("202.db", database(UID, "mine")),
                ],
            );
            assert!(file.len() > 2 * CIPHER_CHUNK);
            let messages =
                read_messages(file, &KEY, UID, &HashSet::from([201])).unwrap();
            let found: Vec<_> = messages
                .iter()
                .map(|m| (m.thread_id, m.id, m.cli_id, m.ts_ms, m.is_self, m.text.as_str()))
                .collect();
            assert_eq!(found, [(200, 6, 5, 7, false, "hello"), (202, 6, 5, 7, true, "mine")]);
        }
    }

    #[test]
    fn hidden_chats_are_listed_and_a_bad_list_is_an_error() {
        let encode = |list: &str| {
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), Default::default());
            gzip.write_all(list.as_bytes()).unwrap();
            base64(&[&NONCE[..], &seal(&KEY, &gzip.finish().unwrap())].concat())
        };
        let encoded = encode(r#"{"resetCount":1,"threads":[{"id":"201","type":1},{"id":"300","type":2}]}"#);
        assert_eq!(hidden_chats(&encode("{}"), &KEY).unwrap(), HashSet::new());
        assert!(hidden_chats(&encode(r#"{"resetCount":1}"#), &KEY).is_err());
        assert_eq!(hidden_chats(&encoded, &KEY).unwrap(), HashSet::from([201, 300]));
        assert_eq!(hidden_chats("", &KEY).unwrap(), HashSet::new());
        assert!(hidden_chats(&encoded, &[0; 32]).is_err());
        assert!(hidden_chats("AAAA", &KEY).is_err());
    }

    #[test]
    fn backup_key_opens_only_with_the_right_code() {
        let code = protection_key("123456", UID);
        let sealed = seal(&code, &KEY);
        let (text, tag) = sealed.split_at(32);
        let mut answer = serde_json::json!({
            "encrypted_secret_key": base64(&[text, &NONCE, tag].concat()),
            "secret_key_sha256": sha256_hex(&KEY),
        });
        assert_eq!(unlock_key(&answer, &code), Some(KEY));
        assert_eq!(unlock_key(&answer, &protection_key("123457", UID)), None);
        answer["secret_key_sha256"] = "00".into();
        assert_eq!(unlock_key(&answer, &code), None);
        assert_eq!(unlock_key(&Value::Null, &code), None);
    }

    #[test]
    fn a_code_is_needed_only_when_the_user_made_one() {
        let kind = |typed: &str, account| access_code(typed, account, UID).map(|(kind, _)| kind).ok();
        assert_eq!(kind("", Some(4)), Some(4));
        assert_eq!(kind("123456", Some(2)), Some(2));
        assert_eq!(kind(&"A1".repeat(32), None), Some(3));
        for (typed, account) in [("", None), ("", Some(2)), ("", Some(6)), ("12345a", Some(2)), ("1234", None)] {
            assert_eq!(kind(typed, account), None);
        }
        assert!(account_code(UID).starts_with("100b6ec"));
    }

    #[test]
    fn a_huge_size_is_refused_before_unpacking() {
        let header = [&b"ZDB4.1"[..], &[0; 8], &1u32.to_be_bytes(), &6u32.to_be_bytes(), b"200.db"];
        let file = encrypt([&header.concat()[..], &u64::MAX.to_le_bytes()].concat());
        let error = read_messages(file, &KEY, UID, &HashSet::new()).unwrap_err();
        assert!(error.contains("too large"));
    }

    #[test]
    fn wrong_key_and_cut_file_are_errors() {
        let file = backup(b"ZDB4.1", &[("200.db", database(200, &"long text ".repeat(500)))]);
        let none = HashSet::new();
        assert!(read_messages(file.clone(), &[b'0'; 32], UID, &none).is_err());
        let cut = file[..file.len() / 2].to_vec();
        assert!(read_messages(cut, &KEY, UID, &none).is_err());
        assert!(read_messages(Vec::new(), &KEY, UID, &none).is_err());
    }
}
