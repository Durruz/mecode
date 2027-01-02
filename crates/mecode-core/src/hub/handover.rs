//! Работа идёт по проводам доски дальше: когда чат закончил, что и кому он передаёт.
//!
//! Чат закончил, когда ответили все его агенты, режим дошёл до итога, а команда отдала правки в проект.
//! Чат на конце провода получает этот итог и задание и начинает в том режиме, который ему выбрал человек.
//! Порядок блокировок: rooms → turns → canvas.

use std::sync::MutexGuard;

use super::*;
use crate::chat_mode::{ChatMode, Outcome, TeamHold};
use crate::pair::{FindingState, PairRun, PairStart};
use crate::persistent::PersistentStart;

/// Что сейчас с командой, которую человек запустил из чата.
pub enum TeamState {
    Working,
    /// Стоит и ждёт человека: согласия с планом, ответа или нового предела.
    Asks,
    /// Работа сделана, правки ждут, когда человек перенесёт их в проект.
    Ready,
    Done(String),
    /// Команду остановили, или она сорвалась.
    Cut,
}

/// Запускает команду: чат и задача.
pub type TeamStarter = Box<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;

/// Где в ответе начинается служебный блок режима.
fn block(text: &str, name: &str) -> Option<usize> {
    let mark = format!("```{name}");
    if text.starts_with(&mark) { Some(0) } else { text.find(&format!("\n{mark}")) }
}

/// Служебный блок в конце ответа нужен режиму, а не соседу.
fn words(text: &str) -> &str {
    ["mecode-review", "mecode-fixes", "mecode-persistent"].iter()
        .filter_map(|name| block(text, name)).min().map_or(text, |at| &text[..at]).trim()
}

/// Чем закончился последний разговор: ответ агента, а после режима — итог всей работы. Второе значение меняется вместе с итогом.
pub(super) fn result(st: &RoomState) -> Option<(String, String)> {
    let rows = st.messages.read();
    // Очищенный разговор закончился: за границу не заглядываем.
    let recent: Vec<&Message> = rows.iter().rev().take_while(|m| !m.is_context_boundary()).collect();
    let said = |m: &&&Message| m.kind == MessageKind::Chat && !matches!(m.author, Author::User | Author::System);
    let last = recent.iter().find(said).copied();
    if let Some(done) = &st.room.outcome
        && last.is_none_or(|m| m.seq <= done.seq) && recent.last().is_some_and(|m| m.seq <= done.seq) {
            return Some((done.text.clone(), format!("team-{}", done.seq)));
        }
    let last = last?;
    let answer = words(&last.text);
    // Человек после проверки ещё не писал: последний ответ относится к ней, даже если проверяющий не назвал итог.
    let quiet = |since: u64| !recent.iter().any(|m| m.author == Author::User && m.seq > since);
    let text = match (&st.room.pair, &st.room.persistent) {
        // Последним в проверке говорит проверяющий, а соседу нужно то, что сделано.
        (Some(run), _) if !run.active() && last.author == Author::from(run.reviewer) && last.seq > run.task_seq
            && (block(&last.text, "mecode-review").is_some() || quiet(run.task_seq)) => reviewed(st, run, &recent, answer),
        (_, Some(run)) if block(&last.text, "mecode-persistent").is_some() && last.author == Author::from(run.agent) => {
            let list = |rows: &[String]| rows.iter().map(|row| format!("- {row}")).collect::<Vec<_>>().join("\n");
            let goals = if run.completed.is_empty() { run.reason.clone().unwrap_or_default() } else { list(&run.completed) };
            say_format!("Итог работы:\n{goals}\n\nШаги:\n{}\n\n{answer}", "Result of the work:\n{goals}\n\nSteps:\n{}\n\n{answer}", list(&run.steps))
        }
        _ => answer.to_owned(),
    };
    Some((text, last.seq.to_string()))
}

fn reviewed(st: &RoomState, run: &PairRun, recent: &[&Message], verdict: &str) -> String {
    let mut text = match &run.reason {
        Some(reason) => say_format!("Проверка неполная: {reason} {verdict}\n", "The review is incomplete: {reason} {verdict}\n"),
        None => say_format!("Работа проверена. {verdict}\n", "The work has been reviewed. {verdict}\n"),
    };
    let left: Vec<String> = run.findings.iter().filter(|f| matches!(f.state, FindingState::Open | FindingState::Disputed))
        .map(|f| format!("- {}", f.line())).collect();
    if !left.is_empty() {
        text.push_str(&say_format!("Осталось неисправленным:\n{}\n", "Still not fixed:\n{}\n", left.join("\n")));
    }
    let files = pair::edited_files(st, run.doer);
    if !files.is_empty() {
        text.push_str(&say_format!("Изменённые файлы: {}\n", "Changed files: {}\n", files.join(", ")));
    }
    text.push_str(say("\nЧто сделано:\n", "\nWhat was done:\n"));
    // Первый ответ исполнителя описывает работу, следующие — исправления.
    let answers: Vec<&str> = recent.iter().rev()
        .filter(|m| m.seq > run.task_seq && m.kind == MessageKind::Chat && m.author == Author::from(run.doer))
        .map(|m| words(&m.text)).filter(|text| !text.is_empty()).collect();
    text.push_str(&answers.join("\n\n"));
    text
}

impl Hub {
    /// Режим у каждого чата свой: кто что делает и сколько можно потратить. `None` — обычный чат.
    pub fn set_mode(&self, room_id: &str, mode: Option<ChatMode>) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария режим не выбирают");
        st.room.mode = mode;
        self.keep_room(st)
    }

    /// Чат мог освободиться: если он закончил, работа идёт дальше по проводам. Затем начинается всё, что теперь может начаться.
    pub(super) fn pass_on<'a>(self: &'a Arc<Self>, mut rooms: MutexGuard<'a, HashMap<String, RoomState>>, mut turns: MutexGuard<'a, TurnQueue>, room_id: &str) {
        // Круг решает первым: пока он идёт, дальше по проводам работа не уходит. Закончился — свободны оба его чата.
        let mut settled = vec![room_id.to_owned()];
        if rooms.get(room_id).is_some_and(|st| Self::idle(st, &turns)) && turns.halted.get(room_id).is_none_or(HashSet::is_empty) {
            settled.extend(self.turn_cycle(&mut rooms, &mut turns, room_id).into_iter().filter(|id| id != room_id));
        }
        self.hand_on(rooms, turns, settled);
    }

    /// Чаты закончили: их задания уходят по проводам, и начинается всё, что теперь может начаться.
    pub(super) fn hand_on<'a>(self: &'a Arc<Self>, mut rooms: MutexGuard<'a, HashMap<String, RoomState>>, mut turns: MutexGuard<'a, TurnQueue>, settled: Vec<String>) {
        let mut next = Vec::new();
        for id in &settled {
            if rooms.get(id).is_some_and(|st| !Self::unfinished(st, &turns)) && turns.halted.remove(id).is_none_or(|who| who.is_empty()) {
                for task in self.wire_tasks(id) {
                    if !next.contains(&task) { next.push(task); }
                }
            }
        }
        if !next.is_empty() {
            // Задание встаёт в чат раньше запуска очереди: сообщение человека, которое там ждало, уйдёт вместе с ним.
            drop(turns);
            drop(rooms);
            for (to, task) in next { self.start_by_wire(&to, &task); }
            rooms = self.rooms.lock().unwrap();
            turns = self.turns.lock().unwrap();
        }
        self.dispatch_turns(&mut rooms, &mut turns);
    }

    /// Кому чат передаёт работу: чат на конце провода и задание для него.
    fn wire_tasks(&self, room_id: &str) -> Vec<(String, String)> {
        let canvas = self.canvas.lock().unwrap();
        canvas.boards.iter().flat_map(|board| board.wires.iter().filter_map(|wire| {
            let from = board.node(&wire.from)?.room.as_deref()?;
            let to = board.node(&wire.to)?.room.clone()?;
            (wire.waits() && !wire.task.trim().is_empty() && from == room_id && to != room_id).then(|| (to, wire.task.clone()))
        })).collect()
    }

    /// Обычный чат получает задание сразу, будто его только что написал человек. Режиму нужен свободный чат: там оно подождёт.
    fn start_by_wire(self: &Arc<Self>, room_id: &str, task: &str) {
        {
            let mut rooms = self.rooms.lock().unwrap();
            let Some(st) = rooms.get_mut(room_id) else { return };
            if st.room.mode.is_some() || st.room.pair.as_ref().is_some_and(PairRun::active) {
                if !st.room.handed.iter().any(|known| known == task) { st.room.handed.push(task.to_owned()); }
                if let Err(error) = self.keep_room(st) { tracing::error!("задание с провода не сохранено: {error}"); }
                return;
            }
        }
        if let Err(error) = self.send(room_id, task, SendOptions::default())
            && let Some(st) = self.rooms.lock().unwrap().get_mut(room_id) {
                self.refuse_task(st, &error);
            }
    }

    fn refuse_task(&self, st: &mut RoomState, error: &anyhow::Error) {
        self.push(st, Author::System, MessageKind::Chat, format!("Задание с провода не отправлено: {error}"));
    }

    /// Задания с проводов: режим берётся за них, когда чат свободен и закончили все соседи.
    pub(super) fn launch_ready(self: &Arc<Self>, rooms: &HashMap<String, RoomState>, turns: &mut TurnQueue, waits: &HashMap<String, Vec<String>>) {
        for st in rooms.values().filter(|st| !st.room.handed.is_empty()) {
            let id = &st.room.id;
            let busy = Self::working(st, turns) || !st.room.teams.is_empty() || st.room.pair.as_ref().is_some_and(PairRun::active)
                || st.room.persistent.as_ref().is_some_and(|run| run.active() || run.hold);
            let early = waits.get(id).is_some_and(|sources| sources.iter()
                .any(|source| rooms.get(source).is_some_and(|st| Self::unfinished(st, turns))));
            if busy || early || !turns.launching.insert(id.clone()) { continue; }
            let (hub, id) = (Arc::clone(self), id.clone());
            tokio::spawn(async move { hub.launch_handed(&id).await });
        }
    }

    async fn launch_handed(self: &Arc<Self>, room_id: &str) {
        let (mode, tasks) = {
            let rooms = self.rooms.lock().unwrap();
            let mut turns = self.turns.lock().unwrap();
            // Задание успели снять, например кнопкой «Стоп»: начинать нечего, и прежний ответ чата дальше не уходит.
            let Some(st) = rooms.get(room_id).filter(|st| !st.room.handed.is_empty()) else {
                turns.launching.remove(room_id);
                return;
            };
            // Начинается новая работа: прежний сбой к ней не относится.
            turns.halted.remove(room_id);
            (st.room.mode.clone(), st.room.handed.clone())
        };
        let started = self.start_mode(room_id, mode, tasks.join("\n\n")).await;
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        turns.launching.remove(room_id);
        if let Some(st) = rooms.get_mut(room_id)
            // Пока режим готовился, человек мог написать сам: задание подождёт, пока чат снова освободится.
            && (started.is_ok() || !Self::working(st, &turns)) {
                st.room.handed.retain(|known| !tasks.contains(known));
                if let Err(error) = &started {
                    self.refuse_task(st, error);
                    turns.halt(room_id, None);
                    turns.cut.push(room_id.to_owned());
                }
                if let Err(error) = self.keep_room(st) { tracing::error!("не удалось сохранить комнату: {error}"); }
            }
        self.pass_on(rooms, turns, room_id);
    }

    /// То же, что делает окно, когда человек отправляет сообщение в чат с выбранным режимом.
    async fn start_mode(self: &Arc<Self>, room_id: &str, mode: Option<ChatMode>, task: String) -> anyhow::Result<()> {
        match mode {
            None => self.send(room_id, &task, SendOptions::default()).map(drop),
            Some(ChatMode::Pair { doer, reviewer, max_rounds }) =>
                self.start_pair(room_id, PairStart { task, doer, reviewer, max_rounds, attachments: Vec::new() }).await.map(drop),
            Some(ChatMode::Autopilot { agent, minutes, steps, tokens, queue }) => self.start_autopilot(room_id, PersistentStart {
                objective: task, agent, max_rounds: steps, max_minutes: minutes, max_tokens: (tokens > 0).then_some(tokens), queue, attachments: Vec::new(),
            }).await.map(drop),
            Some(ChatMode::Team { .. }) => {
                let (hub, room_id) = (Arc::clone(self), room_id.to_owned());
                tokio::task::spawn_blocking(move || {
                    let start = hub.team_starter.get().context("«Команда» работает только в приложении Mecode для Windows")?;
                    start(&room_id, &task).map_err(anyhow::Error::msg)
                }).await?
            }
        }
    }

    /// Команда работает в своих чатах и копиях проекта, поэтому о ней сообщает приложение: соседи по проводам ждут и её.
    pub fn team_state(self: &Arc<Self>, room_id: &str, run: &str, state: TeamState) {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let Some(st) = rooms.get_mut(room_id) else { return };
        let known = st.room.teams.iter().position(|team| team.run == run);
        let hold = |ready| TeamHold { run: run.into(), ready, asks: matches!(state, TeamState::Asks) };
        match (&state, known) {
            (TeamState::Working | TeamState::Asks, None) => st.room.teams.push(hold(false)),
            (TeamState::Working | TeamState::Asks, Some(at)) => st.room.teams[at] = hold(false),
            (TeamState::Ready, Some(at)) => st.room.teams[at] = hold(true),
            (TeamState::Done(text), Some(at)) => {
                st.room.teams.remove(at);
                st.room.outcome = Some(Outcome { seq: st.messages.last().map_or(0, |m| m.seq), text: text.clone() });
                // Решает итог команды: прежний сбой в самом чате к нему не относится.
                turns.halted.remove(room_id);
            }
            (TeamState::Cut, Some(at)) => {
                st.room.teams.remove(at);
                turns.halt(room_id, None);
                turns.cut.push(room_id.to_owned());
            }
            // Итог этой команды уже отдан, или она старше проводов.
            (_, None) => return,
        }
        if let Err(error) = self.keep_room(st) { tracing::error!("не удалось сохранить комнату: {error}"); }
        self.pass_on(rooms, turns, room_id);
    }

    /// Команды, итога которых ещё ждут: чат и запуск.
    pub fn held_teams(&self) -> Vec<(String, String)> {
        self.rooms.lock().unwrap().values()
            .flat_map(|st| st.room.teams.iter().map(|team| (st.room.id.clone(), team.run.clone()))).collect()
    }

    /// Материалы, подведённые к чату: провода до чатов команды не доходят, поэтому она получает их вместе с задачей.
    pub fn board_materials(&self, room_id: &str, agent: AgentId) -> String {
        let rooms = self.rooms.lock().unwrap();
        self.linked_context(&rooms, room_id, agent).and_then(|links| links.unseen(false)).map_or_else(String::new, |links| links.text())
    }

    /// Человек видит в ленте, что именно получила команда.
    pub fn show_board_materials(&self, room_id: &str, agent: AgentId) {
        let mut rooms = self.rooms.lock().unwrap();
        let links = self.linked_context(&rooms, room_id, agent).and_then(|links| links.unseen(false));
        if let Some(st) = rooms.get_mut(room_id) {
            self.show_links(st, agent, links);
            // Хода в этом чате не будет, отмечать полученное нечему.
            st.linked.remove(&agent);
        }
    }

    /// Модель, рассуждение и доступ агента в чате с учётом ограничений проекта.
    pub fn agent_settings(&self, room_id: &str, agent: AgentId) -> anyhow::Result<AgentSettings> {
        let rooms = self.rooms.lock().unwrap();
        Ok(Self::turn_settings(rooms.get(room_id).context("комната не найдена")?, agent, &self.preferences()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::canvas::tests::{Desk, TASK, begin, end, queue_codex, task_draft, tasks, wait_draft, wait_idle};
    use serde_json::json;

    const PAIR: &str = r#"{"kind":"pair","doer":"claude","reviewer":"codex","max_rounds":2}"#;

    fn mode(text: &str) -> Option<ChatMode> { Some(serde_json::from_str(text).unwrap()) }

    /// Доска, где настоящий агент не запустится: место занято, ходы видны в очереди.
    fn still(draft: impl Fn(&Desk) -> BoardDraft) -> Desk {
        let desk = Desk::new();
        desk.hub.patch_preferences(json!({"max_concurrent_agents": 1})).unwrap();
        desk.hub.turns.lock().unwrap().running = 1;
        desk.hub.save_board("main", draft(&desk)).unwrap();
        desk
    }

    fn room(desk: &Desk, room: usize) -> Room { desk.hub.room(&desk.rooms[room]).unwrap().room }

    fn told(desk: &Desk, room: usize, text: &str) -> bool {
        desk.hub.messages(&desk.rooms[room]).unwrap().iter().any(|m| m.author == Author::System && m.text.contains(text))
    }

    /// Режим берётся за задание не сразу: сначала запоминает состояние папки.
    async fn until(what: &str, ready: impl Fn() -> bool) {
        for _ in 0..200 {
            if ready() { return; }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("не дождались: {what}");
    }

    /// Ход режима: очередь пуста, агент начал и ответил.
    fn step(desk: &Desk, room: usize, agent: AgentId, said: &str) {
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            let mut turns = desk.hub.turns.lock().unwrap();
            turns.cancel_waiting(&desk.rooms[room]);
            let st = rooms.get_mut(&desk.rooms[room]).unwrap();
            st.room.queued.clear();
            desk.hub.begin_pair_turn(st, agent);
            assert!(desk.hub.begin_persistent_turn(st, agent));
        }
        begin(desk, room, agent);
        end(desk, room, agent, said);
    }

    #[tokio::test]
    async fn every_chat_keeps_its_own_mode_after_restart() -> anyhow::Result<()> {
        let mut desk = Desk::new();
        desk.hub.set_mode(&desk.rooms[0], mode(PAIR))?;
        desk.hub.set_mode(&desk.rooms[1], mode(r#"{"kind":"autopilot","agent":"codex","minutes":30,"steps":10}"#))?;
        desk.reopen();
        assert_eq!(serde_json::to_value(room(&desk, 0).mode)?, serde_json::from_str::<serde_json::Value>(PAIR)?);
        assert!(matches!(room(&desk, 1).mode, Some(ChatMode::Autopilot { minutes: 30, steps: 10, .. })));
        desk.hub.set_mode(&desk.rooms[0], None)?;
        desk.reopen();
        assert_eq!((room(&desk, 0).mode, room(&desk, 1).mode.is_some()), (None, true), "обычный чат у одного не меняет другой");
        Ok(())
    }

    #[tokio::test]
    async fn review_hands_over_the_work_and_not_only_the_verdict() -> anyhow::Result<()> {
        let desk = still(|desk| task_draft(desk, 0));
        desk.hub.start_pair(&desk.rooms[0], serde_json::from_value(json!({"task": "Построй кольца", "doer": "claude", "reviewer": "codex"}))?).await?;
        for (agent, said) in [
            (AgentId::Claude, "Собрал кольца в rings.rs"),
            (AgentId::Codex, "Одно кривое\n```mecode-review\n{\"findings\":[{\"text\":\"кольцо кривое\",\"file\":\"rings.rs\"}]}\n```"),
            (AgentId::Claude, "Выровнял кольцо\n```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"fixed\"}]}\n```"),
        ] {
            step(&desk, 0, agent, said);
            assert_eq!(tasks(&desk, 1), 0, "проверка ещё идёт: {said}");
        }
        step(&desk, 0, AgentId::Codex, "Теперь ровно\n```mecode-review\n{\"findings\":[]}\n```");
        assert_eq!(tasks(&desk, 1), 1, "сосед начал один раз, когда работа закончена");
        let given = desk.links(1, AgentId::Codex).unwrap().text();
        for part in ["Собрал кольца в rings.rs", "Выровнял кольцо", "Теперь ровно"] { assert!(given.contains(part), "{part}: {given}"); }
        assert!(!given.contains("mecode-review") && !given.contains("mecode-fixes") && !given.contains("Одно кривое"), "{given}");
        // Проверяющий не назвал итог: сосед видит и работу, и то, что проверка неполная.
        desk.hub.start_pair(&desk.rooms[0], serde_json::from_value(json!({"task": "Покрась кольца", "doer": "claude", "reviewer": "codex"}))?).await?;
        step(&desk, 0, AgentId::Claude, "Покрасил кольца");
        step(&desk, 0, AgentId::Codex, "Вроде ничего");
        let given = desk.links(1, AgentId::Codex).unwrap().text();
        for part in ["Проверка неполная", "Вроде ничего", "Покрасил кольца"] { assert!(given.contains(part), "{part}: {given}"); }
        assert!(!given.contains("Собрал кольца"), "прежняя работа к новой не относится: {given}");
        // Обычный разговор после проверки: уходит обычный ответ.
        desk.say(0, Author::User, "Какого они цвета?");
        desk.say(0, AgentId::Codex.into(), "Синие");
        assert!(desk.links(1, AgentId::Codex).unwrap().text().contains(">\nСиние\n<"));
        Ok(())
    }

    #[tokio::test]
    async fn autopilot_hands_over_goals_and_steps_without_service_blocks() -> anyhow::Result<()> {
        let desk = still(|desk| wait_draft(desk, 0, true));
        let run = desk.hub.start_persistent(&desk.rooms[0], serde_json::from_value(json!({"objective": "Построй кольца", "agent": "claude"}))?)?;
        step(&desk, 0, AgentId::Claude, "Работаю.\nСделано: первое кольцо");
        let done = json!({"run_id": run.id, "status": "done", "summary": "кольца стоят"});
        step(&desk, 0, AgentId::Claude, &format!("Всё.\nСделано: второе кольцо\n```mecode-persistent\n{done}\n```"));
        let given = desk.links(1, AgentId::Codex).unwrap().text();
        for part in ["Построй кольца — кольца стоят", "- первое кольцо", "- второе кольцо"] { assert!(given.contains(part), "{part}: {given}"); }
        assert!(!given.contains("mecode-persistent"), "{given}");
        Ok(())
    }

    #[tokio::test]
    async fn task_on_the_wire_starts_the_mode_of_the_next_chat() -> anyhow::Result<()> {
        let desk = still(|desk| task_draft(desk, 0));
        desk.hub.set_mode(&desk.rooms[1], mode(PAIR))?;
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Кольца готовы");
        until("проверка во втором чате", || room(&desk, 1).pair.is_some() && room(&desk, 1).handed.is_empty()).await;
        assert_eq!(tasks(&desk, 1), 1);
        assert!(desk.hub.room(&desk.rooms[1])?.queued.contains(&AgentId::Claude), "делает тот, кого выбрали в режиме");
        assert_eq!(room(&desk, 1).mode, mode(PAIR), "режим остаётся: следующий ответ соседа начнёт его снова");
        // Пока проверка идёт, новый ответ соседа её не прерывает: задание ждёт своей очереди.
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Кольца переделаны");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!((tasks(&desk, 1), room(&desk, 1).handed.len()), (1, 1));
        step(&desk, 1, AgentId::Claude, "Проверил кольца");
        step(&desk, 1, AgentId::Codex, "Хорошо\n```mecode-review\n{\"findings\":[]}\n```");
        until("вторая проверка", || tasks(&desk, 1) == 2).await;
        // Автопилот берёт задание целью.
        desk.hub.stop(&desk.rooms[1])?;
        desk.hub.set_mode(&desk.rooms[1], mode(r#"{"kind":"autopilot","agent":"codex","minutes":30,"steps":10,"tokens":5000}"#))?;
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Кольца покрашены");
        until("автопилот", || room(&desk, 1).persistent.is_some()).await;
        let run = room(&desk, 1).persistent.unwrap();
        assert_eq!((run.objective.as_str(), run.max_rounds, run.max_minutes, run.max_tokens), (TASK, 10, 30, Some(5000)));
        Ok(())
    }

    #[tokio::test]
    async fn mode_waits_for_all_neighbours_and_survives_a_restart() -> anyhow::Result<()> {
        let mut desk = still(|desk| task_draft(desk, 0));
        desk.rooms.push(desk.hub.create_room("Итог", &desk.dir.to_string_lossy())?.id);
        let node = |id: &str, x: u32, room: usize| json!({"id": id, "kind": "chat", "x": x, "y": 0, "w": 420, "h": 560, "room": desk.rooms[room]});
        desk.hub.save_board("main", serde_json::from_value(json!({
            "revision": 1, "nodes": [node("a", 0, 0), node("b", 500, 1), node("c", 1000, 2)],
            "wires": [{"from": "a", "to": "c", "wait": true, "task": "Сверь кольца"}, {"from": "b", "to": "c", "wait": true, "task": "Сверь камеру"}],
        }))?)?;
        desk.hub.set_mode(&desk.rooms[2], mode(PAIR))?;
        begin(&desk, 0, AgentId::Claude);
        begin(&desk, 1, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Кольца готовы");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(room(&desk, 2).pair.is_none() && room(&desk, 2).handed == ["Сверь кольца"], "второй сосед ещё работает");
        // Mecode закрыли, пока второй сосед отвечал: он ответит заново, а задание не потерялось.
        desk.reopen();
        desk.hub.turns.lock().unwrap().running = 1;
        begin(&desk, 1, AgentId::Claude);
        desk.hub.recover_interrupted();
        assert_eq!(room(&desk, 2).handed.len(), 1);
        end(&desk, 1, AgentId::Claude, "Камера готова");
        until("общая проверка", || room(&desk, 2).pair.is_some()).await;
        let sent = desk.hub.messages(&desk.rooms[2])?;
        assert!(sent.iter().any(|m| m.author == Author::User && m.text == "Сверь кольца\n\nСверь камеру"), "{sent:?}");
        Ok(())
    }

    #[tokio::test]
    async fn refused_mode_explains_itself_and_stops_the_chain() -> anyhow::Result<()> {
        let desk = still(|desk| task_draft(desk, 0));
        desk.hub.set_mode(&desk.rooms[1], mode(r#"{"kind":"pair","doer":"claude","reviewer":"claude","max_rounds":2}"#))?;
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Кольца готовы");
        until("объяснение", || told(&desk, 1, "Задание с провода не отправлено")).await;
        assert!(room(&desk, 1).handed.is_empty() && room(&desk, 1).pair.is_none());
        // Сорвался сосед: задание, которое ждало остальных, снимается вместе с обычными сообщениями.
        desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[1]).unwrap().room.handed.push(TASK.into());
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "");
        assert!(room(&desk, 1).handed.is_empty() && told(&desk, 1, "ход не начался"));
        Ok(())
    }

    #[tokio::test]
    async fn stop_before_the_mode_begins_does_not_pass_the_old_answer_on() -> anyhow::Result<()> {
        let desk = still(|desk| task_draft(desk, 0));
        desk.hub.set_mode(&desk.rooms[0], mode(PAIR))?;
        desk.say(0, AgentId::Claude.into(), "Прежний ответ");
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            let mut turns = desk.hub.turns.lock().unwrap();
            rooms.get_mut(&desk.rooms[0]).unwrap().room.handed.push("Построй кольца".into());
            desk.hub.dispatch_turns(&mut rooms, &mut turns);
            assert!(turns.launching.contains(&desk.rooms[0]), "режим берётся за задание");
        }
        desk.hub.stop(&desk.rooms[0])?;
        until("режим узнал о «Стоп»", || desk.hub.turns.lock().unwrap().launching.is_empty()).await;
        assert!(room(&desk, 0).pair.is_none() && room(&desk, 0).handed.is_empty());
        assert_eq!(tasks(&desk, 1), 0, "после «Стоп» следующий чат не начинает");
        Ok(())
    }

    #[tokio::test]
    async fn neighbours_wait_until_the_team_result_is_in_the_project() -> anyhow::Result<()> {
        let desk = Desk::new();
        desk.hub.save_board("main", task_draft(&desk, 0))?;
        desk.say(0, AgentId::Claude.into(), "Прежний ответ");
        let state = |state| desk.hub.team_state(&desk.rooms[0], "run", state);
        state(TeamState::Working);
        queue_codex(&desk, 1, "@codex посмотри");
        // Пока команда работает, чат свободен для разговора, но сосед ждёт команду.
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Команда занята");
        begin(&desk, 0, AgentId::Claude);
        desk.hub.stop(&desk.rooms[0])?;
        end(&desk, 0, AgentId::Claude, "");
        // О том, что дело за человеком, сообщает телефон.
        let waits = || desk.hub.settled(&desk.rooms[0]).map(|(_, _, team)| team);
        assert_eq!(waits(), None);
        state(TeamState::Asks);
        assert_eq!(waits(), Some(Some(false)));
        state(TeamState::Ready);
        assert_eq!(waits(), Some(Some(true)));
        let view = desk.hub.room(&desk.rooms[1])?;
        assert!(view.queued.contains(&AgentId::Codex) && view.busy.is_empty() && tasks(&desk, 1) == 0, "правки ещё не в проекте: {view:?}");
        assert!(room(&desk, 0).teams[0].ready);
        state(TeamState::Done("Кольца перенесены в проект".into()));
        assert_eq!(tasks(&desk, 1), 1);
        assert!(desk.hub.room(&desk.rooms[1])?.busy.contains(&AgentId::Codex), "сосед начал");
        assert!(desk.links(1, AgentId::Codex).unwrap().text().contains("Кольца перенесены в проект"), "ушёл итог команды, а не прежний ответ");
        wait_idle(&desk, 1).await;
        // Правки вернули и перенесли снова: итог уже отдан.
        state(TeamState::Ready);
        state(TeamState::Done("ещё раз".into()));
        assert_eq!((tasks(&desk, 1), room(&desk, 0).teams.len()), (1, 0));
        // Более поздний ответ агента важнее старого итога.
        desk.say(0, AgentId::Claude.into(), "Новый ответ");
        assert!(desk.links(1, AgentId::Codex).unwrap().text().contains("Новый ответ"));
        Ok(())
    }

    #[tokio::test]
    async fn stopped_team_releases_the_neighbours_without_starting_them() -> anyhow::Result<()> {
        let mut desk = Desk::new();
        desk.hub.save_board("main", task_draft(&desk, 0))?;
        desk.hub.team_state(&desk.rooms[0], "run", TeamState::Working);
        desk.reopen();
        assert_eq!(desk.hub.held_teams(), [(desk.rooms[0].clone(), "run".to_string())], "перезапуск команду не теряет");
        queue_codex(&desk, 1, "@codex посмотри");
        desk.hub.team_state(&desk.rooms[0], "run", TeamState::Cut);
        let view = desk.hub.room(&desk.rooms[1])?;
        assert!(view.queued.is_empty() && view.busy.is_empty() && tasks(&desk, 1) == 0);
        assert!(told(&desk, 1, "ход не начался"));
        // Следующий обычный ответ снова передаёт работу.
        begin(&desk, 0, AgentId::Claude);
        end(&desk, 0, AgentId::Claude, "Кольца готовы");
        assert_eq!(tasks(&desk, 1), 1);
        wait_idle(&desk, 1).await;
        Ok(())
    }

    #[tokio::test]
    async fn wire_starts_a_team_through_the_application() -> anyhow::Result<()> {
        let desk = Desk::new();
        desk.hub.save_board("main", task_draft(&desk, 0))?;
        desk.hub.set_mode(&desk.rooms[1], mode(r#"{"kind":"team","lead":"claude","workers":["codex"],"reviewer":"claude","turns":16}"#))?;
        let answer = || { begin(&desk, 0, AgentId::Claude); end(&desk, 0, AgentId::Claude, "Кольца готовы"); };
        answer();
        until("объяснение", || told(&desk, 1, "только в приложении Mecode")).await;
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let _ = desk.hub.team_starter.set(Box::new(move |room, task| { seen.lock().unwrap().push((room.to_owned(), task.to_owned())); Ok(()) }));
        answer();
        until("команда", || !asked.lock().unwrap().is_empty() && room(&desk, 1).handed.is_empty()).await;
        assert_eq!(*asked.lock().unwrap(), [(desk.rooms[1].clone(), TASK.to_string())]);
        assert!(desk.hub.board_materials(&desk.rooms[1], AgentId::Claude).contains("Кольца готовы"), "команда получает материалы с доски");
        Ok(())
    }
}
