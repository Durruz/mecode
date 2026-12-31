use super::*;
const PAGE: usize = 120;

/// Один буфер на снимок для ядра, очереди событий и всех подключённых окон.
/// Границу видимого текста определяем один раз, уже после скрытия секретов.
#[derive(Clone, Debug)]
pub struct Preview {
    raw: Arc<String>,
    end: usize,
}

impl From<String> for Preview {
    fn from(text: String) -> Self {
        let end = visible_preview(&text).len();
        Self { raw: Arc::new(text), end }
    }
}

impl Preview {
    pub fn visible(&self) -> &str {
        &self.raw[..self.end]
    }
}

// Существующие клиенты читают из события delta строку целиком.
impl Serialize for Preview {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.raw)
    }
}

/// Служебный блок может быть ещё не дописан. В ленту он попадёт только
/// после завершения ответа, когда можно показать итог или список правок.
fn visible_preview(text: &str) -> &str {
    for (at, _) in text.match_indices("```mecode-") {
        if at != 0 && text.as_bytes()[at - 1] != b'\n' {
            continue;
        }
        let tag = &text[at + "```mecode-".len()..];
        if ["review", "fixes", "persistent"].iter().any(|name| {
            tag.strip_prefix(name).is_some_and(|tail| {
                !matches!(tail.as_bytes().first(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_'))
            })
        }) {
            return text[..at].trim_end();
        }
    }
    text.trim_end()
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct HistoryQuery {
    pub focus: Option<u64>,
    pub before_clear: bool,
    pub compact: bool,
    /// Окно получает незаконченные ответы по подписке, включая начальный снимок.
    pub streamed: bool,
}

#[derive(Serialize)]
pub struct HistoryPage {
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    previews: HashMap<AgentId, Preview>,
    /// Планы агентов, которые сейчас работают.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    plans: HashMap<AgentId, crate::plan::Plan>,
    rows: Vec<crate::issue::Shown>,
    previous: Option<u64>,
    next: Option<u64>,
    latest: u64,
    timeline: Vec<Marker>,
    events: Vec<HistoryEvent>,
    authors: Vec<Author>,
    plan: Option<Message>,
    pending_plan: bool,
}
// Окно уже получает полные сообщения в rows. На старых страницах последние
// события могут находиться за её пределами, тогда нужен сам текст.
#[derive(Serialize)]
#[serde(untagged)]
enum HistoryEvent {
    Row(u64),
    Message(crate::issue::Shown),
}
#[derive(Serialize)]
struct Marker {
    seq: u64,
    author: Author,
    text: String,
}
// Для страницы истории и проверки запуска берём первый ответ на последний запрос плана.
fn current_plan(all: &[Message]) -> (Option<&Message>, bool) {
    let Some(i) = all.iter().rposition(|m| m.kind == MessageKind::Chat && m.author == Author::User && m.plan) else {
        return (None, false);
    };
    let answer = all[i + 1..].iter().find(|m| m.kind == MessageKind::Chat && m.author != Author::User);
    (answer, answer.is_none())
}

/// Команда из ленты: запись действия, как её хранит история.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RanCommand {
    pub text: String,
    pub failed: bool,
    /// Тесты, сборка, проверка кода: по ним судят о результате.
    pub check: bool,
}

fn ran_commands(all: &[Message]) -> Vec<RanCommand> {
    const CHECKS: [&str; 17] = ["test", "tests", "pytest", "unittest", "ctest", "jest", "vitest", "lint", "eslint", "clippy", "ruff", "mypy", "tsc", "typecheck", "build", "check", "fmt"];
    let start = all.iter().rposition(|m| m.kind == MessageKind::Chat && m.author == Author::User).map_or(0, |at| at + 1);
    let mut commands: Vec<RanCommand> = Vec::new();
    for message in all[start..].iter().filter(|m| m.kind == MessageKind::Activity) {
        let text = message.text.trim_start_matches(crate::agents::claude::HELPER);
        if let Some(call) = text.strip_prefix(crate::agents::claude::FAILED) {
            let call = call.lines().next().unwrap_or_default().trim_end_matches('…');
            if let Some(command) = commands.iter_mut().rev().find(|command| !command.failed && command.text.starts_with(call)) {
                command.failed = true;
            }
            continue;
        }
        let Some(line) = ["Bash: ", "PowerShell: ", "$ "].iter().find_map(|shell| text.strip_prefix(shell)).and_then(|rest| rest.lines().next()) else { continue };
        let code = line.rsplit_once(" → ").and_then(|(_, code)| code.parse::<i64>().ok());
        // Поиск без совпадений заканчивается кодом 1. Это ответ, а не ошибка.
        let search = code == Some(1) && ["rg ", "grep ", "findstr ", "git grep ", "git diff "].iter().any(|name| line.starts_with(name));
        commands.push(RanCommand {
            failed: code.is_some_and(|code| code != 0) && !search,
            check: line.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| CHECKS.contains(&word.to_ascii_lowercase().as_str())),
            text: text.to_owned(),
        });
    }
    commands
}

impl Hub {
    /// Снимок для подписки на чат, который открыли посреди ответа.
    pub fn room_previews(&self, id: &str) -> Option<HashMap<AgentId, Preview>> {
        self.rooms.lock().unwrap().get(id)?;
        Some(self.preview_snapshot(id))
    }

    fn preview_snapshot(&self, id: &str) -> HashMap<AgentId, Preview> {
        self.previews.lock().unwrap().iter()
            .filter(|((room, _), _)| room == id)
            .map(|((_, agent), text)| (*agent, text.clone()))
            .collect()
    }

    pub fn review_plan(&self, id: &str) -> Option<(u64, String)> {
        let rooms = self.rooms.lock().unwrap();
        let messages = rooms.get(id)?.messages.read();
        let (plan, _) = current_plan(&messages);
        plan.map(|m| (m.seq, m.text.clone()))
    }

    /// Команды после последнего сообщения человека и чем они закончились.
    pub fn last_commands(&self, id: &str) -> Vec<RanCommand> {
        let rooms = self.rooms.lock().unwrap();
        rooms.get(id).map(|st| ran_commands(&st.messages.read())).unwrap_or_default()
    }

    pub fn history_page(
        &self,
        id: &str,
        focus: Option<u64>,
        before_clear: bool,
    ) -> anyhow::Result<HistoryPage> {
        self.history_page_with_options(id, HistoryQuery { focus, before_clear, ..Default::default() })
    }

    pub fn history_page_with_options(
        &self,
        id: &str,
        query: HistoryQuery,
    ) -> anyhow::Result<HistoryPage> {
        let mut rooms = self.rooms.lock().unwrap();
        for (key, state) in rooms.iter_mut() {
            if key != id && state.running.is_empty() {
                state.messages.cool();
            }
        }
        let state = rooms.get(id).context("комната не найдена")?;
        let mut result = page(&state.messages, query.focus, query.before_clear, query.compact);
        result.plans = self.plans.lock().unwrap().iter()
            .filter(|((room, agent), plan)| room == id && plan.shown && state.running.contains_key(agent))
            .map(|((_, agent), plan)| (*agent, plan.clone()))
            .collect();
        if query.focus.is_none() && !query.streamed {
            result.previews = self.preview_snapshot(id);
        }
        Ok(result)
    }
}
fn page(all: &[Message], focus: Option<u64>, before_clear: bool, compact: bool) -> HistoryPage {
    let first = if before_clear {
        0
    } else {
        all.iter()
            .rposition(|m| m.kind == MessageKind::Clear)
            .unwrap_or(0)
    };
    let visible = &all[first..];
    let last_start = visible.len().saturating_sub(PAGE);
    let start = focus
        .and_then(|seq| visible.binary_search_by_key(&seq, |m| m.seq).ok())
        .map_or(last_start, |i| i.saturating_sub(PAGE / 2).min(last_start));
    let end = (start + PAGE).min(visible.len());
    let previous = (start > 0).then(|| visible[start.saturating_sub(PAGE / 2)].seq);
    let next = (end < visible.len()).then(|| visible[(end + PAGE / 2).min(visible.len() - 1)].seq);
    let mut authors = Vec::new();
    // Проверка запуска получает план отдельно через review_plan, живые планы идут в plans.
    let (plan, pending_plan) = if compact { (None, false) } else { current_plan(all) };
    let mut count = 0usize;
    for (index, m) in all.iter().enumerate() {
        if matches!(m.kind, MessageKind::Activity | MessageKind::Chat)
            && !authors.contains(&m.author)
        {
            authors.push(m.author)
        }
        if index >= first && m.kind == MessageKind::Chat { count += 1; }
    }
    let chats = visible.iter().filter(|m| m.kind == MessageKind::Chat);
    let n = count.min(12);
    let mut timeline = Vec::with_capacity(n);
    let mut chats = chats;
    let mut cursor = 0;
    for i in 0..n {
        let target = i * (count - 1) / n.saturating_sub(1).max(1);
        if let Some(m) = chats.nth(target - cursor) {
            cursor = target + 1;
            timeline.push(Marker {
                seq: m.seq,
                author: m.author,
                text: m.text.chars().take(90).collect(),
            });
        }
    }
    let events = all
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, m)| matches!(m.kind, MessageKind::Activity | MessageKind::Error))
        .take(12)
        .map(|(index, m)| {
            if compact && (first + start..first + end).contains(&index) {
                HistoryEvent::Row(m.seq)
            } else {
                HistoryEvent::Message(m.clone().into())
            }
        })
        .collect();
    HistoryPage {
        previews: HashMap::new(),
        plans: HashMap::new(),
        rows: visible[start..end].iter().cloned().map(Into::into).collect(),
        previous,
        next,
        latest: all.last().map_or(0, |m| m.seq),
        timeline,
        events,
        authors,
        plan: plan.cloned(),
        pending_plan,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_hides_incomplete_service_blocks_only_at_line_starts() {
        for tag in ["review", "fixes", "persistent"] {
            let block = format!("```mecode-{tag}\n{{\"find");
            assert_eq!(visible_preview(&block), "");
            assert_eq!(visible_preview(&format!("Вывод. 🚀 \r\n{block}")), "Вывод. 🚀");
        }
        for text in ["```js\nlet a;\n```", "```mecode-reviewer", "пример ```mecode-fixes", "```mecode-question"] {
            assert_eq!(visible_preview(text), text);
        }
    }

    fn page(all: &[Message], focus: Option<u64>, before_clear: bool) -> HistoryPage {
        super::page(all, focus, before_clear, false)
    }
    #[test]
    fn history_windows() {
        let mut all: Vec<_> = (1..=10000)
            .map(|seq| Message {
                seq: seq * 2,
                author: Author::User,
                kind: MessageKind::Chat,
                text: "Пример".into(),
                ts: Utc::now(),
                attachments: vec![],
                plan: false, read_only: false, to: Vec::new(),
            })
            .collect();
        assert!(page(&[], None, false).rows.is_empty());
        assert_eq!(page(&all[..1], None, false).timeline.len(), 1);
        assert_eq!(page(&all, None, true).rows[0].seq, 19762);
        assert_eq!(page(&all, Some(2), true).rows[0].seq, 2);
        assert_eq!(page(&all, Some(8400), true).rows[60].seq, 8400);
        for forward in [true, false] {
            let mut seen = std::collections::BTreeSet::new();
            let mut cursor = forward.then_some(2);
            for _ in 0..85 {
                let p = page(&all, cursor, true);
                assert_eq!(p.timeline.len(), 12);
                assert_eq!(p.rows.len(), 120);
                seen.extend(p.rows.iter().map(|m| m.seq));
                cursor = if forward { p.next } else { p.previous };
                if cursor.is_none() {
                    break;
                }
            }
            assert!(cursor.is_none());
            assert_eq!(seen.len(), 10000);
        }
        all[2].plan = true;
        all[3].author = Author::Codex;
        all[4].kind = MessageKind::Activity;
        all[9500].kind = MessageKind::Clear;
        let p = page(&all, Some(19004), false);
        assert_eq!(p.rows[0].seq, 19002);
        assert!(p.previous.is_none());
        assert!(page(&all, Some(4), false).rows.iter().all(|m| m.seq >= 19002));
        assert_eq!(p.plan.unwrap().seq, 8);
        assert!(matches!(&p.events[0], HistoryEvent::Message(m) if m.seq == 10));
        assert_eq!(p.timeline[0].seq, 19004);
        assert_eq!(page(&all, Some(500), true).rows[60].seq, 500);
        all[9997].plan = true;
        all[9998].kind = MessageKind::Activity;
        all[9998].author = Author::Codex;
        let (reply, pending) = current_plan(&all);
        assert!(pending && reply.is_none());
        all[9999].author = Author::Codex;
        assert_eq!(current_plan(&all).0.unwrap().seq, 20000);
    }

    #[test]
    fn the_last_run_is_judged_by_its_commands() {
        let mut seq = 0;
        let mut row = |author: Author, kind: MessageKind, text: &str| {
            seq += 1;
            Message { seq, ts: Utc::now(), author, kind, text: text.into(), attachments: vec![], plan: false, read_only: false, to: Vec::new() }
        };
        let rows = vec![
            row(Author::User, MessageKind::Chat, "раньше"),
            row(Author::Codex, MessageKind::Activity, "$ cargo test → 0"),
            row(Author::User, MessageKind::Chat, "почини"),
            row(Author::Claude, MessageKind::Activity, "Bash: cargo test --workspace\nПрогнать тесты"),
            row(Author::Claude, MessageKind::Activity, "Edit: src/a.rs\n+1"),
            row(Author::Claude, MessageKind::Activity, "Не удалось: Bash: cargo test --workspace"),
            row(Author::Claude, MessageKind::Activity, "↳ PowerShell: npm run lint"),
            row(Author::Claude, MessageKind::Activity, "$ rg latest → 1"),
            row(Author::Claude, MessageKind::Activity, "$ python fix.py → 2"),
        ];
        let commands: Vec<_> = ran_commands(&rows).into_iter().map(|command| (command.text.lines().next().unwrap().to_owned(), command.failed, command.check)).collect();
        assert_eq!(commands, [("Bash: cargo test --workspace".into(), true, true), ("PowerShell: npm run lint".into(), false, true),
            ("$ rg latest → 1".into(), false, false), ("$ python fix.py → 2".into(), true, false)]);
        assert!(ran_commands(&[]).is_empty());
    }

    #[test]
    fn compact_history_reuses_visible_events_without_losing_off_page_entries() {
        let mut rows: Vec<_> = (1..=140).map(|seq| Message {
            seq, ts: Utc::now(), author: Author::Codex, kind: MessageKind::Chat,
            text: "пример".into(), attachments: vec![], plan: false, read_only: false, to: Vec::new(),
        }).collect();
        rows[0].kind = MessageKind::Error;
        rows[19].kind = MessageKind::Clear;
        rows[20].author = Author::User;
        rows[20].plan = true;
        rows[21].text = "длинный план".repeat(500);
        rows[139].kind = MessageKind::Activity;
        rows[139].text = "длинная команда".repeat(500);
        let full = serde_json::to_value(page(&rows, None, false)).unwrap();
        let compact = serde_json::to_value(super::page(&rows, None, false, true)).unwrap();
        assert_eq!(compact["rows"], full["rows"]);
        assert_eq!(compact["events"][0], 140);
        assert_eq!(compact["events"][1], full["events"][1]);
        assert_eq!(full["events"][0]["seq"], 140);
        assert_eq!(full["plan"]["seq"], 22);
        assert!(compact["plan"].is_null());
        let early = serde_json::to_value(super::page(&rows, Some(1), true, true)).unwrap();
        assert_eq!(early["events"][0], full["events"][0]);
        assert_eq!(early["events"][1], 1);
    }
}
