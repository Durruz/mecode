//! Память агента, у которого не осталось сеанса CLI.
//!
//! Разговор помнит сам сеанс. При смене аккаунта он остаётся в прежнем, а закладка чата (`cursors`) говорит, что
//! сообщения уже прочитаны, поэтому новый сеанс получил бы только последнюю реплику. Здесь собирается то, с чем агент
//! продолжит с того же места: задача, план с отметками, изменённые файлы, последние действия и сообщения.
use super::*;

const TASK_CHARS: usize = 3_000;
const MESSAGE_CHARS: usize = 2_500;
const TALK_CHARS: usize = 16_000;
const MAX_FILES: usize = 60;
const MAX_ACTIONS: usize = 12;

/// `None` — вспоминать нечего: агент ещё не читал этот чат, или всё уже сказано сводкой.
pub(super) fn memory(st: &RoomState, agent: AgentId) -> Option<String> {
    let read = st.room.cursors.get(&agent).copied()?;
    let start = compaction::covered_end(st).max(st.room.forgot.get(&agent).copied().unwrap_or(0));
    let own = Author::from(agent);
    let rows = st.messages.read();
    // Свои ответы агент тоже не помнит. Всё остальное после закладки придёт обычным путём.
    let past: Vec<&Message> = rows.iter().filter(|m| m.seq > start && (m.seq <= read || m.author == own)).collect();
    let said = |m: &&Message| !m.text.trim().is_empty() && (m.kind == MessageKind::Chat && m.author != Author::System
        || m.author == Author::User && matches!(m.kind, MessageKind::Persistent | MessageKind::Pair));
    let talk: Vec<&Message> = past.iter().copied().filter(said).collect();
    let first = *talk.first()?;

    let (mut lines, mut left) = (Vec::new(), TALK_CHARS);
    let mut oldest = u64::MAX;
    for message in talk.iter().rev() {
        let text = handoff::excerpt(message.text.trim(), MESSAGE_CHARS.min(left));
        lines.push(format!("[{}]: {text}", message.author.name()));
        oldest = message.seq;
        left = left.saturating_sub(text.chars().count());
        if left < 200 { break; }
    }
    lines.reverse();

    let mut text = say("Разговор уже шёл, но твой сеанс начался заново, например из-за смены аккаунта. Ниже то, что было до этого. \
        Не начинай сначала: сверься с файлами проекта и продолжай с того места, где остановился.",
        "The conversation was already under way, but your session started over, for example because the account changed. Here is what came before. \
        Do not start from the beginning: check the project files and continue from where you stopped.").to_owned();
    if first.seq < oldest {
        text.push_str(&say_format!("\n\nС чего начали:\n{}", "\n\nHow it started:\n{}", handoff::excerpt(first.text.trim(), TASK_CHARS)));
    }
    // Готовый план к новой работе не относится.
    let plan = past.iter().rev().find(|m| m.author == own && m.kind == MessageKind::Activity && m.text.starts_with("План"))
        .and_then(|m| m.text.split_once('\n')).filter(|(_, steps)| steps.lines().any(|step| !step.starts_with("[x]")));
    if let Some((_, steps)) = plan {
        text.push_str(&say_format!("\n\nПлан, [x] сделано, [~] в работе:\n{steps}", "\n\nPlan, [x] done, [~] in progress:\n{steps}"));
    }
    let files = changes::reported(st, agent, start);
    if !files.is_empty() {
        let more = files.len().saturating_sub(MAX_FILES);
        let mut list = files.into_iter().take(MAX_FILES).collect::<Vec<_>>().join(", ");
        if more > 0 { list.push_str(&say_format!(" и ещё {more}", " and {more} more")); }
        text.push_str(&say_format!("\n\nФайлы, которые ты менял: {list}", "\n\nFiles you changed: {list}"));
    }
    // Ход оборвался без ответа: последние действия покажут, на чём именно.
    let answered = past.iter().rev().find(|m| m.author == own && m.kind == MessageKind::Chat).map_or(0, |m| m.seq);
    let asked = past.iter().rev().find(|m| m.author == Author::User).map_or(0, |m| m.seq);
    if answered < asked {
        let actions: Vec<String> = past.iter().rev()
            .filter(|m| m.seq > asked && m.author == own && m.kind == MessageKind::Activity && !m.text.starts_with("План"))
            .filter_map(|m| m.text.lines().next()).take(MAX_ACTIONS).map(|line| format!("- {}", agents_clip(line, 200))).collect();
        if !actions.is_empty() {
            let actions = actions.into_iter().rev().collect::<Vec<_>>().join("\n");
            text.push_str(&say_format!("\n\nПоследние действия перед обрывом:\n{actions}", "\n\nLast actions before the break:\n{actions}"));
        }
    }
    text.push_str(&say_format!("\n\nПоследние сообщения:\n{}", "\n\nLatest messages:\n{}", lines.join("\n\n")));
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::canvas::tests::Desk;

    fn told(desk: &Desk, author: Author, kind: MessageKind, text: &str) {
        let mut rooms = desk.hub.rooms.lock().unwrap();
        desk.hub.push(rooms.get_mut(&desk.rooms[0]).unwrap(), author, kind, text.into());
    }

    /// Всё, что сказано к этому времени, агент прочитал, и сеанс у него был.
    fn read(desk: &Desk, agent: AgentId) {
        let mut rooms = desk.hub.rooms.lock().unwrap();
        let st = rooms.get_mut(&desk.rooms[0]).unwrap();
        let last = st.messages.last().unwrap().seq;
        st.room.cursors.insert(agent, last);
        st.room.sessions.insert(agent, "session".into());
        st.room.session_accounts.insert(agent, "old".into());
    }

    fn memory_of(desk: &Desk, agent: AgentId) -> Option<String> {
        memory(&desk.hub.rooms.lock().unwrap()[&desk.rooms[0]], agent)
    }

    fn work(desk: &Desk, agent: AgentId) {
        let own = Author::from(agent);
        told(desk, Author::User, MessageKind::Chat, "Построй кольца Сатурна в rings.rs");
        read(desk, agent);
        told(desk, own, MessageKind::Activity, "План\n[x] Прочитать проект\n[~] Кольца\n[ ] Тень");
        told(desk, own, MessageKind::Activity, "файлы: add src/rings.rs, update src/main.rs");
        told(desk, own, MessageKind::Chat, "Первое кольцо стоит");
    }

    #[test]
    fn new_session_continues_with_the_task_plan_files_and_own_words() {
        let desk = Desk::new();
        assert_eq!(memory_of(&desk, AgentId::Claude), None, "первый ход получает всё сам");
        work(&desk, AgentId::Claude);
        told(&desk, Author::User, MessageKind::Chat, "Теперь тень");
        let text = memory_of(&desk, AgentId::Claude).unwrap();
        for part in ["Построй кольца Сатурна", "[~] Кольца", "[ ] Тень", "src/rings.rs, src/main.rs", "[claude]: Первое кольцо стоит"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("Теперь тень"), "новое сообщение уходит само: {text}");
        assert!(!text.contains("Последние действия"), "агент ответил, обрыва не было: {text}");
        assert_eq!(memory_of(&desk, AgentId::Codex), None, "Codex этот чат ещё не читал: он получит всю переписку");
        // Очищенный разговор не возвращается.
        desk.hub.clear_context(&desk.rooms[0]).unwrap();
        assert_eq!(memory_of(&desk, AgentId::Claude), None);
    }

    #[test]
    fn interrupted_work_shows_where_it_stopped() {
        let desk = Desk::new();
        told(&desk, Author::User, MessageKind::Chat, "Почини сборку");
        read(&desk, AgentId::Codex);
        told(&desk, AgentId::Codex.into(), MessageKind::Activity, "$ cargo test → 101");
        let text = memory_of(&desk, AgentId::Codex);
        assert!(text.unwrap().contains("Последние действия перед обрывом:\n- $ cargo test → 101"));
    }

    #[test]
    fn long_talk_keeps_the_task_and_the_latest_messages() {
        let desk = Desk::new();
        told(&desk, Author::User, MessageKind::Chat, "Главная задача: доска чатов");
        for step in 0..30 {
            told(&desk, AgentId::Claude.into(), MessageKind::Chat, &format!("Шаг {step} {}", "подробности ".repeat(200)));
        }
        read(&desk, AgentId::Claude);
        let text = memory_of(&desk, AgentId::Claude).unwrap();
        assert!(text.contains("С чего начали:\nГлавная задача: доска чатов") && text.contains("Шаг 29") && !text.contains("Шаг 3 "));
        assert!(text.chars().count() < TALK_CHARS + TASK_CHARS + 2_000, "{}", text.chars().count());
    }

    /// Сменился аккаунт: запрос несёт память, а в прежнем сеансе остаётся коротким.
    #[tokio::test]
    async fn switched_account_brings_the_memory_into_the_request() -> anyhow::Result<()> {
        let desk = Desk::new();
        work(&desk, AgentId::Codex);
        let preview = |desk: &Desk| desk.hub.codex_request(serde_json::json!({"action": "preview", "id": desk.rooms[0], "text": "@codex теперь тень"}));
        let sent = preview(&desk)?;
        assert_eq!(sent["newSession"], true);
        let text = sent["text"].as_str().unwrap();
        assert!(text.contains("[~] Кольца") && text.contains("Первое кольцо стоит") && text.contains("теперь тень"), "{text}");
        assert_eq!(sent["counts"][1], text.chars().count(), "счётчик видит и память");
        desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[0]).unwrap().room.session_accounts.clear();
        let sent = preview(&desk)?;
        assert_eq!(sent["newSession"], false);
        assert!(!sent["text"].as_str().unwrap().contains("Первое кольцо стоит"), "прежний сеанс всё помнит сам");
        Ok(())
    }
}
