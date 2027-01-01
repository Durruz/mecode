    use super::*;
    use super::compaction::{build_summary, merge_summaries};

    #[test]
    fn update_guard_blocks_queued_and_running_work() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-update-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Update demo", &dir.to_string_lossy())?;
        assert_eq!(hub.while_idle_for_update(|| hub.rooms.try_lock().is_err()), Ok(true));
        hub.turns.lock().unwrap().waiting.push_back((room.id.clone(), AgentId::Codex));
        assert!(hub.while_idle_for_update(|| panic!("must not install")).is_err());
        hub.turns.lock().unwrap().waiting.clear();
        hub.rooms.lock().unwrap().get_mut(&room.id).unwrap().running.insert(AgentId::Codex, CancellationToken::new());
        assert!(hub.while_idle_for_update(|| ()).unwrap_err().contains("Update demo"));
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn delete_connection_preserves_history_and_other_profiles() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-delete-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let id = || AgentId::AcpProfile(uuid::Uuid::new_v4());
        let (chat, legacy, claude, other) = (id(), id(), id(), id());
        let patch = serde_json::json!({"default_target": chat, "acp_profiles":{"entries":{
            chat.name(): {"name":"Bot","alias":"bot","launch":{"bin":"","args":[]},
                "chat_api":{"base_url":"http://127.0.0.1:1234/v1","models":["demo"],"keyed":false}},
            legacy.name(): {"name":"Tools","alias":"tools","launch":{"bin":"mecode:freehand","args":[]},
                "freehand_source":chat},
            claude.name(): {"name":"Claude API","alias":"bot","archived":true,"launch":{"bin":"","args":[]},
                "claude_api":{"base_url":"https://example.test","model":"test"}},
            other.name(): {"name":"Other","alias":"external","launch":{"bin":"external","args":[]}}
        }}});
        hub.patch_preferences(patch.clone())?;
        let room = hub.create_room("History", &dir.to_string_lossy())?;
        hub.set_project_permission(&room.workspace, chat, Some(Permission::Read))?;
        assert!(hub.delete_connection(AgentId::Codex).is_err());
        assert!(hub.delete_connection(other).is_err());
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&room.id).unwrap();
            hub.push(state, chat.into(), MessageKind::Chat, "History".into());
            state.running.insert(chat, CancellationToken::new());
        }
        assert!(hub.delete_connection(chat).is_err());
        hub.rooms.lock().unwrap().get_mut(&room.id).unwrap().running.remove(&chat);
        hub.turns.lock().unwrap().waiting.push_back((room.id.clone(), chat));
        assert!(hub.delete_connection(chat).is_err());
        hub.turns.lock().unwrap().waiting.clear();
        hub.delete_connection(chat)?;
        assert!(hub.delete_connection(chat).is_err());
        assert!(hub.patch_preferences(patch).is_err());
        assert!(hub.preferences().acp_profiles.get(claude).is_some());
        hub.delete_connection(claude)?;
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let prefs = hub.preferences();
        assert_eq!(prefs.acp_profiles.entries.len(), 1);
        assert!(prefs.acp_profiles.get(other).is_some());
        assert_eq!(prefs.acp_profiles.removed_names[&chat], "Bot");
        assert_eq!(prefs.acp_profiles.removed_names[&legacy], "Tools");
        assert!(prefs.project_agent_permissions.is_empty());
        assert_ne!(prefs.default_target.agent(), Some(chat));
        assert_eq!(hub.room(&room.id)?.room.default_target.agent(), Some(chat));
        assert!(!hub.agent_enabled(&prefs, chat));
        let count = hub.messages(&room.id)?.len();
        assert!(hub.send(&room.id, "@codex test", SendOptions::default()).is_err());
        assert_eq!(hub.messages(&room.id)?.len(), count);
        assert!(hub.messages(&room.id)?.iter().any(|m| m.author == chat.into() && m.text == "History"));
        hub.set_target(&room.id, Target::Codex)?;
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }


    #[test]
    pub(crate) fn parent_assignment_persists_and_rejects_cycles() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-parent-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let parent = hub.create_quick_room("", None)?;
        let child = hub.create_workspace_fork(&parent.id, parent.workspace.clone())?;
        assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
        assert!(hub.set_room_parent(&parent.id, Some(child.id.clone())).is_err());
        let next = hub.create_quick_room("", None)?;
        hub.set_room_parent(&child.id, Some(next.id.clone()))?;
        assert!(hub.room_storage_path("..").is_err());
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.room(&child.id)?.room.parent_id, Some(next.id));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn quick_chat_uses_default_workspace_and_the_first_message_for_its_title() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-quick-{}", uuid::Uuid::new_v4()));
        let chosen = dir.join("chosen");
        std::fs::create_dir_all(&chosen)?;
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(!hub.preferences().auto_title_rooms);
        let room = hub.create_quick_room("", None)?;
        assert_eq!(room.workspace, dir.join("workspace"));
        assert!(room.workspace.is_dir());
        assert_eq!(room.title, "Новый чат");
        let reused = hub.create_quick_room(&chosen.to_string_lossy(), Some(&room.id))?;
        assert_eq!(reused.id, room.id);
        assert_eq!(reused.workspace, chosen);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&room.id).unwrap();
            let first = msg(1, Author::User, "@codex\nИсправь сборку\nПодробности");
            hub.maybe_title_room(state, &first);
            hub.push_message(state, first);
            hub.maybe_title_room(state, &msg(2, Author::User, "Другая задача"));
        }
        let another = hub.create_quick_room(&dir.to_string_lossy(), Some(&room.id))?;
        assert_ne!(another.id, room.id);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let original = hub.room(&room.id)?.room;
        assert_eq!(original.title, "Исправь сборку");
        assert_eq!(original.workspace, chosen);
        assert_eq!(hub.messages(&room.id)?.len(), 1);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn handoff_applies_the_selected_model_to_the_new_room() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-handoff-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let source = hub.create_room("Source", &dir.to_string_lossy())?;
        let initial = AgentSettings { permission: crate::model::Permission::Read, ..Default::default() };
        hub.set_agent(&source.id, AgentId::Codex, initial.clone())?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&source.id).unwrap();
            hub.push(state, Author::User, MessageKind::Chat, "Original context".into());
        }
        let invalid = HandoffModel { agent: AgentId::Codex, model: "example model".into(), effort: "high".into(), fast: true };
        assert!(hub.handoff(&source.id, "", Some(invalid)).is_err());
        assert_eq!(hub.list_rooms().len(), 1);

        let model = HandoffModel { agent: AgentId::Codex, model: "example-model".into(), effort: "high".into(), fast: true };
        let next = hub.handoff(&source.id, "", Some(model))?;
        assert_eq!(next.default_target, Target::Codex);
        assert_eq!(next.agents[&AgentId::Codex], AgentSettings { model: "example-model".into(), effort: "high".into(), fast: true, ..initial.clone() });
        assert_eq!(hub.room(&source.id)?.room.agents[&AgentId::Codex], initial);
        assert!(hub.messages(&next.id)?[0].text.contains("Original context"));
        assert_eq!(hub.handoff(&source.id, "", None)?.agents[&AgentId::Codex], initial);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn limits_poll_every_fifteen_minutes_and_keep_the_cache_on_failure() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-limits-{}", uuid::Uuid::new_v4()));
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        let mut config = Config::default();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let cached_at = Utc::now();
        hub.set_limits(AgentId::Claude, Limits { plan: Some("pro".into()), account: None, error: None, note: None, accounted: None, provider: None, windows: vec![], updated_at: cached_at });

        let polling = hub.clone();
        let task = tokio::spawn(async move { polling.poll_limits().await });
        tokio::task::yield_now().await;
        let second = Duration::from_secs(1);
        tokio::time::sleep(LIMITS_REFRESH_INTERVAL - second).await;
        assert!(hub.claude_refresh.lock().await.is_none());
        assert!(hub.codex_refresh.lock().await.is_none());

        tokio::time::sleep(second * 2).await;
        let (first, has_error) = {
            let cache = hub.claude_refresh.lock().await;
            let (first, error) = cache.as_ref().unwrap();
            (*first, error.is_some())
        };
        assert!(has_error, "причина сбоя сохранена");
        assert!(hub.codex_refresh.lock().await.is_some());
        assert!(hub.refresh_provider(AgentId::Claude, first).await.is_some(), "повторный запрос получает ту же ошибку");
        assert!(hub.limits().claude.and_then(|limits| limits.error).is_some(), "ошибка видна в данных лимитов");
        assert_eq!(hub.claude_refresh.lock().await.as_ref().unwrap().0, first);

        tokio::time::sleep(LIMITS_REFRESH_INTERVAL).await;
        assert!(hub.claude_refresh.lock().await.as_ref().unwrap().0 > first);
        assert_eq!(hub.limits().claude.unwrap().updated_at, cached_at);
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    pub(crate) fn msg(seq: u64, author: Author, text: &str) -> Message {
        Message { seq, author, kind: MessageKind::Chat, text: text.into(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() }
    }

    #[test]
    pub(crate) fn prompt_lists_authors() {
        let a = msg(1, Author::User, "сделай тесты");
        let b = msg(2, Author::Codex, "@claude я беру api.rs");
        let p = format_prompt(AgentId::Claude, &[&a, &b]);
        assert!(p.contains("[user]: сделай тесты"));
        assert!(p.contains("[codex]: @claude я беру api.rs"));
        assert!(p.ends_with("Ответь как Claude."));
    }

    #[test]
    pub(crate) fn custom_instructions_are_included_on_new_and_resumed_turns() {
        let message = msg(1, Author::User, "Run tests");
        for agent in AgentId::ALL {
            for resumed in [false, true] {
                let prompt = format_turn_prompt(agent, &[&message], "Use concise answers.", resumed, None);
                assert!(prompt.contains("Use concise answers."));
                assert!(prompt.contains("[user]: Run tests"));
            }
            let prompt = format_turn_prompt(agent, &[&message], "", true, None);
            assert!(prompt.starts_with("Глобальные инструкции пользователя не заданы."));
            assert!(system_prompt(agent).contains("mecode-question"));
            assert_eq!(system_prompt(agent).contains("command descriptions"), agent == AgentId::Claude, "у команд Codex описаний нет");
            if agent == AgentId::Codex {
                assert!(prompt.contains("mecode-question"));
            }
        }
    }

    #[test]
    pub(crate) fn patch_merges_nested_fields_and_old_files_load() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_chrome": true } }))?;
        let after = hub.patch_preferences(serde_json::json!({ "provider_options": { "codex_disable_fast": true } }))?;
        assert!(after.provider_options.claude_chrome, "соседнее поле не должно сброситься");
        assert!(after.provider_options.codex_disable_fast);
        assert!(hub.patch_preferences(serde_json::json!({ "max_concurrent_agents": 0 })).is_err());
        assert_eq!(hub.preferences(), after);
        drop(hub);
        // Файл от старой версии без provider_options читается со значениями по умолчанию.
        let path = dir.join("preferences.json");
        let mut value: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        value.as_object_mut().unwrap().remove("provider_options");
        std::fs::write(&path, serde_json::to_vec(&value)?)?;
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.preferences().provider_options, crate::model::ProviderOptions::default());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn archive_round_trips_and_survives_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Архивный", &workspace)?;
        assert!(!room.archived);
        assert!(hub.set_archived(&room.id, true)?.archived);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(hub.room(&room.id)?.room.archived);
        assert!(!hub.set_archived(&room.id, false)?.archived);
        assert!(hub.set_archived("нет-такого", true).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn global_preferences_migrate_and_persist_defaults_for_new_rooms() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config { max_agent_hops: 7, ..Config::default() };
        config.codex.model = "legacy-model".into();
        let hub = Hub::new(config.clone(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let original = hub.create_room("Original", &workspace)?;
        assert_eq!(hub.preferences().max_agent_hops, 7);
        assert_eq!(original.agents[&AgentId::Codex].model, "legacy-model");
        let mut prefs = hub.preferences();
        prefs.default_target = Target::Claude;
        prefs.custom_instructions = "Соблюдай стиль проекта.".into();
        prefs.agent_defaults.codex.model = "new-model".into();
        hub.set_preferences(prefs.clone())?;
        prefs.max_concurrent_agents = Some(2);
        hub.set_preferences(prefs.clone())?;
        let invalid = Preferences { max_concurrent_agents: Some(0), ..prefs.clone() };
        assert!(hub.set_preferences(invalid).is_err());
        assert_eq!(hub.preferences(), prefs);
        drop(hub);
        let hub = Hub::new(config, &dir)?;
        let next = hub.create_room("New", &workspace)?;
        assert_eq!(hub.preferences(), prefs);
        assert_eq!(next.default_target, Target::Claude);
        assert_eq!(next.agents[&AgentId::Codex].model, "new-model");
        assert_eq!(hub.room(&original.id)?.room.agents[&AgentId::Codex].model, "legacy-model");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn environment_variables_apply_by_project_and_validate() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.set_env_var(None, "SHARED", Some("global".into()))?;
        hub.set_env_var(Some("D:/Work/App"), "SHARED", Some("project".into()))?;
        hub.set_env_var(Some("D:/Work/App"), "ONLY_APP", Some("1".into()))?;
        let env = hub.preferences().environment;
        let app = env.for_workspace(std::path::Path::new("d:/work/app/sub"));
        assert!(app.contains(&("SHARED".into(), "project".into())));
        assert!(app.contains(&("ONLY_APP".into(), "1".into())));
        let other = env.for_workspace(std::path::Path::new("D:/Work/Other"));
        assert_eq!(other, vec![("SHARED".to_string(), "global".to_string())]);
        assert!(hub.set_env_var(None, "bad name", Some("x".into())).is_err());
        assert!(!hub.preferences().environment.global.contains_key("bad name"));
        hub.set_env_var(Some("D:/Work/App"), "ONLY_APP", None)?;
        hub.set_env_var(Some("D:/Work/App"), "SHARED", None)?;
        assert!(hub.preferences().environment.projects.is_empty());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn interrupted_turn_is_reported_or_resumed_after_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config.clone(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Прерван", &workspace)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            st.room.in_flight = vec![AgentId::Claude];
            hub.store.save_room(&st.room)?;
        }
        drop(hub);
        // Без включённого возобновления: только сообщение о прерывании, очередь пуста.
        let hub = Hub::new(config.clone(), &dir)?;
        hub.recover_interrupted();
        let state = hub.room(&room.id)?;
        assert!(state.room.in_flight.is_empty());
        assert!(state.queued.is_empty() && state.busy.is_empty());
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("прерван")));
        // С включённым возобновлением агент снова ставится в очередь.
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&room.id).unwrap().room.in_flight = vec![AgentId::Claude];
        }
        let mut prefs = hub.preferences();
        prefs.resume_interrupted = true;
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        hub.recover_interrupted();
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("Продолжи")));
        assert!(hub.room(&room.id)?.busy.contains(&AgentId::Claude));
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn retention_archives_idle_and_deletes_old_archived_rooms() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let idle = hub.create_room("Старый", &workspace)?;
        let fresh = hub.create_room("Свежий", &workspace)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&idle.id).unwrap().room.created = Utc::now() - chrono::Duration::days(100);
        }
        // Правила выключены: ничего не происходит.
        hub.apply_retention();
        assert!(!hub.room(&idle.id)?.room.archived);
        hub.patch_preferences(serde_json::json!({ "retention": { "archive_after_days": 30, "delete_archived_after_days": 10 } }))?;
        hub.apply_retention();
        assert!(hub.room(&idle.id)?.room.archived, "давно неактивный чат архивируется");
        assert!(!hub.room(&fresh.id)?.room.archived);
        assert!(hub.room(&idle.id)?.room.archived_at.is_some());
        // Через 11 дней после архивации чат удаляется.
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&idle.id).unwrap().room.archived_at = Some(Utc::now() - chrono::Duration::days(11));
        }
        hub.apply_retention();
        assert!(hub.room(&idle.id).is_err(), "давно архивный чат удалён");
        assert!(hub.room(&fresh.id).is_ok());
        assert!(hub.patch_preferences(serde_json::json!({ "retention": { "archive_after_days": 0 } })).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn disabled_agent_gets_no_turns_and_cannot_disable_everyone() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        hub.patch_preferences(serde_json::json!({ "disabled_agents": ["codex"] }))?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Отключён", &workspace)?;
        hub.send(&room.id, "привет обоим", SendOptions::default())?;
        let state = hub.room(&room.id)?;
        assert!(state.busy.contains(&AgentId::Claude));
        assert!(state.queued.is_empty(), "Codex отключён и не встаёт в очередь");
        // Упоминание только отключённого агента: ходов нет, пользователь получает пояснение.
        hub.send(&room.id, "@codex ты тут?", SendOptions::default())?;
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("отключён")));
        assert!(hub.patch_preferences(serde_json::json!({ "disabled_agents": ["claude", "codex"] })).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn acp_agent_answers_in_chat_only_when_configured() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let script = dir.join("acp_mock.py");
        std::fs::write(
            &script,
            r#"
import json, sys
def send(o): sys.stdout.write(json.dumps(o) + chr(10)); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); i = m.get("id"); meth = m.get("method")
    if meth == "initialize":
        send({"jsonrpc":"2.0","id":i,"result":{"protocolVersion":1}})
    elif meth == "session/new":
        send({"jsonrpc":"2.0","id":i,"result":{"sessionId":"s-test"}})
    elif meth == "session/prompt":
        send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-test","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ACP на связи"}}}})
        send({"jsonrpc":"2.0","id":i,"result":{"stopReason":"end_turn"}})
"#,
        )?;
        let workspace = dir.to_string_lossy().into_owned();

        // Без настроенной программы ACP-агент не получает ходов.
        let hub = Hub::new(Config::default(), &dir.join("unconfigured"))?;
        let room = hub.create_room("ACP", &workspace)?;
        hub.send(&room.id, "@acp привет", SendOptions::default())?;
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("отключён")));
        assert!(hub.room(&room.id)?.busy.is_empty());
        // Настройки из интерфейса включают агента без config.json.
        let python = if cfg!(windows) { "python" } else { "python3" };
        hub.patch_preferences(serde_json::json!({ "acp_agent": { "bin": python, "args": ["-X", "utf8", "-I", script.to_string_lossy()] } }))?;
        assert!(!hub.disabled_agents(&hub.preferences()).contains(&AgentId::Acp));
        assert!(hub.patch_preferences(serde_json::json!({ "acp_agent": { "bin": "bad
name" } })).is_err());
        drop(hub);

        let mut config = Config::default();
        config.acp.bin = python.into();
        config.acp.extra_args = vec!["-X".into(), "utf8".into(), "-I".into(), script.to_string_lossy().into_owned()];
        let hub = Hub::new(config, &dir.join("configured"))?;
        let room = hub.create_room("ACP", &workspace)?;
        hub.send(&room.id, "@acp привет", SendOptions::default())?;
        let mut answered = false;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let messages = hub.messages(&room.id)?;
            if messages.iter().any(|m| m.author == Author::Acp && m.text == "ACP на связи") {
                answered = true;
                break;
            }
            if messages.iter().any(|m| m.kind == MessageKind::Error && m.text.contains("не удалось запустить")) {
                // Python не установлен: проверка невозможна на этой машине.
                answered = true;
                break;
            }
        }
        assert!(answered, "ACP-агент не ответил в чат: {:?}", hub.messages(&room.id)?.iter().map(|m| (m.author, m.kind, m.text.clone())).collect::<Vec<_>>());
        assert_eq!(hub.room(&room.id)?.room.sessions.get(&AgentId::Acp).map(String::as_str), Some("s-test"));
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn retry_upload_uses_one_copy_and_keeps_other_draft_files() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-upload-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let a = hub.create_room("A", &dir.to_string_lossy())?;
        let b = hub.create_room("B", &dir.to_string_lossy())?;
        let key = uuid::Uuid::new_v4();
        assert_eq!(hub.pending_upload_id(&a.id, key)?, None);
        let upload = |name, bytes: &[u8]| hub.upload_attachment(&a.id, name, bytes, Some(key));
        let original = upload("readme.txt", b"hello")?;
        assert_eq!(hub.pending_upload_id(&b.id, key)?, None);
        assert_eq!(upload("readme.txt", b"hello")?, original);
        assert!(upload("readme.txt", b"world").is_err());
        assert!(upload("other.txt", b"hello").is_err());
        assert_eq!(std::fs::read_dir(original.path.parent().unwrap())?.count(), 1);
        assert_eq!(std::fs::read(&original.path)?, b"hello");
        for bad in ["missing".to_string(), original.id.clone()] {
            let options = SendOptions { attachments: vec![original.id.clone(), bad], ..Default::default() };
            assert!(hub.send(&a.id, "test", options).is_err());
            assert_eq!(hub.pending_upload_id(&a.id, key)?, Some(original.id.clone()));
        }
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn freehand_profile_tracks_models_permissions_and_chat() -> anyhow::Result<()> {
        check_freehand_profile(false).await
    }

    #[tokio::test]
    async fn chat_connection_switches_modes_without_another_agent() -> anyhow::Result<()> {
        check_freehand_profile(true).await
    }

    async fn check_freehand_profile(chat_api: bool) -> anyhow::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = std::env::temp_dir().join(format!("mecode-freehand-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("FreeHand", &dir.to_string_lossy())?;
        let agent = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let legacy = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}/v1", server.local_addr()?);
        let patch = |models: Vec<&str>| serde_json::json!({"acp_profiles":{"entries":{agent.name():{
            "name":"FreeHand", "alias":"freehand", "launch":{"bin":"mecode:freehand", "args":models}
        }}}});
        assert!(hub.patch_preferences(patch(vec![])).is_err());
        if chat_api {
            hub.patch_preferences(serde_json::json!({"acp_profiles":{"entries":{
                agent.name(): {"name":"API","alias":"api","launch":{"bin":"","args":[]},
                    "chat_api":{"base_url":base,"models":["demo","from-live-catalog"],"keyed":false}},
                legacy.name(): {"name":"Old Tools","alias":"api_tools","launch":{"bin":"mecode:freehand","args":[]},
                    "freehand_source":agent}
            }}}))?;
            assert!(!hub.providers().into_iter().find(|p| p.id == legacy).unwrap().enabled);
            hub.set_target(&room.id, legacy.into())?;
            assert_eq!(hub.room(&room.id)?.room.default_target, agent.into());
        } else {
            hub.patch_preferences(patch(vec!["first"]))?;
            hub.patch_preferences(patch(vec!["demo"]))?;
        }
        let profile = hub.providers().into_iter().find(|p| p.id == agent).unwrap();
        assert!(profile.enabled && profile.capabilities.models);
        assert_eq!(profile.freehand, !chat_api);
        assert_eq!(profile.visible_models.unwrap(), if chat_api { vec!["demo","from-live-catalog"] } else { vec!["demo"] });
        let expected = if chat_api {
            vec![Permission::Read, Permission::Edits, Permission::Auto, Permission::Full]
        } else {
            vec![Permission::Read, Permission::Full]
        };
        assert_eq!(profile.capabilities.permissions, expected);
        if chat_api {
            hub.patch_preferences(serde_json::json!({"agent_defaults":{"acp":{"permission":"full"}}}))?;
            let fresh = hub.create_room("Linked API", &dir.to_string_lossy())?;
            assert_eq!(fresh.agents[&agent].permission, Permission::Read);
        }
        let settings = |permission| AgentSettings { permission, model: "from-live-catalog".into(), ..Default::default() };
        hub.set_agent(&room.id, agent, settings(Permission::Full))?;
        hub.set_project_permission(&dir, agent, Some(Permission::Read))?;
        let wait = || async {
            tokio::time::timeout(Duration::from_secs(15), async {
                while !hub.room(&room.id)?.busy.is_empty() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Ok::<_, anyhow::Error>(())
            }).await?
        };
        if !chat_api {
            hub.send(&room.id, "@freehand проверка", SendOptions::default())?;
            wait().await?;
            assert!(hub.messages(&room.id)?.iter().any(|m| m.kind == MessageKind::Error && m.text.contains("Полный доступ")));
            assert!(!dir.join("freehand").exists());
            hub.set_project_permission(&dir, agent, Some(Permission::Full))?;
        }
        let global_base = if chat_api { "http://127.0.0.1:1/v1".into() } else { base };
        hub.set_env_var(None, "MECODE_FREEHAND_CHAT_URL", Some(global_base))?;
        hub.set_env_var(None, "MECODE_FREEHAND_API_KEY", Some("offline-test".into()))?;
        let model = tokio::spawn(async move {
            let turns: &[bool] = if chat_api { &[false, true, false, true] } else { &[true] };
            for (index, &tools) in turns.iter().enumerate() {
                let (mut socket, _) = server.accept().await?;
                let mut request = Vec::new();
                let mut buf = [0; 4096];
                loop {
                    let size = socket.read(&mut buf).await?;
                    anyhow::ensure!(size > 0);
                    request.extend_from_slice(&buf[..size]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n")
                        && let Ok(body) = serde_json::from_slice::<serde_json::Value>(&request[end + 4..]) {
                        assert_eq!(body["model"], "from-live-catalog");
                        if chat_api && index == 0 {
                            let allowed: Vec<_> = body["tools"].as_array().unwrap().iter()
                                .map(|t| t["function"]["name"].as_str().unwrap()).collect();
                            assert_eq!(allowed, ["read_file", "list_files"]);
                        } else {
                            assert_eq!(body["tools"][0]["function"]["name"].as_str(), tools.then_some("bash"));
                        }
                        if chat_api && tools {
                            assert!(body["messages"].to_string().contains("на связи"));
                        }
                        assert_eq!(String::from_utf8_lossy(&request[..end]).contains("Bearer offline-test"), !chat_api);
                        break;
                    }
                }
                let body = r#"{"choices":[{"message":{"content":"на связи"},"finish_reason":"stop"}]}"#;
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await?;
            }
            Ok::<_, anyhow::Error>(())
        });
        if chat_api {
            hub.send(&room.id, "под ограничением проекта", SendOptions::default())?;
            wait().await?;
            assert!(!hub.room(&room.id)?.room.sessions.contains_key(&agent));
            hub.set_project_permission(&dir, agent, Some(Permission::Full))?;
        }
        let message = if chat_api { "с инструментами" } else { "@freehand привет" };
        hub.send(&room.id, message, SendOptions::default())?;
        wait().await?;
        let messages = hub.messages(&room.id)?;
        assert_eq!(messages.last().unwrap().text, "на связи");
        assert!(hub.room(&room.id)?.room.sessions.contains_key(&agent));
        if chat_api {
            let first_session = hub.room(&room.id)?.room.sessions[&agent].clone();
            hub.set_agent(&room.id, agent, settings(Permission::Read))?;
            hub.send(&room.id, "снова текст", SendOptions::default())?;
            wait().await?;
            assert!(!hub.room(&room.id)?.room.sessions.contains_key(&agent));
            hub.set_agent(&room.id, agent, settings(Permission::Full))?;
            hub.send(&room.id, "снова инструменты", SendOptions::default())?;
            wait().await?;
            assert_ne!(hub.room(&room.id)?.room.sessions[&agent], first_session);
            let workspace = dir.join("another-project");
            std::fs::create_dir(&workspace)?;
            assert!(hub.set_room_workspace(&room.id, workspace)?.chat_tools.is_empty());
        }
        model.await??;
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn named_acp_profiles_keep_independent_turns_and_sessions() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-profiles-{}", uuid::Uuid::new_v4()));
        let python = if cfg!(windows) { "python" } else { "python3" };
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("ACP", &dir.to_string_lossy())?;
        let script = dir.join("profile.py");
        std::fs::write(&script, r#"
import json, sys, time
from pathlib import Path
name = sys.argv[1]
session = "session-" + name
resumed = False
def send(**msg):
    print(json.dumps({"jsonrpc": "2.0", **msg}), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    method = m["method"]
    if method == "session/cancel":
        continue
    i = m["id"]
    if method == "initialize":
        send(id=i, result={"protocolVersion": 1, "agentCapabilities": {"sessionCapabilities": {"resume": {}}}})
    elif method == "session/new":
        send(id=i, result={"sessionId": session})
    elif method == "session/resume":
        assert m["params"]["sessionId"] == session
        resumed = True
        send(id=i, result={})
    elif method == "session/prompt":
        if not resumed:
            Path(name + ".ready").touch()
            if name == "left":
                assert json.loads(sys.stdin.readline())["method"] == "session/cancel"
                send(id=i, result={"stopReason": "cancelled"})
                continue
            while not Path("release").exists():
                time.sleep(0.01)
        text = name + (" resumed" if resumed else " answered")
        send(method="session/update", params={"sessionId": session, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}})
        send(id=i, result={"stopReason": "end_turn"})
"#)?;
        // Сохраняем профиль приложения в виде, который понимала версия с одним ACP.
        let mut legacy = serde_json::to_value(hub.preferences())?;
        legacy.as_object_mut().unwrap().remove("acp_profiles");
        drop(hub);
        std::fs::write(dir.join("preferences.json"), serde_json::to_vec(&legacy)?)?;
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(hub.preferences().acp_profiles.entries.is_empty());
        assert!(hub.room(&room.id)?.room.agents.contains_key(&AgentId::Acp));
        let left = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let right = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let launch = |name| serde_json::json!({
            "name": name, "alias": name,
            "launch": { "bin": python, "args": ["-X", "utf8", "-I", script.to_string_lossy(), name] }
        });
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": {
            left.name(): launch("left"), right.name(): launch("right"),
        } } }))?;
        assert!(hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": {
            left.name(): { "alias": "right" }
        } } })).is_err());
        assert!(hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": {
            left.name(): { "launch": { "bin": "other" } }
        } } })).is_err());
        hub.send(&room.id, "@left @right work", SendOptions::default())?;
        tokio::time::timeout(Duration::from_secs(8), async {
            while !dir.join("left.ready").is_file() || !dir.join("right.ready").is_file() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.context("оба агента должны получить промпт")?;
        hub.stop_agent(&room.id, left)?;
        let wait_for = |hub: Arc<Hub>, busy: Vec<AgentId>| {
            let id = room.id.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(8), async {
                    while hub.room(&id)?.busy != busy {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    Ok::<_, anyhow::Error>(())
                }).await?
            }
        };
        wait_for(hub.clone(), vec![right]).await?;
        std::fs::write(dir.join("release"), "")?;
        wait_for(hub.clone(), vec![]).await?;
        assert!(hub.messages(&room.id)?.iter().any(|m| m.author == right.into() && m.text == "right answered"));
        drop(hub);

        let hub = Hub::new(Config::default(), &dir)?;
        hub.send(&room.id, "@left @right continue", SendOptions::default())?;
        wait_for(hub.clone(), vec![]).await?;
        let saved = hub.room(&room.id)?.room;
        assert_eq!(saved.sessions[&left], "session-left");
        assert_eq!(saved.sessions[&right], "session-right");
        let messages = hub.messages(&room.id)?;
        assert!(messages.iter().any(|m| m.author == left.into() && m.text == "left resumed"));
        assert!(messages.iter().any(|m| m.author == right.into() && m.text == "right resumed"));
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": { left.name(): { "archived": true } } } }))?;
        hub.send(&room.id, "@left ignored", SendOptions::default())?;
        assert!(hub.room(&room.id)?.busy.is_empty());
        assert!(!hub.messages(&room.id)?.iter().any(|m| m.kind == MessageKind::Error));
        assert_eq!(hub.preferences().acp_profiles.get(left).unwrap().name, "left");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn project_context_merges_by_folder_and_builds_prompt() {
        use crate::model::{MemoryNote, ProjectContext};
        let mut map = std::collections::BTreeMap::new();
        map.insert(
            "D:\\Work".to_string(),
            ProjectContext {
                instructions: "Пиши тесты".into(),
                folders: vec!["D:\\Shared".into()],
                memory: vec![MemoryNote { id: "a".into(), text: "Сборка: cargo build".into(), author: String::new(), source_seq: None, pinned: false, updated: None }],
                github_read: false,
                setup: String::new(),
            },
        );
        map.insert(
            "d:/work/app".to_string(),
            ProjectContext { instructions: "Только Rust".into(), folders: vec!["D:\\Shared".into()], memory: vec![], github_read: true, setup: String::new() },
        );
        let inside = ProjectContext::merged_for(&map, std::path::Path::new("D:\\Work\\app\\src"));
        assert_eq!(inside.instructions, "Пиши тесты\n\nТолько Rust");
        assert_eq!(inside.folders, ["D:\\Shared"], "папки не дублируются");
        assert!(inside.github_read, "разрешение GitHub наследуется вложенной папкой");
        assert_eq!(inside.memory.len(), 1);
        let outside = ProjectContext::merged_for(&map, std::path::Path::new("D:\\Workshop"));
        assert_eq!(outside, ProjectContext::default(), "соседняя папка с похожим именем не подходит");
        let prompt = inside.prompt();
        assert!(prompt.contains("Project instructions") && prompt.contains("- Сборка: cargo build") && prompt.contains("D:\\Shared"));
        assert!(ProjectContext::default().prompt().is_empty());
    }

    #[test]
    pub(crate) fn project_context_is_validated_and_persisted() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let patch = serde_json::json!({ "project_context": { "D:/p": {
            "instructions": "Правила", "folders": ["D:/docs"], "memory": [{ "id": "1", "text": "Факт" }] } } });
        let hub = std::sync::Arc::new(hub);
        hub.patch_preferences(patch)?;
        assert_eq!(hub.preferences().project_context["D:/p"].memory[0].text, "Факт");
        assert!(hub.patch_preferences(serde_json::json!({ "project_context": { "D:/p": { "memory": [{ "id": "", "text": "x" }] } } })).is_err());
        assert!(hub.patch_preferences(serde_json::json!({ "project_context": { "D:/p": { "folders": ["a\nb"] } } })).is_err());
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.preferences().project_context["D:/p"].instructions, "Правила");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn room_moves_to_another_project_folder() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (one, two) = (dir.join("one"), dir.join("two"));
        std::fs::create_dir_all(&one)?;
        std::fs::create_dir_all(&two)?;
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Перенос", &one.to_string_lossy())?;
        hub.set_agent_session_for_test(&room.id, AgentId::Claude, "old");
        let moved = hub.set_room_workspace(&room.id, two.clone())?;
        assert_eq!(moved.workspace, two.canonicalize()?);
        assert!(!moved.sessions.contains_key(&AgentId::Claude), "сессия Claude привязана к папке");
        assert_eq!(hub.room(&room.id)?.room.workspace, moved.workspace);
        assert!(hub.set_room_workspace(&room.id, dir.join("нет-такой")).is_err());
        // Во время хода переносить нельзя.
        hub.send(&room.id, "привет", SendOptions::default())?;
        assert!(hub.set_room_workspace(&room.id, one.clone()).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn room_view_reports_last_activity_without_context_boundaries() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir.join("data"))?;
        let work = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Активность", &work)?;
        assert!(hub.room(&room.id)?.last_activity.is_none(), "новый чат без сообщений");
        let chat_at = Utc::now() - chrono::Duration::minutes(5);
        let activity_at = chat_at + chrono::Duration::minutes(1);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, Message { seq: 1, author: Author::User, kind: MessageKind::Chat, text: "привет".into(), ts: chat_at, attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
            hub.push_message(st, Message { seq: 2, author: Author::Claude, kind: MessageKind::Activity, text: "Bash: cargo build".into(), ts: activity_at, attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
            // Границы очистки и сжатия свежее разговора, но активностью не считаются.
            hub.push_message(st, Message { seq: 3, author: Author::System, kind: MessageKind::Clear, text: String::new(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
            hub.push_message(st, Message { seq: 4, author: Author::System, kind: MessageKind::Compact, text: "сводка".into(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
        }
        assert_eq!(hub.room(&room.id)?.last_activity, Some(activity_at));
        assert_eq!(hub.list_rooms()[0].last_activity, Some(activity_at), "список комнат отдаёт активность");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn recent_prompts_are_newest_first_unique_and_user_only() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir.join("data"))?;
        let work = dir.to_string_lossy().into_owned();
        let one = hub.create_room("Первый", &work)?;
        let two = hub.create_room("Второй", &work)?;
        hub.send(&one.id, "сделай тесты", SendOptions::default())?;
        hub.send(&two.id, "объясни ошибку", SendOptions::default())?;
        hub.send(&one.id, "сделай тесты", SendOptions::default())?;
        let recent = hub.recent_user_prompts(10);
        let texts: Vec<_> = recent.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["сделай тесты", "объясни ошибку"], "повтор схлопнут, новые первыми");
        assert_eq!(hub.recent_user_prompts(1).len(), 1);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn recent_prompts_keep_latest_unique_prefixes_across_cold_chats() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir.join("data"))?;
        let first = hub.create_room("Первый", &dir.to_string_lossy())?;
        let second = hub.create_room("Второй", &dir.to_string_lossy())?;
        let now = Utc::now();
        let prompt = |seq, seconds, text: String| Message {
            seq, author: Author::User, kind: MessageKind::Chat, text,
            ts: now + chrono::Duration::seconds(seconds), attachments: vec![],
            plan: false, read_only: false, to: Vec::new(),
        };
        let prefix = "ю🚀".repeat(2000);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&first.id).unwrap().messages = vec![
                prompt(1, 3, format!("{prefix}{}", "a".repeat(65536))),
                prompt(2, 1, "старое".into()),
                prompt(3, 10, "  ".into()),
            ].into();
            let other = &mut rooms.get_mut(&second.id).unwrap().messages;
            other.push(prompt(1, 2, "  второе ".into()));
            other.push(prompt(2, 4, format!("{prefix}другой конец")));
            other.push(prompt(3, 2, "позже в чате".into()));
        }
        assert!(hub.recent_user_prompts(0).is_empty());
        let list = hub.recent_user_prompts(2);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].text, prefix);
        assert_eq!(list[0].room_title, "Второй");
        assert_eq!(list[1].text, "второе");
        let all = hub.recent_user_prompts(10);
        assert_eq!(all.len(), 4);
        assert_eq!(all[2].text, "позже в чате");
        assert_eq!(all[3].text, "старое");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn disabling_agent_drops_its_waiting_turns() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Очередь", &workspace)?;
        hub.send(&room.id, "обоим", SendOptions::default())?;
        assert_eq!(hub.room(&room.id)?.queued, [AgentId::Codex]);
        hub.patch_preferences(serde_json::json!({ "disabled_agents": ["codex"] }))?;
        assert!(hub.room(&room.id)?.queued.is_empty(), "ход отключённого агента убран из очереди");
        assert_eq!(hub.concurrency().queued, 0);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn second_hub_on_same_data_dir_is_refused() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let first = Hub::new(Config::default(), &dir)?;
        let second = Hub::new(Config::default(), &dir);
        assert!(second.is_err(), "второй экземпляр не должен получить те же чаты");
        assert!(format!("{:#}", second.err().unwrap()).contains("уже запущен"));
        drop(first);
        // После закрытия первого экземпляра папку можно открыть снова.
        let again = Hub::new(Config::default(), &dir)?;
        drop(again);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn environment_paths_ignore_windows_verbatim_prefix_and_slashes() {
        let mut env = crate::model::EnvironmentVars::default();
        env.projects.insert("D:\\Work\\App\\".into(), [("KEY".to_string(), "v".to_string())].into());
        let found = env.for_workspace(std::path::Path::new("\\\\?\\D:\\work\\app\\sub"));
        assert_eq!(found, vec![("KEY".to_string(), "v".to_string())]);
        assert!(env.for_workspace(std::path::Path::new("D:/Work/Application")).is_empty(), "соседняя папка не совпадает");
    }

    #[tokio::test]
    async fn clear_context_resets_sessions_and_hides_history_from_agents() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Очистка", &workspace)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            st.room.sessions.insert(AgentId::Claude, "old-session".into());
            st.room.context.insert(AgentId::Claude, ContextUsage { used: 500, window: Some(1000), ..Default::default() });
        }
        let cleared = hub.clear_context(&room.id)?;
        assert!(cleared.sessions.is_empty() && cleared.context.is_empty());
        let marker = hub.messages(&room.id)?.into_iter().find(|m| m.kind == MessageKind::Clear).expect("есть граница");
        assert_eq!(cleared.cursors[&AgentId::Claude], marker.seq);
        assert_eq!(cleared.cursors[&AgentId::Codex], marker.seq);
        // Граница не считается репликой, на которую отвечают агенты.
        hub.send(&room.id, "@claude новая задача", SendOptions::default())?;
        assert!(hub.room(&room.id)?.busy.contains(&AgentId::Claude));
        assert!(hub.clear_context(&room.id).is_err(), "во время хода очищать контекст нельзя");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn compact_saves_summary_and_survives_reload() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Сжатие", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "Сделай звуковой движок в crates/mecode-core/src/hub.rs"));
            hub.push_message(st, message(2, Author::Claude, "Готово, редактировал crates/mecode-core/src/hub.rs и crates/mecode-core/src/model.rs"));
            hub.push_message(st, message(3, Author::User, "Проверь ещё desktop/ui/app.js"));
            st.room.sessions.insert(AgentId::Claude, "old-session".into());
            st.room.cursors.insert(AgentId::Claude, 3);
        }
        let preview = hub.preview_summary(&room.id)?;
        assert!(preview.contains("Задачи пользователя"), "нет задач: {preview}");
        assert!(preview.contains("hub.rs"), "файлы не найдены: {preview}");
        assert!(preview.contains("Незавершённое"), "последний запрос не отмечен: {preview}");
        let compacted = hub.compact(&room.id, &preview)?;
        hub.messages(&room.id)?.into_iter().find(|m| m.kind == MessageKind::Compact).expect("есть граница сжатия");
        assert_eq!(compacted.compact.as_ref().expect("сводка сохранена").seq_end, 3);
        assert!(compacted.sessions.is_empty(), "сессии должны пересоздаваться");
        assert_eq!(compacted.cursors[&AgentId::Claude], 3);
        assert_eq!(compacted.cursors[&AgentId::Codex], 3);
        assert_eq!(hub.messages(&room.id)?.into_iter().filter(|m| m.kind == MessageKind::Chat).count(), 3, "история сохранена для чтения");
        // Граница переживает перезапуск: следующий ход начнётся со сводки.
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let reloaded = hub.room(&room.id)?.room;
        assert_eq!(reloaded.compact.map(|c| c.seq_end), Some(3), "граница сводки сохранена");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn long_dialogue_compaction_measures_tokens_and_keeps_files() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Длинный диалог", &workspace)?;
        let filler = "Подробности хода: проверял поведение, менял код, запускал тесты и записывал вывод. ".repeat(6);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            for index in 0..30u64 {
                let user = format!(
                    "Шаг {index}: доработай crates/mecode-core/src/hub.rs, решение — хранить версии в папке данных"
                );
                hub.push_message(st, Message { seq: index * 2 + 1, author: Author::User, kind: MessageKind::Chat, text: user, ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
                hub.push_message(st, Message { seq: index * 2 + 2, author: Author::Claude, kind: MessageKind::Chat, text: filler.clone(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
            }
            hub.push_message(st, Message { seq: 61, author: Author::User, kind: MessageKind::Chat, text: "Незавершённая задача: проверь desktop/ui/app.js перед релизом".into(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() });
            st.room.sessions.insert(AgentId::Claude, "old-session".into());
            st.room.cursors.insert(AgentId::Claude, 61);
        }
        let (before, messages): (u64, usize) = {
            let rooms = hub.rooms.lock().unwrap();
            let st = rooms.get(&room.id).unwrap();
            let count = st.messages.iter().filter(|m| m.kind == MessageKind::Chat).count();
            (st.messages.iter().filter(|m| m.kind == MessageKind::Chat).map(|m| crate::tokens::estimate_tokens(&m.text)).sum(), count)
        };
        let preview = hub.preview_summary(&room.id)?;
        let after = crate::tokens::estimate_tokens(&preview);
        assert!(preview.contains("hub.rs"), "файлы потеряны: {preview}");
        assert!(preview.contains("app.js"), "последняя задача потеряна: {preview}");
        assert!(after * 5 < before, "сводка должна быть заметно короче: {before} → {after}");
        eprintln!("длинный диалог: {messages} сообщений, {before} → {after} токенов ({}%)", after * 100 / before.max(1));
        let compacted = hub.compact(&room.id, &preview)?;
        assert!(compacted.compact.is_some());
        assert!(compacted.sessions.is_empty(), "сессии пересоздаются");
        assert_eq!(compacted.cursors[&AgentId::Claude], 61, "курсор на последнем сообщении до служебного");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn compact_keeps_messages_after_preview_boundary() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Сжатие", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "Первый вопрос про hub.rs"));
            hub.push_message(st, message(2, Author::Claude, "Ответ: правим hub.rs"));
        }
        let (preview, up_to) = hub.preview_summary_at(&room.id)?;
        assert_eq!(up_to, 2);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(3, Author::User, "Сообщение пришло после предпросмотра"));
        }
        let compacted = hub.compact_at(&room.id, &preview, up_to)?;
        assert_eq!(compacted.compact.as_ref().expect("сводка").seq_end, up_to, "граница остаётся на предпросмотре");
        assert_eq!(compacted.cursors[&AgentId::Claude], 2, "позднее сообщение остаётся непрочитанным");
        assert_eq!(hub.messages(&room.id)?.iter().filter(|m| m.kind == MessageKind::Chat).count(), 3);
        let (next, next_up_to) = hub.preview_summary_at(&room.id)?;
        assert_eq!(next_up_to, 3);
        assert!(next.contains("после предпросмотра"), "второй предпросмотр видит позднее сообщение: {next}");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[tokio::test]
    async fn compact_rejects_empty_summary_and_working_agents() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Отмена", &workspace)?;
        assert!(hub.compact(&room.id, "  ").is_err(), "пустая сводка");
        assert!(hub.room(&room.id)?.room.compact.is_none(), "отклонённое сжатие не меняет сессию");
        hub.send(&room.id, "@claude задача", SendOptions::default())?;
        assert!(hub.room(&room.id)?.busy.contains(&AgentId::Claude));
        assert!(hub.compact(&room.id, "сводка").is_err(), "во время хода сжимать контекст нельзя");
        assert!(hub.room(&room.id)?.room.compact.is_none(), "отклонённое сжатие не меняет сессию");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_compaction_keeps_the_triggering_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Авто-сжатие", &workspace)?;
        // Низкий бюджет: авто-сжатие срабатывает прямо перед первым ходом.
        hub.patch_preferences(serde_json::json!({
            "context_compaction": { "safety_gate": true, "auto_percent": 10, "assume_window": 1000 }
        }))?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false, read_only: false, to: Vec::new(),
        };
        let filler = "история разговора про сборку и деплой ".repeat(30);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "первый запрос"));
            hub.push_message(st, message(2, Author::Claude, &filler));
            hub.push_message(st, message(3, Author::User, "неотвеченное сообщение про задачу"));
            st.room.cursors.insert(AgentId::Claude, 2);
        }
        let preferences = hub.preferences();
        let mut rooms = hub.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).unwrap();
        let started = hub.start_turn(st, AgentId::Claude, &preferences, &[], None);
        drop(rooms);
        // Авто-сжатие не должно съедать неотвеченное сообщение: ход обязан начаться.
        assert!(started, "ход не начался: авто-сжатие увело курсор за сообщение пользователя");
        let view = hub.room(&room.id)?;
        assert!(view.room.compact.is_some(), "авто-сжатие должно сработать по бюджету");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn automatic_compaction_preserves_queued_agent_unread_messages() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Очередь", &dir.to_string_lossy())?;
        hub.patch_preferences(serde_json::json!({"context_compaction": {"safety_gate": true, "auto_percent": 10, "assume_window": 1000}}))?;
        let message = |seq, author, text: String| Message {
            seq, author, kind: MessageKind::Chat, text, ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "обсуждение проекта ".repeat(100)));
            hub.push_message(st, message(2, Author::Claude, "Решение принято".into()));
            hub.push_message(st, message(3, Author::User, "@all выполните новую задачу целиком".into()));
            st.room.cursors.insert(AgentId::Claude, 2);
            st.room.cursors.insert(AgentId::Codex, 2);
            hub.maybe_auto_compact(st, AgentId::Claude, &hub.preferences(), &[AgentId::Codex]);
            assert!(st.room.compact.is_some(), "сжатие должно сработать");
            assert_eq!(st.room.cursors[&AgentId::Claude], 2);
            assert_eq!(st.room.cursors[&AgentId::Codex], 2);
            let summary = &st.room.compact.as_ref().unwrap().summary;
            assert!(!summary.contains("выполните новую задачу"), "непрочитанная задача не должна заменяться сводкой");
            for agent in [AgentId::Claude, AgentId::Codex] {
                assert!(st.messages.iter().any(|m| m.seq > st.room.cursors[&agent] && m.text.contains("выполните новую задачу целиком")));
            }
            hub.store.save_room(&st.room)?;
        }
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let view = hub.room(&room.id)?;
        assert_eq!(view.room.cursors[&AgentId::Codex], 2, "ожидающий курсор сохраняется после перезапуска");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_compaction_disabled_without_safety_gate() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Безопасность", &dir.to_string_lossy())?;
        // auto_percent задан, но safety_gate выключен — авто-сжатие не должно сработать.
        hub.patch_preferences(serde_json::json!({"context_compaction": {"auto_percent": 10, "assume_window": 1000}}))?;
        let message = |seq, author, text: String| Message {
            seq, author, kind: MessageKind::Chat, text, ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "обсуждение проекта ".repeat(100)));
            hub.push_message(st, message(2, Author::Claude, "решение".into()));
            st.room.cursors.insert(AgentId::Claude, 1);
            hub.maybe_auto_compact(st, AgentId::Claude, &hub.preferences(), &[]);
            assert!(st.room.compact.is_none(), "авто-сжатие должно быть отключено без safety_gate");
        }
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn token_comparison_splits_journal_of_room_by_compaction() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Замеры", &dir.to_string_lossy())?;
        let other = hub.create_room("Другой", &dir.to_string_lossy())?;
        let entry = |room_id: &str, prompt: u64, after: bool| crate::tokens::TokenUsage {
            ts: Utc::now(),
            room_id: room_id.into(),
            agent: AgentId::Claude,
            prompt_tokens: prompt,
            response_tokens: 10,
            context_used: None,
            window: None,
            after_compaction: after,
            profile: None,
            provider: None,
            model: None,
            input_tokens: None,
            output_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            exact: false,
            prompt_chars: None,
            models: Vec::new(),
        };
        let path = dir.join("tokens.jsonl");
        for usage in [entry(&room.id, 900, false), entry(&room.id, 100, true), entry(&other.id, 5000, false)] {
            crate::tokens::append_usage(&path, &usage);
        }
        let comparison = hub.token_comparison(Some(&room.id));
        assert_eq!(comparison.before.turns, 1, "чужая комната не попадает в сравнение");
        assert_eq!(comparison.before.average_prompt_tokens(), 900);
        assert_eq!(comparison.after.average_prompt_tokens(), 100);
        assert_eq!(hub.token_usage(Some(&room.id), 10).len(), 2);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn queued_agent_survives_restart_after_compaction_and_gets_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config.clone(), &dir)?;
        let room = hub.create_room("Перезапуск", &dir.to_string_lossy())?;
        hub.patch_preferences(serde_json::json!({
            "context_compaction": {"safety_gate": true, "auto_percent": 10, "assume_window": 1000},
            "resume_interrupted": true,
            "max_concurrent_agents": 1
        }))?;
        let message = |seq, author, text: String| Message {
            seq, author, kind: MessageKind::Chat, text, ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            // Создаём историю, при которой сработает авто-сжатие.
            hub.push_message(st, message(1, Author::User, "обсуждение проекта ".repeat(100)));
            hub.push_message(st, message(2, Author::Claude, "Решение принято".into()));
            hub.push_message(st, message(3, Author::User, "@all продолжайте работу".into()));
            st.room.cursors.insert(AgentId::Claude, 2);
            st.room.cursors.insert(AgentId::Codex, 2);
            // Сжимаем контекст для Claude, Codex в ожидании — его курсор должен сохраниться.
            hub.maybe_auto_compact(st, AgentId::Claude, &hub.preferences(), &[AgentId::Codex]);
            assert!(st.room.compact.is_some(), "сжатие должно сработать");
            // Эмулируем прерванную сессию: Claude был in_flight, Codex ждала очереди.
            st.room.in_flight = vec![AgentId::Claude];
            st.room.queued = vec![AgentId::Codex];
            hub.store.save_room(&st.room)?;
        }
        drop(hub);
        // Перезапуск: оба агента должны получить ход.
        let hub = Hub::new(config, &dir)?;
        hub.recover_interrupted();
        // Даём время на запуск упавших процессов (бинарь отсутствует).
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let view = hub.room(&room.id).unwrap();
                if view.busy.is_empty() && view.queued.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await?;
        let msgs = hub.messages(&room.id)?;
        assert!(msgs.iter().any(|m| m.author == Author::Claude && m.kind == MessageKind::Error), "Claude должен был попытаться выполнить ход");
        assert!(msgs.iter().any(|m| m.author == Author::Codex && m.kind == MessageKind::Error), "Codex должна была получить ход после восстановления очереди");
        // Курсоры обоих агентов должны остаться после сжатия.
        let view = hub.room(&room.id)?;
        assert_eq!(view.room.cursors[&AgentId::Claude], 2, "курсор Claude сохраняется");
        assert_eq!(view.room.cursors[&AgentId::Codex], 2, "курсор Codex сохраняется после сжатия и перезапуска");
        assert!(view.room.compact.is_some(), "сжатие сохраняется");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn repeated_compaction_keeps_earlier_summary() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Повторное сжатие", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "настрой деплой через scripts/deploy.sh"));
        }
        hub.compact(&room.id, "Решение: деплой настроен через scripts/deploy.sh")?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            // seq 2 занят границей первого сжатия.
            hub.push_message(st, message(3, Author::User, "добавь тесты в tests/smoke.rs"));
        }
        let compacted = hub.compact(&room.id, "Дальше: тесты в tests/smoke.rs")?;
        let summary = &compacted.compact.as_ref().expect("сводка действует").summary;
        assert!(summary.contains("deploy.sh"), "прежняя сводка потеряна: {summary}");
        assert!(summary.contains("smoke.rs"), "новая часть потеряна: {summary}");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn clear_context_drops_saved_summary() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Очистка", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false, read_only: false, to: Vec::new(),
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "пароль лежит в secret.toml"));
        }
        hub.compact(&room.id, "Сводка: секреты в secret.toml")?;
        hub.clear_context(&room.id)?;
        assert!(hub.room(&room.id)?.room.compact.is_none(), "очистка должна отменять действующую сводку");
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            // seq 2 и 3 заняты границей сжатия и очистки.
            hub.push_message(st, message(4, Author::User, "новая задача про README.md"));
        }
        let preview = hub.preview_summary(&room.id)?;
        assert!(preview.contains("README.md"), "новое сообщение не попало в сводку: {preview}");
        assert!(!preview.contains("secret.toml"), "история до очистки вернулась в сводку: {preview}");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn summary_merge_keeps_both_parts_and_caps_the_length() {
        let merged = merge_summaries("решение по config.toml", "новая работа по build.sh");
        assert!(merged.contains("config.toml") && merged.contains("build.sh"), "{merged}");
        assert!(merge_summaries("", "единственная сводка") == "единственная сводка");
        // Переполнение обрезает начало прежней сводки, новая часть сохраняется целиком.
        let long = "старое ".repeat(6_000);
        let merged = merge_summaries(&long, "новое решение по build.sh");
        assert!(merged.chars().count() <= 20_000, "слишком длинная сводка: {}", merged.chars().count());
        assert!(merged.contains("build.sh"), "новая часть должна сохраняться: {merged}");
        assert!(merged.starts_with("Сводка предыдущего сжатия"), "{merged}");
    }

    #[test]
    pub(crate) fn turn_after_compact_starts_from_summary() -> anyhow::Result<()> {
        let fresh = [Message {
            seq: 2,
            author: Author::User,
            kind: MessageKind::Chat,
            text: "новая задача".into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false, read_only: false, to: Vec::new(),
        }];
        let prompt = format_turn_prompt(
            AgentId::Claude,
            &[&fresh[0]],
            "",
            false,
            Some("Решение: использовать crates/mecode-core/src/store.rs"),
        );
        assert!(prompt.contains("Решение: использовать crates/mecode-core/src/store.rs"), "нет сводки: {prompt}");
        assert!(prompt.contains("новая задача"), "нет свежих сообщений: {prompt}");
        // Продолжающая сессия CLI не дублирует сводку.
        let prompt = format_turn_prompt(AgentId::Claude, &[&fresh[0]], "", true, None);
        assert!(!prompt.contains("Сводка предыдущего обсуждения"), "лишняя сводка: {prompt}");
        Ok(())
    }

    #[test]
    pub(crate) fn summary_keeps_tasks_files_and_open_work() {
        let messages = [
            Message {
                seq: 1,
                author: Author::User,
                kind: MessageKind::Chat,
                text: "Перенеси логику в src/lib.rs".into(),
                ts: Utc::now(),
                attachments: Vec::new(),
                plan: false, read_only: false, to: Vec::new(),
            },
            Message {
                seq: 2,
                author: Author::Claude,
                kind: MessageKind::Chat,
                text: "Готово: изменил src/lib.rs и tests/smoke.rs".into(),
                ts: Utc::now(),
                attachments: Vec::new(),
                plan: false, read_only: false, to: Vec::new(),
            },
            Message {
                seq: 3,
                author: Author::User,
                kind: MessageKind::Chat,
                text: "А что с README.md?".into(),
                ts: Utc::now(),
                attachments: Vec::new(),
                plan: false, read_only: false, to: Vec::new(),
            },
        ];
        let refs: Vec<&Message> = messages.iter().collect();
        let summary = build_summary(&refs);
        assert!(summary.contains("Задачи пользователя"), "{summary}");
        assert!(summary.contains("src/lib.rs"), "{summary}");
        assert!(summary.contains("tests/smoke.rs"), "{summary}");
        assert!(summary.contains("README.md"), "{summary}");
        assert!(summary.contains("Незавершённое"), "{summary}");
    }

    #[tokio::test]
    async fn steer_replaces_only_targeted_agents_waiting_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Steer", &workspace)?;
        hub.send(&room.id, "первое", SendOptions::default())?;
        assert_eq!(hub.room(&room.id)?.queued, [AgentId::Codex]);
        hub.send(&room.id, "@codex поменяй задачу", SendOptions { steer: true, ..SendOptions::default() })?;
        let state = hub.room(&room.id)?;
        assert_eq!(state.queued, [AgentId::Codex], "ход Codex заменён, а не продублирован");
        assert_eq!(hub.concurrency().queued, 1);
        assert!(state.busy.contains(&AgentId::Claude), "Claude не должен быть остановлен");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn failed_cli_launch_keeps_message_for_next_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Сбой", &workspace)?;
        hub.send(&room.id, "@claude сделай задачу", SendOptions::default())?;
        for _ in 0..100 {
            if hub.room(&room.id)?.busy.is_empty() && hub.room(&room.id)?.queued.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let state = hub.room(&room.id)?;
        assert!(state.busy.is_empty());
        let cursor = state.room.cursors.get(&AgentId::Claude).copied().unwrap_or(0);
        assert_eq!(cursor, 0, "курсор не должен уйти за сообщение, которое агент не получил");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn global_limit_queues_turns_across_rooms_and_stop_removes_waiters() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        // Несуществующий путь исключает реальные запросы даже при установленном провайдере.
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        let workspace = dir.to_string_lossy().into_owned();
        let first = hub.create_room("First", &workspace)?;
        let second = hub.create_room("Second", &workspace)?;
        let mut events = hub.subscribe();
        hub.send(&first.id, "first", SendOptions::default())?;
        hub.send(&second.id, "second", SendOptions::default())?;
        hub.send(&second.id, "second again", SendOptions::default())?;
        assert_eq!(hub.concurrency().running, 1);
        assert_eq!(hub.concurrency().queued, 3);
        assert_eq!(hub.room(&first.id)?.queued, [AgentId::Codex]);
        assert_eq!(hub.room(&second.id)?.queued, [AgentId::Claude, AgentId::Codex]);
        hub.stop(&second.id)?;
        assert_eq!(hub.concurrency().queued, 1);
        assert!(hub.room(&second.id)?.queued.is_empty());

        let mut statuses = Vec::new();
        let mut cancelled = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            while statuses.len() < 4 {
                match events.recv().await? {
                    Event::AgentStatus { room_id, agent, busy } => {
                        assert_eq!(room_id, first.id);
                        statuses.push((agent, busy));
                    }
                    Event::AgentQueued { room_id, agent, queued: false } if room_id == second.id => {
                        cancelled.push(agent);
                    }
                    _ => {}
                }
            }
            Ok::<_, anyhow::Error>(())
        }).await??;
        assert_eq!(statuses, [(AgentId::Claude, true), (AgentId::Claude, false), (AgentId::Codex, true), (AgentId::Codex, false)]);
        assert_eq!(cancelled, [AgentId::Claude, AgentId::Codex]);
        assert_eq!(hub.concurrency().running, 0);
        assert_eq!(hub.concurrency().queued, 0);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_title_uses_first_message_without_changing_manual_titles() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        config.claude.bin = dir.join("not-an-agent").to_string_lossy().into_owned();
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let generated = hub.create_room("", &workspace)?;
        let manual = hub.create_room("", &workspace)?;
        hub.rename(&manual.id, "Вручную")?;
        let mut prefs = hub.preferences();
        prefs.auto_title_rooms = true;
        hub.set_preferences(prefs)?;
        hub.send(&generated.id, "@CLAUDE, Исправь   сборку\nПодробности", SendOptions::default())?;
        hub.send(&generated.id, "@claude Другая задача", SendOptions::default())?;
        hub.send(&manual.id, "@claude Исправь сборку", SendOptions::default())?;
        assert_eq!(hub.room(&generated.id)?.room.title, "Исправь сборку");
        assert_eq!(hub.room(&manual.id)?.room.title, "Вручную");
        tokio::time::timeout(Duration::from_secs(5), async {
            while hub.concurrency().running != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await?;
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    pub(crate) fn creates_room_and_persists() {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let room = hub.create_room("", dir.to_str().unwrap()).unwrap();
        hub.set_target(&room.id, Target::Codex).unwrap();
        hub.rename(&room.id, "Мой чат").unwrap();
        drop(hub);
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let rooms = hub.list_rooms();
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].room.default_target, Target::Codex);
        assert_eq!(rooms[0].room.title, "Мой чат");

        let att = hub.add_attachment(&room.id, "..\\..\\x/../ev il?.PNG", b"img").unwrap();
        assert_eq!(att.name, "ev il_.PNG");
        assert!(att.is_image);
        assert!(att.path.starts_with(std::path::absolute(dir.join("rooms").join(&room.id)).unwrap()));
        assert!(hub.add_attachment(&room.id, "a.txt", b"").is_err());

        let p = hub.save_prompt(SavedPrompt { id: String::new(), title: String::new(), text: "Проверь тесты".into() }).unwrap();
        assert_eq!(p.title, "Проверь тесты");
        hub.save_prompt(SavedPrompt { title: "T".into(), ..p.clone() }).unwrap();
        assert_eq!(hub.prompts().len(), 1);
        assert_eq!(hub.prompts()[0].title, "T");
        hub.delete_prompt(&p.id).unwrap();
        assert!(hub.prompts().is_empty());

        hub.delete(&room.id).unwrap();
        assert!(hub.list_rooms().is_empty());
        assert!(!dir.join("rooms").join(&room.id).exists());
        assert!(hub.delete("../x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    pub(crate) fn missing_agents(dir: &std::path::Path) -> Config {
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        config
    }

    /// Ждёт, пока все ходы комнаты закончатся (или истечёт срок).
    async fn settle(hub: &Arc<Hub>, room_id: &str) {
        let deadline = std::time::Instant::now();
        while deadline.elapsed() < std::time::Duration::from_secs(10) {
            let view = hub.room(room_id).unwrap();
            if view.busy.is_empty() && view.queued.is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("ходы комнаты не завершились");
    }

    #[test]
    pub(crate) fn provider_error_without_text_marks_run_failed() {
        use crate::runs::RunStatus;
        assert_eq!(Hub::turn_status(false, &None, &None), RunStatus::Ok, "обычный ход");
        assert_eq!(
            Hub::turn_status(false, &None, &Some("401 Unauthorized".into())),
            RunStatus::Failed,
            "ошибка провайдера без ответа — сбойный ход"
        );
        assert_eq!(Hub::turn_status(false, &Some("упал".into()), &None), RunStatus::Failed);
        assert_eq!(
            Hub::turn_status(true, &Some("упал".into()), &Some("401".into())),
            RunStatus::Canceled,
            "отмена важнее сбоя"
        );
    }

    #[tokio::test]
    async fn failed_run_is_journalled_and_retry_links_to_it() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(missing_agents(&dir), &dir)?;
        let room = hub.create_room("Журнал", &dir.to_string_lossy())?;
        hub.send(&room.id, "Сделай шаг", SendOptions::default())?;
        settle(&hub, &room.id).await;

        // Сообщение без упоминаний уходит всем включённым агентам: запись на каждый ход.
        let runs = hub.runs(Some(&room.id), 10);
        assert_eq!(runs.len(), 2, "оба хода попали в журнал: {runs:?}");
        let failed = runs.iter().find(|run| run.agent == AgentId::Claude).expect("запуск Claude");
        assert_eq!(failed.status, crate::runs::RunStatus::Failed);
        assert!(failed.error.is_some(), "у сбойного запуска есть причина");
        assert_eq!(failed.last_seq, 1);
        assert!(failed.duration_ms.is_some());
        assert!(failed.response_seq.is_none(), "ответа не было");

        hub.retry_run(&failed.id)?;
        settle(&hub, &room.id).await;
        let runs = hub.runs(Some(&room.id), 10);
        assert_eq!(runs.len(), 3, "повтор добавил новый запуск");
        let retried = runs.iter().find(|run| run.retry_of.as_deref() == Some(failed.id.as_str()));
        assert!(retried.is_some(), "новый запуск ссылается на исходный: {runs:?}");

        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn branch_copies_history_to_the_message_and_starts_fresh_sessions() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Ветка", &dir.to_string_lossy())?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            let message = |seq, author, text: &str| Message {
                seq, author, kind: MessageKind::Chat, text: text.into(), ts: Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new(),
            };
            hub.push_message(st, message(1, Author::User, "первый шаг"));
            hub.push_message(st, message(2, Author::Claude, "ответ"));
            hub.push_message(st, message(3, Author::User, "позже"));
            // У исходного чата есть продолжение сессии: ветка его не наследует.
            st.room.sessions.insert(AgentId::Claude, "session-1".into());
            st.room.cursors.insert(AgentId::Claude, 3);
            hub.store.save_room(&st.room)?;
        }
        let edited = hub.branch_at(&room.id, 1, None, true)?;
        assert!(hub.messages(&edited.id)?.is_empty());
        assert!(hub.branch_at(&room.id, 2, None, true).is_err());
        let later = hub.branch_at(&room.id, 3, None, true)?;
        assert_eq!(hub.messages(&later.id)?.len(), 2);
        assert_eq!(hub.messages(&room.id)?.len(), 3);
        let branch = hub.branch(&room.id, 2, None)?;
        assert_eq!(branch.parent_id.as_deref(), Some(room.id.as_str()));
        assert_eq!(branch.branch.as_ref().map(|origin| (origin.room.as_str(), origin.seq)), Some((room.id.as_str(), 2)));
        assert!(branch.title.ends_with("(ветка)"), "название ветки: {}", branch.title);
        assert!(branch.sessions.is_empty(), "ветка начинает новые сессии");
        assert!(branch.cursors.is_empty(), "агенты получают скопированную историю в первом ходе");

        let messages = hub.messages(&branch.id)?;
        assert_eq!(messages.len(), 2, "копия истории до выбранного сообщения");
        assert_eq!(messages[1].text, "ответ");
        drop(hub);

        // История ветки независима: новое сообщение продолжает её, исходный чат не меняется.
        let hub = Hub::new(Config::default(), &dir)?;
        let view = hub.room(&room.id)?;
        assert_eq!(view.room.branch, None);
        let mut rooms = hub.rooms.lock().unwrap();
        let st = rooms.get_mut(&branch.id).unwrap();
        hub.push(st, Author::User, MessageKind::Chat, "дальше".into());
        assert_eq!(st.messages.last().unwrap().seq, 3);
        drop(rooms);
        assert_eq!(hub.messages(&room.id)?.len(), 3, "исходный чат не изменился");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn abandoned_run_marked_interrupted_after_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let record = crate::runs::RunRecord {
            id: "run-1".into(),
            room_id: "room".into(),
            agent: AgentId::Claude,
            created: Utc::now(),
            finished: None,
            status: crate::runs::RunStatus::Running,
            prompt_seq: 1,
            last_seq: 2,
            retry_of: None,
            branch: None,
            error: None,
            duration_ms: None,
            first_text_ms: None,
            activities: Vec::new(),
            response_seq: None,
            tokens: None,
            estimated: false,
        };
        crate::runs::append(&dir.join("runs.jsonl"), &record);
        let hub = Hub::new(Config::default(), &dir)?;
        let runs = hub.runs(None, 10);
        assert_eq!(runs[0].status, crate::runs::RunStatus::Interrupted, "оборванный запуск помечен");
        assert!(runs[0].finished.is_some());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn runs_stay_newest_first_after_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let start = Utc::now();
        for (id, minutes) in [("old", 0), ("new", 5)] {
            let created = start + chrono::Duration::minutes(minutes);
            crate::runs::append(&dir.join("runs.jsonl"), &crate::runs::RunRecord {
                id: id.into(),
                room_id: "room".into(),
                agent: AgentId::Claude,
                created,
                finished: Some(created),
                status: crate::runs::RunStatus::Ok,
                prompt_seq: 1,
                last_seq: 2,
                retry_of: None,
                branch: None,
                error: None,
                duration_ms: None,
                first_text_ms: None,
                activities: Vec::new(),
                response_seq: None,
                tokens: None,
                estimated: false,
            });
        }
        let hub = Hub::new(Config::default(), &dir)?;
        let ids: Vec<_> = hub.runs(Some("room"), 10).into_iter().map(|run| run.id).collect();
        assert_eq!(ids, ["new", "old"]);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn due_automation_sends_prompt_and_skips_missed_without_catch_up() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(missing_agents(&dir), &dir)?;
        let room = hub.create_room("Расписание", &dir.to_string_lossy())?;
        let draft = |catch_up: bool| crate::automations::AutomationDraft {
            id: None,
            title: "Сводка".into(),
            room_id: room.id.clone(),
            prompt: "Сделай сводку".into(),
            schedule: crate::automations::Schedule::Interval { minutes: 60 },
            enabled: true,
            weekdays: vec![],
            utc_offset_minutes: Some(180),
            catch_up,
        };
        let regular = hub.save_automation(draft(false))?;
        let missed = hub.save_automation(draft(false))?;
        // Первое: срок наступил только что. Второе: простой на три часа при интервале в час.
        let started = Utc::now();
        {
            let mut store = hub.automations.list()?;
            let now = Utc::now();
            for entry in store.iter_mut() {
                entry.schedule_since = Some(if entry.id == regular.id { now - chrono::TimeDelta::minutes(61) } else { now - chrono::TimeDelta::hours(3) });
            }
            // Хранилище пишется целиком: сохраняем отметки через публичный API.
            std::fs::write(dir.join("automations.json"), serde_json::to_vec(&store)?)?;
        }
        hub.run_due_automations(started)?;
        let after = hub.automations()?;
        let regular = after.iter().find(|entry| entry.id == regular.id).unwrap();
        assert_eq!(regular.last_status.as_deref(), Some("Промпт отправлен"));
        let missed = after.iter().find(|entry| entry.id == missed.id).unwrap();
        assert!(
            missed.last_status.as_deref().is_some_and(|status| status.contains("Пропущено")),
            "пропуск без догона отмечается: {:?}",
            missed.last_status
        );

        settle(&hub, &room.id).await;
        // С догоном тот же пропуск выполняется.
        let catch_up = hub.save_automation(crate::automations::AutomationDraft {
            id: Some(missed.id.clone()),
            title: "Сводка".into(),
            room_id: room.id.clone(),
            prompt: "Сделай сводку".into(),
            schedule: crate::automations::Schedule::Interval { minutes: 60 },
            enabled: true,
            weekdays: vec![],
            utc_offset_minutes: Some(180),
            catch_up: true,
        })?;
        {
            let mut store = hub.automations.list()?;
            for entry in store.iter_mut().filter(|entry| entry.id == catch_up.id) {
                entry.schedule_since = Some(Utc::now() - chrono::TimeDelta::hours(3));
                entry.last_run = None;
            }
            std::fs::write(dir.join("automations.json"), serde_json::to_vec(&store)?)?;
        }
        hub.run_due_automations(started)?;
        let retried = hub.automations()?.into_iter().find(|entry| entry.id == catch_up.id).unwrap();
        assert_eq!(retried.last_status.as_deref(), Some("Промпт отправлен"));

        settle(&hub, &room.id).await;
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn claude_api_profile_supports_text_read_edit_checked_and_full_modes() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-claude-modes-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("CCode", &dir.to_string_lossy())?;
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": { id.name(): {
            "name": "CCode", "alias": "ccode", "launch": { "bin": "", "args": [] },
            "claude_api": { "base_url": "https://api.ccode.si", "model": "glm-5.3-free" }
        } } } }))?;
        let provider = hub.providers().into_iter().find(|p| p.id == id).unwrap();
        assert!(provider.claude_api && !provider.chat_api);
        assert_eq!(
            provider.capabilities.permissions,
            vec![Permission::Read, Permission::Edits, Permission::Auto, Permission::Full]
        );
        // Новый чат Anthropic-профиля начинается без файловых инструментов.
        let fresh = hub.create_room("Fresh", &dir.to_string_lossy())?;
        assert_eq!(fresh.agents[&id].permission, Permission::Read);
        assert!(!fresh.chat_tools.contains(&id));
        // «Только чтение» включает инструменты проекта, но не полный доступ.
        hub.set_agent_access(&room.id, id, AgentSettings { model: "glm-5.3-free".into(), permission: Permission::Read, ..Default::default() }, true)?;
        let read = hub.room(&room.id)?;
        assert_eq!(read.room.chat_tools, vec![id]);
        assert_eq!(read.room.agents[&id].permission, Permission::Read);
        // «Только текст» выключает инструменты проекта.
        hub.set_agent_access(&room.id, id, AgentSettings { model: "glm-5.3-free".into(), permission: Permission::Read, ..Default::default() }, false)?;
        assert!(hub.room(&room.id)?.room.chat_tools.is_empty());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn api_profile_url_change_keeps_history_but_starts_a_new_external_session() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-api-profile-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_quick_room("", None)?;
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": { id.name(): {
            "name": "Old", "alias": "old", "launch": { "bin": "", "args": [] },
            "claude_api": { "base_url": "https://old.example.test", "model": "m1" }
        } } } }))?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&room.id).unwrap();
            state.room.sessions.insert(id, "claude-session".into());
            state.messages.push(msg(1, Author::User, "history"));
        }
        let new_api = agents::claude_api::ClaudeApi {
            base_url: "https://new.example.test".into(),
            model: "m1".into(),
            ..Default::default()
        };
        hub.update_api_profile(id, "New".into(), "new".into(), new_api.clone())?;
        let after = hub.room(&room.id)?;
        assert!(!after.room.sessions.contains_key(&id), "сессия прежнего API не продолжается");
        assert_eq!(hub.messages(&room.id)?.len(), 1, "история MeCode сохраняется");
        let profile = hub.preferences().acp_profiles.get(id).cloned().unwrap();
        assert_eq!(profile.name, "New");
        assert_eq!(profile.alias, "new");
        assert_eq!(profile.claude_api.as_ref().unwrap().base_url, new_api.base_url);
        // Конфликт псевдонима: файл настроек и профиль не меняются частично.
        assert!(hub.update_api_profile(id, "Broken".into(), "claude".into(), new_api).is_err());
        assert_eq!(hub.preferences().acp_profiles.get(id).unwrap().name, "New");
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let restored = hub.preferences().acp_profiles.get(id).cloned().unwrap();
        assert_eq!((restored.name.as_str(), restored.alias.as_str()), ("New", "new"));
        assert_eq!(restored.claude_api.unwrap().base_url, "https://new.example.test");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn old_codex_notices_collapse_without_rewriting_history() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-notices-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_quick_room("", None)?;
        let warning = "Codex is ignoring 1 unrecognized configuration setting. Check for typos or deprecated settings.\nuser (config.toml): `computer_use.windows.always_allowed_app_ids` is ignored.";
        for (i, text) in ["401 Unauthorized", warning, warning].iter().enumerate() {
            let mut row = msg(i as u64 + 1, Author::Codex, text);
            row.kind = MessageKind::Error;
            hub.store.append_message(&room.id, &row)?;
        }
        drop(hub);
        let path = dir.join("rooms").join(&room.id).join("messages.jsonl");
        let raw = std::fs::read(&path)?;
        let hub = Hub::new(Config::default(), &dir)?;
        let history = hub.messages(&room.id)?;
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].kind, MessageKind::Error);
        assert_eq!(history[1].kind, MessageKind::Activity);
        assert_eq!(history[1].seq, 3);
        assert_eq!(hub.rooms.lock().unwrap()[&room.id].next_seq(), 4);
        assert_eq!(std::fs::read(&path)?, raw);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn damaged_message_does_not_hide_other_history_on_restart() -> anyhow::Result<()> {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("mecode-history-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_quick_room("", None)?;
        hub.store.append_message(&room.id, &msg(1, Author::User, "first"))?;
        let path = dir.join("rooms").join(&room.id).join("messages.jsonl");
        std::fs::OpenOptions::new().append(true).open(path)?.write_all(b"\xff\n{bad\n{partial")?;
        hub.store.append_message(&room.id, &msg(3, Author::User, "last"))?;
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let history = hub.messages(&room.id)?;
        assert_eq!(history.iter().map(|m| m.seq).collect::<Vec<_>>(), [1, 3]);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn send_fails_when_messages_jsonl_is_directory() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Test", &dir.to_string_lossy())?;
        let messages_path = dir.join("rooms").join(&room.id).join("messages.jsonl");
        std::fs::create_dir_all(&messages_path)?;
        let key = uuid::Uuid::new_v4();
        let file = hub.upload_attachment(&room.id, "draft.txt", b"draft", Some(key))?;
        let res = hub.send(&room.id, "q", SendOptions { attachments: vec![file.id.clone()], ..Default::default() });
        assert_eq!(hub.pending_upload_id(&room.id, key)?, Some(file.id));
        assert!(res.is_err());
        assert!(hub.messages(&room.id)?.is_empty());
        assert!(hub.room(&room.id)?.busy.is_empty());
        drop(hub);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn recover_interrupted_requeues_in_flight_agent() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Test", &dir.to_string_lossy())?;
        hub.patch_preferences(serde_json::json!({
            "resume_interrupted": true,
            "max_concurrent_agents": 1
        }))?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            st.room.in_flight = vec![AgentId::Claude];
            hub.store.save_room(&st.room)?;
        }
        drop(hub);

        for _ in 0..2 {
            let hub = Hub::new(Config::default(), &dir)?;
            {
                let mut turns = hub.turns.lock().unwrap();
                turns.running = 1;
            }
            hub.recover_interrupted();
            let room_state = hub.room(&room.id)?;
            assert_eq!(room_state.room.queued, vec![AgentId::Claude]);
            assert_eq!(room_state.queued, vec![AgentId::Claude]);
            drop(hub);
        }
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn fifty_sequential_mock_chat_turns() -> anyhow::Result<()> {
        check_chat_turns(50, false).await
    }

    #[tokio::test]
    async fn length_finish_reason_is_sent_as_chat() -> anyhow::Result<()> {
        check_chat_turns(1, true).await
    }

    async fn check_chat_turns(count: usize, partial: bool) -> anyhow::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = std::env::temp_dir().join(format!("test-{}", uuid::Uuid::new_v4()));
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        let base_url = format!("http://{}/v1", addr);

        let server = tokio::spawn(async move {
            for i in 0..count {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).await.unwrap();
                    assert!(n > 0);
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                        && let Ok(body) = serde_json::from_slice::<serde_json::Value>(&buf[pos + 4..])
                    {
                        assert!(body.to_string().contains(&format!("q-{i:03}")));
                        let resp_body = serde_json::json!({
                            "choices": [{
                                "message": {"content": format!("answer-{:03}", i)},
                                "finish_reason": if partial { "length" } else { "stop" }
                            }]
                        })
                        .to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            resp_body.len(),
                            resp_body
                        );
                        sock.write_all(resp.as_bytes()).await.unwrap();
                        sock.shutdown().await.ok();
                        break;
                    }
                }
            }
        });

        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Test", &dir.to_string_lossy())?;
        let agent = AgentId::AcpProfile(uuid::Uuid::new_v4());
        hub.patch_preferences(serde_json::json!({
            "acp_profiles": {
                "entries": {
                    agent.name(): {
                        "name": "Local",
                        "alias": "localtest",
                        "launch": {"bin": "", "args": []},
                        "chat_api": {
                            "base_url": base_url,
                            "models": ["demo"],
                            "keyed": false
                        }
                    }
                }
            }
        }))?;
        hub.set_target(&room.id, agent.into())?;
        hub.set_agent(
            &room.id,
            agent,
            AgentSettings { model: "demo".into(), ..Default::default() },
        )?;

        for i in 0..count {
            hub.send(&room.id, &format!("q-{:03}", i), SendOptions::default())?;
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let st = hub.room(&room.id)?;
                    if st.busy.is_empty() && st.queued.is_empty() {
                        break Ok::<(), anyhow::Error>(());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await
            .map_err(|_| anyhow::anyhow!("turn timeout"))??;
            let msgs = hub.messages(&room.id)?;
            let last = msgs.last().unwrap();
            if partial {
                assert_eq!(last.kind, MessageKind::Error);
            } else {
                assert_eq!(last.text, format!("answer-{:03}", i));
            }
        }

        tokio::time::timeout(std::time::Duration::from_secs(5), server)
            .await
            .map_err(|_| anyhow::anyhow!("server timeout"))??;

        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let msgs: Vec<_> = hub.messages(&room.id)?.into_iter().filter(|m| m.kind == MessageKind::Chat).collect();
        assert_eq!(msgs.len(), 2 * count);
        for i in 0..count {
            assert_eq!(msgs[i * 2].kind, MessageKind::Chat);
            assert_eq!(msgs[i * 2].author, Author::User);
            assert_eq!(msgs[i * 2].text, format!("q-{:03}", i));
            assert_eq!(msgs[i * 2 + 1].kind, MessageKind::Chat);
            assert_eq!(msgs[i * 2 + 1].author, Author::from(agent));
            if partial {
                assert!(msgs[i * 2 + 1].text.contains("Неполный ответ"));
                assert!(msgs[i * 2 + 1].text.contains("answer-000"));
            } else {
                assert_eq!(msgs[i * 2 + 1].text, format!("answer-{:03}", i));
            }
        }
        drop(hub);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    /// Имитация `codex app-server`, которая рисует: картинка приходит событием, а не текстом.
    #[cfg(windows)]
    const DRAWING_SERVER: &str = r#"
import base64, json, os, sys
HERE = os.path.dirname(sys.argv[0])
PNG = b"\x89PNG\r\n\x1a\n" + b"picture"
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def item(o): send({"method":"item/completed","params":{"threadId":"s","turnId":"t","item":o}})
def say(text): item({"type":"agentMessage","id":"m","text":text})
def draw(**extra): item({"type":"imageGeneration","id":"exec-1","status":"completed","failure":None, **extra})
for raw in sys.stdin:
    m = json.loads(raw); i = m.get("id"); method = m.get("method")
    if method in ("initialize", "config/read"): send({"id":i,"result":{}})
    elif method in ("thread/start", "thread/resume"):
        p = m["params"]
        kind = {"read-only":"readOnly","workspace-write":"workspaceWrite","danger-full-access":"dangerFullAccess"}[p["sandbox"]]
        # Как настоящий Codex на Windows: без выбранной песочницы запись в папку молча превращается в чтение.
        if kind == "workspaceWrite" and "windows.sandbox" not in p["config"]: kind = "readOnly"
        send({"id":i,"result":{"thread":{"id":"s"},"sandbox":{"type":kind},"approvalPolicy":p["approvalPolicy"],"approvalsReviewer":p["approvalsReviewer"]}})
    elif method == "turn/start":
        text = m["params"]["input"][-1]["text"].split("---")[-1]
        send({"id":i,"result":{"turn":{"id":"t"}}})
        if "FILE" in text:
            path = os.path.join(HERE, "exec-1.png")
            with open(path, "wb") as f: f.write(PNG)
            draw(savedPath=path, result="ignored")
            say("Вот маяк"); say("Готово")
        elif "SILENT" in text: draw(savedPath=None, result=base64.b64encode(PNG).decode())
        else:
            path = os.path.join(HERE, "secret.png")
            with open(path, "w") as f: f.write("KEY=1")
            draw(savedPath=path); say("Не вышло")
        send({"method":"turn/completed","params":{"threadId":"s","turn":{"id":"t","status":"completed"}}})
"#;

    #[cfg(windows)]
    #[tokio::test]
    async fn codex_pictures_are_attached_to_its_reply() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, account) = (dir.join("project"), dir.join("account"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&account)?;
        std::fs::write(account.join("server.py"), DRAWING_SERVER)?;
        std::fs::write(account.join("codex.cmd"), "@chcp 65001 >nul\r\n@python -X utf8 -I \"%~dp0server.py\"\r\n")?;
        let mut config = Config::default();
        config.codex.bin = account.join("codex.cmd").to_string_lossy().into_owned();
        config.codex.account_home = Some(account.clone());
        let data = dir.join("data");
        let hub = Hub::new(config.clone(), &data)?;
        let room = hub.create_room("Рисунки", &workspace.to_string_lossy())?;
        let turn = async |text: &str| -> anyhow::Result<Vec<Message>> {
            let before = hub.messages(&room.id)?.len();
            hub.send(&room.id, &format!("@codex {text}"), SendOptions::default())?;
            settle(&hub, &room.id).await;
            Ok(hub.messages(&room.id)?.into_iter().skip(before).filter(|m| m.author == Author::Codex).collect())
        };
        let png = b"\x89PNG\r\n\x1a\npicture";

        let replies = turn("FILE").await?;
        assert_eq!(replies.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Вот маяк", "Готово"]);
        let [file] = &replies[0].attachments[..] else { panic!("картинка стоит под своим текстом: {replies:?}") };
        assert!(replies[1].attachments.is_empty(), "картинка не повторяется");
        assert!(file.is_image && file.local.is_none());
        assert_eq!(file.name, "exec-1.png");
        assert!(file.path.starts_with(std::path::absolute(data.join("rooms").join(&room.id))?), "лежит в папке чата: {:?}", file.path);
        std::fs::remove_file(account.join("exec-1.png"))?;
        assert_eq!(std::fs::read(&file.path)?, png, "исходник больше не нужен");

        // Codex закончил ход молча: картинка всё равно в чате.
        let replies = turn("SILENT").await?;
        assert_eq!(replies.len(), 1);
        assert_eq!((replies[0].text.as_str(), replies[0].attachments.len()), ("Картинка готова.", 1));
        assert_eq!(std::fs::read(&replies[0].attachments[0].path)?, png);

        // Под видом картинки другой файл в чат не попадает, а ответ не теряется.
        let replies = turn("BROKEN").await?;
        assert_eq!(replies.iter().map(|m| m.kind).collect::<Vec<_>>(), [MessageKind::Activity, MessageKind::Chat]);
        assert!(replies[0].text.contains("не изображение"), "{}", replies[0].text);
        assert!(replies[1].attachments.is_empty());

        // После перезапуска картинки на месте, а второй агент получает путь к ним.
        let saved = hub.messages(&room.id)?;
        drop(hub);
        let hub = Hub::new(config, &data)?;
        let loaded = hub.messages(&room.id)?;
        assert_eq!(loaded.iter().map(|m| &m.attachments).collect::<Vec<_>>(), saved.iter().map(|m| &m.attachments).collect::<Vec<_>>());
        let first = loaded.iter().find(|m| !m.attachments.is_empty()).unwrap();
        assert!(format_prompt(AgentId::Claude, &[first]).contains(&first.attachments[0].path.display().to_string()));
        assert!(hub.save_agent_picture("missing", agents::Picture::Base64("iVBORw0KGgo=".into())).is_err());
        assert!(!data.join("rooms").join("missing").exists(), "удалённый чат не появляется снова");
        assert!(hub.save_agent_picture(&room.id, agents::Picture::File(r"\\192.0.2.1\share\a.png".into())).is_err());
        drop(hub);
        // Поддельный Codex держит папку проекта, пока завершается.
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!dir.exists());
        Ok(())
    }

    #[cfg(windows)]
    const PLANNING_SERVER: &str = r#"
import json, os, sys, time
HERE = os.path.dirname(sys.argv[0])
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def plan(note, *steps): send({"method":"turn/plan/updated","params":{"threadId":"s","turnId":"t","explanation":note,"plan":[{"step":s,"status":k} for s, k in steps]}})
for raw in sys.stdin:
    m = json.loads(raw); i = m.get("id"); method = m.get("method")
    if method in ("initialize", "config/read"): send({"id":i,"result":{}})
    elif method in ("thread/start", "thread/resume"):
        p = m["params"]
        kind = {"read-only":"readOnly","workspace-write":"workspaceWrite","danger-full-access":"dangerFullAccess"}[p["sandbox"]]
        send({"id":i,"result":{"thread":{"id":"s"},"sandbox":{"type":kind},"approvalPolicy":p["approvalPolicy"],"approvalsReviewer":p["approvalsReviewer"]}})
    elif method == "turn/start":
        send({"id":i,"result":{"turn":{"id":"t"}}})
        if "PLAN" in m["params"]["input"][-1]["text"].split("---")[-1]:
            plan("Сначала читаю", ("Прочитать", "inProgress"), ("Проверить", "pending"))
            while not os.path.exists(os.path.join(HERE, "go")): time.sleep(.02)
            plan(None, ("Прочитать", "completed"), ("Проверить", "completed"))
        send({"method":"item/completed","params":{"threadId":"s","turnId":"t","item":{"type":"agentMessage","id":"m","text":"Готово"}}})
        send({"method":"turn/completed","params":{"threadId":"s","turn":{"id":"t","status":"completed"}}})
"#;

    #[cfg(windows)]
    #[tokio::test]
    async fn plan_is_live_during_the_turn_and_stays_in_the_chat() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, account) = (dir.join("project"), dir.join("account"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&account)?;
        std::fs::write(account.join("server.py"), PLANNING_SERVER)?;
        std::fs::write(account.join("codex.cmd"), "@chcp 65001 >nul\r\n@python -X utf8 -I \"%~dp0server.py\"\r\n")?;
        let mut config = Config::default();
        config.codex.bin = account.join("codex.cmd").to_string_lossy().into_owned();
        config.codex.account_home = Some(account.clone());
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("План", &workspace.to_string_lossy())?;
        let settings = AgentSettings { permission: Permission::Full, ..Default::default() };
        hub.set_agent(&room.id, AgentId::Codex, settings)?;
        let mut events = hub.subscribe();
        hub.send(&room.id, "@codex PLAN", SendOptions::default())?;
        let plan = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if let Event::AgentPlan { plan, .. } = events.recv().await? { return anyhow::Ok(plan); }
            }
        }).await??;
        assert_eq!((plan.note.as_str(), plan.steps.len()), ("Сначала читаю", 2));
        // Окно, открытое посреди хода, получает план вместе с историей.
        let page = serde_json::to_value(hub.history_page(&room.id, None, false)?)?;
        assert_eq!(page["plans"]["codex"]["steps"][0], serde_json::json!({"text":"Прочитать","state":"in_progress"}));

        std::fs::write(account.join("go"), "")?;
        settle(&hub, &room.id).await;
        let page = serde_json::to_value(hub.history_page(&room.id, None, false)?)?;
        assert!(page["plans"].is_null(), "после хода живого плана нет");
        let said = |hub: &Hub| -> Vec<(MessageKind, String)> {
            hub.messages(&room.id).unwrap().into_iter().filter(|m| m.author == Author::Codex).map(|m| (m.kind, m.text)).collect()
        };
        assert_eq!(said(&hub), [(MessageKind::Chat, "Готово".into()), (MessageKind::Activity, "План\n[x] Прочитать\n[x] Проверить".into())]);

        hub.send(&room.id, "@codex ещё", SendOptions::default())?;
        settle(&hub, &room.id).await;
        assert_eq!(said(&hub).len(), 3, "старый план не повторяется после хода без плана");
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Запасной `codex exec` о картинках молчит: он только складывает их в папку сессии.
    #[cfg(windows)]
    const DRAWING_EXEC: &str = r#"
import json, os, sys, time
if "exec" not in sys.argv: sys.exit(1)
text = sys.stdin.read()
folder = os.path.join(os.environ["CODEX_HOME"], "generated_images", "s-1"); os.makedirs(folder, exist_ok=True)
def send(o): print(json.dumps(o), flush=True)
def say(text): send({"type":"item.completed","item":{"type":"agent_message","text":text}})
def draw(name):
    time.sleep(0.5)  # рисование не мгновенное: прошлая реплика уже в чате
    with open(os.path.join(folder, name), "wb") as f: f.write(b"\x89PNG\r\n\x1a\npicture")
send({"type":"thread.started","thread_id":"s-1"})
if "FIRST" in text: say("Рисую"); draw("exec-1.png"); say("Вот маяк")
elif "LAST" in text: say("Сейчас будет"); draw("exec-2.png")
else: say("Без картинок")
send({"type":"turn.completed","usage":{}})
"#;

    #[cfg(windows)]
    #[tokio::test]
    async fn pictures_drawn_through_codex_exec_reach_the_chat_once() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, account) = (dir.join("project"), dir.join("account"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&account)?;
        std::fs::write(account.join("exec.py"), DRAWING_EXEC)?;
        std::fs::write(account.join("codex.cmd"), "@chcp 65001 >nul\r\n@python -X utf8 -I \"%~dp0exec.py\" %*\r\n")?;
        let mut config = Config::default();
        config.codex.bin = account.join("codex.cmd").to_string_lossy().into_owned();
        config.codex.account_home = Some(account.clone());
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Запасной путь", &workspace.to_string_lossy())?;
        let turn = async |text: &str| -> anyhow::Result<Vec<(String, Vec<String>)>> {
            let before = hub.messages(&room.id)?.len();
            hub.send(&room.id, &format!("@codex {text}"), SendOptions::default())?;
            settle(&hub, &room.id).await;
            Ok(hub.messages(&room.id)?.into_iter().skip(before).filter(|m| m.author == Author::Codex)
                .map(|m| (m.text, m.attachments.into_iter().map(|a| a.name).collect())).collect())
        };
        let said = |text: &str, files: &[&str]| (text.to_owned(), files.iter().map(|f| f.to_string()).collect::<Vec<_>>());
        assert_eq!(turn("FIRST").await?, [said("Рисую", &[]), said("Вот маяк", &["exec-1.png"])]);
        assert_eq!(turn("NOTHING").await?, [said("Без картинок", &[])], "старая картинка не повторяется");
        let last = turn("LAST").await?;
        assert_eq!(last.iter().flat_map(|(_, files)| files).collect::<Vec<_>>(), ["exec-2.png"], "{last:?}");
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!dir.exists());
        Ok(())
    }

    #[test]
    fn claude_compacts_at_600k_by_default_and_the_choice_survives() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        // Настройки прошлых версий поля не знают.
        let old: crate::model::ProviderOptions = serde_json::from_str(r#"{"claude_chrome":true}"#)?;
        assert_eq!((old.claude_compact_limit(), old.claude_compact_window()), (Some(600_000), Some(633_000)));
        hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_compact_at": 0 } }))?;
        assert_eq!(hub.preferences().provider_options.claude_compact_window(), None);
        assert!(hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_compact_at": -5 } })).is_err());
        hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_compact_at": 400_000 } }))?;
        drop(hub);
        assert_eq!(Hub::new(Config::default(), &dir)?.preferences().provider_options.claude_compact_window(), Some(433_000));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// Имитации Claude Code и `codex app-server` с собственным сжатием и временными копиями сессий.
    #[cfg(windows)]
    const SESSION_CLAUDE: &str = r#"
import json, os, sys
HERE = os.path.dirname(sys.argv[0]); args = sys.argv[1:]
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def say(t, used, **more): send({"type":"assistant","message":{"content":[{"type":"text","text":t}],"usage":{"input_tokens":used}},**more})
def turn(text):
    with open(os.path.join(HERE, "claude.log"), "a", encoding="utf8") as f:
        f.write(json.dumps({"args": args, "text": text, "pid": os.getpid(), "base": os.environ.get("ANTHROPIC_BASE_URL")}, ensure_ascii=False) + "\n")
    send({"type":"system","subtype":"init","session_id":"side" if "--fork-session" in args else "claude-1"})
    if text.startswith("/compact"):
        if "НЕЧЕГО" in text: say("Not enough messages to compact.", 0)
        else: send({"type":"system","subtype":"compact_boundary","compact_metadata":{"pre_tokens":456000,"post_tokens":8212}})
        send({"type":"result","subtype":"success","result":"","modelUsage":{}})
        return
    if "ПАРА" in text or "<mecode_fix" in text:
        fixing = "<mecode_fix" in text
        with open("result.txt", "w", encoding="utf8") as f: f.write("исправлено" if fixing else "черновик")
        send({"type":"assistant","message":{"content":[{"type":"tool_use","id":"w","name":"Write","input":{"file_path":os.path.abspath("result.txt"),"content":"x"}}]}})
        send({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"w","content":"ok"}]}})
        say('Исправил. @codex глянь\n```mecode-fixes\n{"items":[{"n":1,"status":"fixed"},{"n":2,"status":"disputed","note":"так просили"}]}\n```' if fixing else "Сделал, @codex проверь", 1000)
        send({"type":"result","subtype":"success","usage":{"input_tokens":1000,"output_tokens":50},"modelUsage":{"m":{"contextWindow":1000000}}})
        return
    if "ОТКАЗ" in text:
        send({"type":"result","subtype":"success","is_error":True,"result":"Not logged in"}); sys.exit(1)
    if "УПАДИ" in text: sys.stderr.write("нет такой сессии\n"); sys.exit(1)
    if "ДОЛГО" in text:
        # Сообщение посреди работы: Claude Code сам решает, когда его прочитать.
        say("Начал", 1000)
        m = json.loads(sys.stdin.readline())
        if "СБОЙ" in text: sys.stderr.write("процесс упал\n"); sys.exit(1)
        with open(os.path.join(HERE, "passed.log"), "a", encoding="utf8") as f:
            f.write(json.dumps({"text": m["message"]["content"], "pid": os.getpid()}, ensure_ascii=False) + "\n")
        usage = {"usage":{"input_tokens":10,"output_tokens":5}}
        read = lambda state: send({"type":"command_lifecycle","command_uuid":m["uuid"],"state":state})
        if "ПОЗДНО" in text:
            read("queued"); say("Ответ", 1000); send({"type":"result","subtype":"success",**usage}); read("started")
        elif "СТАРЫЙ" not in text: read("queued"); read("started")
        say("Учёл", 1000)
        send({"type":"result","subtype":"success",**usage})
        return
    if "ПОМОЩНИК" in text: say("Черновик помощника", 23868, parent_tool_use_id="agent")
    if "ФОН" in text:
        send({"type":"system","subtype":"task_started","task_id":"b","task_type":"local_bash","is_backgrounded":True})
    say("В сторону" if "--fork-session" in args else "Ответ", 456000)
    send({"type":"result","subtype":"success","is_error":"ЛИМИТ" in text,"result":"limit reached","modelUsage":{"m":{"contextWindow":1000000}}})
    if "ФОН" in text and sys.stdin.read() == "": say("Фон закончен", 456100); send({"type":"result","subtype":"success"}); sys.exit(0)
def context(i):
    row = lambda id, n, kind="used": {"id":id,"name":id,"tokens":n,"kind":kind}
    send({"type":"control_response","response":{"subtype":"success","request_id":i,"response":{
        "categories":[row("system_prompt",20000),row("messages",8212),row("free_space",1,"free")],
        "totalTokens":28212,"rawMaxTokens":633000,"autoCompactThreshold":600000,"isAutoCompactEnabled":True}}})
if "stream-json" in args[args.index("--input-format") + 1:][:1] if "--input-format" in args else False:
    for line in sys.stdin:
        m = json.loads(line)
        if m["type"] == "user": turn(m["message"]["content"])
        elif m["request"]["subtype"] == "get_context_usage": context(m["request_id"])
else: turn(sys.stdin.read())
"#;

    #[cfg(windows)]
    fn fake_claude(cli: &Path) -> anyhow::Result<String> {
        std::fs::write(cli.join("claude.py"), SESSION_CLAUDE)?;
        // Пакетный файл испортил бы кавычки в аргументах Claude Code, поэтому его имитация запускается напрямую.
        let (launcher, program) = (cli.join("claude.rs"), cli.join("claude.exe"));
        std::fs::write(&launcher, format!(
            "fn main(){{let s=std::process::Command::new(\"python\").args([\"-X\",\"utf8\",\"-I\",{:?}]).args(std::env::args_os().skip(1)).status().unwrap();std::process::exit(s.code().unwrap_or(1));}}",
            cli.join("claude.py").to_string_lossy()))?;
        anyhow::ensure!(std::process::Command::new("rustc").arg(&launcher).arg("-o").arg(&program).status()?.success());
        Ok(program.to_string_lossy().into_owned())
    }

    /// Claude Code не перечитывает правила в начатом разговоре, поэтому изменения приходят с сообщением.
    #[cfg(windows)]
    #[tokio::test]
    async fn claude_learns_changed_notes_and_instructions_once() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        config.claude.bin = fake_claude(&cli)?;
        let last = || -> serde_json::Value {
            serde_json::from_str(std::fs::read_to_string(cli.join("claude.log")).unwrap().lines().last().unwrap()).unwrap()
        };
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Заметки", &workspace.to_string_lossy())?;
        let (id, scope) = (room.id.as_str(), hub.memory_scope(&room.workspace));
        let ask = async |text: &str| -> anyhow::Result<(String, serde_json::Value)> {
            hub.send(id, &format!("@claude {text}"), SendOptions::default())?;
            settle(&hub, id).await;
            let call = last();
            Ok((call["text"].as_str().unwrap().to_owned(), call))
        };
        let note = |id: &str, text: &str, old: Option<&str>| hub.update_project_note(&room.id, scope.clone(), id.into(), Some(text.into()), false, None, old.map(str::to_owned));

        hub.patch_preferences(serde_json::json!({"custom_instructions": "Пиши коротко"}))?;
        note("a", "Сборка: npm run build", None)?;
        let (text, first) = ask("первое").await?;
        assert!(text.contains("Пиши коротко") && !text.contains("npm run build"));
        assert!(first["args"].as_array().unwrap().iter().any(|a| a.as_str().unwrap().contains("npm run build")), "начальные заметки Claude Code запишет сам");
        let (text, _) = ask("второе").await?;
        assert!(!text.contains("Пиши коротко") && !text.contains("npm run build"), "повторять нечего: {text}");

        // Правка заметки доходит до того же процесса, и только один раз.
        note("a", "Сборка: pnpm build", Some("Сборка: npm run build"))?;
        let (text, changed) = ask("третье").await?;
        assert!(text.contains("pnpm build") && !text.contains("Пиши коротко") && !text.contains("Current Mecode rules"), "{text}");
        assert_eq!(changed["pid"], first["pid"], "ради заметки Claude Code не перезапускается");
        assert!(!ask("четвёртое").await?.0.contains("pnpm build"));

        // После сжатия неизвестно, что осталось в разговоре: всё приходит ещё раз.
        hub.compact_sessions(id, None, "")?;
        settle(&hub, id).await;
        let (text, _) = ask("пятое").await?;
        assert!(["pnpm build", "Пиши коротко", "Current Mecode rules"].iter().all(|part| text.contains(part)), "{text}");
        assert!(!ask("шестое").await?.0.contains("pnpm build"));

        // Учёт переживает перезапуск Mecode.
        drop(hub);
        let saved = std::fs::read_to_string(dir.join("data/rooms").join(id).join("room.json"))?;
        assert!(saved.contains("agent_prompts"));
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Claude Code остаётся открытым между сообщениями, но не тогда, когда это изменило бы его работу.
    #[cfg(windows)]
    #[tokio::test]
    async fn claude_stays_open_between_messages() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        config.claude.bin = fake_claude(&cli)?;
        let calls = || -> Vec<serde_json::Value> {
            std::fs::read_to_string(cli.join("claude.log")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        };
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Быстрые ответы", &workspace.to_string_lossy())?;
        let id = room.id.as_str();
        let ask = async |text: &str| -> anyhow::Result<serde_json::Value> {
            let seen = calls().len();
            hub.send(id, &format!("@claude {text}"), SendOptions::default())?;
            settle(&hub, id).await;
            anyhow::ensure!(calls().len() == seen + 1, "ход выполнен один раз");
            Ok(calls().pop().unwrap())
        };
        let resumed = |call: &serde_json::Value| call["args"].as_array().unwrap().iter().any(|a| a == "--resume");

        let mut updates = hub.subscribe();
        let first = ask("первое").await?;
        let second = ask("второе").await?;
        assert_eq!(first["pid"], second["pid"], "второе сообщение идёт в тот же процесс");
        assert!(!resumed(&second) && second["text"].as_str().unwrap().contains("второе"));
        let live = std::iter::from_fn(|| updates.try_recv().ok()).filter(|event| matches!(event, Event::ContextUpdated { .. })).count();
        assert!(live >= 1, "шкала обновляется посреди хода");

        // Помощник работает в своём контексте: его размер и текст не относятся к чату.
        let count = hub.messages(id)?.len();
        ask("ПОМОЩНИК").await?;
        assert_eq!(hub.room(id)?.room.context[&AgentId::Claude].used, 456_000);
        assert!(hub.messages(id)?.iter().skip(count).all(|m| !m.text.contains("Черновик помощника")));

        // Сжатие в том же процессе: полный размер окна, а не одной переписки, и готовая разбивка.
        let mut updates = hub.subscribe();
        hub.compact_sessions(id, None, "")?;
        settle(&hub, id).await;
        assert_eq!(calls().pop().unwrap()["pid"], first["pid"]);
        let usage = hub.room(id)?.room.context[&AgentId::Claude];
        assert_eq!((usage.used, usage.window), (28_212, Some(1_000_000)));
        assert!(std::iter::from_fn(|| updates.try_recv().ok()).any(|event|
            matches!(event, Event::ContextUpdated { report: Some(report), .. } if report.used == 28_212)));
        assert_eq!(hub.claude_context(id).await?.parts.len(), 2);

        // Другой доступ требует нового процесса с той же сессией.
        hub.set_agent(id, AgentId::Claude, AgentSettings { permission: Permission::Read, ..Default::default() })?;
        let other = ask("третье").await?;
        assert!(other["pid"] != first["pid"] && resumed(&other), "{other}");

        // Правила проекта Claude Code читает при запуске: после правки CLAUDE.md старый процесс не подходит.
        std::fs::write(workspace.join("CLAUDE.md"), "Отвечай кратко")?;
        let ruled = ask("по новым правилам").await?;
        assert!(ruled["pid"] != other["pid"] && resumed(&ruled));
        let other = ruled;

        // Фоновая команда: ввод закрыт, Claude Code доделывает работу и выходит, как при отдельном запуске.
        let background = ask("ФОН").await?;
        assert_eq!(background["pid"], other["pid"]);
        assert!(hub.messages(id)?.iter().any(|m| m.text == "Фон закончен"));
        let after = ask("четвёртое").await?;
        assert!(after["pid"] != background["pid"] && resumed(&after));

        // Причина названа один раз: код выхода под ней ничего не объясняет и заслонил бы её.
        let count = hub.messages(id)?.len();
        ask("ОТКАЗ").await?;
        let errors: Vec<_> = hub.messages(id)?.into_iter().skip(count).filter(|m| m.kind == MessageKind::Error).map(|m| m.text).collect();
        assert_eq!(errors, ["Not logged in"]);
        assert_eq!(hub.runs(Some(id), 1)[0].status, crate::runs::RunStatus::Failed);

        // После отказа провайдера следующий ход начинает с чистого процесса.
        let refused = ask("ЛИМИТ").await?;
        let again = ask("пятое").await?;
        assert_ne!(refused["pid"], again["pid"]);

        // Сбой процесса объясняет он сам, а чат остаётся рабочим.
        ask("УПАДИ").await?;
        let error = hub.messages(id)?.pop().unwrap();
        assert!(error.kind == MessageKind::Error && error.text.contains("нет такой сессии"), "{}", error.text);
        ask("шестое").await?;

        // Настройка возвращает отдельный запуск на каждое сообщение.
        hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_keep_open": false } }))?;
        let (a, b) = (ask("седьмое").await?, ask("восьмое").await?);
        assert!(a["pid"] != b["pid"] && !a["args"].to_string().contains("--input-format"));

        hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_keep_open": true } }))?;
        ask("девятое").await?;
        // Удалённый чат сразу отпускает папку проекта.
        hub.delete(id)?;
        for _ in 0..100 {
            if std::fs::remove_dir_all(&workspace).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!workspace.exists());
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!dir.exists());
        Ok(())
    }

    /// Сообщение посреди работы Claude читает в том же ходе, а если не смог — в следующем.
    #[cfg(windows)]
    #[tokio::test]
    async fn claude_reads_messages_while_working() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        config.claude.bin = fake_claude(&cli)?;
        let log = |name: &str| -> Vec<serde_json::Value> {
            std::fs::read_to_string(cli.join(name)).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        };
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Сразу", &workspace.to_string_lossy())?;
        let id = room.id.as_str();
        let now = || SendOptions { steer: true, ..Default::default() };
        // Запускает долгий ход и ждёт, пока Claude возьмётся за работу.
        let start = async |text: &str| -> anyhow::Result<()> {
            let seen = hub.messages(id)?.len();
            hub.send(id, &format!("@claude ДОЛГО {text}"), SendOptions::default())?;
            for _ in 0..500 {
                if hub.messages(id)?.iter().skip(seen).any(|m| m.text == "Начал") { return Ok(()); }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            bail!("ход не начался")
        };
        let texts = |from: usize| -> Vec<String> {
            hub.messages(id).unwrap().into_iter().skip(from).map(|m| m.text).collect()
        };

        // Очередь уходит вместе с новым сообщением, работа не прерывается.
        let mut updates = hub.subscribe();
        start("первое").await?;
        hub.send(id, "@claude из очереди", SendOptions::default())?;
        let picture = hub.add_attachment(id, "экран.png", b"png")?;
        let sent = hub.send(id, "@claude добавь тесты", SendOptions { attachments: vec![picture.id], ..now() })?;
        assert!(hub.room(id)?.queued.is_empty());
        settle(&hub, id).await;
        assert_eq!(texts(0), ["@claude ДОЛГО первое", "Начал", "@claude из очереди", "@claude добавь тесты", "Учёл"]);
        let passed = log("passed.log").pop().unwrap();
        for part in ["из очереди", "добавь тесты", "экран.png", "пока ты работаешь"] {
            assert!(passed["text"].as_str().unwrap().contains(part), "{part}: {passed}");
        }
        assert_eq!((log("claude.log").len(), &log("claude.log")[0]["pid"]), (1, &passed["pid"]));
        assert_eq!(hub.room(id)?.room.cursors[&AgentId::Claude], sent.seq);
        let marks: Vec<_> = std::iter::from_fn(|| updates.try_recv().ok())
            .filter_map(|event| match event { Event::MessagePassed { seq, read, .. } => Some((seq, read)), _ => None }).collect();
        assert_eq!(marks, [(sent.seq, false), (sent.seq, true)]);

        // Ответ уже дописан: Claude отвечает на сообщение следом, расход обоих ответов складывается.
        let from = hub.messages(id)?.len();
        start("ПОЗДНО").await?;
        hub.send(id, "@claude ещё одно", now())?;
        settle(&hub, id).await;
        assert_eq!(texts(from)[1..], ["Начал", "@claude ещё одно", "Ответ", "Учёл"]);
        assert_eq!(log("claude.log").len(), 2);
        let journal = std::fs::read_to_string(dir.join("data").join("tokens.jsonl"))?;
        let spent: serde_json::Value = serde_json::from_str(journal.lines().last().unwrap())?;
        assert_eq!((&spent["input_tokens"], &spent["output_tokens"]), (&20.into(), &10.into()), "{spent}");

        // Старый CLI о прочтении не сообщает: второй раз то же сообщение не отправляется.
        start("СТАРЫЙ").await?;
        hub.send(id, "@claude без подтверждения", now())?;
        settle(&hub, id).await;
        assert_eq!(log("claude.log").len(), 3);

        // Процесс упал, не прочитав сообщение: оно уходит следующим ходом.
        start("СБОЙ").await?;
        hub.send(id, "@claude не потеряйся", now())?;
        settle(&hub, id).await;
        let calls = log("claude.log");
        assert_eq!(calls.len(), 5);
        assert!(calls[4]["text"].as_str().unwrap().contains("не потеряйся"), "{}", calls[4]);

        // Другой доступ в идущий ход не передать: Claude начинает заново с новыми правами.
        start("ДОСТУП").await?;
        hub.set_agent(id, AgentId::Claude, AgentSettings { permission: Permission::Read, ..Default::default() })?;
        hub.send(id, "@claude только смотри", now())?;
        settle(&hub, id).await;
        let calls = log("claude.log");
        assert!(calls.len() == 7 && calls[6]["text"].as_str().unwrap().contains("только смотри"));
        assert_ne!(calls[5]["pid"], calls[6]["pid"]);

        // После «Стоп» агент сам не продолжает.
        start("СТОП").await?;
        hub.stop(id)?;
        settle(&hub, id).await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(hub.room(id)?.busy.is_empty());
        assert_eq!(log("claude.log").len(), 8);
        hub.delete(id)?;
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(())
    }

    #[cfg(windows)]
    const SESSION_CODEX: &str = r#"
import json, os, sys
HERE = os.path.dirname(sys.argv[0])
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def note(m, p): send({"method":m,"params":{"threadId":thread,"turnId":"t",**p}})
thread = "codex-1"
for raw in sys.stdin:
    m = json.loads(raw); i = m.get("id"); method = m.get("method"); p = m.get("params") or {}
    with open(os.path.join(HERE, "codex.log"), "a", encoding="utf8") as f: f.write(raw)
    if method in ("initialize", "config/read"): send({"id":i,"result":{}})
    elif method in ("thread/start", "thread/resume", "thread/fork"):
        thread = "copy" if method == "thread/fork" else "codex-1"
        kind = {"read-only":"readOnly","workspace-write":"workspaceWrite","danger-full-access":"dangerFullAccess"}[p["sandbox"]]
        send({"id":i,"result":{"thread":{"id":thread},"sandbox":{"type":kind},"approvalPolicy":p["approvalPolicy"],"approvalsReviewer":p["approvalsReviewer"]}})
    elif method == "thread/compact/start":
        send({"id":i,"result":{}})
        note("thread/tokenUsage/updated", {"tokenUsage":{"total":{"totalTokens":90000},"last":{"totalTokens":7000}}})
        note("item/completed", {"item":{"type":"contextCompaction","id":"c"}})
        note("turn/completed", {"turn":{"id":"t","status":"completed"}})
    elif method == "turn/start":
        send({"id":i,"result":{"turn":{"id":"t"}}})
        said = p["input"][-1]["text"]
        answer = "Копия" if thread == "copy" else "Готово"
        if "<mecode_review" in said:
            found = [{"file":"result.txt:1","text":"остался черновик"},{"text":"слишком коротко"}] if 'round="1"' in said else []
            answer = json.dumps({"summary":"Посмотрел.","opened":True,"findings":found}, ensure_ascii=False)
        note("item/completed", {"item":{"type":"agentMessage","id":"m","text":answer}})
        note("thread/tokenUsage/updated", {"tokenUsage":{"total":{"totalTokens":90000},"last":{"totalTokens":90000,"inputTokens":89000,"cachedInputTokens":0,"outputTokens":1000},"modelContextWindow":258400}})
        note("turn/completed", {"turn":{"id":"t","status":"completed"}})
"#;

    /// Один агент делает, второй проверяет только на чтение, первый исправляет. Итог приходит карточкой.
    #[cfg(windows)]
    #[tokio::test]
    async fn pair_makes_reviews_and_fixes_until_approved() -> anyhow::Result<()> {
        use crate::pair::{FindingState, PairStage, PairStart};
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        config.claude.bin = fake_claude(&cli)?;
        std::fs::write(cli.join("codex.py"), SESSION_CODEX)?;
        std::fs::write(cli.join("codex.cmd"), "@chcp 65001 >nul\r\n@python -X utf8 -I \"%~dp0codex.py\" %*\r\n")?;
        config.codex.bin = cli.join("codex.cmd").to_string_lossy().into_owned();
        // Чужая правка была до задачи: в итог она не попадает.
        crate::process::quiet(std::process::Command::new("git").arg("-C").arg(&workspace).args(["init", "-q"])).output()?;
        std::fs::write(workspace.join("чужое.txt"), "до задачи")?;

        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Пара", &workspace.to_string_lossy())?;
        let id = room.id.as_str();
        let start = |doer, reviewer| PairStart { task: "ПАРА: подготовь файл, @codex не отвечай".into(), doer, reviewer, max_rounds: 2, attachments: vec![] };
        hub.set_agent(id, AgentId::Claude, AgentSettings { permission: Permission::Read, ..Default::default() })?;
        assert!(hub.start_pair(id, start(AgentId::Claude, AgentId::Codex)).await.unwrap_err().to_string().contains("Только чтение"));
        assert!(hub.messages(id)?.is_empty(), "отказ не оставляет следов в чате");
        hub.set_agent(id, AgentId::Claude, AgentSettings { permission: Permission::Edits, ..Default::default() })?;
        hub.set_agent(id, AgentId::Codex, AgentSettings { permission: Permission::Full, ..Default::default() })?;

        hub.start_pair(id, start(AgentId::Claude, AgentId::Codex)).await?;
        assert!(hub.start_pair(id, start(AgentId::Claude, AgentId::Codex)).await.is_err(), "второй запуск ждёт первого");
        let done = async {
            loop {
                let last = hub.messages(id)?.pop().unwrap();
                if last.kind == MessageKind::Pair && last.text.contains("```mecode-pair") { return anyhow::Ok(last); }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        let last = tokio::time::timeout(std::time::Duration::from_secs(20), done).await??;
        settle(&hub, id).await;
        let run = hub.room(id)?.room.pair.unwrap();
        assert_eq!((run.stage, run.round, run.approved), (PairStage::Done, 2, true));
        assert_eq!(run.findings.iter().map(|f| f.state).collect::<Vec<_>>(), [FindingState::Fixed, FindingState::Dropped]);
        assert!(run.spent >= 2 * 1050, "расход всех ответов в сумме: {}", run.spent);
        assert!(last.text.starts_with("Codex проверил работу Claude. Исправлено замечаний: 1."), "{}", last.text);
        assert!(last.text.contains("result.txt") && !last.text.contains("чужое.txt"), "{}", last.text);
        assert_eq!(std::fs::read_to_string(workspace.join("result.txt"))?, "исправлено");
        // Ровно четыре ответа: упоминания внутри пары лишних ходов не запускают.
        let answers: Vec<_> = hub.messages(id)?.into_iter().filter(|m| m.kind == MessageKind::Chat && m.author != Author::User).map(|m| m.author).collect();
        assert_eq!(answers, [Author::Claude, Author::Codex, Author::Claude, Author::Codex]);
        let calls: Vec<serde_json::Value> = std::fs::read_to_string(cli.join("codex.log"))?.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let inputs = calls.iter().filter(|m| m["method"] == "turn/start")
            .map(|m| &m["params"]).collect::<Vec<_>>();
        assert_eq!(inputs.len(), 2);
        for p in inputs {
            assert_eq!(p["outputSchema"]["properties"]["opened"]["type"], "boolean");
            let input = p["input"][0]["text"].as_str().unwrap();
            assert!(!input.contains("mecode-question") && !input.contains("```mecode-fixes"));
        }
        let sandboxes: Vec<_> = calls.iter().filter(|m| matches!(m["method"].as_str(), Some("thread/start" | "thread/resume"))).map(|m| m["params"]["sandbox"].clone()).collect();
        assert!(!sandboxes.is_empty() && sandboxes.iter().all(|s| s == "read-only"), "проверяющий не получает права записи: {sandboxes:?}");
        // После проверки доступ чата прежний, а «Стоп» заканчивает новый запуск.
        assert_eq!(hub.room(id)?.room.agents[&AgentId::Codex].permission, Permission::Full);
        hub.start_pair(id, start(AgentId::Claude, AgentId::Codex)).await?;
        hub.stop(id)?;
        settle(&hub, id).await;
        let run = hub.room(id)?.room.pair.unwrap();
        assert!(run.stage == PairStage::Stopped && run.reason.as_deref() == Some("Остановлено пользователем"));

        // Просьба «только читать» касается того, кому она отправлена. Второй агент прочтёт её позже, но работает со своим доступом.
        let sandbox = || -> anyhow::Result<serde_json::Value> {
            Ok(std::fs::read_to_string(cli.join("codex.log"))?.lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
                .rfind(|m| matches!(m["method"].as_str(), Some("thread/start" | "thread/resume"))).unwrap()["params"]["sandbox"].clone())
        };
        for (options, text) in [(SendOptions { read_only: true, ..Default::default() }, "@claude только посмотри"), (SendOptions { plan: true, ..Default::default() }, "@claude составь план")] {
            hub.send(id, text, options.clone())?;
            settle(&hub, id).await;
            hub.send(id, "@codex сделай", SendOptions::default())?;
            settle(&hub, id).await;
            assert_eq!(sandbox()?, "danger-full-access", "{text}");
            hub.send(id, "@codex посмотри", options)?;
            settle(&hub, id).await;
            assert_eq!(sandbox()?, "read-only", "{text}");
        }

        // «Отправить сразу» дополняет идущий ход, и проверка идёт дальше. Обычное сообщение её заканчивает.
        for steer in [true, false] {
            let from = hub.messages(id)?.last().unwrap().seq;
            hub.start_pair(id, PairStart { task: "ДОЛГО".into(), ..start(AgentId::Claude, AgentId::Codex) }).await?;
            let started = async { while !hub.messages(id)?.iter().any(|m| m.seq > from && m.text == "Начал") { tokio::time::sleep(std::time::Duration::from_millis(10)).await; } anyhow::Ok(()) };
            tokio::time::timeout(std::time::Duration::from_secs(20), started).await??;
            hub.send(id, "и ещё вот это", SendOptions { steer, ..Default::default() })?;
            if !steer {
                // Имитация ждёт сообщение посреди работы, а оно теперь в очереди.
                let run = hub.room(id)?.room.pair.unwrap();
                assert!(run.stage == PairStage::Stopped && run.reason.as_deref() == Some("Получено новое сообщение пользователя"), "{run:?}");
                hub.stop(id)?;
            }
            settle(&hub, id).await;
            if steer {
                let run = hub.room(id)?.room.pair.unwrap();
                assert!(run.stage == PairStage::Done && run.reason.is_none() && run.round == 2, "{run:?}");
            }
        }
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!dir.exists());
        Ok(())
    }

    /// Сервер, совместимый с OpenAI: модель пользуется файлами, если ей их дали, и отвечает по просьбе Mecode.
    async fn fake_chat_model(asked: Arc<Mutex<Vec<serde_json::Value>>>) -> anyhow::Result<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}/v1", listener.local_addr()?);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let asked = Arc::clone(&asked);
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let body = loop {
                        let mut part = [0u8; 8192];
                        let n = stream.read(&mut part).await.unwrap_or(0);
                        if n == 0 { return; }
                        raw.extend_from_slice(&part[..n]);
                        let text = String::from_utf8_lossy(&raw).into_owned();
                        let Some((head, _)) = text.split_once("\r\n\r\n") else { continue };
                        let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                        let at = head.len() + 4;
                        if raw.len() >= at + length { break serde_json::from_slice::<serde_json::Value>(&raw[at..at + length]).unwrap(); }
                    };
                    let has = |name: &str| body["tools"].as_array().is_some_and(|t| t.iter().any(|t| t["function"]["name"] == name));
                    let used = body["messages"].as_array().unwrap().iter().any(|m| m["role"] == "tool");
                    let prompt = body["messages"][1]["content"].as_str().unwrap_or("").to_owned();
                    let last = prompt.rsplit("[system]:").next().unwrap_or("").to_owned();
                    let call = |name: &str, args: serde_json::Value| serde_json::json!({"role":"assistant","content":null,"tool_calls":[{"id":"c","type":"function","function":{"name":name,"arguments":args.to_string()}}]});
                    let say = |text: String| serde_json::json!({"role":"assistant","content":text});
                    let message = if last.contains("<mecode_review") {
                        if has("read_file") && !used { call("read_file", serde_json::json!({"path":"total.js"})) }
                        else if last.contains("round=\"1\"") { say("Смотрю.\n{\"summary\":\"Есть ошибка.\",\"opened\":true,\"findings\":[{\"file\":\"total.js:1\",\"text\":\"вычитает\",\"n\":null}]}".into()) }
                        else { say("{\"summary\":\"Теперь верно.\",\"opened\":true,\"findings\":[]}".into()) }
                    } else if last.contains("<mecode_persistent_round>") {
                        let id = last.split("\"run_id\":\"").nth(1).and_then(|t| t.split('"').next()).unwrap().to_owned();
                        let step = if last.contains("Шаг 1 из") { 1 } else { 2 };
                        if has("write_file") && !used { call("write_file", serde_json::json!({"path":format!("step-{step}.txt"),"content":"ok"})) }
                        else if step == 1 { say("Записал первый файл. Дальше второй.".into()) }
                        else { say(format!("Оба файла на месте.\n```mecode-persistent\n{{\"run_id\":\"{id}\",\"status\":\"done\",\"summary\":\"Два файла готовы\"}}\n```")) }
                    } else if has("write_file") && !used {
                        call("write_file", serde_json::json!({"path":"total.js","content":if last.contains("<mecode_fix") {"a+b"} else {"a-b"}}))
                    } else if last.contains("<mecode_fix") {
                        say("Исправил.\n```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"fixed\"}]}\n```".into())
                    } else { say(if used { "Готово." } else { "Файлов не вижу." }.into()) };
                    asked.lock().unwrap().push(body);
                    let answer = serde_json::json!({"choices":[{"message":message,"finish_reason":"stop"}],"usage":{"prompt_tokens":100,"completion_tokens":10}}).to_string();
                    let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
                });
            }
        });
        Ok(base)
    }

    #[tokio::test]
    async fn team_request_keeps_the_assignment_and_chat_effort() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-team-api-{}", uuid::Uuid::new_v4()));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let base = fake_chat_model(Arc::clone(&asked)).await?;
        let hub = Hub::new(Config::default(), &dir)?;
        let agent = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let levels = agents::tuning::LEVELS;
        hub.patch_preferences(serde_json::json!({"acp_profiles":{"entries":{agent.name():{
            "name":"Test","alias":"test","launch":{"bin":"","args":[]},
            "chat_api":{"base_url":base,"models":["m"],"keyed":false,"model_efforts":[["m",levels]]},
            "tuning":{"m":{"reasoning":"low"}}
        }}}}))?;
        let profile = hub.providers().into_iter().find(|p| p.id == agent).unwrap();
        assert_eq!(profile.model_efforts["m"], levels);
        let source = hub.create_room("Source", &dir.to_string_lossy())?;
        let team = hub.create_workflow_room("Team", &source.id, agent, true)?;
        let text = "Задание".repeat(1428) + "итог";
        for effort in levels.into_iter().chain([""]) {
            let settings = AgentSettings { model: "m".into(), effort: effort.into(), permission: Permission::Read, ..Default::default() };
            hub.set_agent(&source.id, agent, settings)?;
            let child = hub.create_team_task(&team.id, "Task", dir.clone(), agent, hub.agent_settings(&source.id, agent)?)?;
            let turn = hub.send_team_step(&child.id, &text, agent, vec![], false)?;
            let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), turn.outcome).await??;
            match outcome {
                WorkflowOutcome::Completed => {}
                WorkflowOutcome::Failed(error) => panic!("team request {effort:?} failed: {error}"),
                WorkflowOutcome::Canceled => panic!("team request {effort:?} was canceled"),
            }
            let body = asked.lock().unwrap().pop().unwrap();
            assert!(body["messages"][1]["content"].as_str().unwrap().contains(&text));
            assert_eq!(body["reasoning_effort"], if effort.is_empty() { "low" } else { effort });
        }
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// «С проверкой» и «Автопилот» целиком на моделях через API: у исполнителя есть файлы, у проверяющего только чтение.
    #[tokio::test]
    async fn api_models_work_in_every_role() -> anyhow::Result<()> {
        use crate::pair::{FindingState, PairStage, PairStart};
        let dir = std::env::temp_dir().join(format!("mecode-api-modes-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let asked = Arc::new(Mutex::new(Vec::new()));
        let base = fake_chat_model(Arc::clone(&asked)).await?;
        let hub = Hub::new(Config::default(), &dir.join("data"))?;
        let (doer, reviewer) = (AgentId::AcpProfile(uuid::Uuid::new_v4()), AgentId::AcpProfile(uuid::Uuid::new_v4()));
        let profile = |name: &str| serde_json::json!({"name":name,"alias":name.to_lowercase(),"launch":{"bin":"","args":[]},"chat_api":{"base_url":base,"models":["m"],"keyed":false}});
        let outside = AgentId::AcpProfile(uuid::Uuid::new_v4());
        hub.patch_preferences(serde_json::json!({"acp_profiles":{"entries":{doer.name():profile("DeepSeek"),reviewer.name():profile("Qwen"),
            outside.name():{"name":"Other","alias":"other","launch":{"bin":"agent.exe","args":[]}}}}}))?;
        let room = hub.create_room("API", &workspace.to_string_lossy())?;
        let id = room.id.as_str();
        let task = || PairStart { task: "Напиши total.js".into(), doer, reviewer, max_rounds: 2, attachments: vec![] };
        let refused = async |start: PairStart| hub.start_pair(id, start).await.unwrap_err().to_string();
        let text = refused(task()).await;
        assert!(text.contains("DeepSeek доступ «Только текст»"), "{text}");
        let text = refused(PairStart { reviewer: outside, ..task() }).await;
        assert!(text.contains("нельзя запретить правки"), "{text}");
        hub.set_agent_access(id, doer, AgentSettings { permission: Permission::Edits, ..Default::default() }, true)?;

        let wait = async |marker: &str| -> anyhow::Result<Message> {
            tokio::time::timeout(std::time::Duration::from_secs(20), async {
                loop {
                    if let Some(found) = hub.messages(id)?.into_iter().rev().find(|m| m.text.contains(marker)) { return anyhow::Ok(found); }
                    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                }
            }).await.with_context(|| format!("не дождались {marker}: {:?}", hub.messages(id)))?
        };
        hub.start_pair(id, task()).await?;
        let last = wait("```mecode-pair").await?;
        settle(&hub, id).await;
        let run = hub.room(id)?.room.pair.unwrap();
        assert_eq!((run.stage, run.round, run.approved), (PairStage::Done, 2, true), "{:?}", run.reason);
        assert_eq!(run.findings[0].state, FindingState::Fixed);
        assert!(last.text.starts_with("Qwen проверил работу DeepSeek.") && last.text.contains("\"files\":[\"total.js\"]"), "{}", last.text);
        assert_eq!(std::fs::read_to_string(workspace.join("total.js"))?, "a+b");
        assert!(!hub.room(id)?.room.chat_tools.contains(&reviewer), "проверка не меняет доступ чата");
        for body in asked.lock().unwrap().iter().filter(|b| b["messages"][1]["content"].as_str().unwrap().contains("<mecode_review")) {
            let tools: Vec<_> = body["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap()).collect();
            assert!(tools.contains(&"read_file") && !tools.contains(&"write_file"), "{tools:?}");
            assert!(body["messages"][1]["content"].as_str().unwrap().contains("\"findings\":[{"), "без схемы модель получает образец ответа");
        }

        asked.lock().unwrap().clear();
        let started = hub.start_autopilot(id, serde_json::from_value(serde_json::json!({"objective":"Сделай два файла","agent":doer}))?).await?;
        let last = wait("```mecode-pilot").await?;
        let run = hub.persistent_status(id)?.unwrap();
        assert_eq!((run.status, run.rounds, run.reason.as_deref()), (crate::persistent::PersistentStatus::Done, 2, Some("Два файла готовы")));
        assert!(workspace.join("step-1.txt").exists() && workspace.join("step-2.txt").exists());
        assert!(last.text.contains("step-1.txt") && last.text.contains("step-2.txt") && !last.text.contains("total.js"), "{}", last.text);
        let second = asked.lock().unwrap().iter().filter_map(|b| b["messages"][1]["content"].as_str().map(str::to_owned)).find(|p| p.contains("Шаг 2 из 50")).unwrap();
        assert!(second.contains("Уже сделано:\n1. Записал первый файл."), "модель без памяти получает журнал: {second}");
        assert!(hub.messages(id)?.iter().any(|m| m.seq == started.task_seq && m.author == Author::User && m.text == "Сделай два файла"), "цель видна в чате");
        settle(&hub, id).await;
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    /// «Отправить сразу» во время автопилота: агент читает сообщение посреди шага, и работа идёт дальше.
    #[cfg(windows)]
    #[tokio::test]
    async fn autopilot_takes_a_message_in_the_middle_of_a_step() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        config.claude.bin = fake_claude(&cli)?;
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Автопилот", &workspace.to_string_lossy())?;
        let id = room.id.as_str();
        let begun = async |count: usize| tokio::time::timeout(std::time::Duration::from_secs(20), async {
            while hub.messages(id).unwrap().iter().filter(|m| m.text == "Начал").count() < count { tokio::time::sleep(std::time::Duration::from_millis(15)).await; }
        }).await;
        hub.start_autopilot(id, serde_json::from_value(serde_json::json!({"objective":"ДОЛГО","agent":"claude"}))?).await?;
        begun(1).await?;
        hub.send(id, "и ещё вот это", SendOptions { steer: true, ..Default::default() })?;
        assert!(hub.persistent_status(id)?.unwrap().active());
        begun(2).await?;
        let run = hub.persistent_status(id)?.unwrap();
        assert!(run.active() && run.rounds == 2, "следующий шаг начался сам: {run:?}");
        hub.stop(id)?;
        settle(&hub, id).await;
        assert_eq!(hub.persistent_status(id)?.unwrap().status, crate::persistent::PersistentStatus::Stopped);
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Подключение по ключу тоже держит процесс открытым, и его адрес не попадает в подписку.
    #[cfg(windows)]
    #[tokio::test]
    // Весь тест идёт в одном потоке, а хранилище ключей Windows тесты занимают по очереди.
    #[allow(clippy::await_holding_lock)]
    async fn key_connection_stays_open_next_to_the_subscription() -> anyhow::Result<()> {
        let _guard = agents::claude_api::tests::credential_guard();
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        config.claude.bin = fake_claude(&cli)?;
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Ключ", &workspace.to_string_lossy())?;
        let api = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let gateway = agents::claude_api::ClaudeApi { base_url: "http://127.0.0.1:9".into(), model: "m".into(), ..Default::default() };
        gateway.store_key(api, "test-credential")?;
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": { api.name(): {
            "name": "Свой", "alias": "own", "launch": { "bin": "", "args": [] }, "claude_api": gateway } } } }))?;
        hub.set_agent_access(&room.id, api, AgentSettings { model: "m".into(), permission: Permission::Full, ..Default::default() }, true)?;
        for text in ["@own первое", "@claude своё", "@own второе", "@claude ещё"] {
            hub.send(&room.id, text, SendOptions::default())?;
            settle(&hub, &room.id).await;
        }
        gateway.discard_new_key(api);
        let calls: Vec<serde_json::Value> = std::fs::read_to_string(cli.join("claude.log")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(calls.len(), 4, "{:?}", hub.messages(&room.id)?.iter().map(|m| &m.text).collect::<Vec<_>>());
        assert_eq!((&calls[0]["pid"], &calls[1]["pid"]), (&calls[2]["pid"], &calls[3]["pid"]));
        assert_ne!(calls[0]["pid"], calls[1]["pid"]);
        assert!(calls[0]["base"] == "http://127.0.0.1:9" && calls[1]["base"] != calls[0]["base"], "{:?} {:?}", calls[0]["base"], calls[1]["base"]);
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!dir.exists());
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn agents_compact_answer_aside_and_forget_on_command() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (workspace, cli) = (dir.join("project"), dir.join("cli"));
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&cli)?;
        let mut config = Config::default();
        std::fs::write(cli.join("codex.py"), SESSION_CODEX)?;
        std::fs::write(cli.join("codex.cmd"), "@chcp 65001 >nul\r\n@python -X utf8 -I \"%~dp0codex.py\" %*\r\n")?;
        config.codex.bin = cli.join("codex.cmd").to_string_lossy().into_owned();
        config.claude.bin = fake_claude(&cli)?;
        let log = |name: &str| -> Vec<serde_json::Value> {
            std::fs::read_to_string(cli.join(format!("{name}.log"))).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        };
        let has = |call: &serde_json::Value, flag: &str| call["args"].as_array().unwrap().iter().any(|a| a == flag);

        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Команды", &workspace.to_string_lossy())?;
        let id = room.id.as_str();
        assert!(hub.compact_sessions(id, None, "").unwrap_err().to_string().contains("нечего"), "в пустом чате сжимать нечего");
        hub.send(id, "@claude @codex порт 5173", SendOptions::default())?;
        settle(&hub, id).await;
        let state = hub.room(id)?.room;
        assert_eq!((state.sessions[&AgentId::Claude].as_str(), state.sessions[&AgentId::Codex].as_str()), ("claude-1", "codex-1"));
        // Сжатие начнётся на 600 тыс., но окно у модели миллион: его и показываем.
        let usage = state.context[&AgentId::Claude];
        assert_eq!((usage.used, usage.window), (456_000, Some(1_000_000)));

        // Сжатие: сессии те же, в чате только две отметки, агенты не считают их новыми сообщениями.
        let before = hub.messages(id)?.len();
        hub.compact_sessions(id, None, " сохрани порт ")?;
        assert!(hub.compact_sessions(id, None, "").unwrap_err().to_string().contains("занят"));
        settle(&hub, id).await;
        let mut marks: Vec<_> = hub.messages(id)?.into_iter().skip(before).map(|m| (m.author, m.kind, m.text)).collect();
        marks.sort_by_key(|(author, ..)| author.name());
        assert_eq!(marks, [
            (Author::Claude, MessageKind::Compact, "Claude: контекст сжат, 456\u{a0}000 → 28\u{a0}212 токенов".to_string()),
            (Author::Codex, MessageKind::Compact, "Codex: контекст сжат, 90\u{a0}000 → 7\u{a0}000 токенов. Пожелания к сжатию Codex не принимает".to_string()),
        ]);
        assert_eq!(log("claude").last().unwrap()["text"], "/compact сохрани порт");
        let after = hub.room(id)?.room;
        assert_eq!(after.sessions, state.sessions);
        assert_eq!((after.context[&AgentId::Claude].used, after.context[&AgentId::Claude].window), (28_212, Some(1_000_000)));
        assert_eq!(after.context[&AgentId::Codex].used, 7000);

        // Отказ CLI объясняется по-русски и не выглядит ответом агента.
        hub.compact_sessions(id, Some(AgentId::Claude), "НЕЧЕГО")?;
        settle(&hub, id).await;
        let last = hub.messages(id)?.pop().unwrap();
        assert_eq!(last.kind, MessageKind::Error);
        assert!(last.text.contains("пока нечего"), "{}", last.text);

        // Вопрос в сторону: копия сессии с правами на чтение, чат и сессии не меняются.
        let (count, sessions) = (hub.messages(id)?.len(), hub.room(id)?.room.sessions);
        assert_eq!(hub.aside(id, AgentId::Claude, "какой порт?").await?, "В сторону");
        let call = log("claude").pop().unwrap();
        for flag in ["--fork-session", "--no-session-persistence", "claude-1", "dontAsk"] { assert!(has(&call, flag), "{flag}: {call}"); }
        assert!(call["text"].as_str().unwrap().ends_with("Вопрос: какой порт?"));
        assert_eq!(hub.aside(id, AgentId::Codex, "какой порт?").await?, "Копия");
        let fork = log("codex").into_iter().find(|m| m["method"] == "thread/fork").unwrap();
        assert_eq!((&fork["params"]["threadId"], &fork["params"]["ephemeral"], &fork["params"]["sandbox"]),
            (&"codex-1".into(), &true.into(), &"read-only".into()));
        assert!(hub.aside(id, AgentId::Acp, "?").await.is_err() && hub.aside(id, AgentId::Claude, " ").await.is_err());
        assert_eq!((hub.messages(id)?.len(), hub.room(id)?.room.sessions), (count, sessions));

        // Забывает один: новая сессия без сводки и старых сообщений, второй продолжает прежнюю.
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let end = rooms[id].messages.last().unwrap().seq;
            rooms.get_mut(id).unwrap().room.compact = Some(crate::model::Compaction {
                seq_end: end, summary: "СВОДКА".into(), ts: Utc::now(), auto: false, tokens_before: None, tokens_after: None, conservative: false,
            });
        }
        let forgot = hub.reset_agent(id, AgentId::Claude)?;
        assert!(!forgot.sessions.contains_key(&AgentId::Claude) && forgot.sessions.contains_key(&AgentId::Codex));
        assert!(forgot.summary_for(AgentId::Claude).is_none() && forgot.summary_for(AgentId::Codex).is_some());
        hub.send(id, "@claude новая задача", SendOptions::default())?;
        settle(&hub, id).await;
        let call = log("claude").pop().unwrap();
        let text = call["text"].as_str().unwrap();
        assert!(!has(&call, "--resume") && text.contains("новая задача") && !text.contains("5173") && !text.contains("СВОДКА"), "{call}");
        assert!(hub.clear_context(id)?.forgot.is_empty());
        drop(hub);
        for _ in 0..100 {
            if std::fs::remove_dir_all(&dir).is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!dir.exists());
        Ok(())
    }

    #[test]
    fn forgotten_talk_stays_out_of_api_history() {
        let message = |seq, author, kind, text: &str| Message {
            seq, author, kind, text: text.into(), ts: Utc::now(), attachments: vec![], plan: false, read_only: false, to: Vec::new(),
        };
        let messages = [
            message(1, Author::User, MessageKind::Chat, "старое"),
            message(2, Author::Claude, MessageKind::Compact, "Claude: контекст сжат"),
            message(3, Author::User, MessageKind::Chat, "новое"),
            message(4, Author::User, MessageKind::Chat, "вопрос"),
        ];
        let kept = agents::chat_api::history(&messages, 4, 0, 4000);
        assert!(kept.contains("старое") && kept.contains("новое"), "сжатие одного агента не обрывает разговор другим");
        let forgot = agents::chat_api::history(&messages, 4, 2, 4000);
        assert!(!forgot.contains("старое") && forgot.contains("новое"));
        assert_eq!(commands::thousands(0), "0");
        assert_eq!(commands::thousands(1_234_567), "1\u{a0}234\u{a0}567");
    }
