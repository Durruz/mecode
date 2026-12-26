//! Only process-local, previously serialized data enters the compressed cache.
use super::*;
use chrono::DateTime;
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec};
use std::{borrow::Cow, ops::Deref, sync::OnceLock};

#[derive(Default)]
pub(super) struct History {
    hot: OnceLock<Vec<Message>>,
    packed: Vec<u8>,
    activity: Option<DateTime<Utc>>,
    tail: Option<DateTime<Utc>>,
}
impl From<Vec<Message>> for History {
    fn from(mut rows: Vec<Message>) -> Self {
        // Old clients persisted the notification as two errors. Only change
        // the in-memory view and keep the latest sequence for next_seq().
        let mut converted = false;
        for row in &mut rows {
            if row.author == Author::Codex && row.kind == MessageKind::Error
                && let Some(text) = agents::codex::config_notice(&row.text)
            {
                row.kind = MessageKind::Activity;
                row.text = text;
                converted = true;
            }
        }
        if converted {
            rows.dedup_by(|later, earlier| {
                let duplicate = later.author == Author::Codex && earlier.author == later.author
                    && later.kind == MessageKind::Activity && earlier.kind == later.kind
                    && later.text.starts_with(agents::codex::CONFIG_NOTICE)
                    && earlier.text == later.text;
                if duplicate {
                    std::mem::swap(earlier, later);
                }
                duplicate
            });
        }
        let mut h = Self {
            hot: OnceLock::from(rows),
            ..Self::default()
        };
        h.cool();
        h
    }
}
impl History {
    fn unpack(&self) -> Vec<Message> {
        if self.packed.is_empty() {
            return vec![];
        }
        let bytes = decompress_to_vec(&self.packed).expect("internal deflate cache");
        serde_json::from_slice(&bytes).expect("validated in-memory messages")
    }
    pub(super) fn read(&self) -> Cow<'_, [Message]> {
        match self.hot.get() {
            Some(rows) => Cow::Borrowed(rows),
            None => Cow::Owned(self.unpack()),
        }
    }
    pub(super) fn push(&mut self, msg: Message) {
        if self.hot.get().is_none() {
            let rows = self.unpack();
            self.hot = OnceLock::from(rows);
        }
        self.packed = Vec::new();
        self.hot.get_mut().unwrap().push(msg);
    }
    pub(super) fn activity(&self) -> Option<DateTime<Utc>> {
        match self.hot.get() {
            None => self.activity,
            Some(rows) => rows
                .iter()
                .rev()
                .find(|m| !matches!(m.kind, MessageKind::Clear | MessageKind::Compact))
                .map(|m| m.ts),
        }
    }
    pub(super) fn tail(&self) -> Option<DateTime<Utc>> {
        match self.hot.get() {
            None => self.tail,
            Some(rows) => rows.last().map(|m| m.ts),
        }
    }
    pub(super) fn cool(&mut self) {
        let Some(rows) = self.hot.get() else { return };
        if self.packed.is_empty() {
            if rows.len() < 256 && rows.iter().map(|m| m.text.len()).sum::<usize>() < 262144 {
                return;
            }
            let Ok(bytes) = serde_json::to_vec(rows) else {
                return;
            };
            let packed = compress_to_vec(&bytes, 1);
            if packed.len() >= bytes.len() {
                return;
            }
            self.packed = packed;
        }
        self.activity = self.activity();
        self.tail = self.tail();
        self.hot.take();
    }
}
impl Deref for History {
    type Target = Vec<Message>;
    fn deref(&self) -> &Self::Target {
        self.hot.get_or_init(|| self.unpack())
    }
}
impl Hub {
    pub fn trim_history(&self, preserve: &[String]) -> serde_json::Value {
        {
            let mut rooms = self.rooms.lock().unwrap();
            for (id,st) in rooms.iter_mut() {
                if !preserve.contains(id) && st.running.is_empty() && st.room.queued.is_empty() {
                    st.messages.cool();
                }
            }
        }
        self.history_stats()
    }

    pub fn history_stats(&self) -> serde_json::Value {
        let rooms = self.rooms.lock().unwrap();
        let mut cold = 0;
        let mut bytes = 0;
        let mut resident = 0;
        for st in rooms.values() {
            let h = &st.messages;
            if h.hot.get().is_none() {
                cold += 1;
            } else {
                resident += h.len();
            }
            bytes += h.packed.len();
        }
        serde_json::json!({"compressed_chats":cold,"packed_bytes":bytes,"resident_messages":resident})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cold_roundtrip_and_append() {
        let mut h = History::default();
        for seq in 1..=10000 {
            h.push(Message {
                seq,
                author: Author::User,
                kind: MessageKind::Chat,
                text: format!("тест {seq}"),
                ts: Utc::now(),
                attachments: vec![],
                plan: false, read_only: false, to: Vec::new(),
            });
        }
        let ts = h.activity();
        h.cool();
        assert_eq!(ts, h.activity());
        assert_eq!(h.read()[9999].text, "тест 10000");
        assert!(h.hot.get().is_none());
        let mut msg = h.last().unwrap().clone();
        msg.seq += 1;
        h.cool();
        h.push(msg);
        h.cool();
        assert_eq!(h.len(), 10001);
        assert_eq!(h.last().unwrap().seq, 10001);
    }
}
