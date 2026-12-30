//! Запуск «Сделать и проверить» в чате. Порядок блокировок: rooms → turns → preferences.
use super::*;
use crate::pair::{Next, PairRun, PairStage, PairStart};
use crate::runs::RunStatus;

impl Hub {
    /// Задача уходит одному агенту, а проверку и исправления Mecode запросит сам.
    pub async fn start_pair(self: &Arc<Self>, room_id: &str, start: PairStart) -> anyhow::Result<PairRun> {
        start.validate()?;
        let workspace = self.room(room_id)?.room.workspace;
        let baseline = tokio::task::spawn_blocking(move || changes::baseline(&workspace)).await?;
        {
            let mut rooms = self.rooms.lock().unwrap();
            let turns = self.turns.lock().unwrap();
            let preferences = self.preferences();
            let st = rooms.get_mut(room_id).context("комната не найдена")?;
            anyhow::ensure!(!st.room.workflow && !st.room.archived, "«Сделать и проверить» работает только в обычном чате");
            anyhow::ensure!(!st.room.pair.as_ref().is_some_and(PairRun::active), "Проверка уже идёт");
            anyhow::ensure!(!st.room.persistent.as_ref().is_some_and(|run| run.active()), "Сначала остановите автопилот");
            anyhow::ensure!(st.running.is_empty() && !turns.waiting.iter().any(|(id, _)| id == room_id), "Дождитесь ответа агентов или остановите их");
            for agent in [start.doer, start.reviewer] {
                anyhow::ensure!(self.agent_enabled(&preferences, agent), "{} отключён или не настроен", agent.display());
                if let Some(reason) = self.cli_block_reason(agent, room_id) {
                    anyhow::bail!("{} · {reason}", agent.display());
                }
            }
            let profile = |agent: AgentId| preferences.acp_profiles.get(agent);
            // У моделей через API в проверке есть только чтение. Другим внешним агентам правки не запретить.
            anyhow::ensure!(matches!(start.reviewer, AgentId::Claude | AgentId::Codex)
                || profile(start.reviewer).is_some_and(|p| p.chat_api.is_some() || p.claude_api.is_some()),
                "Проверять могут Claude, Codex и модели, подключённые через API: этому агенту нельзя запретить правки");
            Self::check_files(st, start.doer, &preferences)?;
            anyhow::ensure!(Self::turn_settings(st, start.doer, &preferences).permission != Permission::Read,
                "У {} доступ «Только чтение»: он не сможет ничего сделать. Выберите «Разрешать правки» или выше.",
                profile(start.doer).map_or(start.doer.display(), |p| p.name.as_str()));
            let run = PairRun::new(&start, st.next_seq());
            self.pair_files.lock().unwrap().insert(run.id.clone(), baseline);
            st.room.pair = Some(run);
        }
        let sent = self.deliver(room_id, &start.task, SendOptions { attachments: start.attachments, ..Default::default() }, Some(start.doer));
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        if let Err(error) = sent {
            st.room.pair = None;
            return Err(error);
        }
        self.publish_pair(st);
        Ok(st.room.pair.clone().expect("запуск только что создан"))
    }

    fn publish_pair(&self, st: &RoomState) {
        if let Err(error) = self.store.save_room(&st.room) {
            tracing::error!("не удалось сохранить проверку: {error}");
        }
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
    }

    /// Пользователь вмешался: остановил агентов или написал сам. Итоговая карточка не нужна.
    pub(super) fn stop_pair(&self, st: &mut RoomState, turns: &mut TurnQueue, reason: &str) {
        let Some(run) = st.room.pair.as_mut().filter(|run| run.active()) else { return };
        let owner = run.pending_seq.and(run.owner());
        self.pair_files.lock().unwrap().remove(&run.id);
        run.stop(reason);
        if let Some(agent) = owner {
            self.drop_waiting(st, turns, agent);
        }
        self.publish_pair(st);
    }

    pub(super) fn begin_pair_turn(&self, st: &mut RoomState, agent: AgentId) {
        if let Some(run) = st.room.pair.as_mut().filter(|run| run.owner() == Some(agent)) {
            run.pending_seq = None;
            run.inflight = true;
            run.hold = false;
        }
    }

    /// true означает ход этой пары: обычная передача по упоминаниям не нужна.
    pub(super) fn finish_pair_turn(self: &Arc<Self>, st: &mut RoomState, turns: &mut TurnQueue, agent: AgentId, status: RunStatus, said: &str) -> bool {
        let files = edited_files(st, agent);
        let preferences = self.preferences();
        let Some(run) = st.room.pair.as_mut().filter(|run| run.inflight && run.owner() == Some(agent)) else { return false };
        run.inflight = false;
        if status == RunStatus::Ok && agent == run.doer && has_workflow_question(said) {
            run.hold = true;
            self.publish_pair(st);
            return true;
        }
        // Лимит обновится, и этот же шаг начнётся заново: проверка не сорвана, а ждёт.
        if status == RunStatus::Failed && st.room.resume.is_some() {
            run.hold = true;
            self.publish_pair(st);
            return true;
        }
        let name = |agent: AgentId| preferences.acp_profiles.get(agent).map_or_else(|| agent.display().to_string(), |profile| profile.name.clone());
        let (doer, reviewer) = (name(run.doer), name(run.reviewer));
        let next = match status {
            RunStatus::Ok if has_workflow_question(said) => {
                run.stop(format!("{} задал вопрос. Ответьте в чате и запустите снова.", name(agent)));
                Next::Finish
            }
            RunStatus::Ok => run.advance(said, &files, &doer, &reviewer),
            RunStatus::Canceled => { run.stop("Остановлено пользователем"); Next::Finish }
            _ => { run.stop(format!("{} не смог закончить. Причина указана в чате.", name(agent))); Next::Finish }
        };
        match next {
            Next::Ask { agent, prompt, read_only } => {
                let message = Message { seq: st.next_seq(), author: Author::System, kind: MessageKind::Pair, text: prompt,
                    ts: Utc::now(), attachments: Vec::new(), plan: false, read_only, to: Vec::new() };
                let seq = message.seq;
                if let Err(error) = self.store.append_message(&st.room.id, &message) {
                    // Ошибка диска не должна запустить ход с несохранённой просьбой.
                    tracing::error!("не удалось сохранить просьбу о проверке: {error}");
                    st.room.pair.as_mut().expect("запуск есть").stop("Не удалось сохранить сообщение на диск");
                    self.publish_pair(st);
                    return true;
                }
                self.record_message(st, message);
                st.room.pair.as_mut().expect("запуск есть").pending_seq = Some(seq);
                self.queue_turn(turns, &st.room.id, agent);
                if !st.room.queued.contains(&agent) { st.room.queued.push(agent); }
            }
            Next::Finish if status != RunStatus::Canceled => self.summarize_pair(st, doer, reviewer),
            Next::Finish => {}
        }
        self.publish_pair(st);
        true
    }

    /// Список файлов читает Git, поэтому итог приходит чуть позже последнего ответа.
    fn summarize_pair(self: &Arc<Self>, st: &RoomState, doer: String, reviewer: String) {
        let run = st.room.pair.clone().expect("запуск есть");
        let (room_id, workspace) = (st.room.id.clone(), st.room.workspace.clone());
        let known = edited_files(st, run.doer);
        let baseline = self.pair_files.lock().unwrap().remove(&run.id).unwrap_or_default();
        let hub = Arc::clone(self);
        tokio::spawn(async move {
            let files = tokio::task::spawn_blocking(move || changes::since(&workspace, &baseline)).await.ok().flatten().unwrap_or(known);
            let mut rooms = hub.rooms.lock().unwrap();
            let Some(st) = rooms.get_mut(&room_id) else { return };
            hub.push(st, Author::System, MessageKind::Pair, run.summary(&files, &doer, &reviewer));
            hub.publish_pair(st);
        });
    }
}

/// Файлы, о правке которых сообщил исполнитель с начала задачи.
pub(super) fn edited_files(st: &RoomState, agent: AgentId) -> Vec<String> {
    let Some(run) = &st.room.pair else { return Vec::new() };
    changes::reported(st, if agent == run.reviewer { run.doer } else { agent }, run.task_seq)
}

/// После перезапуска продолжать нечего: ход агента оборван.
pub(super) fn interrupted(room: &mut Room) -> bool {
    // Вопрос человеку перезапуск не обрывает: агент уже ответил и ничего не делает.
    let Some(run) = room.pair.as_mut().filter(|run| run.active() && !run.hold) else { return false };
    run.stop("Mecode был перезапущен");
    debug_assert_eq!(run.stage, PairStage::Stopped);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вопрос исполнителя ждёт ответа, а не заставляет начинать всё сначала.
    #[tokio::test]
    async fn a_question_holds_the_review_until_the_answer() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-pair-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.patch_preferences(serde_json::json!({"max_concurrent_agents":1}))?;
        let room = hub.create_room("Пара", &dir.to_string_lossy())?.id;
        hub.turns.lock().unwrap().running = 1; // место занято: настоящий агент не запустится
        hub.start_pair(&room, serde_json::from_value(serde_json::json!({"task":"t","doer":"claude","reviewer":"codex"}))?).await?;
        let turn = |agent: AgentId, said: &str| {
            let mut rooms = hub.rooms.lock().unwrap();
            let mut turns = hub.turns.lock().unwrap();
            let st = rooms.get_mut(&room).unwrap();
            assert!(turns.waiting.iter().any(|(_, a)| *a == agent), "очередь: {:?}", turns.waiting);
            turns.waiting.clear();
            st.room.queued.clear();
            hub.begin_pair_turn(st, agent);
            assert!(hub.finish_pair_turn(st, &mut turns, agent, RunStatus::Ok, said));
            st.room.pair.clone().unwrap()
        };
        let run = turn(AgentId::Claude, "```mecode-question\n{\"question\":\"Какой?\",\"options\":[\"A\",\"B\"]}\n```");
        assert!(run.hold && run.stage == PairStage::Working && hub.turns.lock().unwrap().waiting.is_empty());
        hub.send(&room, "A", SendOptions::default())?;
        let run = turn(AgentId::Claude, "Сделал A.");
        assert!(!run.hold && run.stage == PairStage::Reviewing, "после ответа идёт проверка: {run:?}");
        // Новая задача другому агенту вместо ответа заканчивает проверку.
        hub.send(&room, "@claude другое", SendOptions::default())?;
        assert_eq!(hub.room(&room)?.room.pair.unwrap().stage, PairStage::Stopped);
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
