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
        let (_, _, project) = codex_prompt::project_context(&room, &preferences, &[]);
        let mut options = preferences.provider_options.clone();
        options.claude_chrome = false;
        let spec = TurnSpec {
            agent: AGENT,
            task: Task::Reply,
            session: Some(session),
            prompt: String::new(),
            system: self.full_system(AGENT, &preferences, &project, room.workflow),
            settings: room.agents.get(&AGENT).cloned().unwrap_or_else(|| preferences.room_agent_defaults(AGENT)),
            images: Vec::new(),
            extra_dirs: Vec::new(),
            launch_retries: 0,
            options,
            env: preferences.environment.for_workspace(&room.workspace),
            mcp_servers: Vec::new(),
            workspace: room.workspace,
        };
        let cfg = self.room_config(room_id, &preferences, AGENT);
        agents::claude_context::report(&cfg.claude, &spec).await
    }
}
