//! «Автопилот» в чате. Порядок блокировок: rooms → turns → preferences.
use super::*;
use crate::persistent::{PersistentRun, PersistentStart, PersistentStatus};

/// Пауза перед повтором после первого и второго сбоя подряд. Третий сбой останавливает работу.
const RETRY: [i64; 2] = if cfg!(test) { [0, 0] } else { [10, 60] };
const MESSAGE: &str = "Получено новое сообщение пользователя";

#[derive(Serialize, Deserialize)]
struct Before { run: String, files: changes::Baseline }

impl Hub {
    pub fn persistent_status(&self, room_id: &str) -> anyhow::Result<Option<PersistentRun>> {
        let rooms = self.rooms.lock().unwrap();
        Ok(rooms.get(room_id).context("комната не найдена")?.room.persistent.clone())
    }

    /// Запуск человеком: запоминаем состояние папки, чтобы в итоге назвать изменённые файлы.
    pub async fn start_autopilot(self: &Arc<Self>, room_id: &str, start: PersistentStart) -> anyhow::Result<PersistentRun> {
        start.validate()?;
        let workspace = self.room(room_id)?.room.workspace;
        let files = tokio::task::spawn_blocking(move || changes::baseline(&workspace)).await?;
        let run = self.start_persistent(room_id, start)?;
        // Файл, а не чат: список бывает длинным, а чат при каждом изменении уходит в окно целиком.
        if let Err(error) = serde_json::to_vec(&Before { run: run.id.clone(), files }).map_err(anyhow::Error::from)
            .and_then(|bytes| Ok(std::fs::write(self.before_file(room_id), bytes)?)) {
            tracing::warn!("состояние папки до автопилота не сохранено: {error}");
        }
        Ok(run)
    }

    fn before_file(&self, room_id: &str) -> PathBuf {
        self.data_dir.join("rooms").join(room_id).join("autopilot.json")
    }

    /// Только явный запрос API или окна запускает работу; текст агента её не включает.
    pub fn start_persistent(self: &Arc<Self>, room_id: &str, start: PersistentStart) -> anyhow::Result<PersistentRun> {
        start.validate()?;
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let prefs = self.preferences();
        anyhow::ensure!(self.agent_enabled(&prefs, start.agent), "агент отключён или не настроен");
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow && !st.room.archived, "режим доступен только в обычном неархивном чате");
        anyhow::ensure!(!st.room.persistent.as_ref().is_some_and(|r| r.active()), "Автопилот уже работает в этом чате");
        anyhow::ensure!(!st.room.pair.as_ref().is_some_and(crate::pair::PairRun::active), "Сначала дождитесь конца проверки");
        anyhow::ensure!(st.running.is_empty() && !turns.waiting.iter().any(|(id, _)| id == room_id), "Дождитесь ответа агентов или остановите их");
        if let Some(reason) = self.cli_block_reason(start.agent, room_id) {
            anyhow::bail!("{} · {reason}", start.agent.display());
        }
        Self::check_files(st, start.agent, &prefs)?;
        let goal = Message { seq: st.next_seq(), author: Author::User, kind: MessageKind::Persistent, text: start.objective.trim().into(),
            ts: Utc::now(), attachments: st.take_uploads(&start.attachments)?, plan: false, read_only: false, to: Vec::new() };
        self.store.append_message(room_id, &goal).context("Не удалось сохранить цель на диск")?;
        st.uploads.retain(|id, _| !start.attachments.contains(id));
        self.maybe_title_room(st, &goal);
        let previous = st.room.persistent.clone();
        let mut run = PersistentRun::new(start);
        run.task_seq = goal.seq;
        self.record_message(st, goal);
        st.room.persistent = Some(run);
        if let Err(error) = self.store.save_room(&st.room) {
            st.room.persistent = previous;
            return Err(error);
        }
        self.drive_persistent(st, &mut turns)?;
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(rooms[room_id].room.persistent.clone().unwrap())
    }

    /// Модели через API файлы проекта видны только с разрешения. Без него режим отчитался бы о работе, которой не было.
    pub(super) fn check_files(st: &RoomState, agent: AgentId, preferences: &Preferences) -> anyhow::Result<()> {
        let Some(profile) = preferences.acp_profiles.get(agent).filter(|p| p.chat_api.is_some() || p.claude_api.is_some()) else { return Ok(()) };
        anyhow::ensure!(st.room.chat_tools.contains(&agent),
            "У {} доступ «Только текст»: файлы проекта ему не видны. Выберите «Разрешать правки» или выше.", profile.name);
        Ok(())
    }

    /// `extend` даёт ещё столько же шагов или времени, если они кончились.
    pub fn change_persistent(self: &Arc<Self>, room_id: &str, resume: bool, extend: bool) -> anyhow::Result<PersistentRun> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let st = rooms.get_mut(room_id).context("Чат не найден")?;
        let mut run = st.room.persistent.clone().context("Нет запуска")?;
        if resume {
            anyhow::ensure!(st.running.is_empty() && !turns.waiting.iter().any(|(id, _)| id == room_id), "Дождитесь завершения хода.");
            run.resume(extend)?;
            st.room.persistent = Some(run);
            self.drive_persistent(st, &mut turns)?;
            self.dispatch_turns(&mut rooms, &mut turns);
        } else {
            anyhow::ensure!(run.active() || run.hold, "Цикл уже остановлен.");
            if run.active() {
                self.pause_persistent(st, &mut turns, PersistentStatus::Paused, "Пауза пользователя");
                if st.running.is_empty() { turns.cut.push(room_id.to_string()); }
                self.dispatch_turns(&mut rooms, &mut turns);
            } else {
                st.room.persistent.as_mut().unwrap().hold = false;
                self.publish_persistent(st);
            }
        }
        Ok(rooms[room_id].room.persistent.clone().unwrap())
    }

    pub fn stop_persistent(self: &Arc<Self>, room_id: &str) -> anyhow::Result<PersistentRun> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let run = st.room.persistent.as_ref().context("непрерывного запуска нет")?;
        let (agent, owned) = (run.agent, run.active() || run.inflight);
        if !self.finish_paused(st) {
            self.pause_persistent(st, &mut turns, PersistentStatus::Stopped, "Остановлено пользователем");
        }
        if owned && let Some(token) = st.running.get(&agent) { token.cancel(); }
        let run = st.room.persistent.clone().unwrap();
        if owned && st.running.is_empty() { turns.cut.push(room_id.to_string()); }
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(run)
    }

    /// «Стоп» на паузе: ждать нечего, сразу показываем итог.
    pub(super) fn finish_paused(self: &Arc<Self>, st: &mut RoomState) -> bool {
        let Some(run) = st.room.persistent.as_mut().filter(|run| run.status == PersistentStatus::Paused && !run.inflight) else { return false };
        run.settle(PersistentStatus::Stopped, "Остановлено пользователем");
        self.report_persistent(st);
        self.publish_persistent(st);
        true
    }

    pub(super) fn publish_persistent(&self, st: &RoomState) {
        if let Err(error) = self.store.save_room(&st.room) {
            tracing::error!("не удалось сохранить автопилот: {error}");
        }
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
    }

    /// Человек написал в чат. Если отвечает тот же агент, после ответа работа продолжится сама.
    pub(super) fn hold_persistent(self: &Arc<Self>, st: &mut RoomState, turns: &mut TurnQueue, targets: &[AgentId]) {
        self.pause_persistent(st, turns, PersistentStatus::Paused, MESSAGE);
        if let Some(run) = st.room.persistent.as_mut()
            && run.status == PersistentStatus::Paused && targets.contains(&run.agent)
            && (run.hold || run.reason.as_deref() == Some(MESSAGE)) {
            run.hold = true;
            self.publish_persistent(st);
        }
    }

    /// Агент прочтёт сообщение посреди шага: прерывать работу незачем.
    pub(super) fn keep_persistent(&self, st: &mut RoomState, agent: AgentId) {
        let Some(run) = st.room.persistent.as_mut().filter(|run| run.hold && run.inflight && run.agent == agent) else { return };
        run.keep_going();
        self.publish_persistent(st);
    }

    /// Удаляем лишь принадлежащий автопилоту ожидающий ход, а не очередь человека.
    pub(super) fn pause_persistent(self: &Arc<Self>, st: &mut RoomState, turns: &mut TurnQueue, status: PersistentStatus, reason: &str) {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.active()) else { return };
        let agent = run.agent;
        let pending = run.pending_seq.is_some();
        run.settle(status, reason);
        let ended = run.over() && !run.inflight;
        if pending {
            turns.waiting.retain(|(id, a)| !(id == &st.room.id && *a == agent));
            st.room.queued.retain(|a| *a != agent);
            self.emit(Event::AgentQueued { room_id: st.room.id.clone(), agent, queued: false });
        }
        // Идущий шаг ещё может дописать файл: тогда итог подождёт его конца.
        if ended { self.report_persistent(st); }
        self.publish_persistent(st);
    }

    fn drive_persistent(self: &Arc<Self>, st: &mut RoomState, turns: &mut TurnQueue) -> anyhow::Result<()> {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.active()) else { return Ok(()) };
        if run.pending_seq.is_some() || run.inflight { return Ok(()) }
        run.retry_at = None;
        let prefs = self.preferences();
        let reason = if !self.agent_enabled(&prefs, run.agent) { Some("Агент отключён") }
            else if st.room.archived || st.room.workflow { Some("Чат недоступен для непрерывной работы") }
            else if !st.running.is_empty() || turns.waiting.iter().any(|(id, _)| id == &st.room.id) { Some("В чате есть другой ожидающий или выполняющийся ход") }
            else { run.limit(Utc::now()) };
        if let Some(reason) = reason {
            self.pause_persistent(st, turns, PersistentStatus::Paused, reason);
            return Ok(());
        }
        let run = st.room.persistent.as_ref().expect("запуск есть");
        let (agent, text) = (run.agent, run.prompt());
        // Файлы, приложенные к цели, агент читает в начале.
        let attachments = if run.rounds > 0 { Vec::new() } else {
            st.messages.iter().rev().find(|m| m.seq == run.task_seq).map(|m| m.attachments.clone()).unwrap_or_default()
        };
        let message = Message { seq: st.next_seq(), author: Author::System, kind: MessageKind::Persistent,
            text, ts: Utc::now(), attachments, plan: false, read_only: false, to: Vec::new() };
        // Ошибка диска не должна запустить ход с несохранённой целью.
        if let Err(error) = self.store.append_message(&st.room.id, &message) {
            self.pause_persistent(st, turns, PersistentStatus::Paused, "Не удалось сохранить раунд на диск");
            return Err(error);
        }
        let seq = message.seq;
        self.record_message(st, message);
        st.room.persistent.as_mut().unwrap().pending_seq = Some(seq);
        if let Err(error) = self.store.save_room(&st.room) {
            self.pause_persistent(st, turns, PersistentStatus::Paused, "Не удалось сохранить состояние запуска");
            return Err(error);
        }
        self.queue_turn(turns, &st.room.id, agent);
        if !st.room.queued.contains(&agent) { st.room.queued.push(agent); }
        self.publish_persistent(st);
        Ok(())
    }

    /// Проверка в момент фактического запуска, а не только постановки в общую очередь.
    pub(super) fn begin_persistent_turn(&self, st: &mut RoomState, agent: AgentId) -> bool {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.active() && r.agent == agent && r.pending_seq.is_some()) else { return true };
        let reason = if st.room.archived || st.room.workflow { Some("Чат недоступен для непрерывной работы") }
            else { run.limit(Utc::now()) };
        if let Some(reason) = reason {
            run.settle(PersistentStatus::Paused, reason);
            self.publish_persistent(st);
            return false;
        }
        run.pending_seq = None;
        run.inflight = true;
        run.rounds += 1;
        self.publish_persistent(st);
        true
    }

    /// true означает собственный ход автопилота: обычная маршрутизация упоминаний не нужна.
    pub(super) fn finish_persistent_turn(self: &Arc<Self>, st: &mut RoomState, turns: &mut TurnQueue, agent: AgentId,
        status: crate::runs::RunStatus, said: &str) -> bool {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.agent == agent && r.inflight) else { return false };
        run.inflight = false;
        // Вопрос человеку — ещё не сделанный шаг.
        if status == crate::runs::RunStatus::Ok && !has_workflow_question(said) { run.note_step(said); }
        if !run.active() {
            if run.over() { self.report_persistent(st); }
            self.publish_persistent(st);
            return true;
        }
        let mut wait = 0;
        if status == crate::runs::RunStatus::Canceled {
            run.settle(PersistentStatus::Paused, "Ход отменён");
        } else if status == crate::runs::RunStatus::Failed && st.room.resume.is_some() {
            // Повтор через секунды снова упёрся бы в лимит: продолжит `after_limit`, когда он обновится.
            run.settle(PersistentStatus::Paused, after_limit::REASON);
        } else if status == crate::runs::RunStatus::Failed {
            run.consecutive_errors += 1;
            wait = RETRY.get(run.consecutive_errors as usize - 1).copied().unwrap_or(0);
        } else {
            run.consecutive_errors = 0;
            if has_workflow_question(said) {
                run.settle(PersistentStatus::Paused, "Агент ждёт вашего ответа");
                run.hold = true;
            } else if let Some((status, reason)) = run.completion(said) {
                if status == PersistentStatus::Done { run.complete_goal(reason); } else { run.settle(status, reason); }
                if run.over() { self.report_persistent(st); }
            } else {
                run.record_answer(said);
            }
        }
        if wait > 0 && let Some(run) = st.room.persistent.as_mut().filter(|run| run.active()) {
            // Сеть и сервер часто приходят в себя сами: три попытки подряд за секунду ничего не дали бы.
            run.retry_at = Some(Utc::now() + chrono::Duration::seconds(wait));
            let (hub, room_id, id) = (Arc::clone(self), st.room.id.clone(), run.id.clone());
            self.publish_persistent(st);
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(wait.unsigned_abs())).await;
                hub.retry_persistent(&room_id, &id);
            });
            return true;
        }
        self.publish_persistent(st);
        if let Err(error) = self.drive_persistent(st, turns) { tracing::error!("не удалось продолжить автопилот: {error}"); }
        true
    }

    fn retry_persistent(self: &Arc<Self>, room_id: &str, id: &str) {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let Some(st) = rooms.get_mut(room_id) else { return };
        if !st.room.persistent.as_ref().is_some_and(|run| run.id == id && run.active() && run.retry_at.is_some()) { return; }
        if let Err(error) = self.drive_persistent(st, &mut turns) { tracing::error!("не удалось повторить шаг: {error}"); }
        if !st.room.persistent.as_ref().is_some_and(PersistentRun::active) { turns.cut.push(room_id.to_string()); }
        self.dispatch_turns(&mut rooms, &mut turns);
    }

    /// Агент ответил человеку. Сбой или «Стоп» вместо ответа оставляют работу на паузе.
    pub(super) fn note_reply(&self, st: &mut RoomState, agent: AgentId, status: crate::runs::RunStatus, said: &str) {
        let Some(run) = st.room.persistent.as_mut().filter(|run| run.hold && run.agent == agent && run.status == PersistentStatus::Paused) else { return };
        if status != crate::runs::RunStatus::Ok { run.hold = false; } else {
            run.replied = !has_workflow_question(said);
            run.note_done(said);
        }
        self.publish_persistent(st);
    }

    /// Все, кого позвал человек, ответили: работа продолжается сама.
    pub(super) fn resume_after_reply(self: &Arc<Self>, st: &mut RoomState, turns: &mut TurnQueue) {
        let busy = !st.running.is_empty() || turns.waiting.iter().any(|(id, _)| id == &st.room.id);
        let Some(run) = st.room.persistent.as_mut().filter(|run| run.hold && run.replied && !busy) else { return };
        // Предел мог кончиться, пока шёл разговор: тогда решает человек.
        if run.resume(false).is_err() { run.hold = false; }
        self.publish_persistent(st);
        if let Err(error) = self.drive_persistent(st, turns) { tracing::error!("не удалось продолжить автопилот: {error}"); }
    }

    /// Итог в чат. Список файлов читает Git, поэтому он приходит чуть позже последнего ответа.
    fn report_persistent(self: &Arc<Self>, st: &mut RoomState) {
        let run = st.room.persistent.clone().expect("запуск есть");
        if run.rounds == 0 { return; }
        let known = changes::reported(st, run.agent, run.task_seq);
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            self.push(st, Author::System, MessageKind::Persistent, run.summary(&known));
            return;
        };
        let (hub, room_id, workspace, saved) = (Arc::clone(self), st.room.id.clone(), st.room.workspace.clone(), self.before_file(&st.room.id));
        runtime.spawn(async move {
            let id = run.id.clone();
            let files = tokio::task::spawn_blocking(move || {
                let before: Before = serde_json::from_slice(&std::fs::read(&saved).ok()?).ok()?;
                let _ = std::fs::remove_file(&saved);
                (before.run == id).then(|| changes::since(&workspace, &before.files)).flatten()
            }).await.ok().flatten().unwrap_or(known);
            let mut rooms = hub.rooms.lock().unwrap();
            let Some(st) = rooms.get_mut(&room_id) else { return };
            hub.push(st, Author::System, MessageKind::Persistent, run.summary(&files));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> anyhow::Result<(Arc<Hub>, String, PathBuf)> {
        let dir = std::env::temp_dir().join(format!("mecode-persistent-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.patch_preferences(serde_json::json!({"max_concurrent_agents":1}))?;
        let room = hub.create_room("Persistent", &dir.to_string_lossy())?;
        // Occupy the global slot: tests never launch a real provider or spend quota.
        hub.turns.lock().unwrap().running = 1;
        Ok((hub, room.id, dir))
    }
    fn start(hub: &Arc<Hub>, id: &str, max_rounds: u32) -> anyhow::Result<PersistentRun> {
        hub.start_persistent(id, PersistentStart { objective: "Run tests".into(), agent: AgentId::Claude, max_rounds, max_minutes: 120, max_tokens:None,queue:vec![],attachments:vec![] })
    }
    fn round(hub: &Arc<Hub>, id: &str, status: crate::runs::RunStatus, said: &str) {
        let mut rooms = hub.rooms.lock().unwrap();
        let mut turns = hub.turns.lock().unwrap();
        let st = rooms.get_mut(id).unwrap();
        turns.waiting.retain(|(room, _)| room != id);
        st.room.queued.clear();
        assert!(hub.begin_persistent_turn(st, AgentId::Claude));
        assert!(hub.finish_persistent_turn(st, &mut turns, AgentId::Claude, status, said));
    }
    #[test] fn persistent_round_limit_and_no_duplicate_queue() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        let initial = start(&hub, &id, 2)?;
        assert_eq!(initial.rounds, 0);
        assert!(start(&hub, &id, 2).is_err());
        {
            let mut rooms = hub.rooms.lock().unwrap(); let mut turns = hub.turns.lock().unwrap();
            hub.drive_persistent(rooms.get_mut(&id).unwrap(), &mut turns)?;
            assert_eq!(turns.waiting.len(), 1);
        }
        round(&hub, &id, crate::runs::RunStatus::Ok, "step one");
        assert_eq!(hub.turns.lock().unwrap().waiting.len(), 1);
        round(&hub, &id, crate::runs::RunStatus::Ok, "step two");
        let run = hub.persistent_status(&id)?.unwrap();
        assert_eq!(run.rounds, 2); assert_eq!(run.status, PersistentStatus::Paused);
        assert!(hub.turns.lock().unwrap().waiting.is_empty());
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }
    #[test] fn persistent_completion_question_and_error_threshold() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        let run = start(&hub, &id, 10)?;
        let text = format!("Verified\n```mecode-persistent\n{{\"run_id\":\"{}\",\"status\":\"done\",\"summary\":\"tests passed\"}}\n```",run.id);
        round(&hub, &id, crate::runs::RunStatus::Ok, &text);
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Done);
        assert!(hub.messages(&id)?.last().unwrap().text.contains("```mecode-pilot"), "итог виден в чате");
        start(&hub, &id, 10)?;
        round(&hub, &id, crate::runs::RunStatus::Ok, "```mecode-question\n{\"question\":\"Which?\",\"options\":[\"A\",\"B\"]}\n```");
        let run = hub.persistent_status(&id)?.unwrap();
        assert!(run.status == PersistentStatus::Paused && run.hold, "вопрос ждёт ответа, а не заканчивает работу");
        assert!(run.steps.is_empty(), "вопрос — ещё не сделанный шаг");
        start(&hub, &id, 10)?;
        for _ in 0..3 { round(&hub, &id, crate::runs::RunStatus::Failed, "provider error"); }
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Paused);
        assert!(hub.turns.lock().unwrap().waiting.is_empty());
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }
    #[test] fn persistent_stop_and_new_message_remove_only_owned_queue() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        start(&hub, &id, 10)?;
        hub.stop(&id)?;
        assert!(hub.turns.lock().unwrap().waiting.is_empty());
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Stopped);
        start(&hub, &id, 10)?;
        hub.send(&id, "@codex new task", SendOptions::default())?;
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Paused);
        let waiting = hub.turns.lock().unwrap().waiting.clone();
        assert_eq!(waiting.len(), 1); assert_eq!(waiting[0].1, AgentId::Codex);
        // Old continuation messages are never included in normal history replay.
        assert!(!handoff_transcript(&hub.messages(&id)?).contains("mecode_persistent_round"));
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }
    #[test] fn persistent_restart_never_resumes_even_with_resume_interrupted() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        hub.patch_preferences(serde_json::json!({"resume_interrupted":true}))?;
        start(&hub, &id, 10)?;
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Paused);
        assert!(hub.room(&id)?.room.queued.is_empty());
        assert!(hub.room(&id)?.room.in_flight.is_empty());
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }
    #[test]
    fn restart_after_stop_does_not_requeue_a_canceling_round() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        hub.patch_preferences(serde_json::json!({"resume_interrupted":true}))?;
        start(&hub, &id, 10)?;
        let token = CancellationToken::new();
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&id).unwrap();
            hub.turns.lock().unwrap().waiting.clear();
            st.room.queued.clear();
            assert!(hub.begin_persistent_turn(st, AgentId::Claude));
            st.running.insert(AgentId::Claude, token.clone());
            st.room.in_flight.push(AgentId::Claude);
        }
        hub.stop_persistent(&id)?;
        assert!(token.is_cancelled());
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.room(&id)?.room;
        assert!(room.in_flight.is_empty());
        assert_eq!(room.persistent.unwrap().status, PersistentStatus::Stopped);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test] fn expiry_is_checked_at_dispatch() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        start(&hub, &id, 10)?;
        {
            let mut rooms = hub.rooms.lock().unwrap(); let st = rooms.get_mut(&id).unwrap();
            st.room.persistent.as_mut().unwrap().started_at -= chrono::Duration::hours(3);
            assert!(!hub.begin_persistent_turn(st, AgentId::Claude));
            assert_eq!(st.room.persistent.as_ref().unwrap().rounds, 0);
        }
        let stopped = hub.stop_persistent(&id)?;
        assert_eq!(stopped.status, PersistentStatus::Stopped, "«Стоп» работает и на паузе");
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }

    /// Человек вмешался: агент отвечает ему, и работа идёт дальше без новой кнопки.
    #[test] fn a_message_is_answered_and_the_work_goes_on() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        start(&hub, &id, 10)?;
        round(&hub, &id, crate::runs::RunStatus::Ok, "step one");
        // Чат общий, но сообщение без адреса получает тот, кто работает.
        hub.set_target(&id, crate::model::Target::All)?;
        hub.send(&id, "use TypeScript", SendOptions::default())?;
        assert_eq!(hub.turns.lock().unwrap().waiting.iter().map(|(_, a)| *a).collect::<Vec<_>>(), [AgentId::Claude]);
        let held = hub.persistent_status(&id)?.unwrap();
        assert!(held.status == PersistentStatus::Paused && held.hold && held.rounds == 1);
        let answer = |said: &str| {
            let mut rooms = hub.rooms.lock().unwrap(); let mut turns = hub.turns.lock().unwrap();
            let st = rooms.get_mut(&id).unwrap();
            turns.waiting.clear(); st.room.queued.clear();
            hub.note_reply(st, AgentId::Claude, crate::runs::RunStatus::Ok, said);
            hub.resume_after_reply(st, &mut turns);
        };
        answer("Done: config is ready.\n```mecode-question\n{\"question\":\"Strict?\",\"options\":[\"A\",\"B\"]}\n```");
        assert!(hub.persistent_status(&id)?.unwrap().hold, "встречный вопрос тоже ждёт ответа");
        // Позвали и второго: ждём обоих.
        hub.turns.lock().unwrap().waiting.push_back((id.clone(), AgentId::Codex));
        {
            let mut rooms = hub.rooms.lock().unwrap(); let mut turns = hub.turns.lock().unwrap();
            let st = rooms.get_mut(&id).unwrap();
            hub.note_reply(st, AgentId::Claude, crate::runs::RunStatus::Ok, "Will do.");
            hub.resume_after_reply(st, &mut turns);
            assert!(st.room.persistent.as_ref().unwrap().hold);
            turns.waiting.clear();
            hub.resume_after_reply(st, &mut turns);
        }
        let run = hub.persistent_status(&id)?.unwrap();
        assert!(run.active() && run.pending_seq.is_some() && !run.hold);
        assert_eq!(run.steps, ["step one", "config is ready."], "в журнал идёт сделанное, а не разговор");
        // Своя пауза человека сама не снимается.
        hub.change_persistent(&id, false, false)?;
        hub.send(&id, "@claude hi", SendOptions::default())?;
        assert!(!hub.persistent_status(&id)?.unwrap().hold);
        answer("Hi.");
        assert!(!hub.persistent_status(&id)?.unwrap().active());
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }

    #[test] fn a_text_only_model_is_not_started() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        let agent = AgentId::AcpProfile(uuid::Uuid::new_v4());
        hub.patch_preferences(serde_json::json!({"acp_profiles":{"entries":{agent.name():{"name":"DeepSeek","alias":"deep","launch":{"bin":"","args":[]},
            "chat_api":{"base_url":"http://127.0.0.1:9/v1","models":["m"],"keyed":false}}}}}))?;
        let go = || hub.start_persistent(&id, serde_json::from_value(serde_json::json!({"objective":"x","agent":agent})).unwrap());
        assert!(go().unwrap_err().to_string().contains("DeepSeek доступ «Только текст»"));
        hub.set_agent_access(&id, agent, AgentSettings { permission: Permission::Edits, ..Default::default() }, true)?;
        assert!(go()?.active());
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }
}
