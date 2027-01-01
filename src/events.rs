//! `UiEvent` as JSON for the Kotlin interface. It carries names and message texts: never log it.
//! `Events.kt` reads it, and both sides are tested with `android/src/test/resources/events.jsonl`.

use crate::{
    app_core::UiEvent,
    call::{End, State},
};
use serde_json::json;

/// The event, and the RGBA bytes of its picture if it has one.
pub fn encode(event: UiEvent) -> (String, Vec<u8>) {
    let mut pixels = Vec::new();
    let value = match event {
        UiEvent::Busy(on) => json!({ "type": "Busy", "on": on }),
        UiEvent::Status { text, error } => json!({ "type": "Status", "text": text, "error": error }),
        UiEvent::AskQuestion { title, message, choices, required, rejection } => {
            let choices: Vec<_> = choices
                .iter()
                .map(|choice| json!({ "label": choice.label, "avatar_url": choice.avatar_url }))
                .collect();
            json!({
                "type": "AskQuestion",
                "title": title,
                "message": message,
                "choices": choices,
                "required": required,
                "rejection": rejection,
            })
        }
        UiEvent::ChoicesSelected(selected) => json!({ "type": "ChoicesSelected", "selected": selected }),
        UiEvent::AskCode { way, wait_minutes } => {
            json!({ "type": "AskCode", "way": way, "wait_minutes": wait_minutes })
        }
        UiEvent::AskCaptcha { width, height, rgba } => {
            pixels = rgba;
            json!({ "type": "AskCaptcha", "width": width, "height": height })
        }
        UiEvent::SignedIn { account } => json!({ "type": "SignedIn", "account": account }),
        UiEvent::SignInCancelled => json!({ "type": "SignInCancelled" }),
        UiEvent::LoggingOut(on) => json!({ "type": "LoggingOut", "on": on }),
        UiEvent::SignedOut => json!({ "type": "SignedOut" }),
        UiEvent::SessionOver => json!({ "type": "SessionOver" }),
        UiEvent::Inbox(conversations) => json!({ "type": "Inbox", "conversations": conversations }),
        UiEvent::LoadFailed(on) => json!({ "type": "LoadFailed", "on": on }),
        UiEvent::Connected => json!({ "type": "Connected" }),
        UiEvent::LiveDown(on) => json!({ "type": "LiveDown", "on": on }),
        UiEvent::Sending { thread_id, message } => {
            json!({ "type": "Sending", "thread_id": thread_id, "message": message })
        }
        UiEvent::UploadProgress { sent, total } => {
            json!({ "type": "UploadProgress", "sent": sent, "total": total })
        }
        UiEvent::SendDone { thread_id, text, error } => {
            json!({ "type": "SendDone", "thread_id": thread_id, "text": text, "error": error })
        }
        UiEvent::DownloadProgress { thread_id, id, ts_ms, received, total } => json!({
            "type": "DownloadProgress",
            "thread_id": thread_id,
            "id": id,
            "ts_ms": ts_ms,
            "received": received,
            "total": total,
        }),
        UiEvent::DownloadDone { thread_id, id, ts_ms, result } => {
            let (path, name) = result.as_ref().ok().map(|(path, name)| (path, name)).unzip();
            json!({
                "type": "DownloadDone",
                "thread_id": thread_id,
                "id": id,
                "ts_ms": ts_ms,
                "path": path,
                "name": name,
                "error": result.as_ref().err(),
            })
        }
        UiEvent::ChangeDone { thread_id, error } => {
            json!({ "type": "ChangeDone", "thread_id": thread_id, "error": error })
        }
        UiEvent::Older { thread_id, result } => {
            let (messages, more, error) = match result {
                Ok((messages, more)) => (messages, more, None),
                Err(error) => (Vec::new(), false, Some(error)),
            };
            json!({
                "type": "Older",
                "thread_id": thread_id,
                "messages": messages,
                "more": more,
                "error": error,
            })
        }
        UiEvent::Members(Ok(list)) => {
            let members: Vec<_> = list
                .members
                .iter()
                .map(|member| {
                    let avatar = list.pictures.get(&member.id).map_or("", String::as_str);
                    json!({ "id": member.id, "name": member.name, "role": member.role, "avatar": avatar })
                })
                .collect();
            json!({
                "type": "Members",
                "members": members,
                "received": list.received,
                "total": list.total,
                "hidden": list.hidden,
            })
        }
        UiEvent::Members(Err(error)) => json!({ "type": "MembersFailed", "error": error }),
        UiEvent::Profile { id, result } => {
            let error = result.as_ref().err();
            json!({ "type": "Profile", "id": id, "profile": result.as_ref().ok(), "error": error })
        }
        UiEvent::Friends { friends, error } => {
            json!({ "type": "Friends", "friends": friends, "error": error })
        }
        UiEvent::Call(call) => {
            let state = match call.state {
                State::Requested | State::SigningIn | State::Offered | State::Accepted => "CONNECTING",
                State::Ringing => "RINGING",
                State::Active => "ACTIVE",
                State::Ended(End::HungUp) => "HUNG_UP",
                State::Ended(End::TheyHungUp) => "THEY_HUNG_UP",
                State::Ended(End::Declined) => "DECLINED",
                State::Ended(End::Busy) => "BUSY",
                State::Ended(End::NoAnswer) => "NO_ANSWER",
                State::Ended(End::Lost) => "LOST",
                State::Ended(End::Unusable(_) | End::Refused(_)) => "FAILED",
                State::Ended(End::Disconnected) => "DISCONNECTED",
            };
            json!({ "type": "Call", "peer": call.peer, "outgoing": call.outgoing, "state": state, "refusal": call.refusal })
        }
        UiEvent::StickerPacks { packs, error } => {
            json!({ "type": "StickerPacks", "packs": packs, "error": error })
        }
        UiEvent::StickerPack { pack, result } => {
            let (name, stickers, error) = match result {
                Ok((name, stickers)) => (name, stickers, None),
                Err(error) => (String::new(), Vec::new(), Some(error)),
            };
            let stickers: Vec<_> = stickers
                .iter()
                .map(|sticker| {
                    json!({
                        "id": sticker.id,
                        "pack": sticker.pack,
                        "kind": sticker.kind,
                        "picture": sticker.picture_url(),
                    })
                })
                .collect();
            json!({ "type": "StickerPack", "pack": pack, "name": name, "stickers": stickers, "error": error })
        }
        UiEvent::Picture { url, max_size, picture } => {
            let (width, height) = picture.as_ref().map_or((0, 0), |picture| picture.dimensions());
            pixels = picture.map(|picture| picture.into_raw()).unwrap_or_default();
            // Without a size it failed.
            json!({ "type": "Picture", "url": url, "max_size": max_size, "width": width, "height": height })
        }
        UiEvent::Failed { message } => json!({ "type": "Failed", "message": message }),
    };
    (value.to_string(), pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app_core::{CallInfo, Conversation, FileInfo, Message, QuoteInfo, ReactionCount},
        mobile::{Card, CardItem, Choice, Friend, GroupMember, GroupMembers, Profile, Sticker},
    };

    fn message(id: i64, text: &str) -> Message {
        Message {
            id,
            ts_ms: 1_900_000_000_123,
            sender: "Trần Ví Dụ".to_string(),
            avatar: "https://example.com/s.jpg".to_string(),
            text: text.to_string(),
            link: "https://example.com/a?b=1".to_string(),
            picture: String::new(),
            file: None,
            from_me: false,
            sending: id == 0,
            can_recall: id == 5,
            can_reply: id == 5,
            quote: None,
            card: Card::default(),
            reactions: Vec::new(),
        }
    }

    /// Every event once. After a change here, run the tests with `ZRUST_WRITE_EVENTS` set to a file
    /// name, put that file in place of `events.jsonl`, then make the Kotlin test pass.
    #[test]
    fn kotlin_reads_the_same_events() {
        let choice = Choice {
            id: "1".to_string(),
            label: "Bạn thử \"1\"".to_string(),
            avatar_url: "https://example.com/1.jpg".to_string(),
        };
        let file = FileInfo { name: "Bản thảo.pdf".to_string(), size: 5_000_000_000, video: false };
        let quote = QuoteInfo { sender: "An Ví Dụ".to_string(), text: "[Photo]".to_string(), from_me: true };
        let reactions = vec![ReactionCount { emoji: "❤️".to_string(), count: 2, mine: true }];
        let with_file = Message { file: Some(file), quote: Some(quote), reactions, ..message(6, "[File]") };
        let header = CardItem {
            title: "Đơn thử".to_string(),
            text: "Dòng 1\nDòng 2".to_string(),
            picture: "https://example.com/h.jpg".to_string(),
            link: "https://example.com/h".to_string(),
            reply: String::new(),
        };
        let button = CardItem { title: "Xem".to_string(), reply: "#xem".to_string(), ..CardItem::default() };
        let with_card = Message { card: Card { parts: vec![header], buttons: vec![button] }, ..message(7, "Đơn thử") };
        let conversation = Conversation {
            id: 9_007_199_254_740_993, // does not fit a double
            is_group: true,
            title: "Nhóm thử 👋🏽".to_string(),
            avatar: "https://example.com/g.jpg".to_string(),
            preview: "Dòng 1\nDòng 2".to_string(),
            last_ts_ms: 1_900_000_000_123,
            unread: true,
            loads_older: true,
            muted: true,
            messages: vec![message(5, "Xin chào"), message(0, "Đang gửi"), with_file, with_card],
        };
        let members = GroupMembers {
            members: vec![GroupMember { id: 3, name: "Lê Giả Định".to_string(), role: "Owner" }],
            // The one who is not in the list must not be in the event either.
            pictures: [3, 4].map(|id| (id, format!("https://example.com/m{id}.jpg"))).into(),
            received: 1,
            total: 30,
            hidden: true,
        };
        let profile = Profile {
            name: "Bạn Thử".to_string(),
            username: "banthu".to_string(),
            bio: "Dòng 1\nDòng 2".to_string(),
            gender: "Female",
            birthday: "12/08".to_string(),
            phone: "0000".to_string(),
            avatar: "https://example.com/a.jpg".to_string(),
            cover: "https://example.com/c.jpg".to_string(),
            official: true,
            business: false,
        };
        let picture = image::RgbaImage::from_pixel(1, 2, image::Rgba([1, 2, 3, 255]));
        let url = "https://example.com/p.jpg".to_string();
        let events = [
            UiEvent::Busy(true),
            UiEvent::Status { text: "Loading".to_string(), error: false },
            UiEvent::AskQuestion {
                title: "Ai là bạn?".to_string(),
                message: "Chọn 1".to_string(),
                choices: vec![choice],
                required: 1,
                rejection: None,
            },
            UiEvent::ChoicesSelected(vec![true, false]),
            UiEvent::AskCode { way: "Email\na***@***.com".to_string(), wait_minutes: 15 },
            UiEvent::AskCaptcha { width: 1, height: 1, rgba: vec![9, 8, 7, 255] },
            UiEvent::SignedIn { account: "Tài khoản thử".to_string() },
            UiEvent::SignInCancelled,
            UiEvent::LoggingOut(true),
            UiEvent::SignedOut,
            UiEvent::SessionOver,
            UiEvent::Inbox(vec![conversation]),
            UiEvent::LoadFailed(true),
            UiEvent::Connected,
            UiEvent::LiveDown(true),
            UiEvent::Sending { thread_id: 7, message: message(0, "Đang gửi") },
            UiEvent::UploadProgress { sent: 2_097_152, total: 5_000_000_000 },
            UiEvent::SendDone { thread_id: 7, text: "Đã gửi".to_string(), error: None },
            UiEvent::SendDone { thread_id: 7, text: "Chưa gửi".to_string(), error: Some("No".to_string()) },
            UiEvent::ChangeDone { thread_id: 7, error: None },
            UiEvent::ChangeDone { thread_id: 7, error: Some("No".to_string()) },
            UiEvent::Older { thread_id: 7, result: Ok((vec![message(4, "Cũ")], true)) },
            UiEvent::Older { thread_id: 7, result: Err("No".to_string()) },
            UiEvent::Members(Ok(members)),
            UiEvent::Members(Err("No".to_string())),
            UiEvent::StickerPacks { packs: vec![50, 0], error: None },
            UiEvent::StickerPacks { packs: vec![0], error: Some("No".to_string()) },
            UiEvent::StickerPack {
                pack: 50,
                result: Ok(("Bộ thử".to_string(), vec![Sticker { id: 900, pack: 50, kind: 7 }])),
            },
            UiEvent::StickerPack { pack: 50, result: Err("No".to_string()) },
            UiEvent::Picture { url: url.clone(), max_size: 640, picture: Some(picture) },
            UiEvent::Picture { url, max_size: 640, picture: None },
            UiEvent::Profile { id: 9_007_199_254_740_993, result: Ok(profile) },
            UiEvent::Profile { id: 0, result: Err("No".to_string()) },
            UiEvent::Failed { message: "No".to_string() },
            UiEvent::DownloadProgress { thread_id: 7, id: 6, ts_ms: 8, received: 262_144, total: 5_000_000_000 },
            UiEvent::DownloadDone {
                thread_id: 7,
                id: 6,
                ts_ms: 8,
                result: Ok(("/cache/downloads/1".into(), "Bản thảo.pdf".to_string())),
            },
            UiEvent::DownloadDone { thread_id: 7, id: 6, ts_ms: 8, result: Err("No".to_string()) },
            UiEvent::Friends {
                friends: vec![Friend {
                    id: 9_007_199_254_740_993,
                    name: "Bạn Thử".to_string(),
                    avatar: "https://example.com/a.jpg".to_string(),
                }],
                error: None,
            },
            UiEvent::Friends { friends: Vec::new(), error: Some("No".to_string()) },
            UiEvent::Call(CallInfo {
                peer: 9_007_199_254_740_993,
                outgoing: true,
                state: State::Ringing,
                refusal: String::new(),
            }),
            UiEvent::Call(CallInfo {
                peer: 7,
                outgoing: false,
                state: State::Ended(End::Refused(-1)),
                refusal: "No".to_string(),
            }),
        ];
        let mut lines = String::new();
        let mut sizes = Vec::new();
        for event in events {
            let (json, pixels) = encode(event);
            lines += &json;
            lines.push('\n');
            sizes.push(pixels.len());
        }
        assert_eq!((sizes[5], sizes[29], sizes.iter().sum::<usize>()), (4, 8, 12));
        if let Some(path) = std::env::var_os("ZRUST_WRITE_EVENTS") {
            std::fs::write(path, &lines).unwrap();
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/android/src/test/resources/events.jsonl");
        assert_eq!(std::fs::read_to_string(path).unwrap().replace("\r\n", "\n"), lines);
    }
}
