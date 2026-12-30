//! Reads the message backup made by the official Zalo Android app.
//!
//! The file is AES-256-CBC with a zero IV. Inside are a signature (`ZDB4.0` or `ZDB4.1`), a small
//! list of files, and one xz stream holding those files one after another: a SQLite database per
//! conversation.

use std::collections::HashSet;
use std::io::{self, Read};

use aes::cipher::{BlockDecrypt, BlockDecryptMut, KeyInit, KeyIvInit, block_padding::NoPadding};
use base64::Engine as _;
use rusqlite::{Connection, MAIN_DB};
use serde_json::Value;

use crate::history::loads_older;
use crate::mobile::{ChatMessage, md5_hex, picture_url};

/// Key of a backup that was made without a password.
pub fn key_without_password(uid: i64) -> [u8; 32] {
    let digest = md5_hex(uid.to_string().as_bytes());
    digest.as_bytes().try_into().expect("an MD5 digest is 32 hex digits")
}

/// One-to-one chats the user hid behind a PIN in the official app, from `hidden_chat`.
pub fn hidden_chats(encoded: &str, key: &[u8; 32]) -> Result<HashSet<i64>, String> {
    if encoded.is_empty() {
        return Ok(HashSet::new());
    }
    let unreadable = || "the list of hidden chats could not be read".to_string();
    let mut data = base64::engine::general_purpose::STANDARD
        .decode(encoded.split_whitespace().collect::<String>())
        .map_err(|_| unreadable())?;
    let cipher = hex::decode(key)
        .ok()
        .and_then(|key| aes::Aes128::new_from_slice(&key).ok())
        .ok_or_else(unreadable)?;
    for block in data.chunks_exact_mut(16) {
        cipher.decrypt_block(block.into());
    }
    let list: Value = serde_json::from_reader(flate2::read::GzDecoder::new(&data[..]))
        .map_err(|_| unreadable())?;
    list["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|thread| thread["type"] == 1)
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
    let plain = cbc::Decryptor::<aes::Aes256>::new(key.into(), &[0; 16].into())
        .decrypt_padded_mut::<NoPadding>(&mut file)
        .map_err(|_| "the backup file could not be decrypted")?;
    let mut rest = plain;
    let signature = take(&mut rest, 6)?;
    let wide_sizes = match signature {
        b"ZDB4.0" => false,
        b"ZDB4.1" => true,
        _ => return Err("the backup is locked with another key".to_string()),
    };
    take(&mut rest, 8)?; // Size and xxHash; the xz stream has its own checksum.
    let count = take_u32(&mut rest)?;
    let mut entries = Vec::new();
    for _ in 0..count {
        let length = take_u32(&mut rest)?;
        let name = String::from_utf8_lossy(take(&mut rest, length as usize)?).into_owned();
        let size = if wide_sizes {
            u64::from_le_bytes(take(&mut rest, 8)?.try_into().expect("8 bytes"))
        } else {
            u64::from(take_u32(&mut rest)?)
        };
        entries.push((name, size));
    }

    let mut stream = liblzma::read::XzDecoder::new(rest);
    let mut messages = Vec::new();
    for (name, size) in entries {
        let mut entry = stream.by_ref().take(size);
        let thread_id = one_to_one_id(&name).filter(|id| !hidden.contains(id));
        let Some(thread_id) = thread_id else {
            io::copy(&mut entry, &mut io::sink()).map_err(|e| format!("backup data: {e}"))?;
            continue;
        };
        let mut database = Vec::new();
        entry.read_to_end(&mut database).map_err(|e| format!("backup data: {e}"))?;
        if database.len() as u64 != size {
            return Err("the backup file is incomplete".to_string());
        }
        read_conversation(database, thread_id, uid, &mut messages)
            .map_err(|e| format!("backup database: {e}"))?;
    }
    Ok(messages)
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
        "SELECT SenderId, CliMsgId, GlbMsgId, MsgType, TimeStamp, MsgContent FROM ChatContent",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let sender: i64 = row.get(0)?;
        let text = row.get::<_, Option<String>>(5)?.unwrap_or_default();
        let kind = kind(row.get(3)?);
        messages.push(ChatMessage {
            id: row.get(2)?,
            cli_id: row.get(1)?,
            thread_id,
            is_group: false,
            is_self: sender == uid,
            ts_ms: row.get(4)?,
            sender_name: String::new(),
            picture: picture_url(kind, &Value::from(text.as_str())),
            text,
            kind: kind.to_string(),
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

    use aes::cipher::{BlockEncrypt, BlockEncryptMut};

    use super::*;

    const UID: i64 = 100;

    fn database(sender: i64, text: &str) -> Vec<u8> {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE ChatContent (SenderId INTEGER, CliMsgId INTEGER, GlbMsgId INTEGER,
                 MsgType INTEGER, TimeStamp INTEGER, MsgContent TEXT)",
            )
            .unwrap();
        connection
            .execute("INSERT INTO ChatContent VALUES (?, 5, 6, 0, 7, ?)", (sender, text))
            .unwrap();
        connection.serialize(MAIN_DB).unwrap().to_vec()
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
        plain.resize(plain.len().next_multiple_of(16), 0);
        let length = plain.len();
        cbc::Encryptor::<aes::Aes256>::new(&key_without_password(UID).into(), &[0; 16].into())
            .encrypt_padded_mut::<NoPadding>(&mut plain, length)
            .unwrap();
        plain.extend(b"note");
        plain
    }

    #[test]
    fn reads_only_visible_one_to_one_conversations() {
        for signature in [b"ZDB4.0", b"ZDB4.1"] {
            let file = backup(
                signature,
                &[
                    ("group_300.db", database(200, "group")),
                    ("200.db", database(200, "hello")),
                    ("201.db", database(UID, "hidden")),
                    ("204278670.db", database(UID, "cloud")),
                    ("202.db", database(UID, "mine")),
                ],
            );
            let messages =
                read_messages(file, &key_without_password(UID), UID, &HashSet::from([201])).unwrap();
            let found: Vec<_> = messages
                .iter()
                .map(|m| (m.thread_id, m.id, m.cli_id, m.ts_ms, m.is_self, m.text.as_str()))
                .collect();
            assert_eq!(found, [(200, 6, 5, 7, false, "hello"), (202, 6, 5, 7, true, "mine")]);
        }
    }

    #[test]
    fn hidden_chats_are_listed_and_a_bad_list_is_an_error() {
        let list = br#"{"resetCount":1,"threads":[{"id":"201","type":1},{"id":"300","type":2}]}"#;
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        gzip.write_all(list).unwrap();
        let mut data = gzip.finish().unwrap();
        data.resize(data.len().next_multiple_of(16), 0);
        let key = key_without_password(UID);
        let cipher = aes::Aes128::new_from_slice(&hex::decode(key).unwrap()).unwrap();
        for block in data.chunks_exact_mut(16) {
            cipher.encrypt_block(block.into());
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(data);
        assert_eq!(hidden_chats(&encoded, &key).unwrap(), HashSet::from([201]));
        assert_eq!(hidden_chats("", &key).unwrap(), HashSet::new());
        assert!(hidden_chats(&encoded, &[b'0'; 32]).is_err());
    }

    #[test]
    fn wrong_key_and_cut_file_are_errors() {
        let file = backup(b"ZDB4.1", &[("200.db", database(200, &"long text ".repeat(500)))]);
        let none = HashSet::new();
        assert!(read_messages(file.clone(), &[b'0'; 32], UID, &none).is_err());
        let cut = file[..file.len() / 2].to_vec();
        assert!(read_messages(cut, &key_without_password(UID), UID, &none).is_err());
        assert!(read_messages(Vec::new(), &key_without_password(UID), UID, &none).is_err());
    }
}
