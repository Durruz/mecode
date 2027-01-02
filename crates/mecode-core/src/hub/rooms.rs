use super::*;

impl Hub {
    /// Меняет модель, рассуждение и разрешения агента в чате. Действует со следующего хода.
    pub fn set_agent(&self, room_id: &str, agent: AgentId, settings: AgentSettings) -> anyhow::Result<Room> {
        self.set_agent_access(room_id, agent, settings, false)
    }

    pub fn set_agent_access(&self, room_id: &str, agent: AgentId, settings: AgentSettings, enable_files: bool) -> anyhow::Result<Room> {
        self.check_profile(agent)?;
        settings.validate()?;
        let is_api = self.preferences().acp_profiles.get(agent).is_some_and(|p| p.chat_api.is_some() || p.claude_api.is_some());
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let mut room = st.room.clone();
        if is_api {
            room.chat_tools.retain(|&id| id != agent);
            if enable_files || settings.permission == Permission::Full {
                room.chat_tools.push(agent);
            }
        }
        // Модель выбрал человек: предлагать ступень выше подобранной больше не о чем.
        if room.agents.get(&agent).is_none_or(|old| old.model != settings.model || old.effort != settings.effort) { room.auto.remove(&agent); }
        room.agents.insert(agent, settings);
        self.store.save_room(&room)?;
        st.room = room.clone();
        self.emit(Event::RoomUpdated { room: Box::new(room.clone()) });
        Ok(room)
    }

    /// Change the two chat options atomically. Never accept permissions from a remote device.
    pub fn set_mobile_model(&self, room_id: &str, agent: AgentId, model: String, effort: String) -> anyhow::Result<()> {
        self.check_profile(agent)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let mut room = st.room.clone();
        let settings = room.agents.get_mut(&agent).context("Агент не настроен в этом чате")?;
        settings.model = model;
        settings.effort = effort;
        settings.validate()?;
        self.store.save_room(&room)?;
        st.room = room.clone();
        self.emit(Event::RoomUpdated { room: Box::new(room) });
        Ok(())
    }

    pub fn list_rooms(&self) -> Vec<RoomView> {
        let rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        let preferences = self.preferences();
        let mut out: Vec<RoomView> = rooms.values().map(|st| st.view(&turns, &preferences)).collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.room.created));
        out
    }

    pub fn room(&self, room_id: &str) -> anyhow::Result<RoomView> {
        let rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        Ok(rooms.get(room_id).context("комната не найдена")?.view(&turns, &self.preferences()))
    }

    /// Недавние сообщения пользователя: новые первыми, без повторов.
    /// Текст из личного диалога Штаба не подставляем в подсказки других чатов.
    pub fn recent_user_prompts(&self, limit: usize) -> Vec<RecentPrompt> {
        use std::cmp::Reverse;
        if limit == 0 {
            return Vec::new();
        }
        let rooms = self.rooms.lock().unwrap();
        // Если уже набрали достаточно свежих запросов, старые чаты даже не распаковываем.
        let mut candidates: Vec<_> = rooms.values().enumerate()
            .filter(|(_, st)| st.room.shtab_direct.is_none())
            .filter_map(|(i, st)| Some((Reverse(st.messages.latest_prompt?), i, st)))
            .collect();
        candidates.sort_by_key(|&(ts, _, _)| ts);
        let mut recent = BTreeMap::<_, RecentPrompt>::new();
        for (Reverse(latest), room, state) in candidates {
            if recent.len() == limit && recent.last_key_value().is_some_and(|(_, p)| p.ts > latest) {
                break;
            }
            let snapshot = state.messages.read();
            for (index, m) in snapshot.iter().enumerate().rev() {
                if m.author != Author::User || m.kind != MessageKind::Chat {
                    continue;
                }
                // При равном времени сохраняем прежний порядок обхода комнат и сообщений.
                let key = (Reverse(m.ts), room, index);
                if recent.len() == limit && recent.last_key_value().is_some_and(|(k, _)| *k <= key) {
                    continue;
                }
                let text = m.text.trim();
                if text.is_empty() {
                    continue;
                }
                let end = text.char_indices().nth(4000).map_or(text.len(), |(i, _)| i);
                let text = &text[..end];
                if let Some((&old, _)) = recent.iter().find(|(_, p)| p.text == text) {
                    if old < key {
                        continue;
                    }
                    recent.remove(&old);
                } else if recent.len() == limit {
                    recent.pop_last();
                }
                recent.insert(key, RecentPrompt { text: text.to_owned(), room_title: state.room.title.clone(), ts: m.ts });
            }
        }
        recent.into_values().collect()
    }

    pub fn messages(&self, room_id: &str) -> anyhow::Result<Vec<Message>> {
        let rooms = self.rooms.lock().unwrap();
        Ok(rooms.get(room_id).context("комната не найдена")?.messages.read().into_owned())
    }

    pub fn search_messages(&self, query: &str) -> anyhow::Result<Vec<MessageMatch>> {
        let query = query.trim();
        anyhow::ensure!((2..=200).contains(&query.chars().count()), "Введите от 2 до 200 символов");
        let query = query.to_lowercase();
        let rooms = self.rooms.lock().unwrap();
        let mut matches = Vec::new();
        for state in rooms.values() {
            let snapshot = state.messages.read();
            let room_matches = snapshot.iter().rev().filter_map(|message| {
                if message.kind != MessageKind::Chat {
                    return None;
                }
                let (line, around) = message.text.lines().find_map(|line| {
                    let lowercase = line.to_lowercase();
                    let offset = lowercase.find(&query)?;
                    Some((line, lowercase[..offset].chars().count()))
                })?;
                let start = around.saturating_sub(45);
                let mut chars = line.chars().skip(start);
                let fragment: String = chars.by_ref().take(240).collect();
                let excerpt = format!("{}{fragment}{}", if start == 0 { "" } else { "…" }, if chars.next().is_some() { "…" } else { "" });
                Some(MessageMatch {
                    room_id: state.room.id.clone(),
                    room_title: state.room.title.clone(),
                    seq: message.seq,
                    author: message.author,
                    ts: message.ts,
                    excerpt,
                })
            }).take(50);
            matches.extend(room_matches);
        }
        matches.sort_unstable_by(|a, b| b.ts.cmp(&a.ts).then_with(|| b.seq.cmp(&a.seq)).then_with(|| a.room_id.cmp(&b.room_id)));
        matches.truncate(50);
        Ok(matches)
    }

    pub fn create_room(&self, title: &str, workspace: &str) -> anyhow::Result<Room> {
        self.insert_room(self.new_room(title, PathBuf::from(workspace.trim()))?)
    }

    pub fn create_quick_room(&self, workspace: &str, reuse_empty: Option<&str>) -> anyhow::Result<Room> {
        let workspace = if workspace.trim().is_empty() {
            let workspace = self.data_dir.join("workspace");
            std::fs::create_dir_all(&workspace)?;
            workspace
        } else {
            PathBuf::from(workspace.trim())
        };
        let mut room = self.new_room("", workspace)?;
        room.title = "Новый чат".into();
        room.title_from_first_message = true;
        if let Some(id) = reuse_empty {
            let mut rooms = self.rooms.lock().unwrap();
            if let Some(state) = rooms.get_mut(id)
                && state.room.title_from_first_message
                && !state.room.workflow
                && !state.room.archived
                && state.messages.is_empty()
                && state.running.is_empty()
                && state.room.sessions.is_empty()
                && state.uploads.is_empty()
            {
                let mut updated = state.room.clone();
                if updated.workspace != room.workspace {
                    updated.chat_tools.clear();
                }
                updated.workspace = room.workspace;
                self.store.save_room(&updated)?;
                state.room = updated.clone();
                self.emit(Event::RoomUpdated { room: Box::new(updated.clone()) });
                return Ok(updated);
            }
        }
        self.insert_room(room)
    }

    pub fn create_workspace_fork(&self, source_id: &str, workspace: PathBuf) -> anyhow::Result<Room> {
        let source = self.room(source_id)?.room;
        let mut room = self.new_room("", workspace)?;
        room.title = "Новый чат".into();
        room.title_from_first_message = true;
        room.parent_id = Some(source.id);
        room.agents = source.agents;
        room.default_target = source.default_target;
        self.insert_room(room)
    }

    pub fn room_storage_path(&self, room_id: &str) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(!room_id.is_empty() && room_id.bytes().all(|byte| byte.is_ascii_alphanumeric()), "некорректный id чата");
        self.room(room_id)?;
        Ok(self.data_dir.join("rooms").join(room_id))
    }

    pub fn set_room_parent(&self, room_id: &str, parent_id: Option<String>) -> anyhow::Result<Room> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut visited = std::collections::HashSet::new();
        let mut next = parent_id.as_deref();
        while let Some(id) = next {
            anyhow::ensure!(id != room_id && visited.insert(id), "эта связь создаст цикл между чатами");
            let Some(parent) = rooms.get(id) else {
                anyhow::ensure!(Some(id) != parent_id.as_deref(), "родительский чат не найден");
                break;
            };
            next = parent.room.parent_id.as_deref();
        }
        let state = rooms.get_mut(room_id).context("чат не найден")?;
        let mut room = state.room.clone();
        room.parent_id = parent_id;
        self.store.save_room(&room)?;
        state.room = room.clone();
        self.emit(Event::RoomUpdated { room: Box::new(room.clone()) });
        Ok(room)
    }

    #[cfg(test)]
    pub(crate) fn set_agent_session_for_test(&self, room_id: &str, agent: AgentId, session: &str) {
        let mut rooms = self.rooms.lock().unwrap();
        if let Some(state) = rooms.get_mut(room_id) {
            state.room.sessions.insert(agent, session.to_string());
        }
    }

    /// Переносит чат в другую папку (проект). Работающий ход или очередь мешают переносу.
    pub fn set_room_workspace(&self, room_id: &str, workspace: PathBuf) -> anyhow::Result<Room> {
        anyhow::ensure!(workspace.is_dir(), "папка проекта не найдена");
        let workspace = workspace.canonicalize().context("не удалось открыть папку проекта")?;
        let mut rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        let state = rooms.get_mut(room_id).context("чат не найден")?;
        anyhow::ensure!(!state.room.workflow, "чат сценария перенести нельзя");
        anyhow::ensure!(
            state.running.is_empty() && !turns.waiting.iter().any(|(id, _)| id == room_id),
            "остановите агентов перед переносом чата"
        );
        let mut room = state.room.clone();
        if room.workspace == workspace {
            return Ok(room);
        }
        room.workspace = workspace;
        room.chat_tools.clear();
        // Сессии Claude Code хранятся по папке: в новом проекте он получит историю чата заново.
        let keep = |agent: &AgentId| *agent == AgentId::Codex;
        room.sessions.retain(|agent, _| keep(agent));
        room.cursors.retain(|agent, _| keep(agent));
        self.store.save_room(&room)?;
        self.claude_live.forget_room(room_id);
        state.room = room.clone();
        self.emit(Event::RoomUpdated { room: Box::new(room.clone()) });
        Ok(room)
    }

    /// One fresh CLI session per task. Never carry a session across a permission change.
    pub fn create_team_task(&self, parent: &str, title: &str, workspace: PathBuf, agent: AgentId, mut settings: AgentSettings) -> anyhow::Result<Room> {
        self.check_profile(agent)?;
        settings.validate()?;
        let source = self.room(parent)?.room;
        anyhow::ensure!(source.workflow, "Нет командного чата");
        if let Some(limit) = self.preferences().project_permission(&source.workspace, agent)
            && limit.strictness() < settings.permission.strictness() {
            settings.permission = limit;
        }
        // Работу уже раздаёт команда: второй слой помощников только умножил бы расход.
        settings.ultracode = false;
        let mut room = self.new_room(title, workspace)?;
        room.workflow = true;
        room.team_task = true;
        room.parent_id = Some(source.id);
        room.default_target = agent.into();
        room.agents.insert(agent, settings);
        // Доступ к файлам человек выбрал в настройке команды. Без этой отметки модель через API получила бы только текст.
        if self.preferences().acp_profiles.get(agent).is_some_and(|p| p.chat_api.is_some() || p.claude_api.is_some()) {
            room.chat_tools.push(agent);
        }
        self.insert_room(room)
    }

    /// Копия проекта удалена вместе с заданием: чат участника показывает файлы самого проекта.
    pub fn rehome_team_task(&self, id: &str, workspace: &Path) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let state = rooms.get_mut(id).context("Командный чат не найден")?;
        anyhow::ensure!(state.room.team_task, "Нет командного чата");
        state.room.workspace = workspace.to_owned();
        self.store.save_room(&state.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(state.room.clone()) });
        Ok(())
    }

    /// Файлы, приложенные к задаче команды. Из черновика они уходят сразу: запуск дальше живёт своей жизнью.
    pub fn claim_uploads(&self, id: &str, files: &[String]) -> anyhow::Result<Vec<Attachment>> {
        let mut rooms = self.rooms.lock().unwrap();
        let state = rooms.get_mut(id).context("комната не найдена")?;
        let attachments = state.take_uploads(files)?;
        state.uploads.retain(|key, _| !files.contains(key));
        Ok(attachments)
    }

    /// Запись режима в обычный чат: задача, начало работы, итог. Ответа ни от кого не ждёт.
    pub fn mode_message(&self, id: &str, author: Author, kind: MessageKind, text: String, attachments: Vec<Attachment>) -> anyhow::Result<Message> {
        let mut rooms = self.rooms.lock().unwrap();
        let state = rooms.get_mut(id).context("комната не найдена")?;
        let message = Message { seq: state.next_seq(), author, kind, text, ts: Utc::now(), attachments, plan: false, read_only: false, to: Vec::new() };
        self.maybe_title_room(state, &message);
        self.push_message(state, message.clone());
        Ok(message)
    }

    /// Mirror the handoff without routing mentions or scheduling another turn.
    pub fn team_message(&self, id: &str, author: Author, text: String) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let state = rooms.get_mut(id).context("Командный чат не найден")?;
        anyhow::ensure!(state.room.workflow, "Нет командного чата");
        self.push(state, author, MessageKind::Chat, text);
        Ok(())
    }

    /// `team` — служебный чат команды: в списке чатов его нет, всё видно в чате, где поставили задачу.
    pub fn create_workflow_room(&self, title: &str, source_id: &str, agent: AgentId, team: bool) -> anyhow::Result<Room> {
        self.check_profile(agent)?;
        let source = self.room(source_id)?.room;
        let mut room = self.new_room(title, source.workspace)?;
        room.parent_id = Some(source.id);
        room.workflow = true;
        room.team_task = team;
        room.agents = source.agents;
        room.default_target = agent.into();
        self.insert_room(room)
    }

    pub(crate) fn new_room(&self, title: &str, workspace: PathBuf) -> anyhow::Result<Room> {
        if !workspace.is_dir() {
            bail!("папка не найдена: {}", workspace.display());
        }
        let auto_title = title.trim().is_empty();
        let title = match title.trim() {
            "" => workspace.file_name().map_or("Новый чат".into(), |n| n.to_string_lossy().into_owned()),
            t => t.to_string(),
        };
        let preferences = self.preferences();
        Ok(Room {
            shtab_direct: None,
            persistent: None,
            pair: None,
            mode: None,
            teams: Vec::new(),
            outcome: None,
            handed: Vec::new(),
            cycle: None,
            cycle_ask: None,
            resume: None,
            moved_from: None,
            undone: Vec::new(),
            auto: HashMap::new(),
            seat: None,
            computer: false,
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            title,
            parent_id: None,
            auto_title,
            title_from_first_message: false,
            archived: false,
            archived_at: None,
            in_flight: Vec::new(),
            queued: Vec::new(),
            workflow: false,
            team_task: false,
            workspace,
            created: Utc::now(),
            default_target: preferences.resolve_chat_target(preferences.default_target),
            sessions: HashMap::new(),
            session_accounts: HashMap::new(),
            context_pins: Vec::new(),
            forgot: HashMap::new(),
            codex_prompt: None,
            agent_prompts: HashMap::new(),
            cursors: HashMap::new(),
            agents: AgentId::ALL.into_iter().chain(preferences.acp_profiles.iter().map(|(id, _)| id))
                .map(|a| (a, preferences.room_agent_defaults(a))).collect(),
            chat_tools: Vec::new(),
            context: HashMap::new(),
            compact: None,
            branch: None,
        })
    }

    pub(crate) fn insert_room(&self, room: Room) -> anyhow::Result<Room> {
        self.store.save_room(&room)?;
        let state = RoomState {
            room: room.clone(),
            messages: Default::default(),
            running: HashMap::new(),
            hops: 0,
            uploads: HashMap::new(),
            workflow_turn: None,
            run_ids: HashMap::new(),
            retry: HashMap::new(),
            open: HashMap::new(),
            linked: HashMap::new(), limit_tries: HashMap::new(), detour: None,
        };
        self.rooms.lock().unwrap().insert(room.id.clone(), state);
        self.emit(Event::RoomUpdated { room: Box::new(room.clone()) });
        Ok(room)
    }

    pub fn set_target(&self, room_id: &str, target: Target) -> anyhow::Result<()> {
        self.move_target(room_id, target, None)
    }

    /// Меняет получателя чата. `from` — агент, у которого кончился лимит: окно предложит вернуть его, сам чат обратно не перейдёт.
    pub fn move_target(&self, room_id: &str, target: Target, from: Option<AgentId>) -> anyhow::Result<()> {
        let target = self.preferences().resolve_chat_target(target);
        if let Some(agent) = target.agent() {
            self.check_profile(agent)?;
        }
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(st.room.shtab_direct.is_none_or(|agent| target.agent() == Some(agent)),
            "{}", crate::words::say("В личном чате нельзя сменить собеседника.", "You can't change the recipient in a direct chat."));
        let mut room = st.room.clone();
        room.default_target = target;
        room.moved_from = from.filter(|agent| target.agent().is_some_and(|next| next != *agent));
        // Прежний агент не возьмётся за работу сам, когда его лимит обновится: иначе ответили бы оба.
        if Self::plain_wait(&room) && target.agent().is_some_and(|next| room.resume.as_ref().is_some_and(|resume| resume.agent != next)) {
            room.resume = None;
        }
        self.store.save_room(&room)?;
        st.room = room;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(())
    }

    /// Сохраняет чат и показывает его окну.
    pub(super) fn keep_room(&self, st: &RoomState) -> anyhow::Result<()> {
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(())
    }

    pub fn rename(&self, room_id: &str, title: &str) -> anyhow::Result<Room> {
        let title = title.trim();
        if title.is_empty() {
            bail!("пустое название");
        }
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        st.room.title = title.to_string();
        st.room.auto_title = false;
        st.room.title_from_first_message = false;
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(st.room.clone())
    }

    /// Убирает чат в архив или возвращает его в список. Работающий ход продолжается.
    pub fn set_archived(self: &Arc<Self>, room_id: &str, archived: bool) -> anyhow::Result<Room> {
        let mut rooms = self.rooms.lock().unwrap();
        if archived { self.end_cycle_of(&mut rooms, &mut self.turns.lock().unwrap(), room_id, "Чат отправлен в архив"); }
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        if archived {
            let mut turns = self.turns.lock().unwrap();
            self.pause_persistent(st, &mut turns, crate::persistent::PersistentStatus::Paused, "Чат отправлен в архив");
            self.stop_pair(st, &mut turns, "Чат отправлен в архив");
            st.room.resume = None;
            self.claude_live.forget_room(room_id);
        }
        st.room.archived = archived;
        st.room.archived_at = archived.then(Utc::now);
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
        Ok(st.room.clone())
    }

    /// Удаляет комнату и её историю. Работающие агенты останавливаются.
    pub fn delete(self: &Arc<Self>, room_id: &str) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        self.end_cycle_of(&mut rooms, &mut self.turns.lock().unwrap(), room_id, "Чат удалён");
        let mut st = rooms.remove(room_id).context("комната не найдена")?;
        self.console.lock().unwrap().forget(room_id);
        let mut turns = self.turns.lock().unwrap();
        let cancelled = turns.cancel_waiting(room_id);
        for &agent in &cancelled {
            self.emit(Event::AgentQueued { room_id: room_id.to_string(), agent, queued: false });
        }
        if let Some(signals) = st.workflow_turn.take() {
            let _ = signals.outcome.send(WorkflowOutcome::Canceled);
        }
        for token in st.running.values() {
            token.cancel();
        }
        turns.cut.push(room_id.to_string());
        self.dispatch_turns(&mut rooms, &mut turns);
        drop(turns);
        drop(rooms);
        self.revoke_code_tool(room_id);
        self.cancel_code_run(room_id);
        self.claude_live.forget_room(room_id);
        self.store.delete_room(&st.room.id)?;
        crate::artifacts::remove(self, &st.room.id);
        crate::checkpoints::remove(self, &st.room.id);
        self.plans.lock().unwrap().retain(|(room, _), _| *room != st.room.id);
        self.emit(Event::RoomDeleted { room_id: st.room.id });
        // Чаты участников команды без своей задачи никому не нужны, а в списке их не видно.
        let members: Vec<String> = self.rooms.lock().unwrap().values()
            .filter(|st| st.room.team_task && st.room.parent_id.as_deref() == Some(room_id)).map(|st| st.room.id.clone()).collect();
        for id in members { let _ = self.delete(&id); }
        Ok(())
    }

    /// Только локальный клиент: произвольный путь нельзя передать через HTTP-загрузку.
    /// Не копируем оригинал, не обходим дерево и не даём доступ ко всей родительской папке.
    pub fn add_local_reference(&self, room_id: &str, path: PathBuf) -> anyhow::Result<Attachment> {
        use crate::model::{LocalReference, MAX_ATTACHMENT_BYTES};
        anyhow::ensure!(path.is_absolute(), "Нужен абсолютный путь");
        let meta = path.metadata().context("Проверьте, что файл или папка ещё доступны")?;
        let (kind, size) = if meta.is_dir() {
            (LocalReference::Folder, 0)
        } else {
            anyhow::ensure!(meta.is_file() && meta.len() > MAX_ATTACHMENT_BYTES as u64,
                "По пути прикрепляются папки и файлы больше 100 МиБ. Выберите объект заново.");
            (LocalReference::File, meta.len())
        };
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let att = Attachment { id: id.clone(), name, path, size, is_image: false, local: Some(kind) };
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "вложения в чате запуска недоступны");
        st.uploads.insert(id, PendingUpload { attachment: att.clone(), retry: None });
        Ok(att)
    }

    /// Сохраняет приложенный файл. Он уйдёт агентам с ближайшим сообщением, где указан его `id`.
    pub fn add_attachment(&self, room_id: &str, name: &str, bytes: &[u8]) -> anyhow::Result<Attachment> {
        self.upload_attachment(room_id, name, bytes, None)
    }

    /// Если окно прервало запрос до получения ответа, не передаём уже сохранённые байты заново.
    pub fn pending_upload_id(&self, room_id: &str, key: uuid::Uuid) -> anyhow::Result<Option<String>> {
        let rooms = self.rooms.lock().unwrap();
        let st = rooms.get(room_id).context("комната не найдена")?;
        Ok(st.uploads.values().find(|p| p.retry.is_some_and(|(k, _)| k == key))
            .map(|p| p.attachment.id.clone()))
    }

    pub fn upload_attachment(&self, room_id: &str, name: &str, bytes: &[u8], key: Option<uuid::Uuid>) -> anyhow::Result<Attachment> {
        use sha2::{Digest, Sha256};
        const MAX: usize = crate::model::MAX_ATTACHMENT_BYTES;
        anyhow::ensure!(!bytes.is_empty(), "пустой файл");
        anyhow::ensure!(bytes.len() <= MAX, "файл больше 100 МиБ");
        let retry = key.map(|key| {
            let mut hash = Sha256::new();
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            hash.update(bytes);
            (key, <[u8; 32]>::from(hash.finalize()))
        });
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "вложения в чате запуска недоступны");
        // Проверка и запись под одной блокировкой: первый POST мог ещё выполняться при проверке статуса.
        if let Some((key, _)) = retry
            && let Some(previous) = st.uploads.values().find(|p| p.retry.is_some_and(|(k, _)| k == key))
        {
            anyhow::ensure!(previous.retry == retry, "ключ загрузки уже занят другим файлом");
            return Ok(previous.attachment.clone());
        }
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        let att = self.store.save_attachment(room_id, &id, name, bytes)?;
        st.uploads.insert(id, PendingUpload { attachment: att.clone(), retry });
        Ok(att)
    }

    pub(crate) fn maybe_title_room(&self, st: &mut RoomState, message: &Message) {
        if !st.room.auto_title
            || (!st.room.title_from_first_message && !self.preferences.lock().unwrap().auto_title_rooms)
            || st.messages.iter().any(|previous| previous.author == Author::User)
        {
            return;
        }
        let Some(title) = title_from_message(message) else { return };
        let mut room = st.room.clone();
        room.title = title;
        room.auto_title = false;
        room.title_from_first_message = false;
        if let Err(error) = self.store.save_room(&room) {
            tracing::warn!("не удалось сохранить автоматический заголовок: {error}");
            return;
        }
        st.room = room.clone();
        self.emit(Event::RoomUpdated { room: Box::new(room) });
    }

    /// Кладёт картинку агента в папку чата: исходник лежит в папке аккаунта CLI, откуда окно файлы не берёт.
    pub(crate) fn save_agent_picture(&self, room_id: &str, picture: agents::Picture) -> anyhow::Result<Attachment> {
        use base64::Engine;
        const MAX: usize = crate::model::MAX_ATTACHMENT_BYTES;
        let (bytes, name) = match picture {
            agents::Picture::File(path) => {
                // Сетевой путь заставил бы Windows обратиться к чужому компьютеру.
                anyhow::ensure!(path.is_absolute() && !path.to_string_lossy().starts_with(r"\\"), "нужен путь на этом компьютере");
                let size = std::fs::metadata(&path).context("файл картинки не найден")?.len();
                anyhow::ensure!(size <= MAX as u64, "картинка больше 100 МиБ");
                let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                (std::fs::read(&path).context("файл картинки не читается")?, name)
            }
            agents::Picture::Base64(data) => {
                anyhow::ensure!(data.len() / 4 * 3 <= MAX, "картинка больше 100 МиБ");
                let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).context("картинка повреждена")?;
                (bytes, "picture".into())
            }
        };
        let kind = match &bytes[..] {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xFF, 0xD8, 0xFF, ..] => "jpg",
            [b'G', b'I', b'F', b'8', ..] => "gif",
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
            _ => anyhow::bail!("это не изображение PNG, JPEG, WebP или GIF"),
        };
        // Под блокировкой: у удалённого чата папка не должна появиться снова.
        let rooms = self.rooms.lock().unwrap();
        anyhow::ensure!(rooms.contains_key(room_id), "чат не найден");
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        self.store.save_attachment(room_id, &id, &format!("{}.{kind}", agents::clip(&name, 80)), &bytes)
    }

    pub(crate) fn push(&self, st: &mut RoomState, author: Author, kind: MessageKind, text: String) -> Message {
        self.push_with(st, author, kind, text, Vec::new())
    }

    pub(crate) fn push_with(&self, st: &mut RoomState, author: Author, kind: MessageKind, text: String, attachments: Vec<Attachment>) -> Message {
        let msg = Message {
            seq: st.next_seq(),
            author,
            kind,
            text,
            ts: Utc::now(),
            attachments,
            plan: false, read_only: false, to: Vec::new(),
        };
        self.push_message(st, msg.clone());
        msg
    }

    pub(crate) fn push_message(&self, st: &mut RoomState, msg: Message) {
        if let Err(err) = self.store.append_message(&st.room.id, &msg) {
            tracing::error!("не удалось сохранить сообщение: {err}");
            self.record_message(st, Message {
                author: Author::System,
                kind: MessageKind::Error,
                text: format!("Не удалось сохранить сообщение на диск. Скопируйте текст до закрытия чата.\n\n{}", msg.text),
                ..msg
            });
            return;
        }
        self.record_message(st, msg);
    }

    pub(crate) fn record_message(&self, st: &mut RoomState, msg: Message) {
        st.messages.push(msg.clone());
        self.emit(Event::Message { room_id: st.room.id.clone(), message: msg.into() });
    }

    /// Новый чат в той же папке, куда переносится история текущего (как «Hand off to new thread»).
    /// Агенты начинают новые сессии и получают историю первым сообщением.
    pub fn handoff(&self, room_id: &str, title: &str, model: Option<HandoffModel>) -> anyhow::Result<Room> {
        self.handoff_with_brief(room_id, title, model, None)
    }

    pub fn handoff_with_brief(&self, room_id: &str, title: &str, model: Option<HandoffModel>, brief: Option<&str>) -> anyhow::Result<Room> {
        if let Some(text) = brief {
            anyhow::ensure!(!text.trim().is_empty() && text.chars().count() <= 6000, "Сводка должна содержать от 1 до 6000 символов");
        }
        let (workspace, old_title, mut agents, transcript) = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            (st.room.workspace.clone(), st.room.title.clone(), st.room.agents.clone(), brief.map(str::to_owned).unwrap_or_else(|| handoff_transcript(&st.messages)))
        };
        let title = if title.trim().is_empty() { format!("{old_title} (продолжение)") } else { title.to_string() };
        let mut room = self.new_room(&title, workspace)?;
        room.parent_id = Some(room_id.to_owned());
        if let Some(selection) = model {
            self.check_profile(selection.agent)?;
            let settings = agents.entry(selection.agent).or_insert_with(|| self.preferences().room_agent_defaults(selection.agent));
            settings.model = selection.model;
            settings.effort = selection.effort;
            settings.fast = selection.fast;
            settings.validate()?;
            room.default_target = selection.agent.into();
        }
        room.agents = agents;
        let room = self.insert_room(room)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).context("комната не найдена")?;
        if !transcript.is_empty() {
            self.push(
                st,
                Author::System,
                MessageKind::Chat,
                format!("Продолжение чата «{old_title}». Краткая история:\n\n{transcript}"),
            );
        }
        Ok(st.room.clone())
    }

    /// One shared set of notes per working folder. Reuse an existing spelling of Windows paths.
    pub fn memory_scope(&self, workspace: &Path) -> String {
        let path = workspace.to_string_lossy().into_owned();
        let key = |p: &str| p.replace('\\', "/").trim_start_matches("//?/").trim_end_matches('/').to_lowercase();
        self.preferences.lock().unwrap().project_context.keys().find(|p| key(p)==key(&path)).cloned().unwrap_or(path)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_project_note(&self, room_id: &str, scope: String, id: String, text: Option<String>, pinned: bool,
                               source: Option<u64>, expected: Option<String>) -> anyhow::Result<()> {
        let room = self.room(room_id)?.room;
        anyhow::ensure!(scope == self.memory_scope(&room.workspace), "Папка проекта изменилась. Откройте память заново.");
        let mut current = self.preferences.lock().unwrap();
        let mut next = current.clone();
        let notes = &mut next.project_context.entry(scope).or_default().memory;
        let old = notes.iter().position(|n| n.id == id);
        anyhow::ensure!(old.map(|i| notes[i].text.as_str()) == expected.as_deref(), "Заметку уже изменили. Откройте память заново.");
        if let Some(text) = text {
            let text = text.trim().to_owned();
            anyhow::ensure!(!notes.iter().any(|n| n.text.trim() == text && n.id != id), "Такая заметка уже есть");
            let note = crate::model::MemoryNote { id, text, pinned, source_seq: source, author: "user".into(), updated: Some(Utc::now()) };
            if let Some(i) = old { notes[i] = note; } else { notes.push(note); }
        } else if let Some(i) = old { notes.remove(i); }
        next.save(&self.data_dir)?;
        *current = next;
        Ok(())
    }

    pub fn prompts(&self) -> Vec<SavedPrompt> {
        self.load_prompts()
    }

    pub(crate) fn load_prompts(&self) -> Vec<SavedPrompt> {
        std::fs::read_to_string(self.data_dir.join("prompts.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Создаёт (пустой `id`) или обновляет сохранённый промпт.
    pub fn save_prompt(&self, mut p: SavedPrompt) -> anyhow::Result<SavedPrompt> {
        anyhow::ensure!(!p.text.trim().is_empty(), "пустой промпт");
        let _guard = self.prompts_lock.lock().unwrap();
        let mut all = self.load_prompts();
        if p.title.trim().is_empty() {
            p.title = p.text.trim().chars().take(40).collect();
        }
        match all.iter_mut().find(|x| !p.id.is_empty() && x.id == p.id) {
            Some(x) => *x = p.clone(),
            None => {
                p.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
                all.push(p.clone());
            }
        }
        std::fs::write(self.data_dir.join("prompts.json"), serde_json::to_string_pretty(&all)?)?;
        Ok(p)
    }

    pub fn delete_prompt(&self, id: &str) -> anyhow::Result<()> {
        let _guard = self.prompts_lock.lock().unwrap();
        let mut all = self.load_prompts();
        let before = all.len();
        all.retain(|p| p.id != id);
        anyhow::ensure!(all.len() < before, "промпт не найден");
        std::fs::write(self.data_dir.join("prompts.json"), serde_json::to_string_pretty(&all)?)?;
        Ok(())
    }

    /// Ветка от сообщения: новый чат с копией истории до `seq` и без сессий агентов.
    /// Агенты получают скопированную историю в первом же ходе.
    pub fn branch(&self, room_id: &str, seq: u64, title: Option<String>) -> anyhow::Result<Room> {
        self.branch_at(room_id, seq, title, false)
    }

    /// Редактирование: предыдущие реплики остаются в ветке, выбранная становится черновиком в UI.
    pub fn branch_at(&self, room_id: &str, seq: u64, title: Option<String>, before: bool) -> anyhow::Result<Room> {
        let (workspace, origin_title, agents, target, messages) = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            let last = st.messages.last().map_or(0, |message| message.seq);
            anyhow::ensure!(seq > 0 && seq <= last, "сообщение для ветки не найдено");
            let history = st.messages.read();
            if before {
                anyhow::ensure!(history.iter().any(|m| m.seq == seq && m.author == Author::User && m.kind == MessageKind::Chat),
                    "для редактирования выберите сообщение пользователя");
            }
            let messages: Vec<Message> = history.iter().take_while(|m| m.seq < seq || (!before && m.seq == seq)).cloned().collect();
            (st.room.workspace.clone(), st.room.title.clone(), st.room.agents.clone(), st.room.default_target, messages)
        };
        let title = title.filter(|value| !value.trim().is_empty()).unwrap_or_else(|| format!("{origin_title} (ветка)"));
        let mut room = self.new_room(&title, workspace)?;
        room.parent_id = Some(room_id.to_string());
        room.default_target = target;
        room.branch = Some(crate::model::BranchOrigin { room: room_id.to_string(), seq });
        room.agents = agents;
        room.auto_title = false;
        room.title_from_first_message = false;
        let room = self.insert_room(room)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).context("комната не найдена")?;
        for message in messages {
            self.push_message(st, message);
        }
        st.room.cursors.clear();
        let _ = self.store.save_room(&st.room);
        Ok(st.room.clone())
    }
}
