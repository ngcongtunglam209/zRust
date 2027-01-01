//! Messages kept on this phone, because Zalo only returns the latest few on each load.

use std::{collections::{HashMap, HashSet}, fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    mobile::{AttachedFile, Card, ChatMessage, Friend, RECALLED, Reaction, ReadUpTo, Recall, UNKNOWN_CONTACT, shown_name},
    store::read_text,
};

/// Zalo's fixed account ID for the My Cloud conversation.
pub const MY_CLOUD: i64 = 204_278_670;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub uid: i64,
    pub messages: Vec<ChatMessage>,
    /// By conversation: nothing is missing between this message ID and the newest message.
    /// Anything older stays hidden until paging reaches it, so a hole is never shown as complete.
    pub starts: HashMap<i64, i64>,
    /// Whether the messages were saved by a version that keeps picture addresses.
    #[serde(default)]
    pub pictures: bool,
    /// The same for files and videos.
    #[serde(default)]
    pub files: bool,
    /// The same for quotes and the authors' IDs.
    #[serde(default)]
    pub quotes: bool,
    /// By conversation: time of the newest message the user has opened. Stays on this phone.
    #[serde(default)]
    pub opened: HashMap<i64, i64>,
    /// Messages up to this time never count as unread; 0 until the first complete load.
    #[serde(default)]
    pub unread_since: i64,
    /// Names looked up for people whose messages came without one, by account ID.
    #[serde(default)]
    pub names: HashMap<i64, String>,
    /// Kept because Zalo may still send the original, and a backup can have it.
    #[serde(default)]
    pub recalled: Vec<Recall>,
    /// Read on another device up to a message that is not held yet, at most one per conversation.
    #[serde(default)]
    pub reads: Vec<ReadUpTo>,
    /// By message ID. What was taken back stays, because Zalo can send the reaction again.
    #[serde(default)]
    pub reactions: HashMap<i64, Vec<Reaction>>,
}

/// Zalo's app pages back only in groups and My Cloud.
pub fn loads_older(thread_id: i64, is_group: bool) -> bool {
    is_group || thread_id == MY_CLOUD
}

impl History {
    /// This account's saved messages. An error means the file could not be read, so do not replace it.
    // shortcut: keeps one unreadable file, number them if that ever happens twice.
    pub fn read(path: &Path, uid: i64) -> io::Result<Self> {
        let saved = match read_text(path)? {
            None => None,
            Some(text) => match serde_json::from_str::<Self>(&text) {
                Ok(saved) => Some(saved),
                // Set aside, because Zalo no longer has the one-to-one messages in it.
                Err(_) => {
                    fs::rename(path, path.with_extension("bad"))?;
                    None
                }
            },
        };
        let mut history = saved
            .filter(|saved| saved.uid == uid)
            .unwrap_or_else(|| Self { uid, ..Self::default() });
        history.refetch_for_addresses();
        history.hide_phone_numbers();
        Ok(history)
    }

    /// Older versions saved a phone number that someone uses as their name.
    fn hide_phone_numbers(&mut self) {
        for message in &mut self.messages {
            message.sender_name = shown_name(&message.sender_name);
            if let Some(quote) = &mut message.quote {
                quote.sender_name = shown_name(&quote.sender_name);
            }
        }
        for name in self.names.values_mut() {
            *name = shown_name(name);
        }
    }

    /// Messages saved by an older version have no picture or file addresses, or no quotes. Forgetting
    /// `starts` makes paging fetch them again; the held messages stay.
    fn refetch_for_addresses(&mut self) {
        if !(self.pictures && self.files && self.quotes) {
            self.starts.clear();
            self.pictures = true;
            self.files = true;
            self.quotes = true;
        }
    }

    /// The file of this message. Several messages can have the ID 0, so none if two match.
    pub fn file(&self, thread_id: i64, id: i64, ts_ms: i64) -> Option<AttachedFile> {
        let mut found = self
            .messages
            .iter()
            .filter(|held| (held.thread_id, held.id, held.ts_ms) == (thread_id, id, ts_ms));
        let message = found.next()?;
        if found.next().is_some() { None } else { message.file.clone() }
    }

    /// Takes the content out of recalled messages, for good.
    pub fn recall(&mut self, recalls: Vec<Recall>) {
        for recall in recalls {
            if !self.recalled.contains(&recall) {
                self.recalled.push(recall);
            }
        }
        let mut messages = std::mem::take(&mut self.messages);
        self.hide_recalled(&mut messages);
        self.messages = messages;
        self.forget_recalled_reactions();
    }

    /// Zalo repeats reactions that zrust never confirmed, so an older one never undoes a newer one.
    // shortcut: a person who taps one emoji several times counts once, though Zalo counts every tap;
    // keep the number if that is missed.
    pub fn react(&mut self, reactions: Vec<Reaction>) {
        for new in reactions {
            let held = self.reactions.entry(new.message_id).or_default();
            let same_person = |held: &Reaction| (held.thread_id, held.uid) == (new.thread_id, new.uid);
            let is_old = held.iter().any(|held| {
                same_person(held)
                    && (held.emoji == new.emoji || held.emoji.is_empty())
                    && held.ts_ms >= new.ts_ms
            });
            if is_old {
                continue;
            }
            held.retain(|held| {
                !same_person(held)
                    || held.emoji != new.emoji && !new.emoji.is_empty()
                    || held.ts_ms > new.ts_ms
            });
            held.push(new);
        }
        self.forget_recalled_reactions();
    }

    fn forget_recalled_reactions(&mut self) {
        for recall in &self.recalled {
            if let Some(reactions) = self.reactions.get_mut(&recall.id) {
                reactions.retain(|reaction| reaction.thread_id != recall.thread_id);
            }
        }
    }

    pub fn reactions_to(&self, message: &ChatMessage) -> impl Iterator<Item = &Reaction> {
        let reactions = self.reactions.get(&message.id).filter(|_| message.kind != RECALLED);
        let thread_id = message.thread_id;
        reactions.into_iter().flatten().filter(move |reaction| reaction.on && reaction.thread_id == thread_id)
    }

    /// Call for every message that is about to be added.
    pub fn hide_recalled(&self, messages: &mut Vec<ChatMessage>) {
        messages.retain_mut(|message| {
            let about: Vec<_> = self.recalled.iter().filter(|recall| recall.is_about(message)).collect();
            if !about.is_empty() {
                message.kind = RECALLED.to_string();
                message.text.clear();
                message.picture.clear();
                message.file = None;
                message.quote = None;
                message.card = Card::default();
            }
            // The original must not live on in a reply to it.
            if let Some(recall) = self.recalled.iter().find(|recall| recall.is_quoted_in(message))
                && let Some(quote) = &mut message.quote
            {
                quote.text = if recall.gone { "[Message]" } else { "Message recalled" }.to_string();
            }
            !about.iter().any(|recall| recall.gone)
        });
    }

    /// Call before replacing `messages`: `latest` has to be compared with what was held until now.
    pub fn note_latest(&mut self, latest: &[ChatMessage]) {
        let mut oldest: HashMap<i64, i64> = HashMap::new();
        for message in latest {
            if message.id > 0 && loads_older(message.thread_id, message.is_group) {
                let id = oldest.entry(message.thread_id).or_insert(message.id);
                *id = message.id.min(*id);
            }
        }
        for (thread_id, oldest) in oldest {
            let joined = self.starts.get(&thread_id).is_some_and(|start| {
                self.messages.iter().any(|held| {
                    held.thread_id == thread_id && held.id >= oldest.max(*start)
                        && latest.iter().any(|new| new.thread_id == thread_id && new.id == held.id)
                })
            });
            if !joined {
                self.starts.insert(thread_id, oldest);
            }
        }
    }

    /// Adds one-to-one messages that only the chat socket delivers. Groups and My Cloud come from
    /// the inbox reload, where `note_latest` can see whether something is missing.
    pub fn add_pushed(&mut self, mut pushed: Vec<ChatMessage>) {
        self.hide_recalled(&mut pushed);
        for message in pushed {
            // A message sent from this phone is saved before its server ID is known.
            let mut known = self.messages.iter_mut().find(|held| {
                held.thread_id == message.thread_id
                    && if message.id > 0 && held.id > 0 {
                        held.id == message.id
                    } else {
                        held.cli_id == message.cli_id && held.is_self == message.is_self
                    }
            });
            if let Some(held) = known.as_deref_mut() {
                if held.text.is_empty() {
                    held.text.clone_from(&message.text);
                }
                if held.picture.is_empty() {
                    held.picture.clone_from(&message.picture);
                }
                if held.file.is_none() {
                    held.file.clone_from(&message.file);
                }
                if held.quote.is_none() {
                    held.quote.clone_from(&message.quote);
                }
                if held.card == Card::default() {
                    held.card.clone_from(&message.card);
                }
            }
            match known {
                Some(held) if held.id <= 0 => held.id = message.id,
                Some(_) => {}
                None if loads_older(message.thread_id, message.is_group) => {}
                None => self.messages.push(message),
            }
        }
    }

    /// Adds one-to-one messages from a backup and returns how many were new. Held messages stay.
    pub fn add_restored(&mut self, mut restored: Vec<ChatMessage>) -> usize {
        self.hide_recalled(&mut restored);
        // The official app already had these, so they are not unread here.
        for message in &restored {
            let opened = self.opened.entry(message.thread_id).or_default();
            *opened = message.ts_ms.max(*opened);
        }
        let mut ids = HashSet::new();
        // A message sent from this phone can be held without its server ID.
        let mut cli_ids = HashSet::new();
        let mut is_new = |message: &ChatMessage| {
            let id = message.id <= 0 || ids.insert((message.thread_id, message.id));
            let cli_id = message.cli_id == 0
                || cli_ids.insert((message.thread_id, message.cli_id, message.is_self));
            id && cli_id
        };
        for held in &self.messages {
            is_new(held);
        }
        let before = self.messages.len();
        self.messages.extend(restored.into_iter().filter(|message| is_new(message)));
        self.messages.len() - before
    }

    /// Newest message ID that `add_pushed` keeps, to ask for what came after it.
    pub fn newest_pushed(&self) -> i64 {
        self.messages
            .iter()
            .filter(|message| !loads_older(message.thread_id, message.is_group))
            .map(|message| message.id)
            .max()
            .unwrap_or(0)
    }

    /// Without this, every conversation would be unread the first time.
    pub fn start_unread(&mut self) {
        if self.unread_since == 0 {
            self.unread_since = self.messages.iter().map(|message| message.ts_ms).max().unwrap_or(0);
        }
    }

    /// Whether a conversation ending in `last` is unread. Answering from another device counts as reading.
    pub fn is_unread(&self, last: &ChatMessage) -> bool {
        let opened = self.opened.get(&last.thread_id).copied().unwrap_or(0);
        !last.is_self && self.unread_since > 0 && last.ts_ms > opened.max(self.unread_since)
    }

    /// Returns whether anything changed.
    pub fn mark_opened(&mut self, thread_id: i64) -> bool {
        let held = self.messages.iter().filter(|message| message.thread_id == thread_id);
        let Some(newest) = held.map(|message| message.ts_ms).max() else {
            return false;
        };
        self.opened.insert(thread_id, newest) != Some(newest)
    }

    /// Returns whether it changed something.
    pub fn keep_name(&mut self, friend: &Friend) -> bool {
        friend.name != UNKNOWN_CONTACT
            && self.names.insert(friend.id, friend.name.clone()).as_ref() != Some(&friend.name)
    }

    /// Marks conversations as opened up to the message that was read on another device.
    pub fn read_elsewhere(&mut self, reads: Vec<ReadUpTo>) {
        for read in reads {
            let mut known = self.reads.iter_mut();
            match known.find(|known| (known.thread_id, known.is_group) == (read.thread_id, read.is_group)) {
                Some(known) if read.id.is_some() => known.id = known.id.max(read.id),
                _ => self.reads.push(read),
            }
        }
        self.settle_reads();
    }

    /// Call after adding messages: Zalo can say that one was read before the reload brings it.
    pub fn settle_reads(&mut self) {
        self.reads.retain(|read| {
            let held = self.messages.iter().filter(|held| {
                (held.thread_id, held.is_group) == (read.thread_id, read.is_group)
                    && read.id.is_none_or(|id| held.id == id)
            });
            let newest = held.map(|message| message.ts_ms).max();
            if let Some(newest) = newest {
                let opened = self.opened.entry(read.thread_id).or_default();
                *opened = newest.max(*opened);
            }
            newest.is_none() && read.id.is_some()
        });
    }

    pub fn shows(&self, message: &ChatMessage) -> bool {
        message.id <= 0
            || self.starts.get(&message.thread_id).is_none_or(|start| message.id >= *start)
    }

    /// Shown messages of one conversation, oldest first.
    pub fn thread(&self, thread_id: i64) -> Vec<ChatMessage> {
        let mut messages: Vec<ChatMessage> = self
            .messages
            .iter()
            .filter(|message| message.thread_id == thread_id && self.shows(message))
            .cloned()
            .collect();
        messages.sort_by_key(|message| (message.ts_ms, message.id, message.cli_id));
        messages
    }

    /// Client and global ID to page back from.
    pub fn cursor(&self, thread_id: i64) -> Option<(i64, i64)> {
        let held = || {
            self.messages.iter().filter(|message| message.thread_id == thread_id && message.id > 0)
        };
        let id = match self.starts.get(&thread_id) {
            Some(start) => *start,
            None => held().map(|message| message.id).min()?,
        };
        let cli_id = held().find(|message| message.id == id).map_or(0, |message| message.cli_id);
        Some((cli_id, id))
    }

    /// Adds a page requested from `cursor`. `oldest_id` also counts messages that are not shown.
    /// Returns whether older messages became visible.
    pub fn add_older(
        &mut self,
        thread_id: i64,
        cursor: i64,
        mut page: Vec<ChatMessage>,
        oldest_id: i64,
        finished: bool,
    ) -> bool {
        self.hide_recalled(&mut page);
        // A live update can move the start while the page is loading; this page is then below a hole.
        let current = self.cursor(thread_id).is_some_and(|(_, id)| id == cursor);
        for message in page {
            match self
                .messages
                .iter_mut()
                .find(|held| held.thread_id == thread_id && held.id == message.id)
            {
                Some(held) => *held = message,
                None => self.messages.push(message),
            }
        }
        if !current {
            return false;
        }
        let mut start = cursor.min(oldest_id);
        if finished {
            // Zalo has nothing older, so whatever this phone still holds is all there is.
            start = self
                .messages
                .iter()
                .filter(|message| message.thread_id == thread_id && message.id > 0)
                .map(|message| message.id)
                .fold(start, i64::min);
        }
        self.starts.insert(thread_id, start);
        self.messages
            .iter()
            .any(|message| message.thread_id == thread_id && (start..cursor).contains(&message.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile::{CardItem, Quote};

    const GROUP: i64 = 7;

    fn messages(thread_id: i64, ids: impl IntoIterator<Item = i64>) -> Vec<ChatMessage> {
        ids.into_iter()
            .map(|id| ChatMessage {
                id,
                cli_id: id + 1000,
                thread_id,
                is_group: thread_id == GROUP,
                is_self: false,
                ts_ms: id,
                sender_name: String::new(),
                text: String::new(),
                kind: String::new(),
                picture: String::new(),
                file: None,
                sender_id: 0,
                quote: None,
                card: Card::default(),
            })
            .collect()
    }

    fn shown(history: &History, thread_id: i64) -> Vec<i64> {
        history.thread(thread_id).iter().map(|message| message.id).collect()
    }

    fn load_latest(history: &mut History, latest: Vec<ChatMessage>) {
        history.note_latest(&latest);
        for message in latest {
            if !history.messages.iter().any(|held| held.id == message.id) {
                history.messages.push(message);
            }
        }
    }

    #[test]
    fn phone_numbers_saved_as_names_are_hidden() {
        let path = std::env::temp_dir().join(format!("zrust-names-{}.json", std::process::id()));
        let number = "+84 900 000 001".to_string();
        let mut saved = History { uid: 1, messages: messages(5, 1..=2), ..History::default() };
        saved.messages[0].sender_name = number.clone();
        saved.messages[1].sender_name = "An".to_string();
        saved.messages[1].quote =
            Some(Quote { id: 1, cli_id: 1001, is_self: false, sender_name: number.clone(), text: "a".to_string() });
        saved.names = HashMap::from([(5, number), (6, "Binh".to_string())]);
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        let history = History::read(&path, 1).unwrap();
        fs::remove_file(path).unwrap();

        let [first, second] = &history.messages[..] else { panic!() };
        let quote = second.quote.as_ref().unwrap();
        let names = [&first.sender_name, &second.sender_name, &quote.sender_name, &history.names[&5], &history.names[&6]];
        assert_eq!(names, [UNKNOWN_CONTACT, "An", UNKNOWN_CONTACT, UNKNOWN_CONTACT, "Binh"]);
    }

    #[test]
    fn unreadable_file_is_set_aside_instead_of_replaced() {
        let dir = std::env::current_dir()
            .unwrap()
            .join(format!("target/test-tmp/history-{}", std::process::id()));
        let path = dir.join("messages.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(History::read(&path, 1).unwrap().messages.is_empty());

        let saved = History { uid: 1, messages: messages(5, 1..=2), ..History::default() };
        fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(History::read(&path, 1).unwrap().messages.len(), 2);

        fs::write(&path, "{\"uid\":1,\"mess").unwrap();
        let history = History::read(&path, 1).unwrap();
        assert_eq!((history.uid, history.messages.len()), (1, 0));
        assert_eq!(fs::read_to_string(dir.join("messages.bad")).unwrap(), "{\"uid\":1,\"mess");
        assert!(!path.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn messages_saved_without_pictures_get_them_when_paged_again() {
        let mut history = History {
            messages: messages(GROUP, 1..=12),
            starts: HashMap::from([(GROUP, 1)]),
            ..History::default()
        };
        history.refetch_for_addresses();
        load_latest(&mut history, messages(GROUP, 11..=12));
        assert_eq!(shown(&history, GROUP), [11, 12]);

        let mut page = messages(GROUP, 5..=10);
        page[0].picture = "sticker".into();
        assert!(history.add_older(GROUP, 11, page, 5, true));
        assert_eq!(shown(&history, GROUP), (1..=12).collect::<Vec<_>>());
        assert_eq!(history.thread(GROUP)[4].picture, "sticker");

        history.refetch_for_addresses();
        assert_eq!(history.starts[&GROUP], 1);
    }

    #[test]
    fn a_file_is_found_by_its_own_message_only() {
        let mut history = History { pictures: true, starts: HashMap::from([(GROUP, 1)]), ..History::default() };
        history.refetch_for_addresses(); // saved before files had addresses
        assert!(history.starts.is_empty());

        history.messages = messages(5, [1, 2]);
        let file = AttachedFile {
            url: "https://a.zdn.vn/1".into(), name: "a.pdf".into(), size: 1, md5: String::new(), is_video: false,
        };
        let mut pushed = messages(5, [2]);
        pushed[0].file = Some(file.clone());
        history.add_pushed(pushed);
        assert_eq!(history.file(5, 2, 2), Some(file));
        for (thread_id, id, ts_ms) in [(5, 1, 1), (5, 2, 1), (6, 2, 2), (5, 3, 3)] {
            assert_eq!(history.file(thread_id, id, ts_ms), None);
        }
        history.messages.push(history.messages[1].clone());
        assert_eq!(history.file(5, 2, 2), None);
    }

    #[test]
    fn hole_after_time_away_stays_hidden_until_paged_through() {
        let mut history = History::default();
        load_latest(&mut history, messages(GROUP, 10..=12));
        load_latest(&mut history, messages(GROUP, 12..=14));
        assert_eq!(shown(&history, GROUP), [10, 11, 12, 13, 14]);

        load_latest(&mut history, messages(GROUP, 20..=21));
        assert_eq!(shown(&history, GROUP), [20, 21]);
        assert_eq!(history.cursor(GROUP), Some((1020, 20)));

        assert!(history.add_older(GROUP, 20, messages(GROUP, 13..=19), 13, false));
        assert_eq!(shown(&history, GROUP), (13..=21).collect::<Vec<_>>());
        // The server kept nothing below 13, but this phone did.
        assert!(history.add_older(GROUP, 13, Vec::new(), 13, true));
        assert_eq!(shown(&history, GROUP), (10..=21).collect::<Vec<_>>());
        assert!(!history.add_older(GROUP, 10, Vec::new(), 10, true));
    }

    #[test]
    fn page_that_raced_a_live_update_does_not_close_the_hole() {
        let mut history = History::default();
        load_latest(&mut history, messages(GROUP, 10..=12));
        load_latest(&mut history, messages(GROUP, 20..=21));
        assert!(!history.add_older(GROUP, 10, messages(GROUP, 8..=9), 8, false));
        assert_eq!(shown(&history, GROUP), [20, 21]);
    }

    #[test]
    fn page_without_visible_messages_still_moves_the_cursor() {
        let mut history = History::default();
        load_latest(&mut history, messages(MY_CLOUD, 10..=12));
        assert!(!history.add_older(MY_CLOUD, 10, Vec::new(), 5, false));
        assert_eq!(history.cursor(MY_CLOUD), Some((0, 5)));
    }

    #[test]
    fn pushed_messages_are_kept_once_and_only_for_one_to_one_chats() {
        let mut history = History::default();
        history.add_pushed(messages(9, 1..=2));
        history.add_pushed(messages(9, 2..=3));
        history.add_pushed(messages(GROUP, 50..=50));
        history.add_pushed(messages(MY_CLOUD, 60..=60));
        assert_eq!(shown(&history, 9), [1, 2, 3]);
        assert_eq!(history.messages.len(), 3);
        assert_eq!(history.newest_pushed(), 3);

        let mut sent = messages(9, 4..=4);
        sent[0].id = 0;
        history.add_pushed(sent);
        history.add_pushed(messages(9, 4..=4)); // Zalo sends it back with its ID
        assert_eq!(shown(&history, 9), [1, 2, 3, 4]);

        let mut card = messages(9, 2..=2); // saved by a version that did not know cards
        card[0].card.buttons = vec![CardItem::default()];
        card[0].text = "[Missed call]".to_string(); // nor calls
        history.messages.iter_mut().for_each(|held| held.text.clear());
        history.add_pushed(card);
        let held = &history.thread(9)[1];
        assert_eq!((held.card.buttons.len(), held.text.as_str()), (1, "[Missed call]"));
    }

    #[test]
    fn only_messages_newer_than_the_last_opened_one_are_unread() {
        let mut history = History { uid: 1, ..History::default() };
        let unread = |history: &History, thread_id| {
            history.is_unread(history.thread(thread_id).last().unwrap())
        };
        load_latest(&mut history, messages(9, 1..=2));
        assert!(!unread(&history, 9));
        history.start_unread();
        assert!(!unread(&history, 9));

        load_latest(&mut history, messages(9, 3..=4));
        load_latest(&mut history, messages(GROUP, 5..=5));
        history.start_unread(); // every load calls it, only the first one counts
        assert!(unread(&history, 9) && unread(&history, GROUP));
        assert!(history.mark_opened(9));
        assert!(!history.mark_opened(9));

        let saved = serde_json::to_vec(&history).unwrap();
        let mut history: History = serde_json::from_slice(&saved).unwrap();
        assert!(!unread(&history, 9) && unread(&history, GROUP));

        load_latest(&mut history, messages(9, 6..=6));
        assert!(unread(&history, 9));
        let mut answer = messages(9, 7..=7);
        answer[0].is_self = true;
        load_latest(&mut history, answer);
        assert!(!unread(&history, 9));

        assert!(!History::default().mark_opened(9)); // after "Log out and delete saved messages"
    }

    #[test]
    fn reading_on_another_device_clears_only_up_to_a_held_message() {
        let mut history = History { uid: 1, unread_since: 1, ..History::default() };
        let unread = |history: &History, thread_id| {
            history.is_unread(history.thread(thread_id).last().unwrap())
        };
        let read = |thread_id, is_group, id| vec![ReadUpTo { thread_id, is_group, id }];
        load_latest(&mut history, messages(9, 2..=4));
        load_latest(&mut history, messages(GROUP, 5..=5));

        history.read_elsewhere(read(9, false, Some(3)));
        assert!(unread(&history, 9));
        history.read_elsewhere(read(9, true, Some(4))); // a group with the same ID
        assert!(unread(&history, 9));
        history.read_elsewhere(read(9, false, Some(4)));
        assert!(!unread(&history, 9) && unread(&history, GROUP));
        history.read_elsewhere(read(9, false, Some(2))); // late, and older
        assert!(!unread(&history, 9));

        // The notice comes first, and an older one after it.
        history.read_elsewhere(read(GROUP, true, Some(7)));
        history.read_elsewhere(read(GROUP, true, Some(6)));
        assert!(unread(&history, GROUP));
        load_latest(&mut history, messages(GROUP, 6..=7));
        history.settle_reads();
        assert!(!unread(&history, GROUP));
        assert!(!history.reads.iter().any(|read| read.thread_id == GROUP));

        // Without a message, everything held was read, and nothing that comes later.
        load_latest(&mut history, messages(GROUP, 8..=8));
        history.read_elsewhere(read(GROUP, true, None));
        assert!(!unread(&history, GROUP));
        load_latest(&mut history, messages(GROUP, 10..=10));
        history.settle_reads();
        assert!(unread(&history, GROUP));
    }

    #[test]
    fn a_repeated_reaction_changes_nothing_and_a_recall_clears_them() {
        let react = |uid, emoji: &str, on, ts_ms| {
            vec![Reaction { thread_id: 9, message_id: 1, uid, emoji: emoji.into(), on, ts_ms }]
        };
        let mut history = History { uid: 1, ..History::default() };
        history.add_pushed(messages(9, 1..=1));
        let shown = |history: &History| {
            let message = &history.messages[0];
            history.reactions_to(message).map(|it| format!("{}{}", it.uid, it.emoji)).collect::<Vec<_>>()
        };
        history.react(react(2, "a", true, 10));
        history.react(react(2, "b", true, 11));
        history.react(react(3, "a", true, 12));
        assert_eq!(shown(&history), ["2a", "2b", "3a"]);
        history.react(react(2, "a", false, 13));
        let before = history.clone();
        history.react(react(2, "a", true, 10)); // sent again by Zalo
        history.react(react(3, "a", true, 12));
        assert!(history == before);
        assert_eq!(shown(&history), ["2b", "3a"]);
        history.react(react(2, "", false, 20));
        history.react(react(2, "b", true, 11));
        assert_eq!(shown(&history), ["3a"]);
        history.react(react(2, "b", true, 21));
        assert_eq!(shown(&history), ["3a", "2b"]);

        // Someone in another chat can name any message.
        history.react(vec![Reaction { thread_id: 8, ..react(4, "a", true, 30).remove(0) }]);
        assert_eq!(shown(&history), ["3a", "2b"]);

        history.recall(vec![Recall { thread_id: 9, id: 1, cli_id: 0, is_self: false, gone: false }]);
        history.react(react(5, "a", true, 40));
        assert!(shown(&history).is_empty());
        assert!(history.reactions[&1].iter().all(|reaction| reaction.thread_id == 8));
    }

    #[test]
    fn a_recalled_message_never_comes_back() {
        let with_text = |thread_id, ids| {
            let mut messages = messages(thread_id, ids);
            for message in &mut messages {
                message.text = "secret".into();
                message.picture = "secret".into();
                message.file = Some(AttachedFile {
                    url: "secret".into(), name: "secret".into(), size: 1, md5: String::new(), is_video: false,
                });
                message.card.buttons = vec![CardItem { title: "secret".into(), ..CardItem::default() }];
            }
            messages
        };
        let recall = |thread_id, id, gone| Recall { thread_id, id, cli_id: 0, is_self: false, gone };
        let mut history = History { uid: 1, ..History::default() };
        history.add_pushed(with_text(9, 1..=3));
        // 5 is not there yet, and 3 is not the user's own.
        let not_mine = Recall { is_self: true, ..recall(9, 3, false) };
        history.recall(vec![recall(9, 1, false), recall(9, 2, true), recall(9, 5, false), not_mine, recall(8, 3, false)]);
        assert_eq!(shown(&history, 9), [1, 3]);

        let saved = serde_json::to_vec(&history).unwrap();
        let mut history: History = serde_json::from_slice(&saved).unwrap();
        history.add_pushed(with_text(9, 1..=2));
        assert_eq!(history.add_restored(with_text(9, 1..=6)), 3);
        assert_eq!(shown(&history, 9), [1, 3, 4, 5, 6]);
        history.recall(vec![recall(GROUP, 20, false), recall(GROUP, 21, true)]);
        history.add_older(GROUP, 30, with_text(GROUP, 20..=22), 20, true);
        assert_eq!(shown(&history, GROUP), [20, 22]);

        let readable = |history: &History| -> Vec<i64> {
            let mut ids: Vec<i64> = history.messages.iter().filter(|m| !m.text.is_empty()).map(|m| m.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(readable(&history), [3, 4, 6, 22]);
        assert!(history.messages.iter().all(|m| m.text == m.picture && m.file.is_none() == m.text.is_empty() && m.card.buttons.is_empty() == m.text.is_empty() && m.text.is_empty() == (m.kind == RECALLED)));

        // The user's own message, before Zalo has sent back its ID.
        let mut own = with_text(9, 7..=7);
        own[0] = ChatMessage { id: 0, is_self: true, ..own[0].clone() };
        history.add_pushed(own);
        history.recall(vec![Recall { thread_id: 9, id: 7, cli_id: 1007, is_self: true, gone: false }]);
        assert_eq!(readable(&history), [3, 4, 6, 22]);

        // Nor does it live on in the replies to it, whichever comes first.
        let reply = |id, to| {
            let mut reply = messages(9, id..=id);
            reply[0].quote = Some(Quote {
                id: to, cli_id: to + 1000, is_self: false, sender_name: "An".into(), text: "secret".into(),
            });
            reply
        };
        for (id, to) in [(30, 1), (31, 2), (32, 4), (33, 6)] {
            history.add_pushed(reply(id, to));
        }
        history.recall(vec![recall(9, 4, false), recall(9, 33, false)]);
        let quoted: Vec<_> = history.messages.iter().filter(|m| m.id >= 30 && m.thread_id == 9)
            .map(|m| m.quote.as_ref().map(|quote| quote.text.as_str())).collect();
        assert_eq!(quoted, [Some("Message recalled"), Some("[Message]"), Some("Message recalled"), None]);
    }

    #[test]
    fn restored_messages_fill_in_what_is_missing_once() {
        let mut history = History::default();
        history.add_pushed(messages(9, 5..=6));
        let mut sent = messages(9, 7..=7);
        sent[0].id = 0;
        history.add_pushed(sent);

        assert_eq!(history.add_restored(messages(9, 1..=7)), 4);
        assert_eq!(shown(&history, 9), [1, 2, 3, 4, 5, 6, 0]);
        assert_eq!(history.add_restored(messages(9, 1..=7)), 0);

        history.unread_since = 3;
        assert!(!history.is_unread(&messages(9, 7..=7)[0]));
        assert!(history.is_unread(&messages(9, 8..=8)[0]));
    }

    #[test]
    fn one_to_one_messages_are_always_shown_and_survive_saving() {
        let mut history = History { uid: 1, ..History::default() };
        load_latest(&mut history, messages(9, 1..=2));
        load_latest(&mut history, messages(9, 8..=9));
        load_latest(&mut history, messages(GROUP, 20..=21));
        let saved = serde_json::to_vec(&history).unwrap();
        let restored: History = serde_json::from_slice(&saved).unwrap();
        assert!(restored == history);
        assert_eq!(shown(&restored, 9), [1, 2, 8, 9]);
    }
}
