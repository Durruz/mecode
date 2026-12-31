//! Действия команд чата, которые обращаются к сессии одного агента: сжать, забыть, спросить в сторону.
use super::turns::{PromptMetrics, TurnProvider};
use super::*;

pub(super) const NATIVE: [AgentId; 2] = [AgentId::Claude, AgentId::Codex];
pub(super) const CODEX_SERVER_NEEDED: &str =
    "Codex не открыл свою сессию. Проверьте вход и обновите Codex CLI. Если в настройках заданы переменные окружения, эта команда с Codex не работает.";
const ASIDE_LIMIT: Duration = Duration::from_secs(300);
fn aside_rules() -> &'static str {
    say("Это короткий вопрос в сторону от основной задачи. Ответь сразу и кратко, без инструментов и без правок. \
Основную задачу не продолжай.\n\nВопрос: ",
        "This is a quick question on the side, separate from the main task. Answer right away and briefly, without tools or edits. \
        Do not continue the main task.\n\nQuestion: ")
}

pub(super) fn thousands(n: u64) -> String {
    let digits = n.to_string();
    digits.bytes().enumerate().fold(String::new(), |mut out, (i, digit)| {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit as char);
        out
    })
}

pub(super) fn compaction_refused(name: &str, reason: Option<&str>) -> String {
    match reason {
        Some(text) if text.contains("essages to compact") => {
            format!("{name}: сжимать пока нечего, в контексте слишком мало сообщений.")
        }
        Some(text) => format!("{name}: сжать контекст не удалось. {text}"),
        None => format!("{name}: сжать контекст не удалось. Повторите или нажмите «Сжать контекст» в меню чата."),
    }
}

impl Hub {
    fn profile_name(&self, preferences: &Preferences, agent: AgentId) -> String {
        preferences.acp_profiles.get(agent).map_or_else(|| agent.display().to_string(), |profile| profile.name.clone())
    }

    /// Команда к сессии агента, пока он сам отвечает или ждёт очереди, испортила бы его ход.
    fn ensure_idle(&self, st: &RoomState, agent: AgentId, name: &str) -> anyhow::Result<()> {
        let waiting = self.turns.lock().unwrap().waiting.iter().any(|(id, a)| *id == st.room.id && *a == agent);
        anyhow::ensure!(!st.running.contains_key(&agent) && !waiting, "{name} сейчас занят. Дождитесь ответа или остановите его.");
        anyhow::ensure!(
            !st.room.persistent.as_ref().is_some_and(|run| run.agent == agent && run.active()),
            "{name} работает над постоянной целью. Сначала поставьте её на паузу."
        );
        Ok(())
    }

    /// Запуск с теми же правилами и инструментами, что у обычного хода: провайдер берёт разговор из кэша.
    fn session_spec(&self, st: &RoomState, room: &Room, agent: AgentId, preferences: &Preferences, task: Task, prompt: String) -> TurnSpec {
        let last = st.messages.iter().rev().find(|m| m.author == Author::User && m.kind == MessageKind::Chat);
        let recent: Vec<&Message> = last.into_iter().collect();
        let (project, _, current) = codex_prompt::project_context(room, preferences, &recent);
        let mut settings = room.agents.get(&agent).cloned().unwrap_or_else(|| preferences.room_agent_defaults(agent));
        if let Some(maximum) = preferences.project_permission(&room.workspace, agent)
            && maximum.strictness() < settings.permission.strictness()
        {
            settings.permission = maximum;
        }
        if task == Task::Aside {
            settings.permission = Permission::Read;
        }
        settings.drop_auto();
        TurnSpec {
            inline_rules: false, pair_review: false,
            agent,
            task,
            workspace: room.workspace.clone(),
            session: room.sessions.get(&agent).cloned(),
            prompt,
            system: if agent == AgentId::Codex { String::new() } else { self.agent_rules(agent, preferences, room, &recent) + &current },
            settings,
            images: Vec::new(),
            extra_dirs: project.folders.iter().map(PathBuf::from).filter(|path| path.is_dir()).collect(),
            launch_retries: preferences.provider_start_retries,
            options: preferences.provider_options.clone(),
            env: preferences.environment.for_workspace(&room.workspace),
            mcp_servers: preferences.mcp_servers.enabled_servers().into_iter().map(|s| s.into()).collect(),
        }
    }

    /// Claude Code и Codex сжимают свои сессии сами: это точнее сводки Mecode. Без `only` — все, кто отвечал в чате.
    pub fn compact_sessions(self: &Arc<Self>, room_id: &str, only: Option<AgentId>, wish: &str) -> anyhow::Result<Room> {
        let wish = wish.trim();
        anyhow::ensure!(wish.chars().count() <= 4000, "Пожелание длиннее 4000 символов");
        let preferences = self.preferences();
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария контекст сжимать нельзя");
        let mut chosen = Vec::new();
        for agent in NATIVE.into_iter().filter(|agent| only.is_none_or(|only| only == *agent)) {
            self.prepare_cli_session(&mut st.room, agent);
            if !st.room.sessions.contains_key(&agent) || !self.agent_enabled(&preferences, agent) {
                continue;
            }
            self.ensure_idle(st, agent, agent.display())?;
            if let Some(reason) = self.cli_block_reason(agent, room_id) {
                anyhow::bail!("{} · {reason}", agent.display());
            }
            chosen.push(agent);
        }
        anyhow::ensure!(!chosen.is_empty(), "Сжимать пока нечего: {} в этом чате ещё не отвечал.",
            only.map_or("никто из агентов", |agent| agent.display()));
        for agent in chosen {
            let spec = self.session_spec(st, &st.room, agent, &preferences, Task::Compact, wish.to_owned());
            if agent == AgentId::Codex {
                // Правила Mecode могли остаться в сжатой части: следующий ход пришлёт их заново.
                st.room.codex_prompt = None;
            }
            let token = CancellationToken::new();
            st.running.insert(agent, token.clone());
            self.turns.lock().unwrap().running += 1;
            self.emit(Event::AgentStatus { room_id: room_id.into(), agent, busy: true });
            self.emit(Event::AgentProgress { room_id: room_id.into(), agent, text: "Сжимает контекст…".into() });
            let cursor = st.room.cursors.get(&agent).copied().unwrap_or(0);
            let cfg = self.room_config(room_id, &preferences, agent);
            let provider = TurnProvider::cli(agent, preferences.provider_options.claude_keep_open);
            let (hub, id) = (Arc::clone(self), room_id.to_owned());
            tokio::spawn(async move { hub.run(id, spec, token, (cursor, cursor), cfg, provider).await });
        }
        self.store.save_room(&st.room)?;
        Ok(st.room.clone())
    }

    /// Один агент начинает с чистого листа. История чата и память остальных агентов остаются.
    pub fn reset_agent(&self, room_id: &str, agent: AgentId) -> anyhow::Result<Room> {
        self.check_profile(agent)?;
        let name = self.profile_name(&self.preferences(), agent);
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария контекст очищать нельзя");
        self.ensure_idle(st, agent, &name)?;
        let marker = self.push(st, agent.into(), MessageKind::Compact,
            format!("{name}: разговор до этого места забыт. Остальные агенты его помнят"));
        st.room.sessions.remove(&agent);
        st.room.context.remove(&agent);
        st.room.cursors.insert(agent, marker.seq);
        st.room.forgot.insert(agent, marker.seq);
        match agent {
            AgentId::Codex => st.room.codex_prompt = None,
            AgentId::Claude => self.claude_live.forget_room(room_id),
            _ => {}
        }
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(st.room.clone())
    }

    /// Запрос мимо чата: копия сессии или разовый вопрос без неё.
    pub(super) fn launch_aside(self: &Arc<Self>, spec: TurnSpec, cfg: Config, tx: mpsc::Sender<AgentEvent>, token: CancellationToken) -> tokio::task::JoinHandle<anyhow::Result<()>> {
        let hub = Arc::clone(self);
        tokio::spawn(async move {
            if spec.agent == AgentId::Codex {
                return hub.codex_servers.run(&cfg.codex, &spec, None, None, &tx, &token).await
                    .unwrap_or_else(|| Err(anyhow::anyhow!(CODEX_SERVER_NEEDED)));
            }
            agents::run_turn(&cfg, spec, tx, token).await
        })
    }

    /// Ответ на вопрос в сторону. Его даёт временная копия сессии: ни чат, ни контекст агента не меняются.
    pub async fn aside(self: &Arc<Self>, room_id: &str, agent: AgentId, question: &str) -> anyhow::Result<String> {
        self.aside_with_preview(room_id, agent, question, None).await
    }

    /// Предпросмотр получает только автор запроса, даже если на чат подписаны другие окна.
    pub async fn aside_with_preview(
        self: &Arc<Self>, room_id: &str, agent: AgentId, question: &str,
        preview: Option<tokio::sync::watch::Sender<String>>,
    ) -> anyhow::Result<String> {
        let question = question.trim();
        anyhow::ensure!(!question.is_empty() && question.chars().count() <= 8000, "Напишите вопрос до 8000 символов");
        anyhow::ensure!(NATIVE.contains(&agent), "На вопрос в сторону отвечают только Claude и Codex");
        let preferences = self.preferences();
        anyhow::ensure!(self.agent_enabled(&preferences, agent), "{} отключён в настройках", agent.display());
        let spec = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            // Копия: смена аккаунта для вопроса не должна сбрасывать сессию чата.
            let mut room = st.room.clone();
            self.prepare_cli_session(&mut room, agent);
            self.session_spec(st, &room, agent, &preferences, Task::Aside, format!("{}{question}", aside_rules()))
        };
        if let Some(reason) = self.cli_block_reason(agent, room_id) {
            anyhow::bail!("{} · {reason}", agent.display());
        }
        let cfg = self.room_config(room_id, &preferences, agent);
        let secrets: Vec<String> = spec.env.iter().map(|(_, value)| value.clone()).filter(|value| value.len() >= 4).collect();
        let prompt_tokens = crate::tokens::estimate_tokens(&spec.prompt);
        let token = CancellationToken::new();
        // Закрытый вопрос останавливает и агента: запрос из окна прерывается вместе с этой функцией.
        let _stop = token.clone().drop_guard();
        let (tx, mut rx) = mpsc::channel(256);
        let work = self.launch_aside(spec, cfg, tx, token);
        // Не показываем незаконченный секрет на границе фрагментов потока.
        let preview = preview.filter(|_| secrets.is_empty());
        let (mut said, mut error, mut usage) = (String::new(), None, None);
        let mut typing = String::new();
        let events = async {
            while let Some(event) = rx.recv().await {
                match event {
                    AgentEvent::Delta(chunk) if preview.is_some() && typing.len() < 64 * 1024 => {
                        typing.push_str(&chunk);
                        if let Some(tx) = &preview {
                            tx.send_replace(typing.clone());
                        }
                    }
                    AgentEvent::Text(text) => {
                        if !said.is_empty() { said.push_str("\n\n"); }
                        said.push_str(&text);
                        if let Some(tx) = &preview {
                            tx.send_replace(said.clone());
                            typing = format!("{said}\n\n");
                        }
                    }
                    AgentEvent::Error(text) => error = Some(text),
                    AgentEvent::Usage(value) => usage = Some(value),
                    AgentEvent::Limits(limits) => self.room_limits(room_id, agent, *limits),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(ASIDE_LIMIT, events).await.map_err(|_| anyhow::anyhow!("{} не ответил за 5 минут", agent.display()))?;
        let result = work.await?;
        let answer = secrets.iter().fold(said, |text, secret| text.replace(secret.as_str(), "•••"));
        self.record_tokens(room_id, agent, PromptMetrics { prompt_tokens, prompt_chars: None }, &answer,
            usage.as_ref(), agent.display().to_string());
        if answer.trim().is_empty() {
            result?;
            anyhow::bail!("{}", error.unwrap_or_else(|| format!("{} ничего не ответил", agent.display())));
        }
        Ok(answer)
    }
}
