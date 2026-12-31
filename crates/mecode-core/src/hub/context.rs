//! Подробности заполнения контекста по запросу пользователя.
use super::*;
use crate::model::ContextReport;

impl Hub {
    /// Чем занято окно Claude в этом чате. Считает сам Claude Code, без запроса к модели.
    pub async fn claude_context(&self, room_id: &str) -> anyhow::Result<ContextReport> {
        const AGENT: AgentId = AgentId::Claude;
        // Каждый подсчёт запускает CLI: несколько открытых окон не должны делать это одновременно.
        let _one = self.context_probe.lock().await;
        let preferences = self.preferences();
        let mut room = self.rooms.lock().unwrap().get(room_id).context("комната не найдена")?.room.clone();
        // Сессия другого аккаунта этому CLI недоступна.
        self.prepare_cli_session(&mut room, AGENT);
        let session = room.sessions.get(&AGENT).cloned().context("Разбивка появится после следующего ответа Claude.")?;
        // Открытый процесс отвечает сразу. Отдельный запуск нужен, только если его нет или он занят ходом.
        if let Some(report) = self.claude_live.measure(room_id, &session).await {
            return Ok(report);
        }
        let (_, _, project) = codex_prompt::project_context(&room, &preferences, &[]);
        let mut options = preferences.provider_options.clone();
        options.claude_chrome = false;
        let spec = TurnSpec {
            inline_rules: false, pair_review: false,
            agent: AGENT,
            task: Task::Reply,
            session: Some(session),
            prompt: String::new(),
            system: self.agent_rules(AGENT, &preferences, &room, &[]) + &project,
            settings: room.agents.get(&AGENT).cloned().unwrap_or_else(|| preferences.room_agent_defaults(AGENT)),
            images: Vec::new(),
            extra_dirs: Vec::new(),
            launch_retries: 0,
            options,
            env: preferences.environment.for_workspace(&room.workspace),
            mcp_servers: Vec::new(),
            workspace: room.workspace,
        };
        let mut spec = spec;
        spec.settings.drop_auto();
        let cfg = self.room_config(room_id, &preferences, AGENT);
        agents::claude_context::report(&cfg.claude, &spec).await
    }

    pub(super) fn emit_context(&self, st: &RoomState, agent: AgentId, report: Option<ContextReport>) {
        let Some(usage) = st.room.context.get(&agent).copied() else { return };
        self.emit(Event::ContextUpdated { room_id: st.room.id.clone(), agent, usage, report: report.map(Box::new) });
    }

    pub(super) fn apply_context_report(&self, st: &mut RoomState, agent: AgentId, report: ContextReport) {
        // Окно модели бывает больше порога сжатия, который назвал CLI, поэтому известное окно не уменьшаем.
        let usage = st.room.context.entry(agent).or_default();
        *usage = ContextUsage { prompt_chars: usage.prompt_chars, used: report.used, window: usage.window.or(Some(report.window)), ..Default::default() };
        self.emit_context(st, agent, Some(report));
    }

    /// После сжатия, за которым не было запроса к модели, размер контекста сообщает только подсчёт.
    pub(super) async fn remeasure_claude(&self, room_id: &str) {
        const AGENT: AgentId = AgentId::Claude;
        let report = self.claude_context(room_id).await;
        let mut rooms = self.rooms.lock().unwrap();
        // Новый ход уже сообщит размер сам.
        let Some(st) = rooms.get_mut(room_id).filter(|st| !st.running.contains_key(&AGENT)) else { return };
        match report {
            Ok(report) => self.apply_context_report(st, AGENT, report),
            Err(error) => {
                tracing::warn!("размер контекста после сжатия неизвестен: {error:#}");
                // Прежнее число уже неверно: лучше показать, что данных нет.
                st.room.context.remove(&AGENT);
                self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
            }
        }
        let _ = self.store.save_room(&st.room);
    }
}
