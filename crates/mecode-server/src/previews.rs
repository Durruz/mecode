//! Каждое окно само выбирает видимые чаты. До подписки сохраняется прежний
//! протокол с полным текстом каждого события, в том числе для веб-клиента.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use mecode_core::{AgentId, Event, Hub, MessageKind, hub::history::Preview};
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub(super) struct Previews {
    rooms: Option<HashMap<String, View>>,
    // В фоне окну нужна только отметка последней активности для таймера.
    writing: HashMap<(String, AgentId), Instant>,
}

struct View {
    generation: u64,
    sent: HashMap<AgentId, Preview>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    ResetPreviews,
    Watch { room_id: String, generation: u64 },
    Unwatch { room_id: String },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Update<'a> {
    Previews { room_id: &'a str, generation: u64, texts: HashMap<AgentId, &'a str> },
    Preview { room_id: &'a str, generation: u64, agent: AgentId, append: bool, text: &'a str },
    Writing { room_id: &'a str, agent: AgentId },
}

impl Previews {
    pub fn reset(&mut self) {
        self.writing.clear();
        if let Some(rooms) = &mut self.rooms {
            rooms.clear();
        }
    }

    pub fn request(&mut self, hub: &Hub, input: &str) -> Option<String> {
        if input.len() > 1024 {
            return None;
        }
        match serde_json::from_str(input).ok()? {
            Request::ResetPreviews => {
                self.rooms = Some(HashMap::new());
                self.writing.clear();
            }
            Request::Unwatch { room_id } => {
                self.rooms.as_mut()?.remove(&room_id);
            }
            Request::Watch { room_id, generation } => {
                let rooms = self.rooms.as_mut()?;
                let sent = hub.room_previews(&room_id)?;
                self.writing.retain(|(id, _), _| *id != room_id);
                let snapshot = serde_json::to_string(&Update::Previews {
                    room_id: &room_id, generation,
                    texts: sent.iter().map(|(agent, text)| (*agent, text.visible())).collect(),
                }).ok()?;
                rooms.insert(room_id, View { generation, sent });
                return Some(snapshot);
            }
        }
        None
    }

    // Первое событие отправляем сразу. Окно обновляет таймер раз в секунду,
    // поэтому каждому следующему фрагменту в фоне отдельный пакет не нужен.
    fn background(&mut self, room_id: String, agent: AgentId) -> Option<String> {
        let key = (room_id, agent);
        if self.writing.get(&key).is_some_and(|last| last.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        let packet = serde_json::to_string(&Update::Writing { room_id: &key.0, agent }).ok()?;
        self.writing.insert(key, Instant::now());
        Some(packet)
    }

    pub fn encode(&mut self, event: Event) -> Option<String> {
        let Some(rooms) = &mut self.rooms else {
            return serde_json::to_string(&event).ok();
        };
        match event {
            Event::Delta { room_id, agent, text } => {
                let Some(view) = rooms.get_mut(&room_id) else {
                    return self.background(room_id, agent);
                };
                // Сравниваем уже очищенный текст. Если изменилось начало, например
                // после скрытия параметра, окно должно заменить ответ целиком.
                let visible = text.visible();
                let suffix = view.sent.get(&agent).and_then(|old| visible.strip_prefix(old.visible()));
                if suffix == Some("") {
                    return serde_json::to_string(&Update::Writing { room_id: &room_id, agent }).ok();
                }
                let packet = serde_json::to_string(&Update::Preview {
                    room_id: &room_id, generation: view.generation, agent,
                    append: suffix.is_some(), text: suffix.unwrap_or(visible),
                }).ok()?;
                view.sent.insert(agent, text);
                return Some(packet);
            }
            Event::Message { ref room_id, ref message } => {
                self.writing.retain(|(id, agent), _| id != room_id || message.author != (*agent).into());
                if matches!(message.kind, MessageKind::Chat | MessageKind::Error)
                    && let Some(view) = rooms.get_mut(room_id) {
                    view.sent.retain(|agent, _| message.author != (*agent).into());
                }
            }
            Event::AgentProgress { ref room_id, agent, .. } | Event::AgentStatus { ref room_id, agent, .. } => {
                self.writing.remove(&(room_id.clone(), agent));
                if matches!(event, Event::AgentStatus { busy: false, .. })
                    && let Some(view) = rooms.get_mut(room_id) {
                    view.sent.remove(&agent);
                }
            }
            Event::RoomDeleted { ref room_id } => {
                rooms.remove(room_id);
                self.writing.retain(|(id, _), _| id != room_id);
            }
            _ => {}
        }
        serde_json::to_string(&event).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn delta(room: &str, agent: AgentId, text: &str) -> Event {
        Event::Delta { room_id: room.into(), agent, text: text.to_owned().into() }
    }

    fn packet(stream: &mut Previews, event: Event) -> Value {
        serde_json::from_str(&stream.encode(event).unwrap()).unwrap()
    }

    fn watching() -> Previews {
        let view = View { generation: 4, sent: HashMap::new() };
        Previews { rooms: Some(HashMap::from([("r".to_owned(), view)])), ..Default::default() }
    }

    #[test]
    fn background_reports_activity_without_sending_every_fragment() {
        let mut stream = watching();
        let agent = AgentId::Claude;
        let event = delta("hidden", agent, "текст");
        let status = packet(&mut stream, event.clone());
        assert_eq!(status["type"], "writing");
        assert!(status.get("text").is_none());
        assert!(stream.encode(event.clone()).is_none());
        assert_eq!(packet(&mut stream, delta("hidden", AgentId::Codex, "другой"))["type"], "writing");
        *stream.writing.get_mut(&("hidden".into(), agent)).unwrap() -= Duration::from_secs(1);
        assert_eq!(packet(&mut stream, event.clone())["type"], "writing");
        packet(&mut stream, Event::AgentProgress { room_id: "hidden".into(), agent, text: "Read".into() });
        assert_eq!(packet(&mut stream, event)["type"], "writing");
        packet(&mut stream, Event::AgentStatus { room_id: "hidden".into(), agent, busy: false });
        assert_eq!(stream.writing.len(), 1);
        packet(&mut stream, Event::RoomDeleted { room_id: "hidden".into() });
        assert!(stream.writing.is_empty());
    }

    #[test]
    fn clients_keep_independent_views_and_reset_after_lag() {
        let mut legacy = Previews::default();
        let mut stream = watching();
        let event = delta("r", AgentId::Codex, "Готово.\n```mecode-fixes\n{");
        let full = packet(&mut legacy, event.clone());
        assert_eq!(full["type"], "delta");
        assert_eq!(full["text"], "Готово.\n```mecode-fixes\n{");
        let first = packet(&mut stream, event.clone());
        assert_eq!(first["text"], "Готово.");
        assert_eq!(first["generation"], 4);
        assert_eq!(first["append"], false);
        assert!(packet(&mut stream, event.clone()).get("text").is_none());
        assert!(packet(&mut stream, delta("other", AgentId::Codex, "фон")).get("text").is_none());
        stream.reset();
        assert_eq!(packet(&mut stream, event)["type"], "writing");
    }

    #[test]
    fn changes_replace_text_and_finished_turns_forget_prefixes() {
        let mut stream = watching();
        let a = AgentId::Codex;
        packet(&mut stream, delta("r", a, "Начало "));
        packet(&mut stream, delta("r", AgentId::Claude, "Начало"));
        let next = packet(&mut stream, delta("r", a, "Начало 🚀"));
        assert_eq!(next["append"], true);
        assert_eq!(next["text"], " 🚀");
        let changed = packet(&mut stream, delta("r", a, "•••"));
        assert_eq!(changed["append"], false);
        assert_eq!(changed["text"], "•••");
        packet(&mut stream, Event::AgentStatus { room_id: "r".into(), agent: a, busy: false });
        assert_eq!(packet(&mut stream, delta("r", a, "••• ещё"))["append"], false);
        assert_eq!(packet(&mut stream, delta("r", AgentId::Claude, "Начало 2"))["text"], " 2");
    }

    #[test]
    fn long_reply_sends_only_new_text() {
        let mut stream = watching();
        let mut source = String::new();
        let mut output = String::new();
        let mut normal = 0;
        let mut compact = 0;
        for i in 0..200 {
            source.push_str(&format!("\nСтрока {i} — {} 🚀", "abc".repeat(75)));
            let event = delta("r", AgentId::Codex, &source);
            normal += serde_json::to_vec(&event).unwrap().len();
            let data = stream.encode(event).unwrap();
            compact += data.len();
            let update: Value = serde_json::from_str(&data).unwrap();
            if update["append"] == false {
                output.clear();
            }
            output.push_str(update["text"].as_str().unwrap());
            assert_eq!(output, source);
        }
        assert!(compact * 50 < normal, "{compact} / {normal}");
    }
}
