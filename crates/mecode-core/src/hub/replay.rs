//! Запись прогона на доске: кто когда работал, что кому передал, сколько потратил и где сломалось.
//!
//! Ходы берутся из журнала запусков, передачи пишутся сюда же, в `passes.jsonl`. Прогон — ходы, которые вытекают друг из друга:
//! один чат передал работу другому, это одна команда или в одном чате отвечали несколько агентов сразу.
use super::*;
use crate::canvas::{NodeKind, Role};
use crate::runs::{RunRecord, RunStatus};

const KEPT: usize = 1000;
const SHOWN: usize = 20;
const TEXT_CHARS: usize = 1500;
/// Агенты одного сообщения начинают почти вместе.
const TOGETHER: i64 = 10;

/// Один чат передал другому: ответ, задание или замечания.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassRecord {
    pub ts: chrono::DateTime<Utc>,
    pub from: String,
    pub to: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

/// Дорожка записи: окно доски, а если его нет, то чат.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lane {
    pub key: String,
    /// Чат, который стоит в этом окне последним.
    pub room: String,
    pub title: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Shift {
    pub run: String,
    pub room: String,
    pub lane: usize,
    pub agent: AgentId,
    pub from: chrono::DateTime<Utc>,
    /// Пусто — ещё работает.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<chrono::DateTime<Utc>>,
    pub status: RunStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub tokens: u64,
    pub estimated: bool,
    /// Начало ответа.
    pub words: String,
    /// Место на ленте времени от 0 до 1: паузы, когда никто не работал, на ней сжаты.
    pub x: f64,
    pub end: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Handoff {
    pub from: usize,
    pub to: usize,
    pub at: chrono::DateTime<Utc>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    pub x: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Replay {
    pub id: String,
    pub title: String,
    pub lanes: Vec<Lane>,
    pub turns: Vec<Shift>,
    pub passes: Vec<Handoff>,
    pub tokens: u64,
    pub estimated: bool,
    /// Сколько секунд кто-то работал. Ожидание человека сюда не входит.
    pub seconds: f64,
    /// Ход, на котором сломалось.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broken: Option<usize>,
}

pub(super) fn load(data_dir: &Path) -> Vec<PassRecord> {
    let text = std::fs::read_to_string(data_dir.join("passes.jsonl")).unwrap_or_default();
    let all: Vec<PassRecord> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    let kept = all[all.len().saturating_sub(KEPT)..].to_vec();
    // Журнал не растёт бесконечно: старое нужно только пока его видно.
    if all.len() > 2 * KEPT {
        let lines: String = kept.iter().filter_map(|pass| serde_json::to_string(pass).ok()).map(|line| line + "\n").collect();
        let _ = std::fs::write(data_dir.join("passes.jsonl"), lines);
    }
    kept
}

/// Начало ответа для человека. План главного — список JSON: из него берутся названия частей.
fn brief(text: &str) -> String {
    let titles: Vec<&str> = text.split("\"title\"").skip(1)
        .filter_map(|rest| rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?.split('"').next()).filter(|title| !title.is_empty()).collect();
    if !titles.is_empty() && text.contains("\"instruction\"") { return say_format!("Задания: {}", "Tasks: {}", titles.join(", ")); }
    agents::clip(&text.lines().filter(|line| !line.contains("MECODE_REVIEW:")).collect::<Vec<_>>().join("\n"), 400)
}

/// Лента времени: работа идёт в своём масштабе, а пауза занимает не больше двадцатой части всей работы.
struct Tape(Vec<(chrono::DateTime<Utc>, f64)>);

impl Tape {
    fn new(spans: impl Iterator<Item = (chrono::DateTime<Utc>, chrono::DateTime<Utc>)>) -> (Self, f64) {
        let mut spans: Vec<_> = spans.collect();
        spans.sort();
        let mut busy: Vec<(chrono::DateTime<Utc>, chrono::DateTime<Utc>)> = Vec::new();
        for (from, until) in spans {
            match busy.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(until),
                _ => busy.push((from, until)),
            }
        }
        let long = |from: chrono::DateTime<Utc>, until: chrono::DateTime<Utc>| f64::max(0.001, (until - from).num_milliseconds() as f64 / 1000.0);
        let work: f64 = busy.iter().map(|&(from, until)| long(from, until)).sum();
        let (mut marks, mut at) = (Vec::new(), 0.0);
        for (i, &(from, until)) in busy.iter().enumerate() {
            if i > 0 { at += long(busy[i - 1].1, from).min(work / 20.0); }
            marks.push((from, at));
            at += long(from, until);
            marks.push((until, at));
        }
        for mark in &mut marks { mark.1 /= at.max(0.001); }
        (Self(marks), work)
    }
    fn place(&self, at: chrono::DateTime<Utc>) -> f64 {
        let next = self.0.partition_point(|mark| mark.0 <= at);
        let (Some(a), Some(b)) = (next.checked_sub(1).and_then(|i| self.0.get(i)), self.0.get(next)) else { return if next == 0 { 0.0 } else { 1.0 } };
        let share = (at - a.0).num_milliseconds() as f64 / f64::max(1.0, (b.0 - a.0).num_milliseconds() as f64);
        a.1 + (b.1 - a.1) * share
    }
}

/// Группы ходов, которые связаны между собой.
struct Groups(Vec<usize>);

impl Groups {
    fn top(&mut self, i: usize) -> usize {
        if self.0[i] != i { self.0[i] = self.top(self.0[i]); }
        self.0[i]
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.top(a), self.top(b));
        self.0[a.max(b)] = a.min(b);
    }
}

impl Hub {
    /// Запоминает передачу. Текст хранится начерно: полный остаётся в самих чатах.
    pub fn note_pass(&self, from: &str, to: &str, text: &str, role: Option<Role>) {
        let record = PassRecord { ts: Utc::now(), from: from.into(), to: to.into(), text: agents::clip(text.trim(), TEXT_CHARS), role };
        let write = || -> anyhow::Result<()> {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(self.data_dir.join("passes.jsonl"))?;
            writeln!(file, "{}", serde_json::to_string(&record)?)?;
            Ok(())
        };
        if let Err(error) = write() { tracing::warn!("передача между чатами не записана: {error}"); }
        let mut passes = self.passes.lock().unwrap();
        passes.push(record);
        let extra = passes.len().saturating_sub(KEPT);
        passes.drain(..extra);
    }

    /// Прогоны чатов, которые лежат на доске: новые первыми.
    pub fn replays(&self) -> Vec<Replay> {
        let rooms = self.rooms.lock().unwrap();
        let canvas = self.canvas.lock().unwrap();
        let windows: HashMap<&str, &str> = canvas.boards.iter().flat_map(|board| &board.nodes).filter(|node| node.kind == NodeKind::Chat)
            .filter_map(|node| Some((node.room.as_deref()?, node.id.as_str()))).collect();
        // Чат, из которого запустили команду этого участника.
        let source = |room: &Room| rooms.get(room.parent_id.as_ref()?).and_then(|team| team.room.parent_id.clone());
        // Дорожка чата и чат, чьё имя на ней стоит. Главный раздаёт задания в служебных чатах, но для человека это он сам.
        let lane = |id: &str| -> Option<(String, String)> {
            let room = &rooms.get(id)?.room;
            if !room.team_task { return windows.get(id).map(|node| ((*node).to_owned(), id.to_owned())); }
            let lead = source(room)?;
            let node = windows.get(lead.as_str())?;
            Some(room.seat.clone().map_or_else(|| ((*node).to_owned(), lead.clone()), |seat| (seat, id.to_owned())))
        };
        let mut turns: Vec<RunRecord> = self.runs.lock().unwrap().iter().filter(|run| lane(&run.room_id).is_some()).cloned().collect();
        turns.sort_by_key(|run| run.created);
        let passes = self.passes.lock().unwrap().clone();
        let team = |id: &str| rooms.get(id).filter(|st| st.room.team_task).and_then(|st| st.room.parent_id.clone());

        let mut groups = Groups((0..turns.len()).collect());
        let mut teams: HashMap<String, usize> = HashMap::new();
        for i in 0..turns.len() {
            if let Some(team) = team(&turns[i].room_id) { let first = *teams.entry(team).or_insert(i); groups.join(first, i); }
            if let Some(j) = turns[..i].iter().rposition(|run| run.room_id == turns[i].room_id)
                && ((turns[i].created - turns[j].created).num_seconds() < TOGETHER && turns[i].agent != turns[j].agent || turns[i].retry_of.as_ref() == Some(&turns[j].id))
            {
                groups.join(j, i);
            }
        }
        for pass in &passes {
            // Передачу записывают перед самым запуском того, кто получил. Кто взялся за дело через час, начал уже другой прогон.
            let got = turns.iter().position(|run| run.room_id == pass.to && (-5..60).contains(&(run.created - pass.ts).num_seconds()));
            let gave = turns.iter().rposition(|run| run.room_id == pass.from && run.created <= pass.ts);
            if let (Some(got), Some(gave)) = (got, gave) { groups.join(gave, got); }
        }

        let mut found: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..turns.len() { found.entry(groups.top(i)).or_default().push(i); }
        let mut replays: Vec<Replay> = found.into_values().filter_map(|members| {
            let mut lanes: Vec<Lane> = Vec::new();
            let mut place = |id: &str| -> Option<usize> {
                let (key, room) = lane(id)?;
                let at = lanes.iter().position(|lane| lane.key == key).unwrap_or_else(|| {
                    lanes.push(Lane { key, room: String::new(), title: String::new() });
                    lanes.len() - 1
                });
                (lanes[at].title, lanes[at].room) = (rooms.get(&room)?.room.title.clone(), room);
                Some(at)
            };
            let mut shifts: Vec<Shift> = members.iter().filter_map(|&i| {
                let run = &turns[i];
                let answer = run.response_seq.and_then(|seq| rooms.get(&run.room_id)?.messages.read().iter().find(|m| m.seq == seq).map(|m| m.text.clone()));
                Some(Shift {
                    run: run.id.clone(), room: run.room_id.clone(), lane: place(&run.room_id)?, agent: run.agent, from: run.created, until: run.finished, status: run.status,
                    error: run.error.clone(), tokens: run.tokens.unwrap_or(0), estimated: run.estimated,
                    words: answer.map(|text| brief(&text)).unwrap_or_default(),
                    x: 0.0, end: 1.0,
                })
            }).collect();
            let (first, last) = (shifts.first()?.from, shifts.iter().map(|shift| shift.until.unwrap_or_else(Utc::now)).max()?);
            let (tape, seconds) = Tape::new(shifts.iter().map(|shift| (shift.from, shift.until.unwrap_or(last))));
            for shift in &mut shifts { (shift.x, shift.end) = (tape.place(shift.from), shift.until.map_or(1.0, |until| tape.place(until))); }
            let handoffs: Vec<Handoff> = passes.iter().filter(|pass| pass.ts >= first && pass.ts <= last + chrono::Duration::seconds(TOGETHER))
                .filter(|pass| shifts.iter().any(|shift| shift.room == pass.to) || shifts.iter().any(|shift| shift.room == pass.from))
                .filter_map(|pass| Some(Handoff { from: place(&pass.from)?, to: place(&pass.to)?, at: pass.ts, text: pass.text.clone(), role: pass.role, x: tape.place(pass.ts) })).collect();
            // Один ответ без передач — обычный разговор, смотреть в записи нечего.
            if shifts.len() < 2 { return None; }
            let broken = shifts.iter().position(|shift| shift.status == RunStatus::Failed).or_else(|| shifts.iter().position(|shift| shift.status == RunStatus::Interrupted));
            let title = team(&shifts[0].room).and_then(|id| source_title(&rooms, &id)).unwrap_or_else(|| lanes[shifts[0].lane].title.clone());
            Some(Replay {
                id: shifts[0].run.clone(), title, tokens: shifts.iter().map(|shift| shift.tokens).sum(), estimated: shifts.iter().any(|shift| shift.estimated && shift.tokens > 0),
                lanes, turns: shifts, passes: handoffs, broken, seconds,
            })
        }).collect();
        replays.sort_by_key(|replay| std::cmp::Reverse(replay.turns[0].from));
        replays.truncate(SHOWN);
        replays
    }

    /// «Повторить отсюда»: чат заново делает свой ход из записи. Дальше работа сама пойдёт по проводам.
    pub fn repeat_run(self: &Arc<Self>, run_id: &str) -> anyhow::Result<Room> {
        let run = self.runs.lock().unwrap().iter().find(|run| run.id == run_id).cloned().context("запуск не найден")?;
        anyhow::ensure!(run.status.is_terminal(), "запуск ещё выполняется");
        let preferences = self.preferences();
        anyhow::ensure!(self.agent_enabled(&preferences, run.agent), "агент отключён в настройках");
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let room = {
            let st = rooms.get_mut(&run.room_id).context("комната не найдена")?;
            anyhow::ensure!(!st.room.workflow, "шаг команды повторяет сама команда");
            anyhow::ensure!(!Self::unfinished(st, &turns), "Чат ещё занят. Дождитесь ответа или остановите его.");
            st.room.cursors.insert(run.agent, run.prompt_seq);
            st.retry.insert(run.agent, run.id.clone());
            if !st.room.queued.contains(&run.agent) { st.room.queued.push(run.agent); }
            let _ = self.store.save_room(&st.room);
            st.room.clone()
        };
        turns.halted.remove(&room.id);
        self.queue_turn(&mut turns, &room.id, run.agent);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(room)
    }
}

fn source_title(rooms: &HashMap<String, RoomState>, team: &str) -> Option<String> {
    let team = &rooms.get(team)?.room;
    Some(rooms.get(team.parent_id.as_ref()?)?.room.title.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Seat;
    use crate::hub::canvas::tests::{Desk, task_draft};
    use crate::hub::turns::TurnOutcome;
    use serde_json::json;

    fn desk() -> Desk {
        let desk = Desk::new();
        desk.hub.patch_preferences(json!({"max_concurrent_agents": 1})).unwrap();
        desk.hub.turns.lock().unwrap().running = 1;
        desk.hub.save_board("main", task_draft(&desk, 0)).unwrap();
        desk
    }

    /// Ход от начала до конца, с ответом или с ошибкой.
    fn turn(desk: &Desk, room: &str, answer: Result<&str, &str>) {
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            let st = rooms.get_mut(room).unwrap();
            let last = st.messages.last().map_or(0, |m| m.seq);
            st.running.insert(AgentId::Claude, CancellationToken::new());
            desk.hub.turns.lock().unwrap().running += 1;
            desk.hub.begin_run(st, AgentId::Claude, last.saturating_sub(1), None);
            if let Ok(text) = answer { desk.hub.push(st, AgentId::Claude.into(), MessageKind::Chat, text.into()); }
        }
        desk.hub.record_tokens(room, AgentId::Claude, crate::hub::turns::PromptMetrics { prompt_tokens: 100, codex_prompt_chars: None }, answer.unwrap_or(""), None, "Claude".into());
        desk.hub.finish(room, AgentId::Claude, TurnOutcome { said: answer.unwrap_or("").into(), failure: answer.err().map(Into::into), provider_error: None,
            first_text_ms: None, cancelled: false, context_changed: false });
    }

    #[tokio::test]
    async fn a_chain_of_chats_is_one_run_with_its_handoffs_and_the_broken_step() {
        let desk = desk();
        assert!(desk.hub.replays().is_empty());
        desk.say(0, Author::User, "Сделай кольца");
        turn(&desk, &desk.rooms[0], Ok("Кольца готовы"));
        assert!(desk.hub.replays().is_empty(), "один ответ — обычный разговор");
        desk.hub.note_pass(&desk.rooms[0], &desk.rooms[1], "Кольца готовы", None);
        turn(&desk, &desk.rooms[1], Err("сервер не отвечает"));
        let all = desk.hub.replays();
        assert_eq!(all.len(), 1);
        let one = &all[0];
        assert_eq!((one.title.as_str(), one.lanes.len(), one.turns.len(), one.passes.len()), ("Кольца", 2, 2, 1));
        assert_eq!((one.passes[0].from, one.passes[0].to, one.passes[0].text.as_str()), (0, 1, "Кольца готовы"));
        assert_eq!((one.broken, one.turns[1].error.as_deref()), (Some(1), Some("сервер не отвечает")));
        assert!(one.turns[0].words == "Кольца готовы" && one.tokens >= 200 && one.estimated);
    }

    #[tokio::test]
    async fn the_record_survives_a_restart_and_a_step_can_be_repeated() -> anyhow::Result<()> {
        let mut desk = desk();
        desk.say(0, Author::User, "Сделай кольца");
        turn(&desk, &desk.rooms[0], Ok("Кольца готовы"));
        desk.hub.note_pass(&desk.rooms[0], &desk.rooms[1], "Кольца готовы", None);
        turn(&desk, &desk.rooms[1], Ok("Камера готова"));
        desk.reopen();
        let all = desk.hub.replays();
        assert_eq!((all.len(), all[0].passes.len()), (1, 1));
        desk.hub.patch_preferences(json!({"max_concurrent_agents": 1}))?;
        desk.hub.turns.lock().unwrap().running = 1;
        let step = all[0].turns[0].run.clone();
        let room = desk.hub.repeat_run(&step)?;
        assert!(room.queued.contains(&AgentId::Claude));
        assert_eq!(room.cursors.get(&AgentId::Claude), Some(&0), "агент снова получит то же сообщение");
        assert!(desk.hub.repeat_run(&step).is_err(), "чат уже занят этим повтором");
        assert!(desk.hub.repeat_run("нет такого").is_err());
        Ok(())
    }

    #[test]
    fn waiting_for_a_person_takes_little_room_on_the_tape() {
        let start = Utc::now();
        let at = |seconds| start + chrono::Duration::seconds(seconds);
        // Работа 100 с, час ожидания человека, ещё работа 100 с, внутри неё второй агент.
        let (tape, work) = Tape::new([(at(3700), at(3800)), (at(0), at(100)), (at(3720), at(3750))].into_iter());
        assert_eq!(work, 200.0);
        let near = |value: f64, wanted: f64| assert!((value - wanted).abs() < 1e-6, "{value} вместо {wanted}");
        near(tape.place(at(0)), 0.0);
        near(tape.place(at(100)), 100.0 / 210.0);
        near(tape.place(at(3700)), 110.0 / 210.0);
        near(tape.place(at(3750)), 160.0 / 210.0);
        near(tape.place(at(9999)), 1.0);
        near(tape.place(at(-5)), 0.0);
    }

    #[test]
    fn rounds_of_one_worker_share_a_lane() -> anyhow::Result<()> {
        let desk = desk();
        let service = desk.hub.create_workflow_room("Команда", &desk.rooms[0], AgentId::Claude, true)?;
        let child = |title: &str| desk.hub.create_team_task(&service.id, title, desk.dir.clone(), AgentId::Claude, Default::default()).unwrap().id;
        let (plan, first, second) = (child("Руководитель"), child("Сумма"), child("Сумма"));
        turn(&desk, &plan, Ok("```json\n[{\"title\": \"Сумма\", \"instruction\": \"x\"}]\n```"));
        for (room, fix) in [(&first, false), (&second, true)] {
            assert!(desk.hub.seat_member(&desk.rooms[0], &service.id, Seat::Worker(0, 1), room, "Сумма", fix));
            desk.hub.note_pass(&plan, room, "Напиши a.js", Some(if fix { Role::Fix } else { Role::Task }));
            turn(&desk, room, Ok("Готово"));
        }
        let all = desk.hub.replays();
        assert_eq!(all.len(), 1);
        let lanes: Vec<_> = all[0].lanes.iter().map(|lane| (lane.title.as_str(), lane.room.as_str())).collect();
        assert_eq!(lanes, [("Кольца", desk.rooms[0].as_str()), ("Сумма", second.as_str())], "план раздаёт сам главный, круги идут в одном окне");
        assert_eq!(all[0].turns[0].words, "Задания: Сумма");
        assert_eq!(brief("MECODE_REVIEW: PASS\nВсё сходится"), "Всё сходится");
        assert_eq!(all[0].turns.iter().map(|turn| turn.lane).collect::<Vec<_>>(), [0, 1, 1]);
        assert_eq!(all[0].passes.iter().map(|pass| pass.role).collect::<Vec<_>>(), [Some(Role::Task), Some(Role::Fix)]);
        assert!(desk.hub.repeat_run(&all[0].turns[1].run).is_err(), "шаг команды повторяет команда");
        Ok(())
    }
}
