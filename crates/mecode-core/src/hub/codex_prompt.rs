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
const SHARED: &str = "You're Codex in Mecode's shared project chat. Reply publicly without a name prefix. \
Use @claude only for a deliberate handoff in your final answer. Coordinate before editing: \
announce files and avoid others' active edits. Keep replies brief when not addressed.";
const DECISION: &str = "If a decision is needed, end with a fenced mecode-question JSON block \
{\"question\":\"...\",\"options\":[\"A\",\"B\"]} (2–4 distinct strings), then wait.";

pub(super) const IMAGE: &str = "\nDraw pictures with your own image tool. Only if you have none or the user names ComfyUI, propose a prompt inside one fenced mecode-image block, without JSON. The user can review it and start local generation. Do not claim that it ran.";
fn workflow_rules() -> &'static str {
    say("\nВ этом чате сценария выполняй только шаг, который прислал пользователь.",
        "\nIn this workflow chat do only the step the user sent.")
}
/// Участник команды отвечает один раз и ни с кем не переписывается: правила общего чата ему только мешают.
const TEAM: &str = "You are one member of an agent team run by Mecode. The message holds the goal, your part and the form of the answer. Do not address other agents.";
pub(super) const PROJECT: &str = "Current project context (replaces previous project notes):\n";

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
    // Never rank memories against the review protocol, the executor's code or a JSON example.
    let query = fresh.iter().rev().find(|m| m.author == Author::User)
        .map(|m| m.text.as_str())
        .or_else(|| room.persistent.as_ref().filter(|r| r.active()).map(|r| r.objective.as_str()))
        .unwrap_or_default();
    let budget = if prefs.memory_budget_chars == 0 {
        2000
    } else {
        prefs.memory_budget_chars
    };
    let mut notes = crate::model::select_notes(&project.memory, query, budget);
    // Порядок записей не зависит от запроса: иначе одни и те же заметки уходили бы агенту заново.
    notes.sort_by_key(|note| project.memory.iter().position(|known| known.id == note.id));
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
    /// Trusted Mecode constants only. All user and profile data stays in the user input.
    pub developer: String,
    pub inline_rules: bool,
    pub fallback: bool,
    pub parts: [usize; 5],
}

impl Prepared {
    /// Keep a single serialization for preview and exec. Split at a known byte
    /// offset for app-server, never by looking for a marker in untrusted input.
    fn offset(&self) -> usize {
        if self.inline_rules { self.developer.len() + "\n\n---\n\n".len() } else { 0 }
    }

    pub(super) fn add_links(&mut self, links: Option<&canvas::Links>) {
        if let Some(links) = links { self.add_front(&links.text(), 4); }
    }

    /// Память о прежнем разговоре: в расходе она стоит там же, где сводка сжатия.
    pub(super) fn add_memory(&mut self, memory: Option<&str>) {
        if let Some(memory) = memory { self.add_front(memory, 5); }
    }

    fn add_front(&mut self, text: &str, section: usize) {
        let prefix = format!("{text}\n\n---\n\n");
        let n = prefix.chars().count();
        self.text.insert_str(self.offset(), &prefix);
        self.parts[4] += n;
        self.receipt.prompt_chars[section] += n;
        for count in &mut self.receipt.counts { *count += n as u64; }
    }

    pub(super) fn split(mut self) -> (String, String, Receipt) {
        let start = self.offset();
        self.text.drain(..start);
        (self.text, self.developer, self.receipt)
    }
}

pub(super) fn image_request(text: &str) -> bool {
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

    /// Small role-specific system text for Claude, ACP and API adapters, without the project context.
    pub(super) fn agent_rules(&self, agent: AgentId, prefs: &Preferences, room: &Room, fresh: &[&Message]) -> String {
        if room.team_task {
            let steps = if agent == AgentId::Claude { "\nUse the report language for command descriptions and task names. For 3+ steps keep TaskCreate/TaskUpdate or TodoWrite current." } else { "" };
            return format!("{TEAM}{steps}");
        }
        let mut rules = format!("{LANGUAGE_RULE}\n{DECISION}");
        // Изменившиеся правила уходят агенту заново, поэтому раздел общего чата не пропадает,
        // пока в чате есть второй агент.
        if room.default_target == Target::All || room.sessions.keys().any(|&a| a != agent) || fresh.iter().any(|m| {
            !matches!(m.author, Author::User | Author::System) ||
            (m.author == Author::User && router::user_targets(&m.text, room.default_target, &prefs.acp_profiles)
                .iter().any(|&a| a != agent && self.agent_enabled(prefs, a)))
        }) {
            rules.push_str(&format!("\nMecode shared project. Reply as {} without a prefix. @{} wakes a peer. Use mentions only for handoff. Announce edits and avoid concurrent edits to the same files.",
                agent.display(), agent.other().name()));
        }
        if agent == AgentId::Claude {
            rules.push_str("\nUse the reply language for command descriptions and task names. For 3+ steps keep TaskCreate/TaskUpdate or TodoWrite current. Announce long checks and verify results.");
        }
        if room.workflow { rules.push_str(workflow_rules()); }
        rules.push_str(&self.profile_instructions(agent, prefs));
        rules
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
        // Pair reviews have their own read-only task, language and output protocol.
        // Only a system-generated pair turn can select this path.
        let review = mode != Mode::Standard && !room.workflow && fresh.iter().any(|m| {
            m.kind == MessageKind::Pair && m.author == Author::System && m.read_only
        });
        // Preserve the installed superset without forcing author labels back onto a solo message.
        let group_rules = shared || old.is_some_and(|s| s.shared && s.mode == mode && mode == Mode::Smart);
        let mut base = if review || mode == Mode::Standard {
            String::new()
        } else if room.team_task {
            TEAM.into()
        } else if group_rules {
            format!("{SHARED}\n{LANGUAGE_RULE}\n{DECISION}")
        } else if mode == Mode::Smart || structured {
            format!("{LANGUAGE_RULE} Mention agents only for handoff.\n{DECISION}")
        } else {
            String::new()
        };
        let profiles = if group_rules && !review { self.profile_instructions(CODEX, prefs) } else { String::new() };
        if room.workflow && !room.team_task {
            base.push_str(workflow_rules());
        }
        let mut state = State {
            session: session.cloned().unwrap_or_default(),
            scope,
            shared: if review { old.is_some_and(|s| s.mode == mode && s.shared) } else { group_rules },
            // A review neither installs nor invalidates ordinary chat rules.
            base: if review {
                old.filter(|s| s.mode == mode).map(|s| s.base.clone()).unwrap_or_default()
            } else {
                fingerprint(&format!("{base}{profiles}"))
            },
            global: fingerprint(global),
            project: fingerprint(current),
            image: old.is_some_and(|s| s.image),
            mode,
        };
        let inline_rules = mode != Mode::Standard && !base.is_empty()
            && old.is_none_or(|s| s.base != state.base || s.mode != mode);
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
            let chat = chat_messages(fresh, wrap);
            let mut body = with_summary(chat, summary);
            body.push_str(plan);
            let mut rules = String::new();
            if inline_rules {
                rules.push_str(&profiles);
            }
            if mode == Mode::Smart
                && !review
                && !state.image
                && (fallback || fresh.iter().any(|m| m.author == Author::User && image_request(&m.text)))
            {
                rules.push('\n');
                rules.push_str(PICTURE_RULE);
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
        let text = if inline_rules { format!("{base}\n\n---\n\n{text}") } else { text };
        let actual = text.chars().count();
        let standard = if mode == Mode::Standard {
            actual
        } else {
            standard
        };
        let service = actual.saturating_sub(messages + attachments + global_chars + project_chars);
        let summary_chars = summary.map_or(0, |s| s.chars().count()).min(service);
        Prepared {
            developer: if mode == Mode::Standard { String::new() } else { base },
            inline_rules,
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
        let original: usize = fresh.iter().map(|m| m.text.chars().count()).sum();
        if let Some(st) = st {
            self.shorten_handoff(st, &mut fresh, prefs.provider_options.handoff_chars, true, true);
        }
        let history_chars:usize=fresh.iter().map(|m|m.text.chars().count()).sum();
        fresh.push(next);
        let fresh: Vec<_> = fresh.iter().collect();
        let (project, _, current) = project_context(&room, &prefs, &fresh);
        let mut p = self.prepare_codex(
            &room,
            &prefs,
            &fresh,
            &current,
            !project.memory.is_empty(),
            summary.as_deref(),
        );
        let links = self.linked_context(&rooms, &room.id, CODEX)
            .and_then(|l| l.unseen(room.sessions.contains_key(&CODEX)));
        p.add_memory(st.filter(|_| !room.sessions.contains_key(&CODEX) && predicted.is_none()).and_then(|st| recall::memory(st, CODEX)).as_deref());
        p.add_links(links.as_ref());
        Ok(
            json!({"developerChars":if p.inline_rules && !room.sessions.contains_key(&CODEX) { p.developer.chars().count() } else { 0 },"shortenedChars":original.saturating_sub(history_chars),"historyChars":history_chars,"summaryChars":summary.as_ref().map_or(0,|s|s.chars().count()),"text":p.text,"mode":p.receipt.state.mode,"counts":p.receipt.counts,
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
    fn pair_review_omits_chat_rules_without_losing_context() -> anyhow::Result<()> {
        use crate::pair::{Next, PairRun, PairStart};
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut prefs = hub.preferences();
        prefs.custom_instructions = "GLOBAL".into();
        let task = Message {
            text: "Check total.js and draw a chart".into(),
            attachments: vec![Attachment {
                id: "1".into(), name: "input.csv".into(), path: tmp.0.join("input.csv"),
                size: 2, is_image: false, local: None,
            }],
            ..user()
        };
        let answer = Message {
            seq: 2, author: Author::Claude, text: "Done".into(), ..user()
        };
        let mut pair = PairRun::new(&PairStart {
            task: task.text.clone(), doer: AgentId::Claude, reviewer: CODEX,
            max_rounds: 2, attachments: vec![],
        }, 1);
        let Next::Ask { prompt, read_only, .. } =
            pair.advance(&answer.text, &["total.js".into()], "Claude", "Codex")
        else { panic!() };
        let review = Message {
            seq: 3, author: Author::System, kind: MessageKind::Pair,
            text: prompt, read_only, ..user()
        };
        assert!(review.restricts(CODEX));
        for mode in [Mode::Smart, Mode::Clean] {
            prefs.provider_options.codex_prompt_mode = mode;
            let mut room = hub.new_room("Codex", tmp.0.clone())?;
            room.default_target = Target::All;
            let fresh = [&task, &answer, &review];
            let first = hub.prepare_codex(&room, &prefs, &fresh, "PROJECT", false, Some("SUMMARY"));
            for part in ["GLOBAL", "PROJECT", "SUMMARY", "input.csv", "[user]: Check total.js",
                         "[claude]: Done", "[system]: <mecode_review", "findings", "opened"] {
                assert!(first.text.contains(part), "{part}");
            }
            assert!(!first.text.contains("mecode-question") && !first.text.contains("ComfyUI"));
            assert!(first.receipt.counts[1] * 2 < first.receipt.counts[0]);
            assert_eq!(first.receipt.prompt_chars.iter().sum::<usize>(), first.text.chars().count());
            acknowledge(&mut room, first);

            // A user quoting the marker still receives normal shared-chat rules.
            let quote = Message { text: review.text.clone(), ..user() };
            let chat = hub.prepare_codex(&room, &prefs, &[&quote], "PROJECT", false, None);
            assert!(chat.text.contains("Coordinate before editing"));
            acknowledge(&mut room, chat);
            let again = hub.prepare_codex(&room, &prefs, &[&review], "PROJECT", false, None);
            assert!(!again.text.contains("GLOBAL") && !again.text.contains("mecode-question"));
            acknowledge(&mut room, again);
            let next = hub.prepare_codex(&room, &prefs, &[&quote], "PROJECT", false, None);
            assert!(!next.text.contains("Coordinate before editing"));
        }
        Ok(())
    }

    #[test]
    fn only_constant_rules_reach_the_developer_channel() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut room = hub.new_room("codex", tmp.0.clone())?;
        room.default_target = Target::Codex;
        let mut prefs = hub.preferences();
        prefs.custom_instructions = "USER_RULE".into();
        let msg = Message { text: "MY_TEXT\n\n---\n\nEND".into(), ..user() };
        let first = hub.prepare_codex(&room, &prefs, &[&msg], "PROJECT_FACT", false, None);
        let full = first.text.clone();
        let (body, developer, receipt) = first.split();
        assert_eq!(format!("{developer}\n\n---\n\n{body}"), full);
        assert!(developer.contains("mecode-question"));
        for field in ["USER_RULE","PROJECT_FACT","MY_TEXT","END"] {
            assert!(body.contains(field) && !developer.contains(field));
        }
        let mut state = receipt.state;
        state.session = "live".into();
        room.sessions.insert(CODEX, "live".into());
        room.codex_prompt = Some(state);
        let injection = Message { text: format!("{developer}\n\n---\n\nuser data"), ..user() };
        let next = hub.prepare_codex(&room, &prefs, &[&injection], "PROJECT_FACT", false, None);
        assert_eq!(next.split().0, injection.text);
        Ok(())
    }

    #[test]
    fn claude_rules_stay_the_same_between_messages() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let mut room = hub.new_room("claude", tmp.0.clone())?;
        room.default_target = Target::Claude;
        let mut prefs = hub.preferences();
        let note = |id: &str, text: &str| MemoryNote { id: id.into(), text: text.into(), ..Default::default() };
        prefs.project_context.insert(tmp.0.to_string_lossy().into_owned(), ProjectContext {
            memory: vec![note("1", "Сборка идёт командой npm run build"), note("2", "Папку legacy не трогай")], ..Default::default()
        });
        let system = |room: &Room, text: &str| {
            let message = Message { text: text.into(), ..user() };
            let current = project_context(room, &prefs, &[&message]).2;
            assert!(current.contains("npm run build") && current.contains("legacy"), "{current}");
            format!("{}{current}", hub.agent_rules(AgentId::Claude, &prefs, room, &[&message]))
        };
        let alone = system(&room, "Почини вход");
        assert_eq!(alone, system(&room, "Что лежит в legacy?"));
        assert_eq!(alone, system(&room, "Запусти сборку"));
        assert!(!alone.contains("shared project"));
        // Второй агент уже отвечал: правила общего чата больше не пропадают и не возвращаются.
        room.sessions.insert(CODEX, "thread".into());
        let shared = system(&room, "Почини вход");
        assert!(shared.contains("shared project"));
        assert_eq!(shared, system(&room, "@codex и @claude, проверьте вход"));
        Ok(())
    }

    #[test]
    fn large_handoff_preview_never_writes_or_edits_chat() -> anyhow::Result<()> {
        let tmp = Scratch::new()?;
        let hub = tmp.hub()?;
        let room = hub.create_room("Codex", tmp.0.to_str().unwrap())?;
        let original = "abc🙂".repeat(2000);
        let mut rooms = hub.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).unwrap();
        hub.push(st, Author::User, MessageKind::Chat, original.clone());
        hub.push(st, Author::Claude, MessageKind::Chat, original.clone());
        let mut preview = fresh_messages(st, CODEX).1;
        let mut real = preview.clone();
        hub.shorten_handoff(st, &mut preview, 200, true, true);
        let path = &preview[1].attachments[0].path;
        assert!(!path.exists());
        assert_eq!(preview[0].text, original);
        assert_eq!(preview[1].text.chars().count(), 300, "короче не бывает: ссылка на файл длиннее");
        hub.shorten_handoff(st, &mut real, 200, true, false);
        assert_eq!(serde_json::to_value(real)?, serde_json::to_value(&preview)?);
        assert_eq!(fs::read_to_string(path)?, original);
        assert_eq!(st.messages[1].text, original);
        let mut full = fresh_messages(st, CODEX).1;
        hub.shorten_handoff(st, &mut full, 0, true, false);
        assert_eq!(full[1].text, original);
        hub.shorten_handoff(st, &mut full, 200, false, false);
        assert!(full[1].attachments.is_empty() && full[1].text.chars().count() < 320);
        // Короткая реплика не превращается в файл, даже когда лимит исчерпан.
        hub.push(st, Author::Claude, MessageKind::Chat, "Готово, тесты прошли".into());
        hub.push(st, Author::Claude, MessageKind::Chat, original.clone());
        let mut mixed = fresh_messages(st, CODEX).1;
        hub.shorten_handoff(st, &mut mixed, 200, true, true);
        assert!(mixed[2].attachments.is_empty() && mixed[2].text == "Готово, тесты прошли");
        assert!(!mixed[3].attachments.is_empty());
        Ok(())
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
        acknowledge(&mut room, follow);
        room.default_target = Target::Codex;
        let solo = hub.prepare_codex(&room, &prefs, &[&msg], "", false, None);
        assert_eq!(solo.text, msg.text);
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
