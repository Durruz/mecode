//! Продолжение после исчерпанного лимита. Чат ждёт, пока лимит обновится или найдётся свободный аккаунт, и продолжает сам:
//! обычный чат получает просьбу продолжить, «С проверкой» и «Автопилот» — свой прерванный шаг.
//! Порядок блокировок: rooms → turns → accounts → limits.

use super::*;
use crate::model::Resume;
use crate::pair::{PairRun, PairStage};
use crate::persistent::PersistentStatus;

/// Когда лимит сбросится, провайдер не сказал: пробуем всё реже, в минутах.
const BLIND: [i64; 6] = [5, 15, 30, 60, 60, 60];
/// Часы у нас и у провайдера идут не секунда в секунду.
const MARGIN: i64 = 30;
/// Почему автопилот на паузе. По этой причине видно, что продолжить его может само приложение.
pub(super) const REASON: &str = "Лимит исчерпан";

/// Ошибка провайдера говорит об исчерпанном лимите. Отказ во входе или доступе ожиданием не лечится.
pub(super) fn spent(text: &str) -> bool {
    crate::issue::classify(text, None).is_some_and(|issue| issue.id == crate::issue::Kind::Limit)
}

impl Hub {
    /// Ход оборвал лимит. Запоминаем, когда продолжить: соседи по проводам доски тоже подождут.
    pub(super) fn wait_for_limit(&self, st: &mut RoomState, agent: AgentId) {
        if st.room.workflow || st.room.archived || !self.preferences().continue_after_limit { return; }
        self.plan_resume(st, agent);
    }

    fn plan_resume(&self, st: &mut RoomState, agent: AgentId) {
        let tries = st.limit_tries.get(&agent).copied().unwrap_or(0);
        let now = Utc::now();
        let at = if self.spare_accounts(agent, &st.room.id) && tries == 0 {
            now
        } else if let Some(reset) = self.first_reset(agent, &st.room.id) {
            reset + chrono::Duration::seconds(MARGIN)
        } else {
            let Some(&minutes) = BLIND.get(tries as usize) else {
                st.room.resume = None;
                return;
            };
            now + chrono::Duration::minutes(minutes)
        };
        st.limit_tries.insert(agent, tries.saturating_add(1));
        st.room.resume = Some(Resume { agent, at });
    }

    /// Подключение, которое человек заранее выбрал запасным. Работает, только если его не отключили и общего лимита у них нет.
    pub fn spare_connection(&self, agent: AgentId) -> Option<AgentId> {
        let preferences = self.preferences();
        preferences.acp_profiles.spare(agent).filter(|spare| self.agent_enabled(&preferences, *spare))
    }

    /// Кому чат перейдёт сам, если лимит сервиса занят надолго. Режимы держат своих агентов, их шаг ждёт до конца.
    /// Обратно к тому, от кого только что ушли, чат сам не возвращается.
    pub(super) fn next_connection(&self, st: &RoomState, agent: AgentId) -> Option<AgentId> {
        let room = &st.room;
        let held = room.workflow || room.archived || room.shtab_direct.is_some() || room.cycle_ask.is_some() || room.cycle.as_ref().is_some_and(|run| run.pair.active()) || room.pair.as_ref().is_some_and(PairRun::active)
            || room.persistent.as_ref().is_some_and(|run| run.active() || run.hold);
        self.spare_connection(agent).filter(|spare| !held && room.moved_from != Some(*spare))
    }

    /// То же, что кнопка «Продолжить с …»: получатель меняется целиком, потом уходит просьба продолжить.
    pub(super) fn hand_over(self: &Arc<Self>, room_id: &str, from: AgentId, to: AgentId) {
        let name = |agent: AgentId, profiles: &crate::preferences::AcpProfiles| profiles.get(agent).map_or_else(|| (agent.display().to_owned(), agent.name()), |profile| (profile.name.clone(), profile.alias.clone()));
        let profiles = self.preferences().acp_profiles;
        let ((old, _), (_, alias)) = (name(from, &profiles), name(to, &profiles));
        let moved = self.move_target(room_id, to.into(), Some(from)).and_then(|()| {
            self.send(room_id, &say_format!("@{alias} продолжи задачу: {old} упёрся в лимит.", "@{alias} continue the task: {old} has hit its limit."), SendOptions::default())
        });
        if let Err(error) = moved && let Some(st) = self.rooms.lock().unwrap().get_mut(room_id) {
            self.push(st, Author::System, MessageKind::Chat, format!("Не удалось перейти на запасное подключение: {error}"));
        }
    }

    /// Человек сам попросил продолжить этот чат, когда обновится лимит, или передумал.
    pub fn set_resume(self: &Arc<Self>, room_id: &str, agent: AgentId, wait: bool) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow && !st.room.archived, "Чат недоступен для продолжения");
        if wait {
            anyhow::ensure!(!Self::working(st, &turns), "Агент уже работает");
            st.limit_tries.remove(&agent);
            self.plan_resume(st, agent);
        } else if st.room.resume.take().is_some() {
            self.stop_pair(st, &mut turns, "Остановлено пользователем");
            turns.cut.push(room_id.to_owned());
        }
        self.keep_room(st)?;
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(())
    }

    /// Ждёт ли лимита сам чат, а не «Автопилот» или «С проверкой»: их шаг повторит режим.
    pub(super) fn plain_wait(room: &Room) -> bool {
        room.resume.as_ref().is_some_and(|resume| {
            let pilot = room.persistent.as_ref().is_some_and(|run| run.agent == resume.agent && run.status == PersistentStatus::Paused && run.reason.as_deref() == Some(REASON));
            let review = room.pair.as_ref().is_some_and(|run| run.active() && run.hold && run.owner() == Some(resume.agent));
            !pilot && !review
        })
    }

    /// Провайдер только что отказал: узнаём, у каких аккаунтов лимит есть, пока человек читает ошибку.
    pub(super) fn recheck_accounts(self: &Arc<Self>, agent: AgentId) {
        // Тесты настоящие CLI не запускают.
        if cfg!(test) { return; }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let hub = Arc::clone(self);
        runtime.spawn(async move { hub.refresh_all_accounts(agent, true).await; });
    }

    /// Проверяет, кому пора продолжать. Живёт в общем планировщике ядра, раз в 20 секунд.
    pub async fn resume_after_limits(self: &Arc<Self>) {
        let now = Utc::now();
        let due: Vec<(String, AgentId)> = self.rooms.lock().unwrap().values()
            .filter_map(|st| st.room.resume.as_ref().filter(|resume| resume.at <= now).map(|resume| (st.room.id.clone(), resume.agent))).collect();
        for agent in [AgentId::Claude, AgentId::Codex] {
            if due.iter().any(|(room, waiting)| *waiting == agent && self.spare_accounts(agent, room))
                && let Err(error) = self.auto_account(agent).await {
                tracing::warn!("свободный аккаунт не выбран: {error:#}");
            }
        }
        for (room, agent) in due {
            if let Err(error) = self.continue_room(&room, agent)
                && let Some(st) = self.rooms.lock().unwrap().get_mut(&room) {
                    self.push(st, Author::System, MessageKind::Chat, format!("Не удалось продолжить после обновления лимита: {error}"));
                }
        }
    }

    fn continue_room(self: &Arc<Self>, room_id: &str, agent: AgentId) -> anyhow::Result<()> {
        {
            let mut rooms = self.rooms.lock().unwrap();
            let turns = self.turns.lock().unwrap();
            let Some(st) = rooms.get_mut(room_id).filter(|st| st.room.resume.as_ref().is_some_and(|resume| resume.agent == agent)) else { return Ok(()) };
            if Self::working(st, &turns) { return Ok(()); }
            // Свободного аккаунта не нашлось или окно сдвинулось: ждём дальше, запрос только потратил бы время.
            if let Some(reset) = self.limit_reset(agent, room_id) {
                st.room.resume = Some(Resume { agent, at: self.first_reset(agent, room_id).unwrap_or(reset) + chrono::Duration::seconds(MARGIN) });
                return self.keep_room(st);
            }
        }
        self.proceed(room_id, agent)
    }

    /// Чат берётся за прерванное: режим повторяет свой шаг, обычный чат получает просьбу продолжить.
    pub(super) fn proceed(self: &Arc<Self>, room_id: &str, agent: AgentId) -> anyhow::Result<()> {
        {
            let mut rooms = self.rooms.lock().unwrap();
            let st = rooms.get_mut(room_id).context("комната не найдена")?;
            if st.room.resume.take().is_some() { self.keep_room(st)?; }
        }
        let room = self.room(room_id)?.room;
        if room.persistent.as_ref().is_some_and(|run| run.agent == agent && run.status == PersistentStatus::Paused && run.reason.as_deref() == Some(REASON)) {
            return self.change_persistent(room_id, true, false).map(drop);
        }
        if room.pair.as_ref().is_some_and(|run| run.active() && run.hold && run.owner() == Some(agent) && run.stage != PairStage::Working) {
            return self.repeat_pair_step(room_id, agent);
        }
        if room.cycle_ask.as_ref().is_some_and(|ask| ask.agent == agent) { return self.repeat_cycle_step(room_id); }
        self.deliver(room_id, say("Продолжай с того места, на котором остановился.", "Continue from where you stopped."), SendOptions::default(), Some(agent)).map(drop)
    }

    /// Проверка и исправления начинаются заново с той же просьбой: она лежит в чате.
    fn repeat_pair_step(self: &Arc<Self>, room_id: &str, agent: AgentId) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let asked = st.messages.iter().rev().find(|m| m.kind == MessageKind::Pair && m.author == Author::System && m.text.starts_with("<mecode_"))
            .map(|m| m.seq).context("просьба о проверке не найдена")?;
        let run: &mut PairRun = st.room.pair.as_mut().context("проверка уже закончилась")?;
        (run.hold, run.pending_seq) = (false, Some(asked));
        if st.room.cursors.get(&agent).is_some_and(|read| *read >= asked) { st.room.cursors.insert(agent, asked - 1); }
        self.queue_turn(&mut turns, room_id, agent);
        if !st.room.queued.contains(&agent) { st.room.queued.push(agent); }
        self.keep_room(st)?;
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::canvas::tests::{Desk, begin, task_draft, tasks, wait_draft, queue_codex};
    use crate::hub::turns::TurnOutcome;
    use crate::model::{Limits, Target};
    use serde_json::json;

    const HIT: &str = "You've hit your 5-hour limit · resets 9:10pm (Europe/Moscow)";

    /// Доска, где настоящий агент не запустится: место занято, ходы видны в очереди.
    fn desk(on: bool) -> Desk {
        let desk = Desk::new();
        desk.hub.patch_preferences(json!({"max_concurrent_agents": 1, "continue_after_limit": on})).unwrap();
        desk.hub.turns.lock().unwrap().running = 1;
        desk
    }

    fn fail(desk: &Desk, room: usize, agent: AgentId, error: &str) {
        begin(desk, room, agent);
        desk.hub.finish(&desk.rooms[room], agent, TurnOutcome {
            said: String::new(), failure: Some(error.into()), provider_error: Some(error.into()), first_text_ms: None, cancelled: false, context_changed: false,
        });
    }

    fn windows(desk: &Desk, agent: AgentId, minutes: i64) {
        let resets = (Utc::now() + chrono::Duration::minutes(minutes)).timestamp();
        let limits: Limits = serde_json::from_value(json!({"windows": [{"id": "5h", "used_percent": 100.0, "resets_at": resets}], "updated_at": Utc::now()})).unwrap();
        desk.hub.set_limits(agent, limits);
    }

    fn resume(desk: &Desk, room: usize) -> Option<Resume> { desk.hub.room(&desk.rooms[room]).unwrap().room.resume }

    /// Лимит обновился: сбросилось окно, и подошёл срок.
    fn reset(desk: &Desk, room: usize, agent: AgentId) {
        windows(desk, agent, -1);
        desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[room]).unwrap().room.resume.as_mut().unwrap().at = Utc::now();
    }

    /// Что ушло в чат и кто встал в очередь: сообщение человека отменяет ожидание лимита.
    fn ask(desk: &Desk, room: usize, text: &str) -> Vec<AgentId> {
        desk.hub.turns.lock().unwrap().cancel_waiting(&desk.rooms[room]);
        desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[room]).unwrap().room.queued.clear();
        desk.hub.send(&desk.rooms[room], text, SendOptions::default()).unwrap();
        desk.hub.room(&desk.rooms[room]).unwrap().queued
    }

    #[test]
    fn only_a_spent_limit_is_worth_waiting_for() {
        for yes in [HIT, "HTTP 429 Too Many Requests", "You have reached your usage limit", "insufficient_quota", "rate_limit_error", "Лимит исчерпан"] {
            assert!(spent(yes), "{yes}");
        }
        for no in ["401 Unauthorized: limit", "403 quota project", "HTTP 14290", "сеть недоступна", "Prompt is too long: context limit", "hit your target. No limit"] {
            assert!(!spent(no), "{no}");
        }
    }

    #[tokio::test]
    async fn chat_continues_by_itself_when_the_limit_resets() -> anyhow::Result<()> {
        let mut desk = desk(true);
        windows(&desk, AgentId::Claude, 40);
        fail(&desk, 0, AgentId::Claude, HIT);
        let wait = (resume(&desk, 0).unwrap().at - Utc::now()).num_minutes();
        assert!((39..=41).contains(&wait), "ждёт сброса окна: {wait}");
        desk.hub.resume_after_limits().await;
        assert!(desk.hub.room(&desk.rooms[0])?.queued.is_empty(), "раньше срока не начинает");
        desk.reopen();
        desk.hub.turns.lock().unwrap().running = 1;
        assert!(resume(&desk, 0).is_some(), "перезапуск ожидание не теряет");
        reset(&desk, 0, AgentId::Claude);
        desk.hub.resume_after_limits().await;
        assert_eq!(resume(&desk, 0), None);
        assert!(desk.hub.room(&desk.rooms[0])?.queued.contains(&AgentId::Claude));
        assert!(desk.hub.messages(&desk.rooms[0])?.iter().any(|m| m.author == Author::User && m.text.starts_with("Продолжай с того места")));
        Ok(())
    }

    #[tokio::test]
    async fn waiting_is_off_by_default_and_any_step_of_the_person_cancels_it() -> anyhow::Result<()> {
        let off = desk(false);
        fail(&off, 0, AgentId::Claude, HIT);
        assert_eq!(resume(&off, 0), None);
        off.hub.set_resume(&off.rooms[0], AgentId::Claude, true)?;
        assert!(resume(&off, 0).is_some(), "человек попросил сам");
        off.hub.set_resume(&off.rooms[0], AgentId::Claude, false)?;
        assert_eq!(resume(&off, 0), None);
        let on = desk(true);
        for step in ["message", "stop"] {
            fail(&on, 0, AgentId::Claude, HIT);
            assert!(resume(&on, 0).is_some());
            if step == "message" { on.hub.send(&on.rooms[0], "@codex сделай ты", SendOptions::default())?; } else { on.hub.stop(&on.rooms[0])?; }
            assert_eq!(resume(&on, 0), None, "{step}");
            on.hub.turns.lock().unwrap().cancel_waiting(&on.rooms[0]);
        }
        fail(&on, 0, AgentId::Claude, "сеть недоступна");
        assert_eq!(resume(&on, 0), None, "другой сбой ожиданием не лечится");
        Ok(())
    }

    #[tokio::test]
    async fn a_chat_handed_over_stays_with_the_new_agent() -> anyhow::Result<()> {
        for before in [Target::Claude, Target::All] {
            let mut desk = desk(true);
            desk.hub.set_target(&desk.rooms[0], before)?;
            windows(&desk, AgentId::Claude, 40);
            fail(&desk, 0, AgentId::Claude, HIT);
            assert!(resume(&desk, 0).is_some());
            desk.hub.move_target(&desk.rooms[0], Target::Codex, Some(AgentId::Claude))?;
            assert_eq!(resume(&desk, 0), None, "Claude сам уже не продолжит: иначе ответили бы оба");
            let ask = |desk: &Desk, text: &str| {
                desk.hub.turns.lock().unwrap().cancel_waiting(&desk.rooms[0]);
                desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[0]).unwrap().room.queued.clear();
                desk.hub.send(&desk.rooms[0], text, SendOptions::default()).unwrap();
                desk.hub.room(&desk.rooms[0]).unwrap().queued
            };
            assert_eq!(ask(&desk, "@codex продолжи задачу: Claude упёрся в лимит."), [AgentId::Codex]);
            assert_eq!(ask(&desk, "кодекс продолжай"), [AgentId::Codex], "следующее сообщение без @ тоже для Codex");
            desk.hub.turns.lock().unwrap().cancel_waiting(&desk.rooms[0]);
            desk.reopen();
            desk.hub.turns.lock().unwrap().running = 1;
            assert_eq!(ask(&desk, "и ещё раз"), [AgentId::Codex], "и после перезапуска");
            let room = desk.hub.room(&desk.rooms[0])?.room;
            assert_eq!((room.default_target, room.moved_from), (Target::Codex, Some(AgentId::Claude)), "лимит обновится: окно предложит вернуть, само не вернёт");
            desk.hub.set_target(&desk.rooms[0], Target::Claude)?;
            assert_eq!(desk.hub.room(&desk.rooms[0])?.room.moved_from, None);
        }
        Ok(())
    }

    /// «С проверкой», оборванная лимитом, остаётся у нового агента: прежний не отвечает и сам не продолжает.
    #[tokio::test]
    async fn a_review_cut_by_the_limit_stays_with_the_new_agent() -> anyhow::Result<()> {
        let desk = desk(true);
        desk.hub.set_target(&desk.rooms[0], Target::Claude)?;
        desk.hub.start_pair(&desk.rooms[0], serde_json::from_value(json!({"task": "Построй кольца", "doer": "claude", "reviewer": "codex"}))?).await?;
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            let mut turns = desk.hub.turns.lock().unwrap();
            turns.cancel_waiting(&desk.rooms[0]);
            let st = rooms.get_mut(&desk.rooms[0]).unwrap();
            st.room.queued.clear();
            desk.hub.begin_pair_turn(st, AgentId::Claude);
        }
        fail(&desk, 0, AgentId::Claude, HIT);
        let pair = || desk.hub.room(&desk.rooms[0]).unwrap().room.pair.clone().unwrap();
        assert!(pair().active() && pair().hold && resume(&desk, 0).is_some(), "проверка не сорвана, а ждёт лимита");
        desk.hub.move_target(&desk.rooms[0], Target::Codex, Some(AgentId::Claude))?;
        assert_eq!(ask(&desk, 0, "@codex продолжи"), [AgentId::Codex]);
        assert_eq!(resume(&desk, 0), None, "ожидание лимита отменено");
        assert!(!desk.hub.room(&desk.rooms[0])?.room.pair.as_ref().is_some_and(PairRun::active), "проверка больше не идёт");
        assert_eq!(ask(&desk, 0, "кодекс продолжай"), [AgentId::Codex], "сообщение без адреса получает только Codex");
        Ok(())
    }

    /// «Автопилот», оборванный лимитом, остаётся у нового агента.
    #[tokio::test]
    async fn an_autopilot_cut_by_the_limit_stays_with_the_new_agent() -> anyhow::Result<()> {
        let desk = desk(true);
        desk.hub.set_target(&desk.rooms[0], Target::Claude)?;
        desk.hub.start_persistent(&desk.rooms[0], serde_json::from_value(json!({"objective": "Построй кольца", "agent": "claude"}))?)?;
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            let mut turns = desk.hub.turns.lock().unwrap();
            turns.cancel_waiting(&desk.rooms[0]);
            let st = rooms.get_mut(&desk.rooms[0]).unwrap();
            st.room.queued.clear();
            assert!(desk.hub.begin_persistent_turn(st, AgentId::Claude));
        }
        fail(&desk, 0, AgentId::Claude, HIT);
        let run = || desk.hub.persistent_status(&desk.rooms[0]).unwrap().unwrap();
        assert_eq!((run().status, run().reason.as_deref()), (PersistentStatus::Paused, Some(REASON)), "автопилот ждёт лимита");
        assert!(resume(&desk, 0).is_some());
        desk.hub.move_target(&desk.rooms[0], Target::Codex, Some(AgentId::Claude))?;
        assert_eq!(ask(&desk, 0, "@codex продолжи"), [AgentId::Codex]);
        assert_eq!(resume(&desk, 0), None, "ожидание лимита отменено");
        assert!(!run().active(), "автопилот больше не работает");
        assert_eq!(ask(&desk, 0, "кодекс продолжай"), [AgentId::Codex], "сообщение без адреса получает только Codex");
        Ok(())
    }

    #[tokio::test]
    async fn a_busy_connection_gives_the_chat_to_the_spare_one() -> anyhow::Result<()> {
        let desk = desk(true);
        let id = |n: u128| AgentId::AcpProfile(uuid::Uuid::from_u128(n));
        let save = |n: u128, alias: &str, pace: serde_json::Value| desk.hub.patch_preferences(json!({"acp_profiles": {"entries": {id(n).name(): {
            "name": alias, "alias": alias, "launch": {"bin": "", "args": []}, "chat_api": {"base_url": "https://example.org/v1", "models": ["m"], "keyed": false}, "pace": pace}}}})).unwrap();
        save(1, "one", json!({"requests": 60, "spare": id(2)}));
        save(2, "two", json!({"requests": 60, "spare": id(1)}));
        let state = || { let view = desk.hub.room(&desk.rooms[0]).unwrap(); (view.room.default_target.agent(), view.room.moved_from, view.queued, view.room.resume.is_some()) };
        desk.hub.set_target(&desk.rooms[0], id(1).into())?;
        fail(&desk, 0, id(1), "HTTP 429. Лимит подключения занят дольше минуты");
        assert_eq!(state(), (Some(id(2)), Some(id(1)), vec![id(2)], false), "чат перешёл сам, прежнее подключение больше не отвечает");
        assert!(desk.hub.messages(&desk.rooms[0])?.last().unwrap().text.starts_with("@two продолжи задачу: one"));
        // Запасное тоже занято: по кругу чат не прыгает, дальше обычное ожидание.
        desk.hub.turns.lock().unwrap().cancel_waiting(&desk.rooms[0]);
        fail(&desk, 0, id(2), "HTTP 429");
        assert_eq!((state().0, state().3), (Some(id(2)), true));
        // Идущий режим держит своего агента, а с общим счётчиком запасное ждало бы так же.
        desk.hub.set_target(&desk.rooms[1], id(1).into())?;
        let next = |desk: &Desk| { let rooms = desk.hub.rooms.lock().unwrap(); desk.hub.next_connection(&rooms[&desk.rooms[1]], id(1)) };
        assert_eq!(next(&desk), Some(id(2)));
        desk.hub.set_agent(&desk.rooms[1], id(1), crate::AgentSettings { permission: Permission::Edits, ..Default::default() })?;
        desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[1]).unwrap().room.chat_tools.push(id(1));
        desk.hub.start_persistent(&desk.rooms[1], serde_json::from_value(json!({"objective": "Построй кольца", "agent": id(1).name()}))?)?;
        assert_eq!(next(&desk), None);
        desk.hub.stop(&desk.rooms[1])?;
        save(2, "two", json!({"group": id(1).name()}));
        assert_eq!(next(&desk), None);
        Ok(())
    }

    #[tokio::test]
    async fn unknown_reset_is_tried_less_and_less_often() {
        let desk = desk(true);
        let mut waits = Vec::new();
        for _ in 0..=BLIND.len() {
            fail(&desk, 0, AgentId::Claude, HIT);
            let Some(resume) = resume(&desk, 0) else { break };
            waits.push((resume.at - Utc::now()).num_minutes() + 1);
            desk.hub.rooms.lock().unwrap().get_mut(&desk.rooms[0]).unwrap().room.resume = None;
        }
        assert_eq!(waits, BLIND, "и в какой-то момент перестаёт");
    }

    #[tokio::test]
    async fn neighbours_on_the_board_wait_for_the_limit_too() -> anyhow::Result<()> {
        let desk = desk(true);
        desk.hub.save_board("main", task_draft(&desk, 0))?;
        fail(&desk, 0, AgentId::Claude, HIT);
        reset(&desk, 0, AgentId::Claude);
        desk.hub.resume_after_limits().await;
        assert_eq!(tasks(&desk, 1), 0);
        desk.hub.turns.lock().unwrap().cancel_waiting(&desk.rooms[0]);
        begin(&desk, 0, AgentId::Claude);
        crate::hub::canvas::tests::end(&desk, 0, AgentId::Claude, "Кольца готовы");
        assert_eq!(tasks(&desk, 1), 1, "ответ после паузы ведёт цепочку дальше");
        // Сообщение, которое ждало соседа, остаётся в очереди, а после отказа ждать снимается.
        desk.hub.save_board("main", wait_draft(&desk, 1, true))?;
        fail(&desk, 0, AgentId::Claude, HIT);
        queue_codex(&desk, 1, "@codex посмотри");
        let waits = |desk: &Desk| desk.hub.turns.lock().unwrap().waiting.iter().any(|(id, _)| id == &desk.rooms[1]);
        assert!(waits(&desk));
        desk.hub.set_resume(&desk.rooms[0], AgentId::Claude, false)?;
        assert!(!waits(&desk));
        Ok(())
    }

    #[tokio::test]
    async fn modes_repeat_the_step_the_limit_has_cut() -> anyhow::Result<()> {
        let desk = desk(true);
        let step = |agent: AgentId, said: Result<&str, &str>| {
            {
                let mut rooms = desk.hub.rooms.lock().unwrap();
                let mut turns = desk.hub.turns.lock().unwrap();
                turns.cancel_waiting(&desk.rooms[0]);
                let st = rooms.get_mut(&desk.rooms[0]).unwrap();
                st.room.queued.clear();
                desk.hub.begin_pair_turn(st, agent);
                assert!(desk.hub.begin_persistent_turn(st, agent));
            }
            match said {
                Ok(said) => { begin(&desk, 0, agent); crate::hub::canvas::tests::end(&desk, 0, agent, said); }
                Err(error) => fail(&desk, 0, agent, error),
            }
        };
        desk.hub.start_pair(&desk.rooms[0], serde_json::from_value(json!({"task": "Построй кольца", "doer": "claude", "reviewer": "codex"}))?).await?;
        step(AgentId::Claude, Ok("Собрал кольца"));
        step(AgentId::Codex, Err(HIT));
        let pair = || desk.hub.room(&desk.rooms[0]).unwrap().room.pair.unwrap();
        assert!(pair().active() && pair().hold && resume(&desk, 0).is_some(), "проверка не сорвана, а ждёт");
        reset(&desk, 0, AgentId::Codex);
        desk.hub.resume_after_limits().await;
        assert!(!pair().hold && pair().pending_seq.is_some() && desk.hub.room(&desk.rooms[0])?.queued.contains(&AgentId::Codex));
        step(AgentId::Codex, Ok("Хорошо\n```mecode-review\n{\"findings\":[]}\n```"));
        assert_eq!(pair().stage, PairStage::Done, "проверка дошла до конца");

        desk.hub.start_persistent(&desk.rooms[0], serde_json::from_value(json!({"objective": "Построй кольца", "agent": "claude"}))?)?;
        step(AgentId::Claude, Err(HIT));
        let run = || desk.hub.persistent_status(&desk.rooms[0]).unwrap().unwrap();
        assert_eq!((run().status, run().reason.as_deref()), (PersistentStatus::Paused, Some(REASON)), "три попытки подряд ничего бы не дали");
        reset(&desk, 0, AgentId::Claude);
        desk.hub.resume_after_limits().await;
        assert!(run().active() && run().pending_seq.is_some());
        Ok(())
    }

    /// Человек сам просит прежнего агента продолжить: чат уже у другого, но просьба уходит тому, кого звали.
    #[tokio::test]
    async fn the_person_can_continue_with_the_previous_agent() -> anyhow::Result<()> {
        let desk = desk(true);
        windows(&desk, AgentId::Claude, 40);
        fail(&desk, 0, AgentId::Claude, HIT);
        desk.hub.move_target(&desk.rooms[0], Target::Codex, Some(AgentId::Claude))?;
        windows(&desk, AgentId::Claude, -1);
        desk.hub.proceed(&desk.rooms[0], AgentId::Claude)?;
        let view = desk.hub.room(&desk.rooms[0])?;
        assert!(view.queued.contains(&AgentId::Claude), "просьба человека ушла");
        assert_eq!(view.room.default_target, Target::Codex, "получатель прежний");
        Ok(())
    }
}
