//! Нативный экспериментальный цикл. Порядок блокировок: rooms → turns → preferences.
use super::*;
use crate::persistent::{PersistentRun, PersistentStart, PersistentStatus};

impl Hub {
    pub fn persistent_status(&self, room_id: &str) -> anyhow::Result<Option<PersistentRun>> {
        let rooms = self.rooms.lock().unwrap();
        Ok(rooms.get(room_id).context("комната не найдена")?.room.persistent.clone())
    }

    /// Только явный запрос API/интерфейса запускает цикл; текст агента его не включает.
    pub fn start_persistent(self: &Arc<Self>, room_id: &str, start: PersistentStart) -> anyhow::Result<PersistentRun> {
        start.validate()?;
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let prefs = self.preferences();
        anyhow::ensure!(prefs.persistent_mode_enabled, "Включите непрерывный режим в экспериментальных функциях");
        anyhow::ensure!(self.agent_enabled(&prefs, start.agent), "агент отключён или не настроен");
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow && !st.room.archived, "режим доступен только в обычном неархивном чате");
        anyhow::ensure!(!st.room.persistent.as_ref().is_some_and(|r| r.active()), "непрерывный запуск уже активен");
        anyhow::ensure!(st.running.is_empty() && !turns.waiting.iter().any(|(id, _)| id == room_id), "Дождитесь завершения текущих и ожидающих ходов");
        let previous = st.room.persistent.clone();
        st.room.persistent = Some(PersistentRun::new(start));
        if let Err(error) = self.store.save_room(&st.room) {
            st.room.persistent = previous;
            return Err(error);
        }
        self.drive_persistent(st, &mut turns)?;
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(rooms[room_id].room.persistent.clone().unwrap())
    }

    pub fn change_persistent(self:&Arc<Self>, room_id:&str, resume:bool) -> anyhow::Result<PersistentRun> {
        let mut rooms=self.rooms.lock().unwrap();
        let mut turns=self.turns.lock().unwrap();
        let st=rooms.get_mut(room_id).context("Чат не найден")?;
        let mut run=st.room.persistent.clone().context("Нет запуска")?;
        if resume {
            anyhow::ensure!(st.running.is_empty()&&!turns.waiting.iter().any(|(id,_)|id==room_id),"Дождитесь завершения хода.");
            run.resume()?;
            st.room.persistent=Some(run);
            self.drive_persistent(st,&mut turns)?;
            self.dispatch_turns(&mut rooms,&mut turns);
        }else{
            anyhow::ensure!(run.active(),"Цикл уже остановлен.");
            self.pause_persistent(st,&mut turns,PersistentStatus::Paused,"Пауза пользователя");
        }
        Ok(rooms[room_id].room.persistent.clone().unwrap())
    }

    pub fn stop_persistent(&self, room_id: &str) -> anyhow::Result<PersistentRun> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(st.room.persistent.is_some(), "непрерывного запуска нет");
        let owned = st.room.persistent.as_ref().is_some_and(|r| r.active() || r.inflight);
        self.pause_persistent(st, &mut turns, PersistentStatus::Stopped, "Остановлено пользователем");
        let run = st.room.persistent.as_ref().unwrap();
        if owned && let Some(token) = st.running.get(&run.agent) { token.cancel(); }
        Ok(run.clone())
    }

    pub(super) fn publish_persistent(&self, st: &RoomState) {
        if let Err(error) = self.store.save_room(&st.room) {
            tracing::error!("не удалось сохранить непрерывный запуск: {error}");
        }
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
    }

    /// Удаляем лишь принадлежащий циклу ожидающий ход, а не очередь человека.
    pub(super) fn pause_persistent(&self, st: &mut RoomState, turns: &mut TurnQueue, status: PersistentStatus, reason: &str) {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.active()) else { return };
        let agent = run.agent;
        let pending = run.pending_seq.is_some();
        run.settle(status, reason);
        if pending {
            turns.waiting.retain(|(id, a)| !(id == &st.room.id && *a == agent));
            st.room.queued.retain(|a| *a != agent);
            self.emit(Event::AgentQueued { room_id: st.room.id.clone(), agent, queued: false });
        }
        self.publish_persistent(st);
    }

    fn drive_persistent(&self, st: &mut RoomState, turns: &mut TurnQueue) -> anyhow::Result<()> {
        let Some(run) = st.room.persistent.as_ref().filter(|r| r.active()) else { return Ok(()) };
        if run.pending_seq.is_some() || run.inflight { return Ok(()) }
        let prefs = self.preferences();
        let reason = if !prefs.persistent_mode_enabled { Some("Экспериментальная функция выключена") }
            else if !self.agent_enabled(&prefs, run.agent) { Some("Агент отключён") }
            else if st.room.archived || st.room.workflow { Some("Чат недоступен для непрерывной работы") }
            else if !st.running.is_empty() || turns.waiting.iter().any(|(id, _)| id == &st.room.id) { Some("В чате есть другой ожидающий или выполняющийся ход") }
            else { run.limit(Utc::now()) };
        if let Some(reason) = reason {
            self.pause_persistent(st, turns, PersistentStatus::Paused, reason);
            return Ok(());
        }
        let agent = run.agent;
        let message = Message { seq: st.next_seq(), author: Author::System, kind: MessageKind::Persistent,
            text: run.prompt(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() };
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
    pub(super) fn begin_persistent_turn(&self, st: &mut RoomState, agent: AgentId, preferences: &Preferences) -> bool {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.active() && r.agent == agent && r.pending_seq.is_some()) else { return true };
        let reason = if !preferences.persistent_mode_enabled { Some("Экспериментальная функция выключена") }
            else if st.room.archived || st.room.workflow { Some("Чат недоступен для непрерывной работы") }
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

    /// true означает собственный ход цикла: обычная маршрутизация упоминаний не нужна.
    pub(super) fn finish_persistent_turn(&self, st: &mut RoomState, turns: &mut TurnQueue, agent: AgentId,
        status: crate::runs::RunStatus, said: &str) -> bool {
        let Some(run) = st.room.persistent.as_mut().filter(|r| r.agent == agent && r.inflight) else { return false };
        run.inflight = false;
        if !run.active() { self.publish_persistent(st); return true; }
        if status == crate::runs::RunStatus::Canceled {
            run.settle(PersistentStatus::Paused, "Ход отменён");
        } else if status == crate::runs::RunStatus::Failed {
            run.consecutive_errors += 1;
        } else {
            run.consecutive_errors = 0;
            if has_workflow_question(said) {
                run.settle(PersistentStatus::Stopped, "Агент запросил решение пользователя");
            } else if let Some((status, reason)) = run.completion(said) {
                if status==PersistentStatus::Done {run.complete_goal(reason);}else{run.settle(status,reason);}
            } else {
                run.record_answer(said);
            }
        }
        self.publish_persistent(st);
        if let Err(error) = self.drive_persistent(st, turns) { tracing::error!("не удалось продолжить цикл: {error}"); }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> anyhow::Result<(Arc<Hub>, String, PathBuf)> {
        let dir = std::env::temp_dir().join(format!("mecode-persistent-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.patch_preferences(serde_json::json!({"persistent_mode_enabled":true,"max_concurrent_agents":1}))?;
        let room = hub.create_room("Persistent", &dir.to_string_lossy())?;
        // Occupy the global slot: tests never launch a real provider or spend quota.
        hub.turns.lock().unwrap().running = 1;
        Ok((hub, room.id, dir))
    }
    fn start(hub: &Arc<Hub>, id: &str, max_rounds: u32) -> anyhow::Result<PersistentRun> {
        hub.start_persistent(id, PersistentStart { objective: "Run tests".into(), agent: AgentId::Claude, max_rounds, max_minutes: 120, max_tokens:None,queue:vec![] })
    }
    fn round(hub: &Arc<Hub>, id: &str, status: crate::runs::RunStatus, said: &str) {
        let mut rooms = hub.rooms.lock().unwrap();
        let mut turns = hub.turns.lock().unwrap();
        let st = rooms.get_mut(id).unwrap();
        turns.waiting.retain(|(room, _)| room != id);
        st.room.queued.clear();
        assert!(hub.begin_persistent_turn(st, AgentId::Claude, &hub.preferences()));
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
        start(&hub, &id, 10)?;
        round(&hub, &id, crate::runs::RunStatus::Ok, "```mecode-question\n{\"question\":\"Which?\",\"options\":[\"A\",\"B\"]}\n```");
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Stopped);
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
            assert!(hub.begin_persistent_turn(st, AgentId::Claude, &hub.preferences()));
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
    #[test] fn persistent_disable_clears_queue_and_expiry_checked_at_dispatch() -> anyhow::Result<()> {
        let (hub, id, dir) = setup()?;
        start(&hub, &id, 10)?;
        hub.patch_preferences(serde_json::json!({"persistent_mode_enabled":false}))?;
        assert!(hub.turns.lock().unwrap().waiting.is_empty());
        assert_eq!(hub.persistent_status(&id)?.unwrap().status, PersistentStatus::Paused);
        assert!(start(&hub, &id, 10).is_err());
        hub.patch_preferences(serde_json::json!({"persistent_mode_enabled":true}))?;
        start(&hub, &id, 10)?;
        {
            let mut rooms = hub.rooms.lock().unwrap(); let st = rooms.get_mut(&id).unwrap();
            st.room.persistent.as_mut().unwrap().started_at -= chrono::Duration::hours(3);
            assert!(!hub.begin_persistent_turn(st, AgentId::Claude, &hub.preferences()));
            assert_eq!(st.room.persistent.as_ref().unwrap().rounds, 0);
        }
        drop(hub); std::fs::remove_dir_all(dir)?; Ok(())
    }
}
