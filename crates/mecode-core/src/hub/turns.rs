use super::*;
use crate::agents::door::Passed;

// Snapshot the provider at dispatch, not at completion after a possible rename.
#[derive(Default)]
pub(super) struct TurnProvider {
    codex_receipt: Option<codex_prompt::Receipt>,
    /// Символов запроса без экономии и в отправленном виде, если их не считает `codex_receipt`.
    prompt_counts: Option<[u64; 2]>,
    sections: Option<[usize; 6]>,
    prompt_state: Option<crate::model::AgentPromptState>,
    api: Option<agents::claude_api::ClaudeApi>,
    chat: Option<agents::chat_api::ChatApi>,
    chat_tools: Option<agents::chat_api::ChatApi>,
    project_files: bool,
    /// Режим Anthropic-профиля: текст, файловые инструменты проекта или полный доступ.
    claude_mode: ClaudeMode,
    name: String,
    /// Claude Code остаётся открытым между сообщениями.
    keep_open: bool,
    /// Сообщения, которые Claude читает посреди хода.
    inbox: Option<agents::door::Inbox>,
    /// Модель ещё не выбрана: что оценить перед запуском.
    wish: Option<auto_pick::Wish>,
    /// Сколько запросов в минуту пропускает сервис.
    gate: crate::pace::Gate,
    /// Настройка модели из карточки подключения.
    tuning: agents::tuning::Tuning,
}

impl TurnProvider {
    /// Обычный CLI без профиля API.
    pub(super) fn cli(agent: AgentId, keep_open: bool) -> Self {
        Self { name: agent.display().to_string(), keep_open, ..Default::default() }
    }
}

/// Что доступно Anthropic-профилю в этом ходе.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ClaudeMode {
    #[default]
    /// «Только текст»: один запрос без инструментов.
    Text,
    /// «Только чтение» / «Разрешать правки» / «Автопроверка»: файловые
    /// инструменты проекта без оболочки и MCP.
    Files,
    /// «Полный доступ»: CLI Claude Code или прямой цикл с оболочкой.
    Full,
}

pub(super) struct PromptMetrics {
    pub(super) prompt_tokens: u64,
    pub(super) prompt_chars: Option<[u64; 2]>,
}

impl Hub {
    /// Сообщение пользователя в чат.
    pub fn send(self: &Arc<Self>, room_id: &str, text: &str, opts: SendOptions) -> anyhow::Result<Message> {
        self.deliver_desk(room_id, text, opts, None, desk_turns::Source::User)
    }

    /// Сообщение одному агенту: имена через «@» в тексте адресата не меняют.
    pub fn send_to(self: &Arc<Self>, room_id: &str, text: &str, agent: AgentId) -> anyhow::Result<Message> {
        self.deliver(room_id, text, SendOptions::default(), Some(agent))
    }

    /// `only` — единственный адресат, что бы ни было написано в тексте.
    pub(super) fn deliver(self: &Arc<Self>, room_id: &str, text: &str, opts: SendOptions, only: Option<AgentId>) -> anyhow::Result<Message> {
        self.deliver_desk(room_id, text, opts, only, desk_turns::Source::Other)
    }

    pub(super) fn deliver_desk(self: &Arc<Self>, room_id: &str, text: &str, opts: SendOptions, only: Option<AgentId>, source: desk_turns::Source<'_>) -> anyhow::Result<Message> {
        let text = text.trim();
        if text.is_empty() && opts.attachments.is_empty() {
            bail!("пустое сообщение");
        }
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария сообщения отправляет сам запуск");
        if let Some(peer) = st.room.shtab_direct {
            anyhow::ensure!(only.is_none_or(|agent| agent == peer),
                "{}", crate::words::say("В личном чате нельзя сменить собеседника.", "You can't change the recipient in a direct chat."));
        }
        let only = only.or(st.room.shtab_direct);
        if let Some(agent @ AgentId::AcpProfile(_)) = st.room.default_target.agent() {
            anyhow::ensure!(self.preferences.lock().unwrap().acp_profiles.get(agent).is_some(),
                "Подключение удалено. Выберите получателя сообщения.");
        }
        let preferences = self.preferences();
        // «Отправить сразу» во время проверки получает тот, чей сейчас ход. Ему же достаётся ответ на его вопрос.
        let in_pair = st.room.pair.as_ref().filter(|run| run.hold || (opts.steer && run.inflight)).and_then(crate::pair::PairRun::owner)
            // Пока агент идёт к цели, сообщения без адреса тоже для него, даже если чат общий.
            .or(st.room.persistent.as_ref().filter(|run| run.active() || run.hold).map(|run| run.agent))
            .filter(|owner| only.is_none() && router::mentions(text, &preferences.acp_profiles).iter().all(|named| named == owner));
        let mut targets = only.or(in_pair).map_or_else(|| router::user_targets(text, st.room.default_target, &preferences.acp_profiles), |agent| vec![agent]);
        targets.retain(|&agent| self.agent_enabled(&preferences, agent));
        if only.is_none() { self.detour_auto(st, &preferences, &mut targets, text); }
        for &agent in &targets {
            if let Some(reason)=self.cli_block_reason(agent,&st.room.id) {
                anyhow::bail!("{} · {reason}",agent.display());
            }
        }
        for (agent, pick) in &mut st.room.auto {
            pick.offer = only.is_none() && targets.contains(agent) && pick.next.is_some() && crate::auto_model::unhappy(text);
        }
        let binding = self.desk_binding(st, source, &targets)?;
        // Пока в очереди есть поручение, нужен адресат и у следующей обычной
        // реплики: она получит отдельный ход только у того, кому её отправили.
        let routed = binding.is_some() || (!st.room.queued.is_empty() && self.desk_queued(room_id, None));
        let attachments = st.take_uploads(&opts.attachments)?;
        let msg = Message {
            seq: st.next_seq(),
            author: Author::User,
            kind: MessageKind::Chat,
            text: text.to_string(),
            ts: Utc::now(),
            attachments,
            plan: opts.plan,
            read_only: opts.read_only,
            to: if routed || opts.plan || opts.read_only { targets.clone() } else { Vec::new() },
        };
        self.store
            .append_message(&st.room.id, &msg)
            .context("Не удалось сохранить сообщение. Проверьте доступ к папке чата и свободное место на диске.")?;
        for id in &opts.attachments {
            st.uploads.remove(id);
        }
        self.maybe_title_room(st, &msg);
        self.record_message(st, msg.clone());
        // Записываем номер до запуска. Даже мгновенный ответ попадёт к своему заказчику.
        if let Some(binding) = binding {
            self.attach_desk_turn(room_id, &targets, msg.seq, binding)?;
        }
        st.hops = 0;
        // Работа пошла дальше: ждать обновления лимита больше незачем.
        st.room.resume = None;
        let mut turns = self.turns.lock().unwrap();
        if Self::idle(st, &turns) { turns.halted.remove(room_id); }
        self.hold_persistent(st, &mut turns, &targets);
        if only.or(in_pair).is_none() && st.room.pair.as_ref().is_some_and(crate::pair::PairRun::active) {
            self.stop_pair(st, &mut turns, "Получено новое сообщение пользователя");
        }
        if targets.is_empty() {
            // Сообщение уже в истории; ход никто не получит, пока агента не включат.
            self.push(st, Author::System, MessageKind::Chat, "Адресованный агент отключён в настройках. Включите его или выберите другого.".into());
        }
        if opts.steer {
            targets.retain(|&agent| {
                // Вместе с уточнением в текущий ход ушло бы и непрочитанное поручение.
                if self.desk_queued(room_id, Some(agent)) { return true; }
                let passed = self.pass_to_running(st, agent, &preferences);
                if passed != Passed::Taken {
                    self.stop_pair(st, &mut turns, "Получено новое сообщение пользователя");
                }
                self.drop_waiting(st, &mut turns, agent);
                if passed == Passed::Taken { self.keep_persistent(st, agent); }
                // Кому сообщение уже передано, тому новый ход не нужен.
                passed != Passed::Taken
            });
        }
        for agent in targets {
            self.queue_turn(&mut turns, room_id, agent);
            if !st.room.queued.contains(&agent) {
                st.room.queued.push(agent);
            }
        }
        let _ = self.store.save_room(&st.room);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(msg)
    }

    /// Передаёт непрочитанные сообщения в идущий ход. Если это невозможно, останавливает его.
    fn pass_to_running(&self, st: &mut RoomState, agent: AgentId, preferences: &Preferences) -> Passed {
        let Some(token) = st.running.get(&agent).cloned() else { return Passed::Answered };
        let passed = if token.is_cancelled() { Passed::Closed } else { self.pass_through_door(st, agent, preferences) };
        if passed == Passed::Closed { token.cancel(); }
        passed
    }

    fn pass_through_door(&self, st: &mut RoomState, agent: AgentId, preferences: &Preferences) -> Passed {
        let settings = Self::turn_settings(st, agent, preferences);
        let (_, mut fresh) = codex_prompt::fresh_messages(st, agent);
        let already_passed = st.open.get(&agent).map_or(0, |open| open.passed);
        fresh.retain(|m| m.seq > already_passed);
        self.shorten_handoff(st, &mut fresh, preferences.provider_options.handoff_chars,
            matches!(agent, AgentId::Codex | AgentId::Claude), false);
        let Some(open) = st.open.get_mut(&agent) else { return Passed::Closed };
        let fresh: Vec<&Message> = fresh.iter().collect();
        let Some(last) = fresh.last().map(|m| m.seq) else { return Passed::Closed };
        let reachable = fresh.iter().flat_map(|m| &m.attachments).filter(|a| a.local.is_none())
            .all(|a| a.path.parent().is_some_and(|folder| open.folders.iter().any(|known| known == folder)));
        if settings != open.settings || !reachable || (!open.plan && fresh.iter().any(|m| m.restricts(agent))) {
            return Passed::Closed;
        }
        let images = fresh.iter().flat_map(|m| &m.attachments).filter(|a| a.is_image).map(|a| a.path.clone()).collect();
        let passed = open.door.pass(last, format_passed(agent, &fresh), images);
        if passed == Passed::Taken {
            open.passed = last;
            self.emit(Event::MessagePassed { room_id: st.room.id.clone(), agent, seq: last, read: false });
        }
        passed
    }

    pub(super) fn drop_waiting(&self, st: &mut RoomState, turns: &mut TurnQueue, agent: AgentId) {
        let before = turns.waiting.len();
        turns.waiting.retain(|(id, waiting)| !(id == &st.room.id && *waiting == agent));
        if turns.waiting.len() != before {
            st.room.queued.retain(|a| *a != agent);
            self.emit(Event::AgentQueued { room_id: st.room.id.clone(), agent, queued: false });
        }
    }

    /// Модель и доступ агента с учётом ограничения проекта.
    pub(super) fn turn_settings(st: &RoomState, agent: AgentId, preferences: &Preferences) -> AgentSettings {
        let mut settings = st.room.agents.get(&agent).cloned().unwrap_or_else(|| preferences.room_agent_defaults(agent));
        if let Some(maximum) = preferences.project_permission(&st.room.workspace, agent)
            && maximum.strictness() < settings.permission.strictness() {
                settings.permission = maximum;
        }
        settings
    }

    /// Отправляет один сохранённый шаг без маршрутизации по упоминаниям.
    pub fn send_workflow_step(
        self: &Arc<Self>,
        room_id: &str,
        text: &str,
        agent: AgentId,
    ) -> anyhow::Result<WorkflowTurn> {
        self.send_team_step(room_id, text, agent, Vec::new(), false)
    }

    /// То же для участника команды: к заданию приложены файлы человека.
    /// `leaves` — лимит сервиса занят надолго: не ждать, часть сразу возьмёт запасное подключение.
    pub fn send_team_step(self: &Arc<Self>, room_id: &str, text: &str, agent: AgentId, attachments: Vec<Attachment>, leaves: bool) -> anyhow::Result<WorkflowTurn> {
        let text = text.trim();
        anyhow::ensure!(!text.is_empty(), "пустой шаг сценария");
        anyhow::ensure!(self.agent_enabled(&self.preferences(), agent), "агент отключён или не настроен");
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("чат сценария не найден")?;
        anyhow::ensure!(st.room.workflow, "этот чат не принадлежит сценарию");
        anyhow::ensure!(st.workflow_turn.is_none() && st.running.is_empty(), "шаг уже выполняется");
        let message = Message {
            seq: st.next_seq(),
            author: Author::User,
            kind: MessageKind::Chat,
            text: text.to_owned(),
            ts: Utc::now(),
            attachments,
            plan: false, read_only: false, to: Vec::new(),
        };
        self.store.append_message(&st.room.id, &message)?;
        self.record_message(st, message);
        let (start_tx, started) = oneshot::channel();
        let (outcome_tx, outcome) = oneshot::channel();
        st.workflow_turn = Some(WorkflowSignals {
            started: Some(start_tx),
            outcome: outcome_tx,
            failure: None,
            leaves,
        });
        let mut turns = self.turns.lock().unwrap();
        self.queue_turn(&mut turns, room_id, agent);
        if !st.room.queued.contains(&agent) {
            st.room.queued.push(agent);
        }
        let _ = self.store.save_room(&st.room);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(WorkflowTurn { started, outcome })
    }

    /// Останавливает всех агентов в комнате.
    pub fn stop(self: &Arc<Self>, room_id: &str) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let unfinished = {
            let mut turns = self.turns.lock().unwrap();
            let unfinished = Self::unfinished(st, &turns);
            self.pause_persistent(st, &mut turns, crate::persistent::PersistentStatus::Stopped, "Остановлено пользователем");
            self.stop_pair(st, &mut turns, "Остановлено пользователем");
            self.end_cycle_of(&mut rooms, &mut turns, room_id, "Остановлено пользователем");
            unfinished
        };
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let cancelled = self.cancel_waiting(room_id);
        let handed = !std::mem::take(&mut st.room.handed).is_empty() | st.room.resume.take().is_some();
        if cancelled > 0 || handed {
            st.room.queued.clear();
            let _ = self.keep_room(st);
        }
        if cancelled > 0 || handed || !st.running.is_empty() {
            for token in st.running.values() {
                token.cancel();
            }
            if st.running.is_empty()
                && let Some(signals) = st.workflow_turn.take() {
                    let _ = signals.outcome.send(WorkflowOutcome::Canceled);
                }
            self.push(st, Author::System, MessageKind::Chat, "Остановлено пользователем.".into());
        }
        let mut turns = self.turns.lock().unwrap();
        // Не ждём позднего finish: ждущие соседи снимаются сразу, остальная очередь идёт дальше.
        // Команду этого чата «Стоп» не трогает: её соседи дождутся.
        if unfinished && rooms.get(room_id).is_some_and(|st| st.room.teams.is_empty()) { turns.cut.push(room_id.to_string()); }
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(())
    }

    pub fn stop_agent(self: &Arc<Self>, room_id: &str, agent: AgentId) -> anyhow::Result<()> {
        self.check_profile(agent)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let mut turns = self.turns.lock().unwrap();
        let unfinished = Self::unfinished(st, &turns);
        if st.room.resume.as_ref().is_some_and(|resume| resume.agent == agent) {
            st.room.resume = None;
            let _ = self.keep_room(st);
        }
        if st.room.persistent.as_ref().is_some_and(|r| r.agent == agent) {
            self.pause_persistent(st, &mut turns, crate::persistent::PersistentStatus::Stopped, "Агент остановлен пользователем");
        }
        if st.room.pair.as_ref().is_some_and(|run| run.owner() == Some(agent) && run.pending_seq.is_some()) {
            self.stop_pair(st, &mut turns, "Остановлено пользователем");
        }
        let before = turns.waiting.len();
        turns.waiting.retain(|(id, queued)| !(id == room_id && *queued == agent));
        if before != turns.waiting.len() {
            self.emit(Event::AgentQueued { room_id: room_id.into(), agent, queued: false });
            st.room.queued.retain(|a| *a != agent);
            let _ = self.store.save_room(&st.room);
            if st.running.is_empty()
                && let Some(signals) = st.workflow_turn.take() {
                    let _ = signals.outcome.send(WorkflowOutcome::Canceled);
                }
        }
        if let Some(token) = st.running.get(&agent) {
            token.cancel();
        }
        // Другие агенты этого чата ещё могут ответить соседям, один остановленный — нет.
        let others = st.running.keys().any(|other| *other != agent) || turns.waiting.iter().any(|(id, _)| id == room_id);
        if unfinished && !others && st.room.teams.is_empty() { turns.cut.push(room_id.to_string()); }
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(())
    }

}

impl Hub {
    pub(crate) fn queue_turn(&self, turns: &mut TurnQueue, room_id: &str, agent: AgentId) {
        if !turns.waiting.iter().any(|(id, waiting_agent)| id == room_id && *waiting_agent == agent) {
            turns.waiting.push_back((room_id.to_string(), agent));
            self.emit(Event::AgentQueued { room_id: room_id.to_string(), agent, queued: true });
        }
    }

    pub(crate) fn cancel_waiting(&self, room_id: &str) -> usize {
        let cancelled = self.turns.lock().unwrap().cancel_waiting(room_id);
        for &agent in &cancelled {
            self.emit(Event::AgentQueued { room_id: room_id.to_string(), agent, queued: false });
        }
        cancelled.len()
    }

    /// Агенты чата заняты: ход идёт, стоит в очереди или режим сам ведёт работу дальше.
    pub(super) fn working(st: &RoomState, turns: &TurnQueue) -> bool {
        !st.running.is_empty()
            || turns.waiting.iter().any(|(id, _)| *id == st.room.id)
            || st.room.persistent.as_ref().is_some_and(crate::persistent::PersistentRun::retrying)
            || st.room.pair.as_ref().is_some_and(crate::pair::PairRun::working)
    }

    /// Соседям по проводам рано начинать: чат занят, его команда не отдала итог, он сам ещё не взялся за задание
    /// или ждёт обновления лимита.
    pub(super) fn unfinished(st: &RoomState, turns: &TurnQueue) -> bool {
        !Self::idle(st, turns) || st.room.cycle_ask.is_some() || st.room.cycle.as_ref().is_some_and(crate::cycle::CycleRun::active)
    }

    /// Чат ответил сам и ничего не ждёт. Круг, в котором он участвует, при этом может идти дальше у соседа.
    pub(super) fn idle(st: &RoomState, turns: &TurnQueue) -> bool {
        !Self::working(st, turns) && st.room.teams.is_empty() && st.room.handed.is_empty() && st.room.resume.is_none()
    }

    /// Соседний чат не закончил ход: снимаем ждущие его ходы и все зависимые дальше по цепочке.
    fn cancel_waiting_on_failure(&self, rooms: &mut HashMap<String, RoomState>, turns: &mut TurnQueue, waits: &HashMap<String, Vec<String>>) {
        let mut queue = VecDeque::from(std::mem::take(&mut turns.cut));
        let mut seen = HashSet::new();
        while let Some(failed) = queue.pop_front() {
            for target in waits.iter().filter(|(_, sources)| sources.contains(&failed)).map(|(to, _)| to.clone()) {
                if !seen.insert(target.clone()) { continue; }
                let waiting: Vec<AgentId> = turns.waiting.iter()
                    .filter_map(|(id, agent)| (id == &target).then_some(*agent))
                    .collect();
                let Some(st) = rooms.get_mut(&target) else { continue };
                if waiting.is_empty() && st.room.handed.is_empty() { continue; }
                turns.waiting.retain(|(id, _)| id != &target);
                st.room.handed.clear();
                for &agent in &waiting {
                    st.room.queued.retain(|queued| *queued != agent);
                    self.emit(Event::AgentQueued { room_id: target.clone(), agent, queued: false });
                }
                self.push(st, Author::System, MessageKind::Chat, say_format!(
                    "Соседний чат не закончил работу, поэтому ход не начался.",
                    "The neighbouring chat did not finish, so the turn did not start."
                ));
                if let Err(error) = self.keep_room(st) {
                    tracing::error!("не удалось сохранить комнату: {error}");
                }
                // Этот чат тоже не ответил: его ожидающие соседи дальше по цепочке отменяются.
                queue.push_back(target);
            }
        }
    }

    pub(crate) fn dispatch_turns(self: &Arc<Self>, rooms: &mut HashMap<String, RoomState>, turns: &mut TurnQueue) {
        let preferences = self.preferences();
        for st in rooms.values_mut() {
            if let Some(run) = st.room.persistent.as_ref().filter(|r| r.active()) {
                let reason = if !self.agent_enabled(&preferences, run.agent) { Some("Агент отключён") }
                    else { self.cli_block_reason(run.agent,&st.room.id) };
                if let Some(reason) = reason {
                    self.pause_persistent(st, turns, crate::persistent::PersistentStatus::Paused, reason);
                    if st.running.is_empty() { turns.cut.push(st.room.id.clone()); }
                }
            }
        }
        let limit = preferences.max_concurrent_agents.map_or(usize::MAX, |limit| limit as usize);
        turns.waiting.retain(|(room_id, agent)| {
            let enabled = self.agent_enabled(&preferences, *agent);
            if !enabled {
                self.emit(Event::AgentQueued { room_id: room_id.clone(), agent: *agent, queued: false });
            }
            enabled
        });
        // Провод с ожиданием держит ход в конце, пока чат в начале работает или стоит в очереди.
        // Такой ход остаётся в очереди, а следующие за ним готовые ходы не ждут.
        let waits = self.wait_edges();
        self.cancel_waiting_on_failure(rooms, turns, &waits);
        while turns.running < limit {
            let ready = {
                let blocked = |id: &str| waits.get(id).is_some_and(|sources| sources.iter()
                    .any(|source| rooms.get(source).is_some_and(|st| Self::unfinished(st, turns))));
                turns.waiting.iter().position(|(id, agent)| {
                    rooms.get(id).is_some_and(|st| !st.running.contains_key(agent)) && !blocked(id)
                })
            };
            let Some(ready) = ready else { break };
            let (room_id, agent) = turns.waiting.remove(ready).expect("очередь ходов заблокирована");
            self.emit(Event::AgentQueued { room_id: room_id.clone(), agent, queued: false });
            let links = self.linked_context(rooms, &room_id, agent);
            let st = rooms.get_mut(&room_id).expect("комнаты заблокированы");
            st.room.queued.retain(|a| *a != agent);
            let pending: Vec<_> = turns.waiting.iter().filter_map(|(id, agent)| (id == &room_id).then_some(*agent)).collect();
            if self.start_turn(st, agent, &preferences, &pending, links) {
                if st.room.queued.contains(&agent) {
                    self.queue_turn(turns, &room_id, agent);
                }
                turns.running += 1;
                continue;
            }
            if let Some(signals) = st.workflow_turn.take() {
                let _ = signals.outcome.send(WorkflowOutcome::Failed("шаг не удалось запустить".into()));
            }
            // Сообщение осталось без ответа, например кончился лимит: ждущие соседи его не дождутся.
            if !codex_prompt::fresh_messages(st, agent).1.is_empty() {
                turns.cut.push(room_id);
                self.cancel_waiting_on_failure(rooms, turns, &waits);
            }
        }
        self.launch_ready(rooms, turns, &waits);
    }

    /// Запуск Code Mode: короткая изолированная программа по папке комнаты.
    /// Белый список операций и лимиты проверяются до запуска; запись и событие появляются по завершении.
    pub async fn run_code(
        self: &Arc<Self>,
        room_id: &str,
        run: crate::code_mode::CodeRun,
        limits: crate::code_mode::CodeLimits,
    ) -> anyhow::Result<crate::code_mode::CodeRunRecord> {
        self.run_code_with_token(room_id, run, limits, CancellationToken::new(), None).await
    }

    pub(super) async fn run_code_with_token(
        self: &Arc<Self>,
        room_id: &str,
        run: crate::code_mode::CodeRun,
        limits: crate::code_mode::CodeLimits,
        cancel: CancellationToken,
        expected_workspace: Option<&Path>,
    ) -> anyhow::Result<crate::code_mode::CodeRunRecord> {
        // Папка комнаты — единственный корень: выход за неё обёртка пресекает сама.
        let workspace = {
            let rooms = self.rooms.lock().unwrap();
            let Some(st) = rooms.get(room_id) else { anyhow::bail!("комната не найдена") };
            anyhow::ensure!(expected_workspace.is_none_or(|path| path == st.room.workspace), "Рабочая папка чата изменилась");
            let mut runs = self.code_runs.lock().unwrap();
            anyhow::ensure!(!runs.contains_key(room_id), "Code Mode уже выполняется в этом чате");
            runs.insert(room_id.to_string(), cancel.clone());
            st.room.workspace.clone()
        };
        let program = run.program.clone();
        let run = crate::code_mode::CodeRun { workspace, ..run };
        let hub = self.clone();
        let room_id = room_id.to_owned();
        Ok(tokio::spawn(async move {
            let out = crate::code_mode::run_code(run, limits, cancel).await;
            let record = crate::code_mode::CodeRunRecord::new(room_id.clone(), &program, out);
            {
                let mut records = hub.code_records.lock().unwrap();
                records.push(record.clone());
                let extra = records.len().saturating_sub(200);
                records.drain(..extra);
                crate::code_mode::append_record(&hub.data_dir.join("code-runs.jsonl"), &record);
            }
            hub.code_runs.lock().unwrap().remove(&room_id);
            hub.emit(Event::CodeRun { room_id, run: record.clone() });
            record
        }).await?)
    }
}

impl Hub {
    /// Журнал запусков: записи чата (или все), новые первыми.
    pub fn runs(&self, room_id: Option<&str>, limit: usize) -> Vec<crate::runs::RunRecord> {
        let runs = self.runs.lock().unwrap();
        runs.iter()
            .rev()
            .filter(|run| room_id.is_none_or(|id| run.room_id == id))
            .take(limit.max(1))
            .cloned()
            .collect()
    }

    /// Открывает запись запуска: она сразу попадает в журнал со статусом `running`,
    /// поэтому оборванный ход виден после перезапуска.
    pub(crate) fn begin_run(&self, st: &mut RoomState, agent: AgentId, prompt_seq: u64, retry_of: Option<String>) -> String {
        let record = crate::runs::RunRecord {
            id: uuid::Uuid::new_v4().to_string(),
            room_id: st.room.id.clone(),
            agent,
            created: Utc::now(),
            finished: None,
            status: crate::runs::RunStatus::Running,
            prompt_seq,
            last_seq: st.messages.last().map_or(0, |m| m.seq),
            retry_of,
            branch: st.room.branch.clone(),
            error: None,
            duration_ms: None,
            first_text_ms: None,
            activities: Vec::new(),
            response_seq: None,
            tokens: None,
            estimated: false,
        };
        st.run_ids.insert(agent, record.id.clone());
        crate::runs::append(&self.data_dir.join("runs.jsonl"), &record);
        {
            let mut runs = self.runs.lock().unwrap();
            runs.push(record.clone());
            let extra = runs.len().saturating_sub(500);
            runs.drain(..extra);
        }
        self.emit(Event::RunUpdated { run: record.clone() });
        record.id
    }

    /// Статус хода для журнала: отмена важнее сбоя, сбой — важнее успеха.
    /// Ошибка провайдера без ответа (`error_only`) тоже считается сбоем,
    /// чтобы такой ход можно было повторить из журнала.
    pub(crate) fn turn_status(cancelled: bool, failure: &Option<String>, error_only: &Option<String>) -> crate::runs::RunStatus {
        if cancelled {
            crate::runs::RunStatus::Canceled
        } else if failure.is_some() || error_only.is_some() {
            crate::runs::RunStatus::Failed
        } else {
            crate::runs::RunStatus::Ok
        }
    }

    /// Запоминает команду или инструмент в записи текущего хода.
    pub(crate) fn note_activity(&self, st: &RoomState, agent: AgentId, text: &str) {
        let Some(id) = st.run_ids.get(&agent) else { return };
        let mut runs = self.runs.lock().unwrap();
        let Some(run) = runs.iter_mut().find(|run| run.id == *id) else { return };
        const MAX_ACTIVITIES: usize = 5;
        if run.activities.len() >= MAX_ACTIVITIES {
            run.activities.remove(0);
        }
        let line: String = text.lines().next().unwrap_or_default().chars().take(160).collect();
        if !line.trim().is_empty() {
            run.activities.push(line.trim().to_string());
        }
    }

    /// Разговор мог начаться заново: номера шагов прежнего больше ничего не значат.
    fn begin_plan(&self, st: &RoomState, agent: AgentId) {
        let mut plans = self.plans.lock().unwrap();
        let key = (st.room.id.clone(), agent);
        if !st.room.sessions.contains_key(&agent) {
            plans.remove(&key);
        } else if let Some(plan) = plans.get_mut(&key) {
            plan.next_turn();
        }
    }

    fn change_plan(&self, room_id: &str, agent: AgentId, change: crate::plan::PlanChange, redact: &impl Fn(String) -> String) {
        let mut plans = self.plans.lock().unwrap();
        let plan = plans.entry((room_id.to_owned(), agent)).or_default();
        if plan.apply(change, redact) {
            self.emit(Event::AgentPlan { room_id: room_id.to_owned(), agent, plan: plan.clone() });
        }
    }

    /// Ход закончен: план остаётся в чате таким, каким его оставил агент.
    fn keep_plan(&self, st: &mut RoomState, agent: AgentId) {
        let entry = self.plans.lock().unwrap().get_mut(&(st.room.id.clone(), agent)).and_then(|plan| {
            let entry = plan.entry();
            plan.shown = false;
            entry
        });
        if let Some(entry) = entry {
            self.push(st, agent.into(), MessageKind::Activity, entry);
        }
    }

    /// Закрывает запись запуска: статус, длительность, причина сбоя и сообщение с ответом.
    pub(crate) fn end_run(&self, st: &mut RoomState, agent: AgentId, status: crate::runs::RunStatus, error: Option<String>, first_text_ms: Option<u64>) {
        let Some(id) = st.run_ids.remove(&agent) else { return };
        let finished = Utc::now();
        let snapshot = {
            let mut runs = self.runs.lock().unwrap();
            let Some(run) = runs.iter_mut().find(|run| run.id == id) else { return };
            run.status = status;
            run.finished = Some(finished);
            run.duration_ms = Some((finished - run.created).num_milliseconds().max(0) as u64);
            run.first_text_ms = first_text_ms;
            run.error = error;
            run.response_seq = st
                .messages
                .iter()
                .rev()
                .find(|message| {
                    message.kind == MessageKind::Chat && message.author == Author::from(agent) && message.seq > run.last_seq
                })
                .map(|message| message.seq);
            run.clone()
        };
        crate::runs::append(&self.data_dir.join("runs.jsonl"), &snapshot);
        self.finish_desk_run(st, &snapshot);
        self.emit(Event::RunUpdated { run: snapshot });
    }
}

impl Hub {
    /// Повтор сбойного запуска: агент заново обрабатывает те же сообщения.
    pub fn retry_run(self: &Arc<Self>, run_id: &str) -> anyhow::Result<Room> {
        let run = self
            .runs
            .lock()
            .unwrap()
            .iter()
            .find(|run| run.id == run_id)
            .cloned()
            .context("запуск не найден")?;
        anyhow::ensure!(run.status.is_terminal(), "запуск ещё выполняется");
        anyhow::ensure!(
            !matches!(run.status, crate::runs::RunStatus::Ok),
            "повторяют только сбойные запуски и отменённые ходы"
        );
        let preferences = self.preferences();
        anyhow::ensure!(self.agent_enabled(&preferences, run.agent), "агент отключён в настройках");
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let room = {
            let st = rooms.get_mut(&run.room_id).context("комната не найдена")?;
            anyhow::ensure!(!st.running.contains_key(&run.agent), "агент уже выполняет ход");
            // Курсор возвращается к сообщению, на котором ход сорвался: агент получит те же входные данные.
            st.room.cursors.insert(run.agent, run.prompt_seq.saturating_sub(1));
            st.retry.insert(run.agent, run.id.clone());
            if !st.room.queued.contains(&run.agent) {
                st.room.queued.push(run.agent);
            }
            let _ = self.store.save_room(&st.room);
            st.room.clone()
        };
        self.queue_turn(&mut turns, &room.id, run.agent);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(room)
    }

    /// Завершённый ход попадает в журнал токенов: оценка запроса и ответа плюс
    /// измерение провайдера. Журнал сравнивает одинаковые задачи до и после сжатия.
    pub(super) fn record_tokens(
        &self,
        room_id: &str,
        agent: AgentId,
        prompt: PromptMetrics,
        said: &str,
        usage: Option<&crate::tokens::TurnUsage>,
        provider: String,
    ) {
        let (context, after_compaction) = {
            let rooms = self.rooms.lock().unwrap();
            match rooms.get(room_id) {
                Some(st) => (st.room.context.get(&agent).copied().unwrap_or_default(), st.room.compact.is_some()),
                None => return,
            }
        };
        // Оценки по тексту остаются для сравнения до/после сжатия и для провайдеров
        // без usage. Точные числа берутся из финального usage один раз за ход.
        let entry = crate::tokens::TokenUsage {
            ts: Utc::now(),
            room_id: room_id.to_string(),
            agent,
            prompt_tokens: prompt.prompt_tokens,
            response_tokens: crate::tokens::estimate_tokens(said),
            context_used: context.used.ne(&0).then_some(context.used),
            window: context.window,
            after_compaction,
            profile: matches!(agent, AgentId::AcpProfile(_)).then(|| agent.name()),
            provider: Some(provider),
            model: usage.and_then(|u| u.model.clone()),
            input_tokens: usage.map(|u| u.input_tokens),
            output_tokens: usage.map(|u| u.output_tokens),
            cache_read_tokens: usage.map(|u| u.cache_read_tokens),
            cache_write_tokens: usage.map(|u| u.cache_write_tokens),
            exact: usage.is_some(),
            prompt_chars: prompt.prompt_chars,
            models: usage.map(|u| u.models.clone()).unwrap_or_default(),
        };
        if let Some(run) = self.rooms.lock().unwrap().get_mut(room_id)
            .and_then(|st| st.room.persistent.as_mut()).filter(|r| r.inflight && r.agent == agent) {
            run.spent=run.spent.saturating_add(entry.total_input()).saturating_add(entry.total_output());
            run.estimated |= !entry.exact;
        }
        if let Some(run) = self.rooms.lock().unwrap().get_mut(room_id)
            .and_then(|st| st.room.pair.as_mut()).filter(|run| run.inflight && run.owner() == Some(agent)) {
            run.spent = run.spent.saturating_add(entry.total_input()).saturating_add(entry.total_output());
        }
        self.count_in_cycle(room_id, entry.total_input().saturating_add(entry.total_output()), entry.exact);
        if let Some(id) = self.rooms.lock().unwrap().get(room_id).and_then(|st| st.run_ids.get(&agent))
            && let Some(run) = self.runs.lock().unwrap().iter_mut().find(|run| run.id == *id)
        {
            run.tokens = Some(run.tokens.unwrap_or(0).saturating_add(entry.total_input()).saturating_add(entry.total_output()));
            run.estimated |= !entry.exact;
        }
        self.account_usage(&entry);
        crate::tokens::append_usage(&self.data_dir.join("tokens.jsonl"), &entry);
    }

    pub(crate) fn start_turn(self: &Arc<Self>, st: &mut RoomState, agent: AgentId, preferences: &Preferences, pending: &[AgentId], links: Option<canvas::Links>) -> bool {
        // Повтор из журнала и остальные источники очереди тоже обязаны соблюдать адресата.
        if st.room.shtab_direct.is_some_and(|peer| peer != agent) { return false; }
        // Snapshot unread messages before compaction advances room cursors.
        let (cursor, mut fresh) = codex_prompt::fresh_messages(st,agent);
        let (request, more) = self.desk_segment(st, agent, &mut fresh);
        if fresh.is_empty() {
            return false;
        }
        if let Some(reason)=self.cli_block_reason(agent,&st.room.id) {
            self.push(st, Author::System, MessageKind::Chat,
                format!("{} · {reason}", agent.display()));
            let _ = self.store.save_room(&st.room);
            return false;
        }
        self.prepare_cli_session(&mut st.room, agent);
        if !self.begin_persistent_turn(st, agent) { return false; }
        self.begin_pair_turn(st, agent);
        self.maybe_auto_compact(st, agent, preferences, pending);
        // Очередь чата объединяет соседние сообщения. У каждого поручения свой ход.
        let last = if more {
            st.room.queued.push(agent);
            fresh.last().expect("непустой ход").seq
        } else {
            st.messages.last().map_or(0, |m| m.seq)
        };
        let api = preferences.acp_profiles.get(agent).and_then(|p| p.chat_api.clone());
        let plan = fresh.iter().any(|m| m.plans(agent));
        let chosen = Self::turn_settings(st, agent, preferences);
        let mut settings = chosen.clone();
        if fresh.iter().any(|m| m.restricts(agent)) {
            settings.permission = Permission::Read;
        }
        // Проверяющему файлы открыты на чтение: без них проверять нечего, а писать он не может.
        let pair_review = handoff::review(&fresh);
        let tools = pair_review || st.room.chat_tools.contains(&agent);
        let opted_in = api.is_some() && tools;
        let project_files = opted_in && settings.permission != Permission::Full;
        let has_claude_api = preferences.acp_profiles.get(agent).is_some_and(|p| p.claude_api.is_some());
        let claude_mode = if !has_claude_api || !tools {
            ClaudeMode::Text
        } else if settings.permission == Permission::Full {
            ClaudeMode::Full
        } else {
            ClaudeMode::Files
        };
        let (chat, chat_tools) = if settings.permission == Permission::Full && opted_in {
            (None, api)
        } else {
            (api, None)
        };
        let local = matches!(agent, AgentId::Codex | AgentId::Claude);
        if let Some(run) = &st.room.persistent
            && run.inflight && run.agent == agent && run.rounds > 1
            && let Some(message) = fresh.iter_mut().find(|m| m.kind == MessageKind::Persistent)
        {
            if st.room.sessions.contains_key(&agent) && (agent != AgentId::Codex || st.room.codex_prompt.is_some()) {
                message.text = run.round_prompt(true, false);
            } else if chat.is_some() || (has_claude_api && claude_mode != ClaudeMode::Full) {
                // Каждый запрос такой модели начинается с чистого листа: журнал шагов заменяет ей память.
                message.text = run.recall_prompt();
            }
        }
        let length = |messages: &[Message]| messages.iter().map(|m| m.text.chars().count()).sum::<usize>();
        let full = length(&fresh);
        self.shorten_handoff(st, &mut fresh, preferences.provider_options.handoff_chars, local, false);
        // Сколько символов чужих ответов не ушло в запрос.
        let mut spared = full.saturating_sub(length(&fresh));
        // The text adapter cannot open local attachments. Do not send local file paths.
        if chat.is_some() || (has_claude_api && claude_mode != ClaudeMode::Full) {
            for message in &mut fresh { message.attachments.clear(); }
            if chat.is_some() && !project_files { settings.permission = Permission::Read; }
            st.room.sessions.remove(&agent);
        }
        let fresh: Vec<&Message> = fresh.iter().collect();
        let wish = Self::wish(st, agent, &settings, &fresh, plan);
        if wish.is_none() { settings.drop_auto(); }
        let session = st.room.sessions.get(&agent).cloned();
        // Сводка подставляется только в новую сессию: продолжающая сессия CLI уже содержит разговор.
        let summary = session.is_none().then_some(st.room.summary_for(agent)).flatten()
            .map(|c|compaction::pinned_summary(st,&c.summary,c.seq_end));
        // Сеанс CLI пропал посреди разговора, например сменился аккаунт. Моделям через API историю дают каждый раз, рецензенту — его задание.
        let recall = (session.is_none() && !pair_review && (local || (has_claude_api && claude_mode == ClaudeMode::Full)))
            .then(|| recall::memory(st, agent)).flatten();
        // Later fixes/reviews have a service message but usually no new user message.
        let mut query = fresh.clone();
        if fresh.iter().any(|m| m.kind == MessageKind::Pair)
            && !fresh.iter().any(|m| m.author == Author::User)
            && let Some(pair) = &st.room.pair
            && let Some(task) = st.messages.iter().rev().take_while(|m| !m.is_context_boundary())
                .find(|m| m.seq == pair.task_seq && m.author == Author::User)
        {
            query.push(task);
        }
        // Per-room instructions go through the same provider-specific change tracking as global ones.
        let local_instructions = self.shtab.lock().unwrap().shared.prompts.get(&st.room.id).cloned();
        let scoped;
        let preferences = if let Some(extra) = local_instructions.filter(|p| !p.trim().is_empty() && !pair_review) {
            scoped = { let mut p = preferences.clone();
                p.custom_instructions.push_str("\n\n");
                p.custom_instructions.push_str(&extra);
                p
            };
            &scoped
        } else { preferences };
        let (project, notes, current) = codex_prompt::project_context(&st.room,preferences,&query);
        let links = links.and_then(|l| l.unseen(session.is_some()));
        // Эти агенты работают через Claude Code: правила он помнит с начала разговора.
        let snapshot = agent == AgentId::Claude || (has_claude_api && claude_mode == ClaudeMode::Full);
        let mut inline_rules = !snapshot || session.is_none();
        // Символов инструкций и контекста проекта в этом ходе.
        let mut own = (preferences.custom_instructions.trim().chars().count(), current.chars().count());
        let mut prompt_state = None;
        let (mut prompt, system, mut receipt) = if agent == AgentId::Codex {
            let mut input = self.prepare_codex(&st.room,preferences,&fresh,&current,!project.memory.is_empty(),summary.as_deref());
            input.add_memory(recall.as_deref());
            input.add_links(links.as_ref());
            inline_rules = input.inline_rules;
            // A failed or interrupted turn must never leave a stale confirmation.
            st.room.codex_prompt = None;
            let (prompt, developer, receipt) = input.split();
            (prompt, developer, Some(receipt))
        } else {
            let messages = with_summary(chat_messages(&fresh, true), summary.as_deref());
            // Рецензент без памяти получает только просьбу о проверке: правила обычного чата просят другой вид ответа.
            let rules = if pair_review && !snapshot { String::new() } else { self.agent_rules(agent, preferences, &st.room, &fresh) };
            let mut prompt = if snapshot {
                // Как и у Codex: сорванный ход не подтверждает, что агент это получил.
                let known = st.room.agent_prompts.remove(&agent).filter(|known| session.as_ref() == Some(&known.session));
                let update = claude_prompt::update(messages, known.as_ref(), session.as_deref(), &rules, &current, &preferences.custom_instructions);
                if session.is_some() {
                    // Инструкции и заметки, которые агент уже знает, второй раз не отправляются.
                    spared += own.0.saturating_sub(update.global) + own.1.saturating_sub(update.project);
                    own.1 = update.project;
                }
                own.0 = update.global;
                prompt_state = Some(update.state);
                update.prompt
            } else {
                with_global(messages, &preferences.custom_instructions, session.is_some())
            };
            if !pair_review && fresh.iter().any(|m| m.author == Author::User && codex_prompt::image_request(&m.text)) {
                prompt = format!("{PICTURE_RULE}{}\n\n{prompt}", codex_prompt::IMAGE);
            }
            (prompt, rules + &current, None)
        };
        let mut history_chars = 0;
        if chat.is_some() || (chat_tools.is_some() && session.is_none())
            || (has_claude_api && claude_mode != ClaudeMode::Full)
        {
            let history = agents::chat_api::history(&st.messages, fresh[0].seq,
                st.room.forgot.get(&agent).copied().unwrap_or(0), preferences.provider_options.handoff_chars);
            if !history.is_empty() {
                history_chars = history.chars().count();
                prompt = say_format!("Предыдущие реплики для контекста:\n{history}\n\n{prompt}", "Earlier messages for context:\n{history}\n\n{prompt}");
            }
        }
        if plan && agent != AgentId::Codex {
            prompt.push_str(codex_prompt::plan_rules());
        }
        if pair_review && !matches!(agent, AgentId::Codex | AgentId::Claude) {
            prompt.push_str(crate::pair::REVIEW_SHAPE);
        }
        if agent != AgentId::Codex {
            for front in [recall.clone(), links.as_ref().map(canvas::Links::text)].into_iter().flatten() {
                prompt = format!("{front}\n\n---\n\n{prompt}");
            }
        }
        if let Some(receipt) = &mut receipt { receipt.counts[0] += spared as u64; }
        let prompt_counts = (agent == AgentId::Claude).then(|| {
            let sent = prompt.chars().count() as u64;
            [sent + spared as u64, sent]
        });
        let mut sections = receipt.as_ref().map(|r| r.prompt_chars).unwrap_or_else(|| {
            let text: usize = fresh.iter().map(|m| m.text.chars().count()).sum();
            let paths = format_chat(agent, &fresh, false).chars().count() - text;
            let (global, project) = own;
            let summary = [&summary, &recall].into_iter().flatten().map(|s| s.chars().count()).sum();
            let total = prompt.chars().count() + if inline_rules { system.chars().count() } else { 0 };
            let rules = total.saturating_sub(text + history_chars + global + project + paths + summary);
            [text + history_chars, global, project, paths, rules, summary]
        });
        // The two service message types are generated by Mecode, not human chat.
        let generated: usize = fresh.iter().filter(|m| matches!(m.kind, MessageKind::Pair | MessageKind::Persistent))
            .map(|m| m.text.chars().count()).sum();
        sections[0] = sections[0].saturating_sub(generated);
        sections[4] += generated;
        if pair_review { sections[4] += crate::pair::review_schema().to_string().chars().count(); }
        let attachments: Vec<&Attachment> = fresh.iter().flat_map(|m| &m.attachments).collect();
        let images = attachments.iter().filter(|a| a.is_image).map(|a| a.path.clone()).collect();
        let extra_dirs = attachments
            .iter()
            .filter(|a| a.local.is_none())
            .filter_map(|a| a.path.parent().map(|p| p.to_path_buf()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        // Курсор встаёт за последнее сообщение (включая границу сжатия): ход только что
        // получил всё свежее, в том числе неотвеченное сообщение из снимка.
        st.room.cursors.insert(agent, last);
        if !st.room.in_flight.contains(&agent) {
            st.room.in_flight.push(agent);
        }
        let _ = self.store.save_room(&st.room);
        // Запись запуска открывается до старта процесса: оборванный ход виден в журнале.
        let retry_of = st.retry.remove(&agent);
        let run = self.begin_run(st, agent, cursor, retry_of);
        if let Some(seq) = request {
            self.bind_desk_run(&st.room.id, agent, seq, &run);
        }
        self.show_links(st, agent, links);

        let note_ids: Vec<String> = notes.iter().map(|note| note.id.clone()).collect();
        {
            let notes_text: Vec<String> = notes.iter().map(|note| note.text.chars().take(160).collect()).collect();
            let folders = project.folders.len();
            let instructions = !project.instructions.trim().is_empty();
            self.emit(Event::MemoryUsed { room_id: st.room.id.clone(), agent, note_ids, notes: notes_text, folders, instructions });
        }
        let mut extra_dirs: Vec<PathBuf> = extra_dirs;
        for folder in &project.folders {
            let path = PathBuf::from(folder);
            if path.is_dir() && !extra_dirs.contains(&path) {
                extra_dirs.push(path);
            }
        }
        // Чаты команды работают в своих копиях проекта: их папки удаляют сразу после задания.
        let keep_open = preferences.provider_options.claude_keep_open && !st.room.workflow && !pair_review;
        let listens = match agent {
            AgentId::Claude => keep_open,
            // Codex принимает сообщения посреди хода только через app-server.
            AgentId::Codex => cfg!(any(windows, target_os = "linux")) && !st.room.workflow,
            _ => keep_open && claude_mode == ClaudeMode::Full,
        };
        let inbox = listens.then(|| {
            // Снимок экрана, присланный посреди работы, должен открыться без нового запуска.
            let uploads = self.store.attachments_dir(&st.room.id);
            if let Ok(uploads) = std::fs::create_dir_all(&uploads).and_then(|()| std::path::absolute(&uploads))
                && !extra_dirs.contains(&uploads)
            {
                extra_dirs.push(uploads);
            }
            let (door, inbox) = agents::door::door();
            st.open.insert(agent, OpenTurn { door, settings: chosen, plan, folders: extra_dirs.clone(), passed: 0 });
            inbox
        });
        let claude_api = preferences.acp_profiles.get(agent).and_then(|profile| profile.claude_api.clone());
        // Профиль и имя провайдера фиксируем на момент хода: переименование в настройках
        // не должно переписывать историю расхода.
        let provider_name = preferences
            .acp_profiles
            .get(agent)
            .map(|profile| {
                profile
                    .claude_api
                    .as_ref()
                    .map_or_else(|| profile.name.clone(), |api| api.display_name(&profile.name))
            })
            .unwrap_or_else(|| agent.display().to_string());
        if let Some(api) = &claude_api {
            settings.model = api.selected_model(&settings.model);
        }
        let mut spec = TurnSpec {
            inline_rules, pair_review,
            agent,
            task: Task::Reply,
            workspace: st.room.workspace.clone(),
            session,
            prompt,
            system,
            settings,
            images,
            extra_dirs,
            launch_retries: preferences.provider_start_retries,
            options: preferences.provider_options.clone(),
            env: preferences.environment.for_workspace(&st.room.workspace),
            mcp_servers: preferences.mcp_servers.enabled_servers().into_iter().map(|s| s.into()).collect(),
        };
        let token = CancellationToken::new();
        st.running.insert(agent, token.clone());
        self.begin_plan(st, agent);
        self.emit(Event::AgentStatus { room_id: st.room.id.clone(), agent, busy: true });
        if let Some(started) = st.workflow_turn.as_mut().and_then(|signals| signals.started.take()) {
            let _ = started.send(());
        }

        let hub = Arc::clone(self);
        let room_id = st.room.id.clone();
        // Сбой запуска поручения возвращается в его карточку. Следующий ход не
        // должен получить и это поручение заново вместе со своим вопросом.
        let cursors = (request.unwrap_or(cursor), st.room.cursors.get(&agent).copied().unwrap_or(0));
        let cfg = self.room_config(&room_id,preferences,agent);
        let leaves = st.workflow_turn.as_ref().map_or_else(|| self.next_connection(st, agent).is_some(), |signals| signals.leaves);
        let gate = crate::pace::Gate::of(preferences, &self.data_dir, agent, leaves);
        let tuning = chat.as_ref().or(chat_tools.as_ref()).and_then(|api| {
            let name = api.select(&spec.settings.model).ok()?;
            let saved = preferences.acp_profiles.get(agent)?.tuning(name);
            Some(api.turn_tuning(name, saved, &mut spec.settings.effort))
        }).unwrap_or_default();
        if !tuning.system.trim().is_empty() { spec.system.push_str(&format!("\n\n{}", tuning.system.trim())); }
        let provider = TurnProvider { api: claude_api, chat, chat_tools, project_files, claude_mode, name: provider_name, codex_receipt: receipt, prompt_counts, sections: Some(sections), prompt_state, keep_open, inbox, wish, gate, tuning };
        tokio::spawn(async move { hub.run(room_id, spec, token, cursors, cfg, provider).await });
        true
    }

    pub(super) async fn run(
        self: Arc<Self>,
        room_id: String,
        mut spec: TurnSpec,
        token: CancellationToken,
        cursors: (u64, u64),
        cfg: Config,
        provider: TurnProvider,
    ) {
        let TurnProvider { api: claude_api, chat, chat_tools, project_files, claude_mode, name: provider_name, codex_receipt, prompt_counts, sections, prompt_state, keep_open, mut inbox, wish, gate, tuning } = provider;
        let agent = spec.agent;
        let compacting = spec.task == Task::Compact;
        let pair_review = spec.pair_review;
        let wish_ignored = compacting && agent == AgentId::Codex && !spec.prompt.is_empty();
        let claude_cli = agent == AgentId::Claude || (claude_api.is_some() && claude_mode == ClaudeMode::Full);
        let local = chat.as_ref().map(|api| &api.base_url)
            .or_else(|| claude_api.as_ref().map(|api| &api.base_url))
            .or_else(|| chat_tools.as_ref().map(|api| &api.base_url))
            .and_then(|base| url::Url::parse(base).ok())
            .is_some_and(|url| agents::claude_api::ClaudeApi::loopback(&url));
        // Оценка токенов запроса по промпту целиком: она попадёт в журнал расхода.
        let prompt_tokens = crate::tokens::estimate_tokens(&spec.prompt)
            + if spec.inline_rules { crate::tokens::estimate_tokens(&spec.system) } else { 0 };
        // Значения переменных среды не должны попадать в историю, даже если CLI их напечатает.
        let credential = if let Some(api) = chat.as_ref().or(chat_tools.as_ref()) {
            api.key(agent)
        } else {
            claude_api.as_ref().map(|api| api.load_key(agent)).transpose()
        };
        let mut secrets: Vec<String> = spec.env.iter().map(|(_, value)| value.clone()).filter(|value| value.len() >= 4).collect();
        if let Ok(Some(key)) = &credential {
            secrets.push(key.clone());
        }
        // Снимок папки до работы. Агент первые секунды думает, поэтому долгий снимок запуск не задерживает.
        let shots = if compacting || pair_review || spec.settings.permission == Permission::Read { None } else {
            let (data, workspace) = (self.data_dir.clone(), spec.workspace.clone());
            self.watches_changes(&room_id).then(|| tokio::task::spawn_blocking(move || turn_changes::shoot(&data, &workspace)))
        };
        // Снимок папки тем временем делается сам.
        if let Some(wish) = wish {
            self.pick_model(&room_id, &mut spec, &cfg, wish, &token).await;
            spec.settings.drop_auto();
        }
        // Место у компьютера держится до конца хода: функция закончится, и его займёт другой чат.
        if spec.task==Task::Reply && !pair_review {self.attach_hq(&room_id,&mut spec);}
        let _code_access = (spec.task == Task::Reply && !pair_review && claude_api.is_none() && chat.is_none() && chat_tools.is_none())
            .then(|| self.attach_code_tool(&room_id, &mut spec, &token)).flatten();
        if let Some((_, key)) = spec.mcp_servers.iter().find_map(crate::code_mode::mcp_address).and_then(|value| value.split_once('/')) {
            secrets.push(key.into());
        }
        let redact = |text: String| secrets.iter().fold(text, |acc, secret| acc.replace(secret.as_str(), "•••"));
        let computer = (spec.task == Task::Reply && !pair_review && self.rooms.lock().unwrap().get(&room_id).is_some_and(|st| st.room.computer))
            .then(|| self.sit_at_computer(&room_id, &mut spec, agent == AgentId::Codex && cfg!(windows) && agents::codex::own_computer(&cfg.codex), &token))
            .flatten();
        let codex_questions = computer.as_ref().filter(|seat| seat.own).map(|_| self.codex_questions(&room_id));
        let mut shots = shots;
        let mut before = None;
        if let Some(task) = shots.as_mut() && let Ok(done) = tokio::time::timeout(Duration::from_millis(1200), &mut *task).await {
            before = done.ok().flatten();
            shots = None;
        }
        let workspace = spec.workspace.clone();
        let (etx, mut erx) = mpsc::channel(256);
        let tok = token.clone();
        let hub = Arc::clone(&self);
        let room = room_id.clone();
        let is_freehand = chat_tools.is_some()
            || (matches!(agent, AgentId::AcpProfile(_)) && cfg.acp.bin == agents::freehand::PROFILE);
        let task = tokio::spawn(async move {
            // A saved setting can outlive an account, model or plan change.
            if matches!(spec.agent, AgentId::Codex | AgentId::Claude)
                && (spec.settings.fast || spec.settings.effort == "persistent") {
                let catalog = tokio::select! {
                    _ = tok.cancelled() => return Ok(()),
                    list = hub.cli_catalog(spec.agent) => list,
                };
                let selected = catalog.iter().find(|m| m.id == spec.settings.model);
                if spec.settings.effort == "persistent" {
                    anyhow::ensure!(spec.agent == AgentId::Codex && selected.is_some_and(|m|m.persistent),
                        "Persistent недоступен. Выберите GPT-6.3 Astra с поддержкой Persistent или другой уровень рассуждения.");
                }
                if spec.settings.fast && !selected.is_some_and(|m|m.fast) {
                    spec.settings.fast = false;
                    let _ = etx.send(AgentEvent::Warning("Ускорение не подтверждено для этой модели. Запрос отправлен на обычной скорости.".into())).await;
                }
            }
            if let Some(api) = chat {
                if project_files {
                    return api.run_project(spec, credential?, &tuning, &gate, etx, tok).await;
                }
                return api.run(spec, credential?, &tuning, &gate, etx, tok).await;
            }
            if let Some(api) = claude_api {
                let key = credential?.context("API-ключ не найден")?;
                return match claude_mode {
                    ClaudeMode::Text => api.text_turn(&spec, &key, &gate, &etx, tok).await,
                    ClaudeMode::Files => api.project_turn(&spec, &key, &gate, &etx, tok).await,
                    ClaudeMode::Full => {
                        let live = keep_open.then_some(agents::ApiSeat { pool: &hub.claude_live, room: &room, inbox });
                        agents::run_claude_api_turn(&cfg, spec, &api, &key, &gate, live, etx, tok).await
                    }
                };
            }
            if is_freehand {
                if let Some(api) = chat_tools {
                    spec.settings.model = api.select(&spec.settings.model)?.to_owned();
                    spec.env.retain(|(name, _)| {
                        !name.eq_ignore_ascii_case("MECODE_FREEHAND_CHAT_URL")
                            && !name.eq_ignore_ascii_case("MECODE_FREEHAND_CONNECTION_KEY")
                    });
                    spec.env.push(("MECODE_FREEHAND_CHAT_URL".into(), api.base_url));
                    spec.env.push(("MECODE_FREEHAND_CONNECTION_KEY".into(), credential?.unwrap_or_default()));
                }
                return agents::freehand::run(hub.data_dir(), &cfg.acp.extra_args, spec, &tuning, &gate, etx, tok).await;
            }
            let own_session = spec.task != Task::Reply && spec.agent == AgentId::Codex;
            if cfg!(any(windows, target_os = "linux")) && spec.agent == AgentId::Codex
                && let Some(result) = hub.codex_servers.run(&cfg.codex, &spec, inbox.take(), codex_questions, &etx, &tok).await
            {
                return result;
            }
            anyhow::ensure!(!own_session, commands::CODEX_SERVER_NEEDED);
            if spec.agent == AgentId::Claude {
                if !keep_open {
                    hub.claude_live.forget_room(&room);
                } else if let Some(result) = hub.claude_live.run(agents::claude_live::Seat::new(&room), &cfg.claude, &spec, inbox, &etx, &tok).await {
                    return result;
                }
            }
            agents::run_turn(&cfg, spec, etx, tok).await
        });

        let mut said = String::new();
        // Нарисованное ждёт следующей реплики: картинка стоит под текстом, который её описывает.
        let mut pictures: Vec<Attachment> = Vec::new();
        let mut reply_start = 0;
        let mut claude_error: Option<String> = None;
        let mut typing = String::new();
        // Send the first fragment immediately. Coalesce bursts, but don't
        // strand their last fragment while the model is waiting for a tool.
        let mut next_preview = tokio::time::Instant::now();
        let mut pending_preview = false;
        let preview = |typing: &str| {
            let text = redact(typing.to_owned());
            let cache = text.len() <= 512 * 1024;
            let text = history::Preview::from(text);
            let key = (room_id.clone(), agent);
            if cache {
                self.previews.lock().unwrap().insert(key, text.clone());
            } else {
                self.previews.lock().unwrap().remove(&key);
            }
            self.emit(Event::Delta { room_id: room_id.clone(), agent, text });
            // Keep large cumulative Markdown previews at the previous rate.
            tokio::time::Instant::now() + std::time::Duration::from_millis(
                if typing.len() < 16 * 1024 { 25 } else { 50 }
            )
        };
        let mut context_changed = false;
        // Последняя ошибка провайдера: если текста нет, ход считается сбойным.
        let mut provider_error: Option<String> = None;
        let mut sandbox_broken = false;
        let mut model_unavailable = false;
        // Точный usage финального события; промежуточные usage не суммируются.
        let mut exact_usage: Option<crate::tokens::TurnUsage> = None;
        // Агент принял промпт: процесс стартовал и что-то ответил.
        let mut accepted = false;
        let mut confirmed_session = None;
        let mut compacted = false;
        // После сжатия размер контекста неизвестен, пока его не назовёт следующий запрос к модели.
        let mut unmeasured = false;
        let mut refusal: Option<String> = None;
        // Время до первого видимого текста: метрика P0 для App Server и CLI.
        let started = std::time::Instant::now();
        let mut first_text_ms: Option<u64> = None;
        loop {
            let event = if pending_preview {
                match tokio::time::timeout_at(next_preview, erx.recv()).await {
                    Ok(event) => event,
                    Err(_) => {
                        next_preview = preview(&typing);
                        pending_preview = false;
                        continue;
                    }
                }
            } else {
                erx.recv().await
            };
            let Some(ev) = event else { break };
            // Claude Code emits this local API failure as assistant text, then
            // as an error result and finally as an unsuccessful process exit.
            if local && matches!(&ev, AgentEvent::Text(t) | AgentEvent::Error(t)
                if t.trim().trim_end_matches('.').eq_ignore_ascii_case("API Error: 400 This model is not ready"))
            {
                model_unavailable = true;
                continue;
            }
            match ev {
                AgentEvent::Terminal(event) => {
                    if self.rooms.lock().unwrap().contains_key(&room_id) {
                        self.console.lock().unwrap().record(&room_id, agent, event, &redact);
                    }
                    continue;
                }
                AgentEvent::Delta(chunk) => {
                    if pair_review || chunk.is_empty() { continue; }
                    first_text_ms.get_or_insert_with(|| started.elapsed().as_millis() as u64);
                    typing.push_str(&chunk);
                    pending_preview = tokio::time::Instant::now() < next_preview;
                    if !pending_preview {
                        next_preview = preview(&typing);
                    }
                    continue;
                }
                AgentEvent::Limits(l) => {
                    self.room_limits(&room_id,agent,*l);
                    continue;
                }
                AgentEvent::Image(picture) => {
                    let (hub, room) = (Arc::clone(&self), room_id.clone());
                    let saved = tokio::task::spawn_blocking(move || hub.save_agent_picture(&room, picture)).await
                        .map_err(anyhow::Error::from).and_then(|saved| saved);
                    match saved {
                        Ok(file) => {
                            accepted = true;
                            pictures.push(file);
                        }
                        Err(error) => if let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id) {
                            self.push(st, agent.into(), MessageKind::Activity, redact(format!("Картинку не удалось добавить в чат: {error:#}")));
                        },
                    }
                    continue;
                }
                AgentEvent::Usage(usage) => {
                    // Финальный result приходит последним: сохраняем только его.
                    exact_usage = Some(usage);
                    continue;
                }
                _ => {}
            }
            let mut rooms = self.rooms.lock().unwrap();
            let Some(st) = rooms.get_mut(&room_id) else { token.cancel(); break };
            match ev {
                AgentEvent::Session(id) => {
                    accepted = true;
                    if agent == AgentId::Codex { confirmed_session = Some(id.clone()); }
                    if st.room.sessions.get(&agent) != Some(&id) {
                        st.room.sessions.insert(agent, id);
                        let _ = self.store.save_room(&st.room);
                    }
                }
                AgentEvent::Delivered(seq) => {
                    accepted = true;
                    let cursor = st.room.cursors.entry(agent).or_default();
                    if *cursor < seq {
                        *cursor = seq;
                        let _ = self.store.save_room(&st.room);
                    }
                    self.emit(Event::MessagePassed { room_id: room_id.clone(), agent, seq, read: true });
                }
                AgentEvent::ContextCompacted { before, after } => {
                    compacted = true;
                    // Что из присланных правил и заметок осталось в сводке, неизвестно: следующий ход повторит их.
                    st.room.agent_prompts.remove(&agent);
                    // Об одном сжатии Codex может сообщить двумя событиями подряд.
                    let repeated = st.messages.last().is_some_and(|m| m.kind == MessageKind::Compact && m.author == agent.into());
                    let usage = st.room.context.get(&agent).copied().unwrap_or_default();
                    if !repeated {
                        let before = before.unwrap_or(usage.used);
                        let mut text = format!("{provider_name}: контекст сжат");
                        match after {
                            Some(after) if before > 0 => text.push_str(&format!(", {} → {} токенов", commands::thousands(before), commands::thousands(after))),
                            None if before > 0 => text.push_str(&format!(", было {} токенов", commands::thousands(before))),
                            _ => {}
                        }
                        if wish_ignored { text.push_str(". Пожелания к сжатию Codex не принимает"); }
                        self.push(st, agent.into(), MessageKind::Compact, text);
                    }
                    unmeasured = after.is_none();
                    if let Some(used) = after {
                        st.room.context.insert(agent, ContextUsage { used, window: usage.window, ..Default::default() });
                        context_changed = true;
                        self.emit_context(st, agent, None);
                    }
                }
                AgentEvent::CodexContext(mut usage) => {
                    if usage.window.is_none() {
                        usage.window = st.room.context.get(&agent).and_then(|c| c.window);
                    }
                    usage.prompt_chars = sections;
                    st.room.context.insert(agent, usage);
                    context_changed = true;
                    self.emit_context(st, agent, None);
                }
                AgentEvent::ContextReport(report) => {
                    unmeasured = false;
                    st.room.context.entry(agent).or_default().prompt_chars = sections;
                    self.apply_context_report(st, agent, *report);
                    context_changed = true;
                }
                AgentEvent::Delta(_) | AgentEvent::Limits(_) | AgentEvent::Usage(_) | AgentEvent::Terminal(_)
                | AgentEvent::Image(_) => {}
                AgentEvent::Context { used, window } => {
                    let c = st.room.context.entry(agent).or_insert(ContextUsage::default());
                    let before = *c;
                    c.prompt_chars = sections;
                    if let Some(u) = used {
                        c.used = u;
                        unmeasured = false;
                    }
                    if window.is_some() || is_freehand {
                        c.window = window;
                    }
                    context_changed = true;
                    // Ход бывает долгим: шкала в окне идёт за ним, а не ждёт его конца.
                    if *c != before {
                        self.emit_context(st, agent, None);
                    }
                }
                // Отказ от сжатия CLI пишет обычным текстом: это причина, а не реплика.
                AgentEvent::Text(t) if compacting => refusal = Some(redact(t)),
                AgentEvent::Text(t) => {
                    let t = redact(t);
                    let t = if pair_review { crate::pair::display_review(&t).unwrap_or(t) } else { t };
                    // Ответ об отказе сети приходит также в result.is_error и при выходе CLI.
                    if claude_cli && t.starts_with("API Error: Request blocked before it reached Anthropic") {
                        typing.clear();
                        claude_error = Some(t);
                        continue;
                    }
                    // При успешном повторе ответ заменяет временный отказ.
                    claude_error = None;
                    first_text_ms.get_or_insert_with(|| started.elapsed().as_millis() as u64);
                    accepted = true;
                    self.previews.lock().unwrap().remove(&(room_id.clone(), agent));
                    typing.clear();
                    pending_preview = false;
                    next_preview = tokio::time::Instant::now();
                    // Codex публикует промежуточные реплики как обычный текст.
                    // Только последнее сообщение может передать задачу другому агенту.
                    if agent == AgentId::Codex {
                        reply_start = said.len();
                    }
                    said.push_str(&t);
                    said.push('\n');
                    if let Some(signals) = st.workflow_turn.as_mut()
                        && signals.failure.is_none()
                        && has_workflow_question(&t)
                    {
                        signals.failure = Some("Агент попросил уточнение. Откройте чат запуска, чтобы прочитать вопрос.".into());
                    }
                    self.push_with(st, agent.into(), MessageKind::Chat, t, std::mem::take(&mut pictures));
                }
                // О наших инструментах Mecode уже написал сам, словами вместо имён и номеров.
                AgentEvent::Progress(a) | AgentEvent::Activity(a) if computer::own_call(&a) => {}
                AgentEvent::Progress(a) => {
                    self.emit(Event::AgentProgress { room_id: room_id.clone(), agent, text: redact(a) });
                }
                AgentEvent::Plan(change) => self.change_plan(&room_id, agent, change, &redact),
                AgentEvent::Activity(a) => {
                    let a = redact(a);
                    self.note_activity(st, agent, &a);
                    self.push(st, agent.into(), MessageKind::Activity, a);
                }
                AgentEvent::Warning(text) => {
                    let text = redact(text);
                    // Repeated CLI launches in one conversation can emit this on every turn.
                    let author = Author::from(agent);
                    if !st.messages.iter().rev().take_while(|m| m.kind != MessageKind::Clear)
                        .any(|m| m.author == author && m.kind == MessageKind::Activity && m.text == text)
                    {
                        self.push(st, author, MessageKind::Activity, text);
                    }
                }
                // Codex продолжает отвечать и без команд. Объяснение нужно одно и под ответом, рядом с кнопкой.
                AgentEvent::Error(e) if e == agents::codex::SANDBOX_BROKEN => sandbox_broken = true,
                AgentEvent::Error(e) => {
                    let e = redact(e);
                    if claude_cli && e.starts_with("API Error:") {
                        if typing.trim() == e.trim() {
                            typing.clear();
                        }
                        claude_error = Some(e);
                        continue;
                    }
                    provider_error = Some(e.clone());
                    if let Some(signals) = st.workflow_turn.as_mut() {
                        signals.failure = Some(e.clone());
                    }
                    self.push(st, agent.into(), MessageKind::Error, e);
                }
            }
        }

        self.previews.lock().unwrap().remove(&(room_id.clone(), agent));
        drop(erx);
        let mut failure = match task.await {
            Ok(_) if model_unavailable && said.trim().is_empty() && provider_error.is_none() =>
                Some(agents::chat_api::MODEL_NOT_READY.into()),
            Ok(Ok(())) => claude_error,
            Ok(Err(e)) => {
                let detail = redact(format!("{e:#}"));
                Some(match claude_error {
                    Some(diagnostic) if e.is::<agents::CliExit>() => diagnostic,
                    // Причину агент уже назвал, код выхода ничего не добавит.
                    None if e.is::<agents::CliExit>() && provider_error.is_some() => provider_error.clone().unwrap_or(detail),
                    Some(diagnostic) if !detail.contains(&diagnostic) => format!("{diagnostic}\n{detail}"),
                    _ => detail,
                })
            }
            Err(e) => Some(format!("сбой задачи: {e}")),
        };
        if compacting {
            typing.clear();
            if !compacted && failure.is_none() && provider_error.is_none() && !token.is_cancelled() {
                failure = Some(commands::compaction_refused(&provider_name, refusal.as_deref()));
            }
        }
        if !typing.trim().is_empty() {
            if let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id) {
                self.push_with(st, agent.into(), MessageKind::Chat, format!("Неполный ответ\n\n{}", redact(typing)),
                    std::mem::take(&mut pictures));
            }
            if failure.is_none() && provider_error.is_none() && !token.is_cancelled() {
                failure = Some("Поток завершился до конца ответа.".into());
            }
        }
        // Ход закончился сразу после рисования: картинка не должна пропасть.
        if !pictures.is_empty() && let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id) {
            const READY: &str = "Картинка готова.";
            if said.trim().is_empty() { said.push_str(READY); }
            self.push_with(st, agent.into(), MessageKind::Chat, READY.into(), pictures);
        }
        if sandbox_broken && let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id) {
            self.push(st, agent.into(), MessageKind::Error, agents::codex::SANDBOX_BROKEN.into());
        }
        self.console.lock().unwrap().finish_turn(&room_id, agent, token.is_cancelled(), &redact);
        // CLI не запустился или упал до ответа: возвращаем курсор, чтобы сообщение вошло в повторный ход.
        if failure.is_some() && !accepted && !token.is_cancelled()
            && let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id)
                && st.room.cursors.get(&agent).copied() == Some(cursors.1) {
                    st.room.cursors.insert(agent, cursors.0);
                }
        if let Some(task) = shots { before = tokio::time::timeout(Duration::from_secs(5), task).await.ok().and_then(Result::ok).flatten(); }
        if let Some(before) = before { self.show_changes(&room_id, agent, workspace, before, cursors.1).await; }
        let answered = failure.is_none() && provider_error.is_none() && !token.is_cancelled() && !said.trim().is_empty();
        if answered && !compacted && let Some(mut state) = prompt_state
            && let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id)
            && let Some(id) = st.room.sessions.get(&agent).cloned() {
            state.session = id;
            st.room.agent_prompts.insert(agent, state);
        }
        let mut prompt_chars = prompt_counts.filter(|_| answered);
        if answered && let Some(mut receipt) = codex_receipt {
            prompt_chars = Some(receipt.counts);
            if !compacted && let Some(id) = confirmed_session.filter(|id| !id.is_empty())
                && (receipt.state.session.is_empty() || receipt.state.session == id)
                && let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id)
                && st.room.sessions.get(&agent) == Some(&id) {
                receipt.state.session = id;
                st.room.codex_prompt = Some(receipt.state);
            }
        }
        self.record_tokens(
            &room_id,
            agent,
            PromptMetrics { prompt_tokens, prompt_chars },
            &said,
            exact_usage.as_ref(),
            provider_name,
        );
        self.finish(
            &room_id,
            agent,
            TurnOutcome {
                said: if reply_start == 0 { said } else { said.split_off(reply_start) },
                failure,
                provider_error,
                first_text_ms,
                cancelled: token.is_cancelled(),
                context_changed,
            },
        );
        if compacted && unmeasured && agent == AgentId::Claude {
            self.remeasure_claude(&room_id).await;
        }
    }
}

/// Итог завершившегося хода агента.
pub(crate) struct TurnOutcome {
    pub(crate) said: String,
    pub(crate) failure: Option<String>,
    pub(crate) provider_error: Option<String>,
    pub(crate) first_text_ms: Option<u64>,
    pub(crate) cancelled: bool,
    pub(crate) context_changed: bool,
}

impl Hub {
    pub(crate) fn finish(self: &Arc<Self>, room_id: &str, agent: AgentId, outcome: TurnOutcome) {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let error_only = outcome.provider_error.clone().filter(|_| outcome.said.trim().is_empty());
        let status = Self::turn_status(outcome.cancelled, &outcome.failure, &error_only);
        turns.running -= 1;
        let mut stumbled = false;
        let limited = status == crate::runs::RunStatus::Failed
            && [&outcome.failure, &error_only].into_iter().flatten().any(|text| after_limit::spent(text));
        let next = rooms.get(room_id).filter(|_| limited).and_then(|st| self.next_connection(st, agent));
        if limited {
            self.refuse_account(agent, room_id);
            self.recheck_accounts(agent);
        }
        if let Some(st) = rooms.get_mut(room_id) {
            // Решаем до разбора хода: режимам нужно знать, что их шаг повторится сам.
            if next.is_some() { self.drop_waiting(st, &mut turns, agent); }
            if limited && next.is_none() { self.wait_for_limit(st, agent); } else if status == crate::runs::RunStatus::Ok { st.limit_tries.remove(&agent); }
            if !self.finish_room_turn(st, &mut turns, agent, outcome) {
                turns.halt(room_id, Some(agent));
                stumbled = true;
            } else if let Some(who) = turns.halted.get_mut(room_id) {
                // Прошлый ход этого агента сорвался или его прервало новое сообщение, а теперь он ответил.
                who.remove(&Some(agent));
            }
        }
        // Автопилот повторит шаг сам, команда работает отдельно от чата, а прерванному ходу человек уже отправил замену:
        // соседи их дождутся.
        let goes_on = next.is_some() || turns.waiting.iter().any(|(id, next)| id == room_id && *next == agent)
            || rooms.get(room_id).is_some_and(|st| !st.room.teams.is_empty() || st.room.resume.is_some()
                || st.room.persistent.as_ref().is_some_and(crate::persistent::PersistentRun::retrying));
        if matches!(status, crate::runs::RunStatus::Failed | crate::runs::RunStatus::Canceled) && !goes_on {
            turns.cut.push(room_id.to_string());
        }
        if stumbled && !goes_on { self.hold_cycle(&mut rooms, &mut turns, room_id, agent, status, limited); }
        // Удалённый чат тоже освобождает слот, когда его процесс остановился.
        self.pass_on(rooms, turns, room_id);
        if let Some(next) = next { self.hand_over(room_id, agent, next); }
    }

    /// `true` — агент ответил или режим продолжает работу сам. `false` — дальше чату нужен человек.
    pub(crate) fn finish_room_turn(
        self: &Arc<Self>,
        st: &mut RoomState,
        turns: &mut TurnQueue,
        agent: AgentId,
        outcome: TurnOutcome,
    ) -> bool {
        let TurnOutcome { said, failure, provider_error, first_text_ms, cancelled, context_changed } = outcome;
        // Сжатие контекста в журнал запусков не попадает: ответом оно не считается.
        let mut answered = st.run_ids.contains_key(&agent) && !has_workflow_question(&said);
        st.running.remove(&agent);
        st.room.in_flight.retain(|a| *a != agent);
        let shown = provider_error.is_some() && provider_error == failure;
        // Ход без текста, закончившийся ошибкой провайдера (401, лимит), — сбойный:
        // иначе журнал запусков показывает «ok», и повтор из журнала недоступен.
        let error_only = provider_error.filter(|_| said.trim().is_empty());
        let status = Self::turn_status(cancelled, &failure, &error_only);
        self.settle_links(st, agent, status);
        self.end_run(st, agent, status, failure.clone().or(error_only), first_text_ms);
        if context_changed {
            self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        }
        if let Some(f) = failure.as_ref().filter(|_| !shown) {
            self.push(st, agent.into(), MessageKind::Error, f.clone());
        }
        self.keep_plan(st, agent);
        self.emit(Event::AgentStatus { room_id: st.room.id.clone(), agent, busy: false });
        // Переданное, но не прочитанное сообщение не теряется: ему достаётся следующий ход.
        let read = st.room.cursors.get(&agent).copied().unwrap_or(0);
        if st.open.remove(&agent).is_some_and(|open| open.passed > read) && !cancelled {
            self.queue_turn(turns, &st.room.id, agent);
            if !st.room.queued.contains(&agent) {
                st.room.queued.push(agent);
            }
        }
        if let Some(signals) = st.workflow_turn.take() {
            let outcome = match (cancelled, signals.failure.or(failure)) {
                (true, _) => WorkflowOutcome::Canceled,
                (false, Some(error)) => WorkflowOutcome::Failed(error),
                (false, None) => WorkflowOutcome::Completed,
            };
            let _ = signals.outcome.send(outcome);
        }
        if self.finish_persistent_turn(st, turns, agent, status, &said) {
            return st.room.persistent.as_ref().is_some_and(|run| run.active() || run.status == crate::persistent::PersistentStatus::Done);
        }
        if self.finish_pair_turn(st, turns, agent, status, &said) {
            return st.room.pair.as_ref().is_some_and(|run| !run.hold && run.stage != crate::pair::PairStage::Stopped);
        }
        self.note_reply(st, agent, status, &said);
        if st.room.resume.is_some() { self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) }); }
        if cancelled || st.room.workflow || status == crate::runs::RunStatus::Failed {
            if let Err(e) = self.store.save_room(&st.room) {
                tracing::error!("не удалось сохранить комнату: {e}");
            }
            return false;
        }

        let preferences = self.preferences();
        let max_agent_hops = preferences.max_agent_hops;
        for other in router::agent_targets(agent, &said, &preferences.acp_profiles).into_iter()
            .filter(|&other| st.room.shtab_direct.is_none() && self.agent_enabled(&preferences, other)) {
            if st.hops >= max_agent_hops {
                self.push(
                    st,
                    Author::System,
                    MessageKind::Chat,
                    format!(
                        "Агенты обменялись {} сообщениями подряд. Пауза до вашего ответа.",
                        max_agent_hops
                    ),
                );
                answered = false;
                break;
            }
            st.hops += 1;
            self.queue_turn(turns, &st.room.id, other);
            if !st.room.queued.contains(&other) {
                st.room.queued.push(other);
            }
        }
        if let Err(e) = self.store.save_room(&st.room) {
            tracing::error!("не удалось сохранить комнату: {e}");
        }
        self.resume_after_reply(st, turns);
        answered
    }
}
