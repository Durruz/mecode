//! Build the actual Codex input and the read-only preview through the same path.
use super::*;
use crate::model::{
    CodexPromptMode as Mode, CodexPromptState as State, MemoryNote, ProjectContext,
};
use anyhow::ensure;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CODEX: AgentId = AgentId::Codex;
pub(super) fn plan_rules() -> &'static str {
    say("\n\nРежим плана: ничего не меняй и не запускай изменяющих команд. Изучи проект и предложи пошаговый план.",
        "\n\nPlan mode: do not change anything or run commands that change things. Study the project and suggest a step-by-step plan.")
}
const IMAGE: &str = "\nDraw pictures with your own image tool. Only if you have none or the user names ComfyUI, propose a prompt inside one fenced mecode-image block, without JSON. The user can review it and start local generation. Do not claim that it ran.";
fn workflow_rules() -> &'static str {
    say("\nВ этом чате сценария выполняй только шаг, который прислал пользователь.",
        "\nIn this workflow chat do only the step the user sent.")
}
const PROJECT: &str = "Current project context (replaces previous project notes):\n";

pub(super) fn fingerprint(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        format!("{:x}", Sha256::digest(s.as_bytes()))
    }
}

pub(super) fn project_context(
    room: &Room,
    prefs: &Preferences,
    fresh: &[&Message],
) -> (ProjectContext, Vec<MemoryNote>, String) {
    let project = ProjectContext::merged_for(&prefs.project_context, &room.workspace);
    let query = fresh.last().map(|m| m.text.as_str()).unwrap_or_default();
    let budget = if prefs.memory_budget_chars == 0 {
        2000
    } else {
        prefs.memory_budget_chars
    };
    let notes = crate::model::select_notes(&project.memory, query, budget);
    let current = project.prompt_with(&notes);
    (project, notes, current)
}

pub(super) fn fresh_messages(st: &RoomState, agent: AgentId) -> (u64, Vec<Message>) {
    let cursor = st.room.cursors.get(&agent).copied().unwrap_or_else(|| {
        st.messages
            .iter()
            .rev()
            .find(|m| m.is_context_boundary())
            .map_or(0, |m| m.seq)
    });
    let fresh = st
        .messages
        .iter()
        .filter(|m| {
            m.seq > cursor
                && m.author != Author::from(agent)
                && (m.kind == MessageKind::Chat
                    || (m.kind == MessageKind::Persistent
                        && st.room.persistent.as_ref().is_some_and(|r| {
                            r.active() && r.agent == agent && r.pending_seq == Some(m.seq)
                        }))
                    || (m.kind == MessageKind::Pair
                        && st.room.pair.as_ref().is_some_and(|r| {
                            r.owner() == Some(agent) && r.pending_seq == Some(m.seq)
                        })))
        })
        .cloned()
        .collect();
    (cursor, fresh)
}

pub(super) struct Receipt {
    pub state: State,
    pub counts: [u64; 2],
    pub prompt_chars: [usize; 6],
}

pub(super) struct Prepared {
    pub text: String,
    pub receipt: Receipt,
    pub fallback: bool,
    pub parts: [usize; 5],
}

fn image_request(text: &str) -> bool {
    let s = text.to_lowercase();
    [
        "comfyui",
        "mecode-image",
        "нарисуй", // i18n: слова человека
        "сгенерируй изображ", // i18n: слова человека
        "сгенерируй картин", // i18n: слова человека
        "создай изображ", // i18n: слова человека
        "создай картин", // i18n: слова человека
        "generate an image",
        "generate image",
        "draw a ",
        "create an image",
    ]
    .iter()
    .any(|k| s.contains(k))
}

impl Hub {
    pub(super) fn profile_instructions(&self, agent: AgentId, prefs: &Preferences) -> String {
        let mut extra = String::new();
        if let Some(profile) = prefs.acp_profiles.get(agent) {
            extra.push_str(&format!(
                "\nYour agent profile is {} (@{}, author ID {}).",
                profile.name,
                profile.alias,
                agent.name()
            ));
        }
        for (id, profile) in prefs
            .acp_profiles
            .iter()
            .filter(|(id, _)| *id != agent && self.agent_enabled(prefs, *id))
        {
            extra.push_str(&format!(
                "\n{} can be addressed as @{} (author ID {}).",
                profile.name,
                profile.alias,
                id.name()
            ));
        }
        extra
    }

    pub(super) fn full_system(
        &self,
        agent: AgentId,
        prefs: &Preferences,
        project: &str,
        workflow: bool,
    ) -> String {
        let mut system = system_prompt(agent);
        system.push_str(IMAGE);
        system.push_str(&self.profile_instructions(agent, prefs));
        system.push_str(project);
        if workflow {
            system.push_str(workflow_rules());
        }
        system
    }

    pub(super) fn prepare_codex(
        &self,
        room: &Room,
        prefs: &Preferences,
        fresh: &[&Message],
        current: &str,
        has_memory: bool,
        summary: Option<&str>,
    ) -> Prepared {
        let session = room.sessions.get(&CODEX);
        let resumed = session.is_some();
        let mode = prefs.provider_options.codex_prompt_mode;
        let global = prefs.custom_instructions.trim();
        let plan = if fresh.iter().any(|m| m.plans(CODEX)) {
            plan_rules()
        } else {
            ""
        };
        let messages: usize = fresh.iter().map(|m| m.text.chars().count()).sum();
        let attachments = format_chat(CODEX, fresh, false).chars().count() - messages;
        let mut classic = format_turn_prompt(CODEX, fresh, global, resumed, summary);
        classic.push_str(plan);
        if !resumed {
            classic = format!(
                "{}\n\n---\n\n{classic}",
                self.full_system(CODEX, prefs, current, room.workflow)
            );
        } else if !current.is_empty() || has_memory {
            classic = format!("{PROJECT}{current}\n{classic}");
        }
        let standard = classic.chars().count();
        let scope = fingerprint(&format!(
            "v1\n{}\n{}\n{}",
            room.session_accounts
                .get(&CODEX)
                .map(String::as_str)
                .unwrap_or("main"),
            room.workspace.display(),
            IMAGE
        ));
        let old = room
            .codex_prompt
            .as_ref()
            .filter(|s| Some(&s.session) == session && s.scope == scope);
        let fallback = resumed && old.is_none() && mode == Mode::Smart;
        // Never strip authors, plan restrictions or workflow instructions from a shared turn.
        let shared = room.default_target == Target::All
            || fresh.iter().any(|m| {
                !matches!(m.author, Author::User | Author::System)
                    || (m.author == Author::User
                        && router::user_targets(&m.text, room.default_target, &prefs.acp_profiles)
                            .iter()
                            .any(|&a| a != CODEX && self.agent_enabled(prefs, a)))
            });
        let structured =
            shared || room.workflow || fresh.iter().any(|m| matches!(m.kind, MessageKind::Persistent | MessageKind::Pair));
        let mut base = if shared {
            format!(
                "{}{}",
                system_prompt(CODEX),
                self.profile_instructions(CODEX, prefs)
            )
        } else if mode == Mode::Smart || structured {
            format!(
                "{LANGUAGE_RULE} In Mecode, mention another agent only for an intentional handoff.\n{PICTURE_RULE}\n{QUESTION_PROTOCOL}"
            )
        } else {
            String::new()
        };
        if room.workflow {
            base.push_str(workflow_rules());
        }
        let mut state = State {
            session: session.cloned().unwrap_or_default(),
            scope,
            base: fingerprint(&base),
            global: fingerprint(global),
            project: fingerprint(current),
            image: old.is_some_and(|s| s.image),
            mode,
        };
        let mut global_chars = global.chars().count();
        let mut project_chars = current.chars().count();
        let text = if mode == Mode::Standard {
            // A session started in another mode may never have seen the
            // standard initial rules. Restore them once without resetting history.
            let restore = old.is_some_and(|s| s.mode != Mode::Standard);
            if restore {
                let intro = self.full_system(CODEX, prefs, "", room.workflow);
                let messages = with_summary(format_prompt(CODEX, fresh), summary);
                let body = with_global(messages, global, true);
                classic = format!("{intro}\n\n---\n\n{PROJECT}{current}\n{body}{plan}");
            }
            state.image = !resumed || state.image || restore;
            classic
        } else {
            let wrap = structured || fresh.len() != 1 || fresh[0].author != Author::User;
            let mut body = with_summary(format_chat(CODEX, fresh, wrap), summary);
            body.push_str(plan);
            let mut rules = String::new();
            if !base.is_empty() && old.is_none_or(|s| s.base != state.base || s.mode != mode) {
                rules.push_str(&base);
            }
            if mode == Mode::Smart
                && !state.image
                && (fallback || fresh.iter().any(|m| image_request(&m.text)))
            {
                rules.push_str(IMAGE);
                state.image = true;
            }
            if old.is_some_and(|s| s.global == state.global) {
                global_chars = 0;
            } else {
                body = with_global(
                    body,
                    global,
                    fallback || old.is_some_and(|s| !s.global.is_empty()),
                );
            }
            if old.is_some_and(|s| s.project == state.project) {
                project_chars = 0;
            } else if !current.is_empty() || old.is_some_and(|s| !s.project.is_empty()) || fallback
            {
                if resumed {
                    rules.push('\n');
                    rules.push_str(PROJECT);
                }
                rules.push_str(current);
            }
            if rules.is_empty() {
                body
            } else {
                format!("{}\n\n---\n\n{body}", rules.trim())
            }
        };
        let actual = text.chars().count();
        let standard = if mode == Mode::Standard {
            actual
        } else {
            standard
        };
        let service = actual.saturating_sub(messages + attachments + global_chars + project_chars);
        let summary_chars = summary.map_or(0, |s| s.chars().count()).min(service);
        Prepared {
            text,
            receipt: Receipt {
                state,
                counts: [standard as u64, actual as u64],
                prompt_chars: [
                    messages,
                    global_chars,
                    project_chars,
                    attachments,
                    service - summary_chars,
                    summary_chars,
                ],
            },
            fallback,
            parts: [messages, global_chars, project_chars, attachments, service],
        }
    }

    /// Local Tauri command. The preview never creates a chat, consumes an upload or runs a CLI.
    pub fn codex_request(&self, op: Value) -> anyhow::Result<Value> {
        if op["action"] == "pin" {
            return Ok(json!(self.pin_context(op["id"].as_str().context("Выберите чат")?,
                op["seq"].as_u64().context("Выберите сообщение")?,
                op["enabled"].as_bool().context("Укажите режим")?)?));
        }
        if op["action"] == "stats" {
            let today = chrono::Local::now().date_naive();
            let mut buckets = [[0i64; 3]; 3];
            for entry in crate::tokens::entries(&self.data_dir.join("tokens.jsonl"))
                .filter(|e| e.agent == CODEX)
            {
                let Some([standard, actual]) = entry.codex_prompt_chars else {
                    continue;
                };
                let age = (today - entry.ts.with_timezone(&chrono::Local).date_naive()).num_days();
                for (bucket, days) in buckets.iter_mut().zip([1, 7, 30]) {
                    if (0..days).contains(&age) {
                        bucket[0] += 1;
                        bucket[1] += standard as i64;
                        bucket[2] += actual as i64;
                    }
                }
            }
            return Ok(json!(buckets));
        }
        ensure!(op["action"] == "preview", "Неизвестная операция");
        let text = op["text"].as_str().unwrap_or("").trim();
        ensure!(
            text != "/clear",
            "Эта команда очищает контекст и не отправляется Codex."
        );
        let prefs = self.preferences();
        let rooms = self.rooms.lock().unwrap();
        let st = op["id"]
            .as_str()
            .map(|id| rooms.get(id).context("Чат не найден"))
            .transpose()?;
        let mut room = if let Some(st) = st {
            ensure!(
                !st.room.workflow,
                "Чат сценария получает сообщения из шагов."
            );
            ensure!(
                !st.running.contains_key(&CODEX)
                    && !self
                        .turns
                        .lock()
                        .unwrap()
                        .waiting
                        .iter()
                        .any(|(id, a)| id == &st.room.id && *a == CODEX),
                "Дождитесь ответа Codex, чтобы увидеть следующий запрос."
            );
            st.room.clone()
        } else {
            let workspace = op["workspace"].as_str().unwrap_or("").trim();
            let mut room = if workspace.is_empty() {
                // New quick chats create this directory on send, never on preview.
                let mut room = self.new_room("", self.data_dir.clone())?;
                room.workspace = self.data_dir.join("workspace");
                room
            } else {
                self.new_room("", PathBuf::from(workspace))?
            };
            if let Ok(target) = serde_json::from_value(op["target"].clone()) {
                room.default_target = prefs.resolve_chat_target(target);
            }
            room
        };
        let targets: Vec<_> = router::user_targets(text, room.default_target, &prefs.acp_profiles)
            .into_iter()
            .filter(|&a| self.agent_enabled(&prefs, a))
            .collect();
        ensure!(
            targets.contains(&CODEX),
            "Выберите Codex или адресуйте сообщение ему через @codex."
        );
        let mut attachments = Vec::new();
        let mut approximate = false;
        for f in op["files"].as_array().into_iter().flatten() {
            if let Some(upload) = f["id"].as_str().and_then(|id| st?.uploads.get(id)) {
                attachments.push(upload.attachment.clone());
                continue;
            }
            let name = f["name"].as_str().unwrap_or("file").to_owned();
            let local = serde_json::from_value(f["local"].clone()).ok();
            let path = if let Some(p) = f["path"].as_str().filter(|_| local.is_some()) {
                PathBuf::from(p)
            } else {
                approximate = true;
                PathBuf::from(say("<путь после загрузки>", "<path after upload>")).join(&name)
            };
            attachments.push(Attachment {
                id: String::new(),
                name,
                path,
                size: 0,
                is_image: false,
                local,
            });
        }
        ensure!(
            !text.is_empty() || !attachments.is_empty(),
            "Введите сообщение или прикрепите файл."
        );
        let next = Message {
            seq: st.map_or(1, RoomState::next_seq),
            author: Author::User,
            kind: MessageKind::Chat,
            text: text.to_owned(),
            ts: Utc::now(),
            attachments,
            plan: op["plan"].as_bool().unwrap_or_default(),
            read_only: false, to: Vec::new(),
        };
        self.prepare_cli_session(&mut room, CODEX);
        let mut fresh = st.map(|s| fresh_messages(s, CODEX).1).unwrap_or_default();
        let predicted = st
            .and_then(|s| Self::auto_summary(s, &room, CODEX, &prefs, &targets, Some(&next)))
            .map(|(summary, _)| {
                compaction::merge_summaries(
                    room.compact.as_ref().map_or("", |c| &c.summary),
                    &summary,
                )
            });
        if predicted.is_some() {
            room.sessions.remove(&CODEX);
        }
        let summary = predicted.as_deref().or_else(|| {
            room.summary_for(CODEX)
                .filter(|_| !room.sessions.contains_key(&CODEX))
                .map(|c| c.summary.as_str())
        });
        let summary=summary.map(|text| {
            let through=if predicted.is_some(){next.seq.saturating_sub(1)}else{room.compact.as_ref().map_or(0,|c|c.seq_end)};
            st.map_or_else(||text.to_owned(),|st|compaction::pinned_summary(st,text,through))
        });
        let history_chars:usize=fresh.iter().map(|m|m.text.chars().count()).sum();
        fresh.push(next);
        let fresh: Vec<_> = fresh.iter().collect();
        let (project, _, current) = project_context(&room, &prefs, &fresh);
        let p = self.prepare_codex(
            &room,
            &prefs,
            &fresh,
            &current,
            !project.memory.is_empty(),
            summary.as_deref(),
        );
        Ok(
            json!({"historyChars":history_chars,"summaryChars":summary.as_ref().map_or(0,|s|s.chars().count()),"text":p.text,"mode":p.receipt.state.mode,"counts":p.receipt.counts,
            "fallback":p.fallback,"parts":p.parts,"approximate":approximate,"blocked":self.cli_blocked(CODEX,&room.id),
            "newSession":!room.sessions.contains_key(&CODEX)}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> anyhow::Result<Self> {
            let path = std::env::temp_dir().join(format!("mecode-prompt-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path)?;
            Ok(Self(path))
        }
        fn hub(&self) -> anyhow::Result<Arc<Hub>> {
            Hub::new(Config::default(), &self.0)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn user() -> Message {
        Message {
            seq: 1,
            author: Author::User,
            kind: MessageKind::Chat,
            text: "привет".into(),
            ts: Utc::now(),
            plan: false, read_only: false, to: Vec::new(),
            attachments: vec![],
        }
    }

    fn acknowledge(room: &mut Room, mut p: Prepared) {
        p.receipt.state.session = "thread-1".into();
        room.sessions.insert(CODEX, "thread-1".into());
        room.codex_prompt = Some(p.receipt.state);
    }

    #[test]
    fn prompt_sections_count_submitted_characters_once() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut room = hub.new_room("Codex", tmp.0.clone())?;
        room.default_target = Target::Codex;
        let mut prefs = hub.preferences();
        prefs.custom_instructions = "  кратко  ".into();
        let msg = user();
        let first = hub.prepare_codex(&room, &prefs, &[&msg], "проект", false, Some("сводка 📝"));
        let parts = first.receipt.prompt_chars;
        assert_eq!(parts, [6, 6, 6, 0, parts[4], 8]);
        assert!(parts[4] > 0);
        assert_eq!(parts.iter().sum::<usize>(), first.text.chars().count());
        acknowledge(&mut room, first);
        let next = hub.prepare_codex(&room, &prefs, &[&msg], "проект", false, None);
        assert_eq!(next.receipt.prompt_chars, [6, 0, 0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn codex_prompt_restart_and_scope() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut room = hub.create_room("Codex", tmp.0.to_str().unwrap())?;
        room.default_target = Target::Codex;
        let msg = user();
        let prefs = hub.preferences();
        let first = hub.prepare_codex(&room, &prefs, &[&msg], "", false, None);
        assert!(first.text.contains("mecode-question"));
        assert!(!first.text.contains("Claude"));
        acknowledge(&mut room, first);
        hub.store.save_room(&room)?;
        drop(hub);
        let hub = tmp.hub()?;
        let mut room = hub.room(&room.id)?.room;
        let op = json!({"action":"preview","id":room.id,"text":msg.text});
        for _ in 0..2 {
            let preview = hub.codex_request(op.clone())?;
            assert_eq!(preview["text"], msg.text);
            assert_eq!(preview["counts"], json!([441, 6]));
        }
        assert!(hub.messages(&room.id)?.is_empty());
        assert_eq!(
            hub.codex_request(json!({"action":"stats"}))?,
            json!([[0, 0, 0], [0, 0, 0], [0, 0, 0]])
        );
        room.sessions.insert(CODEX, "different-thread".into());
        assert!(
            hub.prepare_codex(&room, &prefs, &[&msg], "", false, None)
                .fallback
        );
        room.sessions.insert(CODEX, "thread-1".into());
        room.session_accounts
            .insert(CODEX, "different-profile".into());
        assert!(
            hub.prepare_codex(&room, &prefs, &[&msg], "", false, None)
                .fallback
        );
        Ok(())
    }

    #[test]
    fn codex_prompt_context_updates_and_multiuser() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut room = hub.new_room("Codex", tmp.0.clone())?;
        room.default_target = Target::Codex;
        let mut prefs = hub.preferences();
        let msg = user();
        let prepare = |room: &Room, project: &str| {
            hub.prepare_codex(room, &prefs, &[&msg], project, true, None)
        };
        let first = prepare(&room, "NOTE_1");
        assert!(first.text.contains("NOTE_1"));
        acknowledge(&mut room, first);
        assert!(!serde_json::to_string(&room)?.contains("NOTE_1"));
        assert_eq!(prepare(&room, "NOTE_1").text, msg.text);
        let changed = prepare(&room, "NOTE_2");
        assert!(changed.text.contains("NOTE_2") && !changed.text.contains("NOTE_1"));
        acknowledge(&mut room, changed);
        let reset = prepare(&room, "");
        assert!(reset.text.contains("replaces previous project notes"));
        acknowledge(&mut room, reset);
        assert_eq!(prepare(&room, "").text, msg.text);
        room.default_target = Target::All;
        let group = prepare(&room, "");
        assert!(group.text.contains("Coordinate before editing") && group.text.contains("[user]"));
        acknowledge(&mut room, group);
        let other = Message {
            author: Author::System,
            text: "CONTEXT".into(),
            ..user()
        };
        let follow = hub.prepare_codex(&room, &prefs, &[&other, &msg], "", false, None);
        assert!(
            follow.text.contains("[system]: CONTEXT") && follow.text.contains("[user]: привет")
        );
        assert!(!follow.text.contains("Coordinate before editing"));
        room.default_target = Target::Codex;
        prefs.provider_options.codex_prompt_mode = Mode::Clean;
        let restricted = Message {
            plan: true,
            attachments: vec![Attachment {
                id: "1".into(),
                name: "file.txt".into(),
                path: tmp.0.join("file.txt"),
                size: 2,
                is_image: false,
                local: None,
            }],
            ..user()
        };
        let clean = hub.prepare_codex(&room, &prefs, &[&restricted], "", false, None);
        assert!(clean.text.contains("Режим плана") && clean.text.contains("file.txt"));
        assert!(!clean.text.contains("mecode-question"));
        room.workflow = true;
        let workflow = hub.prepare_codex(&room, &prefs, &[&msg], "", false, None);
        assert!(workflow.text.contains("mecode-question") && workflow.text.contains(workflow_rules()));
        Ok(())
    }

    #[test]
    fn codex_prompt_clean_standard_and_invalid_modes() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut room = hub.new_room("Codex", tmp.0.clone())?;
        room.default_target = Target::Codex;
        let mut prefs = hub.preferences();
        assert!(
            hub.patch_preferences(json!({"provider_options":{"codex_prompt_mode":"bad"}}))
                .is_err()
        );
        let msg = user();
        prefs.provider_options.codex_prompt_mode = Mode::Clean;
        let clean = hub.prepare_codex(&room, &prefs, &[&msg], "", false, None);
        assert_eq!(clean.text, msg.text);
        prefs.provider_options.codex_prompt_mode = Mode::Standard;
        let standard = hub.prepare_codex(&room, &prefs, &[&msg], "", false, None);
        assert_eq!(standard.receipt.counts, [1722, 1722]);
        // Просьба «нарисуй» достаётся рисующему инструменту агента, а не заготовке для ComfyUI.
        let own = standard.text.find("your own image tool. Only if you have none").expect("свой инструмент первым");
        assert!(own < standard.text.find("mecode-image").unwrap() && standard.text.contains("ComfyUI"));
        acknowledge(&mut room, standard);
        let next = hub.prepare_codex(&room, &prefs, &[&msg], "", false, None);
        assert_eq!(
            next.text,
            format_turn_prompt(CODEX, &[&msg], "", true, None)
        );
        Ok(())
    }
}
