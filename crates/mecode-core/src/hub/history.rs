use super::*;
const PAGE: usize = 120;
#[derive(Serialize)]
pub struct HistoryPage {
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    previews: HashMap<AgentId, String>,
    /// Планы агентов, которые сейчас работают.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    plans: HashMap<AgentId, crate::plan::Plan>,
    rows: Vec<Message>,
    previous: Option<u64>,
    next: Option<u64>,
    latest: u64,
    timeline: Vec<Marker>,
    events: Vec<Message>,
    authors: Vec<Author>,
    plan: Option<Message>,
    pending_plan: bool,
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

impl Hub {
    pub fn review_plan(&self, id: &str) -> Option<(u64, String)> {
        let rooms = self.rooms.lock().unwrap();
        let (plan, _) = current_plan(&rooms.get(id)?.messages);
        plan.map(|m| (m.seq, m.text.clone()))
    }

    pub fn history_page(
        &self,
        id: &str,
        focus: Option<u64>,
        before_clear: bool,
    ) -> anyhow::Result<HistoryPage> {
        let mut rooms = self.rooms.lock().unwrap();
        for (key, state) in rooms.iter_mut() {
            if key != id && state.running.is_empty() {
                state.messages.cool();
            }
        }
        let state = rooms.get(id).context("комната не найдена")?;
        let mut result = page(&state.messages, focus, before_clear);
        result.plans = self.plans.lock().unwrap().iter()
            .filter(|((room, agent), plan)| room == id && plan.shown && state.running.contains_key(agent))
            .map(|((_, agent), plan)| (*agent, plan.clone()))
            .collect();
        if focus.is_none() {
            result.previews = self.previews.lock().unwrap().iter()
                .filter(|((room, _), _)| room == id)
                .map(|((_, agent), text)| (*agent, text.clone()))
                .collect();
        }
        Ok(result)
    }
}
fn page(all: &[Message], focus: Option<u64>, before_clear: bool) -> HistoryPage {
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
    let (plan, pending_plan) = current_plan(all);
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
        .rev()
        .filter(|m| matches!(m.kind, MessageKind::Activity | MessageKind::Error))
        .take(12)
        .cloned()
        .collect();
    HistoryPage {
        previews: HashMap::new(),
        plans: HashMap::new(),
        rows: visible[start..end].to_vec(),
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
        assert_eq!(p.plan.unwrap().seq, 8);
        assert_eq!(p.events[0].seq, 10);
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
}
