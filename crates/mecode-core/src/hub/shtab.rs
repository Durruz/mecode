//! Состояние «Штаба» для окна и телефона.
//!
//! Хранилище держит только задачи и время открытия сайтов Dot и Duet. Состояние чатов
//! собирается здесь из комнат, очереди ходов, журнала запусков и `Hub::settled`, поэтому
//! второго учёта нет. Любое изменение, влияющее на снимок, поднимает `revision` и шлёт
//! короткое событие `shtab_changed`: после обрыва связи клиент сверяет номер и читает полный
//! снимок только при отличии.

use super::*;
use crate::runs::{RunRecord, RunStatus};
use crate::shtab::{
    Agent, AgentKind, AgentStatus, Draft, FeedEvent, FeedEventKind, RESERVED_STEP, Runner, SaveError, Snapshot, ERROR_CHARS, LINE_CHARS,
    QUESTION_CHARS, VERSION, safe_line,
};
use crate::words::say;
use chrono::{DateTime, Duration, Utc};

/// Через сколько чат без вестей считается «давно молчащим».
pub const STALE_AFTER_HOURS: i64 = 24;
const MAX_FEED: usize = 100;

/// Адрес Mecode в личной ссылке агента: только `https://имя`, без пути, входа и параметров.
fn link_base(raw: &str) -> anyhow::Result<String> {
    let base = raw.strip_suffix('/').unwrap_or(raw);
    let host = base.strip_prefix("https://").unwrap_or_default();
    anyhow::ensure!(!host.is_empty() && host.len() <= 253 && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b)), "base");
    Ok(base.to_owned())
}

struct RoomInfo {
    id: String,
    title: String,
    workspace: std::path::PathBuf,
    created: DateTime<Utc>,
    busy: bool,
    activity: Option<DateTime<Utc>>,
    last_line: Option<String>,
    last_error: Option<String>,
    running: Vec<AgentId>,
}

impl Hub {
    /// Меняет ли событие то, что показывает «Штаб».
    fn shtab_event(ev: &Event) -> bool {
        match ev {
            Event::RunUpdated { .. }
            | Event::RoomUpdated { .. }
            | Event::RoomDeleted { .. }
            | Event::AgentStatus { .. }
            | Event::AgentQueued { .. } => true,
            Event::Message { message, .. } => matches!(
                message.kind,
                MessageKind::Chat | MessageKind::Error | MessageKind::Pair | MessageKind::Persistent
            ),
            _ => false,
        }
    }

    /// Поднимает версию снимка на живом изменении. Номер меняется в памяти, а диск
    /// нужен только при исчерпании заранее выданного запаса `reserved`, чтобы поток
    /// событий чатов не переписывал `shtab.json` на каждое сообщение.
    /// Возвращает новый номер для события `shtab_changed`.
    pub(crate) fn note_shtab_event(&self, ev: &Event) -> Option<u64> {
        if !Self::shtab_event(ev) {
            return None;
        }
        let revision = {
            let mut shtab = self.shtab.lock().unwrap();
            shtab.revision = shtab.revision.saturating_add(1);
            if shtab.revision >= shtab.reserved {
                // При сбое старый предел остаётся исчерпанным. Следующее событие
                // повторит запись, даже если до очередной тысячи ещё далеко.
                let mut next = shtab.clone();
                next.reserved = shtab.revision.saturating_add(RESERVED_STEP);
                match next.save(&self.data_dir) {
                    Ok(()) => shtab.reserved = next.reserved,
                    Err(error) => tracing::warn!("запас номеров версии «Штаба» не сохранён: {error}"),
                }
            }
            shtab.revision
        };
        Some(revision)
    }

    pub fn cloud_profile(&self, id: &str) -> Option<crate::shtab::Profile> {
        self.shtab.lock().unwrap().shared.profiles.iter().find(|p| p.id == id && crate::shtab::cloud_id(id)).cloned()
    }

    pub(crate) fn change_desk<T>(&self, change: impl FnOnce(&mut crate::shtab::Shtab) -> anyhow::Result<T>) -> anyhow::Result<T> {
        let mut locked = self.shtab.lock().unwrap();
        let mut next = locked.clone();
        let result = change(&mut next)?;
        if *locked != next {
            next.revision += 1;
            next.track_tasks(&locked);
            next.reserved = next.reserved.max(next.revision);
            next.save(&self.data_dir)?;
            super::shared::prune_versions(&self.data_dir,&locked,&next);
            for (id, key) in &locked.access {
                if next.access.get(id) != Some(key) || next.shared.permissions.get(id) != locked.shared.permissions.get(id) {
                    self.listeners.invalidate(Some(id));
                }
            }
            let revision = next.revision;
            *locked = next;
            drop(locked);
            let _ = self.tx.send(Event::ShtabChanged { revision });
        }
        Ok(result)
    }

    /// Меняет номер снимка без правки файла: изменилось то, что хранится в памяти.
    pub(super) fn touch_desk(&self) { let _ = self.change_desk(|d| { d.pulse = !d.pulse; Ok(()) }); }

    pub fn desk_action(&self, command: serde_json::Value) -> anyhow::Result<serde_json::Value> {
        use anyhow::ensure;
        use serde_json::json;
        let id = command["id"].as_str().unwrap_or_default();
        let op = command["op"].as_str().unwrap_or_default();
        if matches!(op,"prompt"|"permission"|"rotate"|"revoke") {
            ensure!(self.cloud_profile(id).is_some() || self.rooms.lock().unwrap().contains_key(id));
        }
        if op=="permission" && command["mode"]=="off"{self.revoke_hq(id);}
        self.change_desk(|desk| {
            let shared = &mut desk.shared;
            match op {
                "edit_task" => {
                    let task = desk.tasks.iter_mut().find(|t| t.id == id).context("task")?;
                    ensure!(!shared.chat_seq.contains_key(id) && !shared.active.contains_key(id), "active_task");
                    ensure!(command["updated_at"] == json!(task.updated_at), "task_changed");
                    let (title, text) = super::shared::task_text(command["text"].as_str().unwrap_or_default())?;
                    task.title = title;
                    task.updated_at = Utc::now();
                    if let Some(text) = text {
                        shared.texts.insert(id.to_owned(), text);
                    } else {
                        shared.texts.remove(id);
                    }
                }
                "prompt" => {
                    let text=command["text"].as_str().context("prompt")?;
                    ensure!(text.chars().count()<=16000);
                    shared.prompts.insert(id.into(),text.into());
                }
                "permission" => {
                    let mode=command["mode"].as_str().context("mode")?;
                    ensure!(matches!(mode,"read"|"write"|"off"));
                    shared.permissions.insert(id.into(),mode.into());
                    if mode=="off" {
                        desk.access.remove(id);shared.linked.retain(|v|v!=id);shared.bases.remove(id);
                        if let Some(folder) = &mut desk.drive { folder.agents.remove(id); }
                    }
                }
                "rotate" | "revoke" => {
                    ensure!(shared.profiles.iter().any(|a|a.id==id));
                    if command["oauth"] == true {
                        ensure!(shared.permissions.get(id).is_some_and(|mode| mode == "write"));
                    }
                    let base=if op=="rotate" {command["base"].as_str().map(link_base).transpose()?}else{None};
                    desk.access.remove(id);
                    shared.linked.retain(|v|v!=id);
                    shared.bases.remove(id);
                    if let Some(base)=base {shared.bases.insert(id.into(),base);}
                    if op=="rotate" {
                        let key=crate::shtab::new_key();
                        desk.access.insert(id.into(),crate::shtab::digest(&key));
                        shared.linked.push(id.into());
                        let profile=shared.permissions.entry(id.to_owned()).or_default();
                        if profile.is_empty() || profile=="off" {*profile="read".into();}
                        return Ok(json!({"key":key}));
                    }
                }
                "add" => {
                    let kind: AgentKind = serde_json::from_value(command["kind"].clone())?;
                    ensure!(kind != AgentKind::Chat);
                    let n = shared.profiles.iter().filter(|a| a.kind==kind).count()+1;
                    let id = format!("cloud-{}", uuid::Uuid::new_v4().simple());
                    let name = format!("{kind:?} {n}");
                    shared.profiles.push(crate::shtab::Profile{id:id.clone(),kind,name,job:String::new(),look:((n-1)%10) as u8});
                    return Ok(json!({"id":id}));
                }
                "profile" => {
                    let p = shared.profiles.iter_mut().find(|a| a.id==id).context("profile")?;
                    let name = command["name"].as_str().unwrap_or_default().trim();
                    let job = command["job"].as_str().unwrap_or_default().trim();
                    let look = command["look"].as_u64().unwrap_or_default();
                    ensure!(!name.is_empty() && name.chars().count()<=80 && job.chars().count()<=160 && look<10);
                    p.name=name.into(); p.job=job.into(); p.look=look as u8;
                }
                "mail" => {
                    ensure!(shared.profiles.iter().any(|a| a.id==id && a.kind==AgentKind::Dot));
                    let mail=command["mail"].as_str().context("mail")?.trim();
                    if mail.is_empty() {shared.mail.remove(id);return Ok(json!(null));}
                    let valid=mail.len()<=254 && mail.split_once('@').is_some_and(|(name,host)|!name.is_empty() && host.contains('.') && !host.contains('@'))
                        && mail.bytes().all(|b|b.is_ascii_alphanumeric() || b"@.-_+".contains(&b));
                    ensure!(valid,"mail");
                    shared.mail.insert(id.into(),mail.into());
                }
                "remove" => {
                    ensure!(shared.profiles.iter().any(|a| a.id==id));
                    for t in &mut desk.tasks {
                        if t.agent_id.as_deref()==Some(id) && shared.active.remove(&t.id).is_some(){t.status=crate::shtab::TaskStatus::Queued;}
                    }
                    shared.profiles.retain(|a| a.id!=id);
                    desk.opened.remove(id);
                    desk.access.remove(id);
                    shared.linked.retain(|v|v!=id);
                    shared.permissions.remove(id);
                    if let Some(folder) = &mut desk.drive { folder.agents.remove(id); }
                    shared.prompts.remove(id);
                    shared.reports.remove(id);
                    shared.bases.remove(id);
                    shared.mail.remove(id);
                    shared.direct.remove(id);
                    for task in &mut desk.tasks {
                        if task.agent_id.as_deref()==Some(id) {task.agent_id=None;}
                    }
                }
                _ => return super::shared::shared_action(&self.data_dir,desk,op,&command,None)
            }
            Ok(json!(null))
        })
    }

    pub fn shtab_revision(&self) -> u64 {
        self.refresh_desk_time();
        self.shtab.lock().unwrap().revision
    }

    /// Полный снимок «Штаба»: комнаты, Dot и Duet, задачи и лента запусков.
    pub fn shtab(&self) -> Snapshot {
        self.refresh_desk_time();
        self.settle_desk_chats();
        let preferences = self.preferences();
        let runner = |agent: AgentId| Runner { id: serde_json::to_value(agent).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(), name: preferences.acp_profiles.get(agent).map_or_else(|| agent.display().to_string(), |p| p.name.clone()) };
        let (mut infos, latest_runs, recent_runs, stored) = {
            let rooms = self.rooms.lock().unwrap();
            let turns = self.turns.lock().unwrap();
            let runs = self.runs.lock().unwrap();
            let shtab = self.shtab.lock().unwrap();

            let mut infos = Vec::new();
            for st in rooms.values() {
                // Служебные чаты не дублируем. Личная переписка не попадает в карточки и журнал Штаба.
                if st.room.workflow || st.room.team_task || st.room.shtab_direct.is_some() {
                    continue;
                }
                let busy = Hub::working(st, &turns)
                    || !st.room.in_flight.is_empty()
                    || !st.room.queued.is_empty()
                    || !st.running.is_empty();
                let rows = st.messages.read();
                let activity = st.messages.activity().or_else(|| st.messages.tail());
                let last = rows.iter().rev().find(|m| {
                    matches!(m.kind, MessageKind::Chat | MessageKind::Error | MessageKind::Pair | MessageKind::Persistent)
                        && !(m.author == Author::System && m.text.starts_with("<mecode_"))
                        && !m.text.trim().is_empty()
                });
                let last_line = last.map(|m| safe_line(&m.text, LINE_CHARS)).filter(|s| !s.is_empty());
                let last_error = last.filter(|m| m.kind == MessageKind::Error).map(|m| safe_line(&m.text, ERROR_CHARS));
                infos.push(RoomInfo {
                    id: st.room.id.clone(),
                    title: safe_line(&st.room.title, 120),
                    workspace: st.room.workspace.clone(),
                    created: st.room.created,
                    busy,
                    activity,
                    last_line,
                    last_error,
                    running: st.running.keys().copied().collect(),
                });
            }
            infos.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));

            let mut latest: HashMap<String, RunRecord> = HashMap::new();
            for run in runs.iter() {
                match latest.get(&run.room_id) {
                    Some(old) if old.created > run.created => {}
                    _ => {
                        latest.insert(run.room_id.clone(), run.clone());
                    }
                }
            }
            let recent: Vec<RunRecord> = runs.iter().rev().take(MAX_FEED).cloned().collect();
            (infos, latest, recent, shtab.clone())
        };

        let now = Utc::now();
        let mut agents = Vec::with_capacity(infos.len() + 2);
        let mut included = std::collections::HashSet::new();
        for info in &infos {
            included.insert(info.id.clone());
        }

        // Идентификатор первого чата различает одноимённые папки без передачи полного пути.
        let mut projects = HashMap::new();
        for info in infos.drain(..) {
            let project = info.workspace.file_name().map(|name| safe_line(&name.to_string_lossy(), 80)).filter(|name| !name.is_empty());
            let project_id = project.as_ref().map(|_| projects.entry(info.workspace).or_insert_with(|| info.id.clone()).clone());
            // `settled` сам решает, закончил ли чат и спрашивает ли человек ответа.
            let settled = self.settled(&info.id);
            let word = settled.as_ref().map(|(_, word, _)| word);
            let team = settled.as_ref().and_then(|(_, _, team)| *team);
            let latest = latest_runs.get(&info.id);
            let run_active = latest.is_some_and(|run| run.status == RunStatus::Running);
            let working = info.busy || run_active;

            let mut error = match latest {
                Some(run) if run.status == RunStatus::Failed => {
                    let fallback = say("Ошибка запуска", "Run failed");
                    Some(safe_line(run.error.as_deref().unwrap_or(fallback), ERROR_CHARS))
                }
                Some(run) if run.status == RunStatus::Interrupted => {
                    let fallback = say("Ход прерван перезапуском", "The turn was interrupted by a restart");
                    Some(safe_line(run.error.as_deref().unwrap_or(fallback), ERROR_CHARS))
                }
                _ => None,
            };
            if error.is_none() {
                error = info.last_error.clone();
            }
            let error = error.filter(|text| !text.is_empty());

            let asks = team.is_some() || word.is_some_and(|word| word.asks);
            let question = word
                .filter(|word| word.asks)
                .map(|word| safe_line(&word.text, QUESTION_CHARS))
                .filter(|text| !text.is_empty());
            let waiting_for_human = asks || error.is_some();
            let updated_at = [Some(info.created), info.activity, latest.map(|run| run.finished.unwrap_or(run.created))]
                .into_iter()
                .flatten()
                .max();
            let status = if working {
                AgentStatus::Working
            } else if waiting_for_human {
                AgentStatus::Waiting
            } else {
                let age = now.signed_duration_since(updated_at.unwrap_or(info.created));
                if age <= Duration::hours(STALE_AFTER_HOURS) { AgentStatus::Idle } else { AgentStatus::Stale }
            };
            let line = word
                .map(|word| safe_line(&word.text, LINE_CHARS))
                .filter(|text| !text.is_empty())
                .or_else(|| info.last_line.clone())
                .or_else(|| error.clone());
            agents.push(Agent {
                id: info.id.clone(),
                kind: AgentKind::Chat,
                name: if info.title.is_empty() { say("Новый чат", "New chat").to_owned() } else { info.title },
                status,
                room_id: Some(info.id),
                project,
                project_id,
                line,
                question,
                error,
                last_opened_at: None,
                updated_at,
                run_id: latest.map(|run| run.id.clone()),
                by: if working {
                    // Ход в очереди ещё не числится запущенным: берём того, кто отвечал последним.
                    let now: Vec<AgentId> = if info.running.is_empty() { latest.map(|run| run.agent).into_iter().collect() } else { info.running };
                    let mut by: Vec<Runner> = now.into_iter().map(runner).collect();
                    by.sort_by(|a, b| a.id.cmp(&b.id));
                    by
                } else { Vec::new() },
                listens: false,
                since: latest.filter(|run| working && run.status == RunStatus::Running).map(|run| run.created),
            });
        }

        for profile in &stored.shared.profiles {
            let id = profile.id.as_str();
            let kind = profile.kind;
            let name = profile.name.as_str();
            let opened = stored.opened.get(id).copied();
            let report=stored.shared.reports.get(id).copied();
            let current=stored.tasks.iter().filter(|t|t.agent_id.as_deref()==Some(id) && stored.shared.active.contains_key(&t.id))
                .max_by_key(|t|(t.status==crate::shtab::TaskStatus::Waiting,t.updated_at));
            let run=current.and_then(|t|stored.shared.active.get(&t.id));
            let status=match current {
                Some(t) if t.status==crate::shtab::TaskStatus::Waiting=>AgentStatus::Waiting,
                Some(t) if now-t.updated_at>=Duration::minutes(30)=>AgentStatus::Stale,
                Some(_)=>AgentStatus::Working,
                None if report.is_some() && stored.shared.linked.iter().any(|v|v==id)=>AgentStatus::Idle,
                _=>AgentStatus::Disconnected
            };
            agents.push(Agent {
                id: id.into(),
                kind,
                name: name.into(),
                status,
                room_id: None,
                project: None,
                project_id: None,
                line: current.map(|t|t.title.clone()),
                question: run.and_then(|r|stored.shared.runs.get(r)).filter(|r|r["state"]=="waiting").and_then(|r|r["text"].as_str()).map(str::to_owned),
                error: None,
                last_opened_at: opened,
                updated_at: report.or(opened),
                run_id: run.cloned(),
                by: Vec::new(),
                listens: self.listener(id).is_some(),
                since: run.and_then(|r|stored.shared.runs.get(r)).and_then(|r|r["at"].as_str()).and_then(|t|t.parse().ok()),
            });
        }

        for (id,v) in &stored.shared.external {
            let at=v["at"].as_str().and_then(|s|s.parse::<DateTime<Utc>>().ok());
            let status=if v["active"]!=true{AgentStatus::Idle}else if at.is_some_and(|t|now-t>Duration::hours(2)){AgentStatus::Stale}else{AgentStatus::Working};
            agents.push(Agent{id:id.clone(),kind:AgentKind::Chat,name:v["name"].as_str().unwrap_or_default().into(),status,room_id:None,project:None,project_id:None,line:None,question:None,error:None,last_opened_at:None,updated_at:at,run_id:Some(id.clone()),by:Vec::new(),listens:false,since:at});
        }
        let mut events = Vec::new();
        let mut awaiting_runs: std::collections::HashSet<_> = stored.local_turns.iter()
            .filter(|turn| turn.question.is_some()).filter_map(|turn| turn.run.as_deref()).collect();
        let mut asking = std::collections::HashSet::new();
        for task in &stored.tasks {
            if let Some((id, question)) = task.agent_id.as_ref().zip(stored.shared.chat_questions.get(&task.id)) {
                if let Some(text) = question["text"].as_str() {
                    asking.insert(id.as_str());
                    events.push(FeedEvent {
                        id: format!("{}:question", task.id), agent_id: id.clone(), task_id: Some(task.id.clone()),
                        text: safe_line(text, QUESTION_CHARS), at: task.updated_at, kind: Some(FeedEventKind::Question),
                    });
                }
            }
        }
        for agent in &agents {
            if agent.status != AgentStatus::Waiting || agent.room_id.is_none() || asking.contains(agent.id.as_str()) { continue; }
            if let Some((text, at)) = agent.question.as_ref().zip(agent.updated_at) {
                awaiting_runs.extend(agent.run_id.as_deref());
                events.push(FeedEvent {
                    id: format!("{}:question", agent.run_id.as_deref().unwrap_or(&agent.id)), agent_id: agent.id.clone(),
                    text: text.clone(), at, kind: Some(FeedEventKind::Question), task_id: None,
                });
            }
        }
        let result_by_run: HashMap<_, _> = stored.shared.results.iter().flat_map(|(id, results)| {
            results.iter().filter_map(move |result| result["run"].as_str().map(|run| (run, (id, result))))
        }).collect();
        for run in recent_runs.iter().filter(|run| included.contains(&run.room_id)) {
            let result = result_by_run.get(run.id.as_str());
            let task_id = result.map(|(id, _)| (*id).clone());
            events.push(FeedEvent {
                id: format!("{}:start", run.id),
                agent_id: run.room_id.clone(),
                text: say("Начал работу", "Started work").to_owned(),
                at: run.created,
                kind: Some(FeedEventKind::Started),
                task_id: task_id.clone(),
            });
            if run.status.is_terminal() {
                if run.status == RunStatus::Ok && awaiting_runs.contains(run.id.as_str()) { continue; }
                let at = run.finished.unwrap_or(run.created);
                let (kind, text) = match run.status {
                    RunStatus::Ok => (FeedEventKind::Finished, say("Закончил работу", "Finished work").to_owned()),
                    RunStatus::Failed => {
                        let reason = run.error.as_deref().map(|error| safe_line(error, ERROR_CHARS)).unwrap_or_default();
                        let label = say("Ошибка", "Error");
                        (FeedEventKind::Error, if reason.is_empty() { label.to_owned() } else { format!("{label}: {reason}") })
                    }
                    RunStatus::Canceled => (FeedEventKind::Stopped, say("Остановлен", "Stopped").to_owned()),
                    RunStatus::Interrupted => (FeedEventKind::Error, say("Прерван", "Interrupted").to_owned()),
                    RunStatus::Running => continue,
                };
                let text = result.and_then(|(_, result)| result["text"].as_str())
                    .map(|text| safe_line(text, LINE_CHARS)).filter(|text| !text.is_empty()).unwrap_or(text);
                events.push(FeedEvent { id: format!("{}:end", run.id), agent_id: run.room_id.clone(), text, at, kind: Some(kind), task_id });
            }
        }
        for (key,run) in &stored.shared.runs {
            if let Some(at)=run["at"].as_str().and_then(|s|s.parse().ok()) {
                let kind = match run["state"].as_str() {
                    Some("waiting") => FeedEventKind::Question,
                    Some("done") => FeedEventKind::Finished,
                    Some("error") => FeedEventKind::Error,
                    _ => FeedEventKind::Started,
                };
                events.push(FeedEvent {
                    id: key.clone(), agent_id: run["author"].as_str().unwrap_or_default().into(),
                    text: safe_line(run["text"].as_str().unwrap_or_else(|| say("Начал работу", "Started work")), LINE_CHARS),
                    at, kind: Some(kind), task_id: run["task"].as_str().map(str::to_owned),
                });
            }
        }
        events.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
        events.truncate(MAX_FEED);

        Snapshot { shared: stored.shared, version: VERSION, revision: stored.revision, agents, tasks: stored.tasks, events }
    }

    /// Сохраняет задачи или время открытия сайта. Устаревшая версия отклоняется без записи.
    pub fn save_shtab(&self, draft: Draft) -> Result<Snapshot, SaveError> {
        let revision = {
            let mut shtab = self.shtab.lock().unwrap();
            if draft.revision != shtab.revision {
                return Err(SaveError::Stale);
            }
            let now = Utc::now();
            let mut next = shtab.clone();
            match (draft.tasks, draft.opened) {
                (Some(tasks), None) => {
                    next.tasks = crate::shtab::normalize_tasks(tasks, &shtab.tasks, now)?;
                    for old in &shtab.tasks {
                        let found=next.tasks.iter().find(|t|t.id==old.id);
                        if (next.shared.chat_seq.contains_key(&old.id) || next.shared.active.contains_key(&old.id))
                            && !found.is_some_and(|t|t.agent_id==old.agent_id && t.status==old.status && t.title==old.title) {
                            return Err(SaveError::Invalid(anyhow::anyhow!("active_task")));
                        }
                        // PUT правит однострочное поручение целиком. Старая полная
                        // инструкция не должна пережить замену названия с доски.
                        if found.is_some_and(|t| t.title != old.title) {
                            next.shared.texts.remove(&old.id);
                        }
                        if found.is_none() {
                            next.shared.results.remove(&old.id);
                            next.shared.authors.remove(&old.id);
                            next.shared.pending.remove(&old.id);
                            next.shared.groups.remove(&old.id);
                        }
                    }
                }
                (None, Some(opened)) => {
                    let opened = opened.trim();
                    if !next.shared.profiles.iter().any(|a| a.id==opened) {
                        return Err(SaveError::Invalid(anyhow::anyhow!("сайт можно открыть только у dot или duet")));
                    }
                    next.opened.insert(opened.to_owned(), now);
                }
                _ => return Err(SaveError::Invalid(anyhow::anyhow!("передайте ровно одно поле: tasks или opened"))),
            }
            next.version = VERSION;
            next.revision = shtab.revision.saturating_add(1);
            next.track_tasks(&shtab);
            next.reserved = next.reserved.max(next.revision);
            next.save(&self.data_dir)?;
            *shtab = next;
            shtab.revision
        };
        let _ = self.tx.send(Event::ShtabChanged { revision });
        Ok(self.shtab())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Event, MessageKind};
    use crate::shtab::{TaskInput, TaskStatus};
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    struct Desk {
        hub: Arc<Hub>,
        dir: PathBuf,
        rooms: Vec<String>,
    }

    #[test]
    fn shtab_agents_race_pause_retry_restart_and_finish_late(){
        use serde_json::json;
        let mut d=Desk::new();
        let link=|agent:&str|{
            d.hub.desk_action(json!({"op":"permission","id":agent,"mode":"write"})).unwrap();
            d.hub.desk_action(json!({"op":"rotate","id":agent})).unwrap()["key"].as_str().unwrap().to_string()
        };
        let keys=[link("dot"),link("duet")];
        let id=d.hub.desk_action(json!({"op":"add_task","title":"Test"})).unwrap()["id"].clone();
        let take=json!({"task":id});
        let race=std::thread::scope(|s|{
            let a=s.spawn(||d.hub.hq_call(&keys[0],false,"take_task",&take));
            let b=s.spawn(||d.hub.hq_call(&keys[1],false,"take_task",&take));
            [a.join().unwrap(),b.join().unwrap()]
        });
        assert_eq!(race.iter().filter(|r|r.is_ok()).count(),1);
        let winner=usize::from(race[0].is_err());
        let a=&keys[winner];let b=&keys[1-winner];
        let first=race[winner].as_ref().unwrap()["run"].clone();
        assert_eq!(d.hub.hq_call(a,false,"take_task",&take).unwrap()["run"],first);
        for bad in [json!({"state":"done","run":"absent","text":"late"}),json!({"state":"done","text":"late"})]{
            assert!(d.hub.hq_call(a,false,"report",&bad).is_err());
        }
        let sub=|child:&str|d.hub.hq_call(a,false,"report",&json!({"task":id,"state":"started","parent":first,"child":child})).unwrap();
        assert_ne!(sub("a"),sub("b"));
        assert!(d.hub.hq_call(b,false,"report",&json!({"state":"done","run":first,"text":"oops"})).is_err());
        d.hub.hq_call(a,false,"report",&json!({"state":"waiting","run":first,"text":"?","options":["A","B"]})).unwrap();
        let advance=|h:&Hub|h.change_desk(|d|{d.tasks[0].updated_at=Utc::now()-Duration::hours(3);Ok(())}).unwrap();
        advance(&d.hub);
        d.reopen();
        assert_eq!(d.hub.shtab().tasks[0].status,TaskStatus::Waiting);
        let revision=d.hub.shtab_revision();
        d.hub.desk_action(json!({"op":"answer","id":id,"text":"B"})).unwrap();
        let changes=d.hub.hq_call(a,false,"changes",&json!({"revision":revision})).unwrap();
        assert_eq!(changes["answers"][0]["answer"],"B");
        assert_eq!(d.hub.hq_call(b,false,"changes",&json!({"revision":revision})).unwrap().as_object().unwrap().len(),1);
        advance(&d.hub);
        assert!(d.hub.shtab().tasks[0].agent_id.is_none());
        let current=d.hub.hq_call(b,false,"take_task",&take).unwrap()["run"].clone();
        let finish=json!({"state":"done","run":first,"text":"late"});
        for _ in 0..2{d.hub.hq_call(a,false,"report",&finish).unwrap();}
        let snap=d.hub.shtab();
        assert_eq!(snap.shared.results[id.as_str().unwrap()].len(),1);
        assert_eq!(snap.shared.active[id.as_str().unwrap()],current);
        assert_eq!(snap.tasks[0].status,TaskStatus::Working);
        d.hub.hq_call(b,false,"report",&json!({"run":current,"state":"done","text":"new"})).unwrap();
        assert_eq!(d.hub.shtab().tasks[0].status,TaskStatus::Done);
    }
    #[test]
    fn shtab_local_calendar_survives_sync_restart_and_stale_rejection() {
        use serde_json::json;
        let mut d = Desk::new();
        let event = json!({"op":"propose","local":true,"title":"План","start":"2027-01-03","end":"2027-01-04"});
        d.hub.desk_action(event.clone()).unwrap();
        d.hub.desk_action(json!({"op":"permission","id":"dot","mode":"write"})).unwrap();
        let key = d.hub.desk_action(json!({"op":"rotate","id":"dot"})).unwrap();
        d.hub.hq_call(key["key"].as_str().unwrap(), false, "propose_event", &event).unwrap();
        let events = d.hub.shtab().shared.proposals;
        assert_eq!(events[0]["local"], true);
        assert!(events[1]["local"].is_null());
        let id = &events[1]["id"];
        d.hub.desk_action(json!({"op":"accept_event","id":id})).unwrap();
        d.hub.calendar_cache(true, vec![], None).unwrap();
        d.hub.calendar_cache(false, vec![], None).unwrap();
        d.reopen();
        assert!(d.hub.desk_action(json!({"op":"reject_event","id":id})).is_err());
        assert_eq!(d.hub.shtab().shared.proposals[1]["local"], true);
        d.hub.desk_action(json!({"op":"reject_event","id":id,"local":true})).unwrap();
        assert_eq!(d.hub.shtab().shared.proposals, vec![events[0].clone()]);
    }

    #[test]
    fn shtab_tools_are_scoped(){
        use serde_json::json;
        let d=Desk::new();
        let key=d.hub.desk_action(json!({"op":"rotate","id":"duet"})).unwrap()["key"].as_str().unwrap().to_owned();
        let call=|name:&str,args|d.hub.hq_call(&key,false,name,&args);
        assert!(call("add_task",json!({"title":"test"})).is_err());
        d.hub.desk_action(json!({"op":"permission","id":"duet","mode":"write"})).unwrap();
        assert!(call("write_file",json!({"name":"../foo","text":"test","version":""})).is_err());
        call("propose_note",json!({"text":"test"})).unwrap();
        assert!(call("memory",json!({})).unwrap().as_array().unwrap().is_empty());
        let id=d.hub.shtab().shared.memory[0]["id"].clone();
        d.hub.desk_action(json!({"op":"accept_note","id":id})).unwrap();
        assert_eq!(call("memory",json!({})).unwrap()[0]["author"],"duet");
        let task=call("add_task",json!({"title":"test","target":d.rooms[0]})).unwrap();
        assert_eq!(d.hub.shtab().shared.pending[task["id"].as_str().unwrap()],d.rooms[0]);
        assert!(d.hub.messages(&d.rooms[0]).unwrap().is_empty());
        assert!(call("remove",json!({"id":"dot"})).is_err());
        assert!(call("hq",json!({"agent":"dot"})).is_err());
        d.hub.desk_action(json!({"op":"rotate","id":"duet"})).unwrap();
        assert!(call("hq",json!({})).is_err());
    }

    #[test]
    fn shtab_link_remembers_its_address() {
        use serde_json::json;
        let mut d=Desk::new();
        let rotate=|d:&Desk,base:&str|d.hub.desk_action(json!({"op":"rotate","id":"dot","base":base})).map(|v|v["key"].as_str().unwrap().to_owned());
        rotate(&d,"https://one.trycloudflare.com/").unwrap();
        d.reopen();
        assert_eq!(d.hub.shtab().shared.bases["dot"],"https://one.trycloudflare.com");
        let key=rotate(&d,"https://two.example.com").unwrap();
        assert_eq!(d.hub.shtab().shared.bases["dot"],"https://two.example.com");
        for bad in ["http://a.b","https://","https://a.b/x","https://u@a.b","https://a b","https://a.b?x","https://a.b#x","https://a.b//"] {assert!(rotate(&d,bad).is_err(),"{bad}");}
        assert!(d.hub.hq_identity(&key,false).is_some(),"плохой адрес не отзывает прежнюю ссылку");
        assert!(!serde_json::to_string(&d.hub.shtab()).unwrap().contains(&key));
        d.hub.desk_action(json!({"op":"revoke","id":"dot"})).unwrap();
        assert!(d.hub.shtab().shared.bases.is_empty());
        rotate(&d,"https://two.example.com").unwrap();
        d.hub.desk_action(json!({"op":"permission","id":"dot","mode":"off"})).unwrap();
        assert!(d.hub.shtab().shared.bases.is_empty());
        d.hub.desk_action(json!({"op":"rotate","id":"dot"})).unwrap();
        assert!(d.hub.shtab().shared.bases.is_empty());
    }
    #[test]
    fn shtab_long_task_reaches_the_agent_whole() {
        use serde_json::json;
        let d=Desk::new();
        let link=|id:&str|{
            let key=d.hub.desk_action(json!({"op":"rotate","id":id})).unwrap()["key"].as_str().unwrap().to_owned();
            d.hub.desk_action(json!({"op":"permission","id":id,"mode":"write"})).unwrap();
            key
        };
        let (dot,duet)=(link("dot"),link("duet"));
        let long=format!("Сводка\n{}","я".repeat(15_000));
        let id=d.hub.desk_action(json!({"op":"add_task","title":long,"target":"dot"})).unwrap()["id"].clone();
        for tool in ["hq","changes"] {assert_eq!(d.hub.hq_call(&dot,false,tool,&json!({})).unwrap()["tasks"][0]["text"],long,"{tool}");}
        let other=d.hub.hq_call(&duet,false,"hq",&json!({})).unwrap();
        assert!(other["tasks"][0]["title"]=="Сводка…" && other["tasks"][0].get("text").is_none());
        d.hub.hq_call(&dot,false,"update_task",&json!({"task":id,"title":"Коротко"})).unwrap();
        assert!(d.hub.shtab().shared.texts.is_empty());
    }
    #[tokio::test]
    async fn shtab_long_task_reaches_the_chat_whole() {
        use serde_json::json;
        let d=Desk::new();
        let long=format!("Сводка\n{}","я".repeat(15_000));
        d.hub.dispatch_desk(&json!({"title":long,"targets":[d.rooms[0],"dot"]})).unwrap();
        let sent=d.hub.messages(&d.rooms[0]).unwrap();
        assert_eq!(sent.iter().find(|m|m.author==Author::User).unwrap().text,long);
        assert_eq!(d.hub.shtab().shared.texts.len(),2);
        assert!(d.hub.dispatch_desk(&json!({"title":"я".repeat(100_001),"targets":["dot"]})).is_err());
        assert_eq!(d.hub.shtab().tasks.len(),2);
    }
    #[tokio::test]
    async fn shtab_board_reassigns_exact_edited_instruction() {
        use serde_json::json;
        for original in ["Подготовить отчёт\nВключить стоимость".into(), "я".repeat(301)] {
            let d = Desk::new();
            let id = d.hub.desk_action(json!({"op":"add_task","title":original,"target":"dot"})).unwrap()["id"].clone();
            let id = id.as_str().unwrap();
            d.hub.desk_action(json!({"op":"release","id":id})).unwrap();
            let old = d.hub.shtab();
            let edit = |snapshot: &Snapshot, text: &str| d.hub.desk_action(json!({
                "op":"edit_task","id":id,"updated_at":snapshot.tasks[0].updated_at,"text":text
            }));
            let next = format!("Заголовок\n{}", "я".repeat(301));
            edit(&old, &next).unwrap();
            let edited = d.hub.shtab();
            assert_eq!(edited.shared.texts[id], next);
            assert_eq!(edited.tasks[0].title, "Заголовок…");
            assert!(edit(&edited, &"я".repeat(100_001)).is_err());
            assert_eq!(d.hub.shtab().shared.texts[id], next);
            edit(&edited, "Только заголовок").unwrap();
            assert!(!d.hub.shtab().shared.texts.contains_key(id));
            d.hub.start_desk_chat(id, &d.rooms[0]).unwrap();
            let messages = d.hub.messages(&d.rooms[0]).unwrap();
            assert_eq!(messages.iter().find(|m| m.author == Author::User).unwrap().text, "Только заголовок");
        }
    }

    #[test]
    fn shtab_board_put_preserves_full_text_until_rename_and_rejects_active_edits() {
        use serde_json::json;
        let d = Desk::new();
        let text = "Старое\nпоручение";
        let id = d.hub.desk_action(json!({"op":"add_task","title":text})).unwrap()["id"].as_str().unwrap().to_owned();
        let save = |tasks| d.hub.save_shtab(Draft { revision: d.hub.shtab_revision(), tasks: Some(tasks), opened: None });
        let mut task = TaskInput { id: id.clone(), title: "Старое…".into(), status: TaskStatus::Queued, agent_id: Some("dot".into()), updated_at: None };
        assert_eq!(save(vec![task.clone()]).unwrap().shared.texts[&id], text);
        task.title = "Новое".into();
        assert!(save(vec![task.clone()]).unwrap().shared.texts.is_empty());
        d.hub.change_desk(|desk| { desk.shared.active.insert(id.clone(), "run".into()); Ok(()) }).unwrap();
        task.title = "Ещё правка".into();
        assert!(matches!(save(vec![task]), Err(SaveError::Invalid(_))));
        assert!(matches!(save(vec![]), Err(SaveError::Invalid(_))));
        let still_there = d.hub.shtab();
        assert_eq!(still_there.tasks[0].title, "Новое");
        assert!(d.hub.desk_action(json!({"op":"edit_task","id":id,"updated_at":still_there.tasks[0].updated_at,"text":"Другое"})).is_err());
    }

    #[test]
    fn dot_mail_is_checked_and_leaves_with_the_agent() {
        use serde_json::json;
        let d=Desk::new();
        let set=|id:&str,mail:&str|d.hub.desk_action(json!({"op":"mail","id":id,"mail":mail}));
        set("dot"," dot@example.com ").unwrap();
        assert_eq!(d.hub.shtab().shared.mail["dot"],"dot@example.com");
        for bad in ["dot","@example.com","a@b","a@b.c@d.e","a@b.c?cc=x@y.z","a b@c.d","a@b.c\nBcc:x@y.z"] {assert!(set("dot",bad).is_err(),"{bad}");}
        assert!(set("duet","duet@example.com").is_err(),"почта есть только у Dot");
        set("dot","").unwrap();
        assert!(d.hub.shtab().shared.mail.is_empty());
        set("dot","dot@example.com").unwrap();
        d.hub.desk_action(json!({"op":"remove","id":"dot"})).unwrap();
        assert!(d.hub.shtab().shared.mail.is_empty());
    }
    #[test]
    fn private_link_is_returned_once_and_prompt_survives() {
        use serde_json::json;
        let mut d=Desk::new();
        let id=d.rooms[0].clone();
        d.hub.desk_action(json!({"op":"prompt","id":id,"text":"test"})).unwrap();
        let link=d.hub.desk_action(json!({"op":"rotate","id":"dot"})).unwrap();
        let key=link["key"].as_str().unwrap();
        assert_eq!(key.len(),64);
        assert!(!std::fs::read_to_string(crate::shtab::file(&d.dir)).unwrap().contains(key));
        d.reopen();
        assert_eq!(d.hub.shtab().shared.prompts[&id],"test");
        assert!(!serde_json::to_string(&d.hub.shtab()).unwrap().contains(&crate::shtab::digest(key)));
        d.hub.desk_action(json!({"op":"revoke","id":"dot"})).unwrap();
        assert!(d.hub.shtab.lock().unwrap().access.is_empty());
    }
    #[test]
    fn cloud_profiles_survive_reopen() {
        use serde_json::json;
        let mut desk=Desk::new();
        let legacy=desk.hub.cloud_profile("dot").unwrap();
        let mut ids=std::collections::HashSet::new();
        for kind in ["dot","dot","dot","duet"] {
            let v=desk.hub.desk_action(json!({"op":"add","kind":kind})).unwrap();
            let id=v["id"].as_str().unwrap();
            assert!(crate::shtab::cloud_id(id) && ids.insert(id.to_owned()));
            desk.hub.desk_action(json!({"op":"profile","id":id,"name":"X","job":"QA","look":4})).unwrap();
        }
        desk.reopen();
        assert_eq!(desk.hub.cloud_profile("dot"),Some(legacy));
        for id in ids {
            assert_eq!(desk.hub.cloud_profile(&id).unwrap().look,4);
            desk.hub.desk_action(json!({"op":"remove","id":id})).unwrap();
            assert!(desk.hub.cloud_profile(&id).is_none());
        }
    }

    impl Desk {
        fn open(dir: &Path) -> Arc<Hub> {
            let mut config = Config::default();
            config.claude.bin = dir.join("not-an-agent").to_string_lossy().into_owned();
            config.codex.bin = config.claude.bin.clone();
            Hub::new(config, dir).unwrap()
        }

        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("mecode-shtab-hub-{}", uuid::Uuid::new_v4()));
            let hub = Self::open(&dir);
            let rooms = ["Кольца", "Камера", "Сводка"].iter().map(|title| hub.create_room(title, &dir.to_string_lossy()).unwrap().id).collect();
            Self { hub, dir, rooms }
        }

        fn reopen(&mut self) {
            let spare = Self::open(&self.dir.join("spare"));
            drop(std::mem::replace(&mut self.hub, spare));
            self.hub = Self::open(&self.dir);
        }

        fn say(&self, room: usize, author: Author, kind: MessageKind, text: &str) {
            let mut rooms = self.hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&self.rooms[room]).unwrap();
            self.hub.push(st, author, kind, text.into());
        }

        fn agent(&self, id: &str) -> Agent {
            self.hub.shtab().agents.into_iter().find(|agent| agent.id == id).expect("агент в снимке")
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Desk {
        // Блокируем слоты до ручного запуска: в тесте нет ни CLI, ни сетевого сервиса.
        fn queued() -> Self {
            let d = Self::new();
            d.hub.preferences.lock().unwrap().max_concurrent_agents = Some(1);
            d.hub.turns.lock().unwrap().running = 1;
            d.hub.set_target(&d.rooms[0], Target::Claude).unwrap();
            d.hub.change_desk(|s| { s.shared.talk_room = Some(d.rooms[0].clone()); Ok(()) }).unwrap();
            d
        }

        fn start_local(&self, expected: &str) {
            let agent = AgentId::Claude;
            let mut rooms = self.hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&self.rooms[0]).unwrap();
            let (cursor, mut fresh) = codex_prompt::fresh_messages(st, agent);
            let (request, more) = self.hub.desk_segment(st, agent, &mut fresh);
            assert_eq!(fresh.iter().filter(|m| m.author == Author::User).count(), 1);
            assert!(fresh.last().unwrap().text.contains(expected));
            st.room.cursors.insert(agent, fresh.last().unwrap().seq);
            if !more { st.room.queued.clear(); }
            self.hub.store.save_room(&st.room).unwrap();
            let run = self.hub.begin_run(st, agent, cursor, None);
            self.hub.bind_desk_run(&self.rooms[0], agent, request.unwrap(), &run);
        }

        fn finish_local(&self, result: Result<&str, &str>) {
            let (kind, status, error) = match result {
                Ok(_) => (MessageKind::Chat, RunStatus::Ok, None),
                Err(text) => (MessageKind::Error, RunStatus::Failed, Some(text.to_owned())),
            };
            self.say(0, Author::Claude, kind, result.unwrap_or_else(|e| e));
            let mut rooms = self.hub.rooms.lock().unwrap();
            self.hub.end_run(rooms.get_mut(&self.rooms[0]).unwrap(), AgentId::Claude, status, error, None);
        }

        fn assign(&self, text: &str) -> String {
            self.hub.dispatch_desk(&serde_json::json!({"targets":[self.rooms[0]],"title":text})).unwrap();
            self.hub.shtab().tasks.last().unwrap().id.clone()
        }

        fn ask(&self, text: &str) -> String {
            self.hub.talk_say(&serde_json::json!({"to":["claude"],"text":text})).unwrap().0
        }
    }

    #[test]
    fn shtab_direct_chat_is_separate_persistent_and_cannot_be_forwarded() {
        use serde_json::json;
        let mut d = Desk::queued();
        let send = |d: &Desk, to: &str, text: &str| d.hub.talk_say(&json!({"op":"direct","to":[to],"text":text})).unwrap().0;
        for invalid in [json!([]), json!(["claude","codex"]), json!(["claude",null]), json!(["unknown"])] {
            assert!(d.hub.talk_say(&json!({"op":"direct","to":invalid,"text":"Ошибка адресата"})).is_err());
        }
        let group = d.ask("Вопрос в общей ленте");
        d.start_local("Вопрос в общей ленте");
        d.finish_local(Ok("Общий ответ"));
        let one = send(&d, "claude", "Личный вопрос с @codex");
        let direct_room = |d: &Desk, agent: AgentId| {
            let rooms: Vec<_> = d.hub.list_rooms().into_iter().filter(|v| v.room.shtab_direct == Some(agent)).collect();
            assert_eq!(rooms.len(), 1);
            rooms[0].room.id.clone()
        };
        let private = direct_room(&d, AgentId::Claude);
        assert_ne!(private, d.rooms[0]);
        assert!(d.hub.set_target(&private, Target::Codex).is_err());
        assert!(d.hub.send_to(&private, "Передать", AgentId::Codex).is_err());
        assert!(d.hub.talk_move(&json!({"id": one, "from":"claude", "to":"codex"})).is_err());
        d.rooms[0] = private.clone();
        d.start_local("Личный вопрос с @codex");
        let two = send(&d, "claude", "Второй личный вопрос");
        d.finish_local(Ok("Первый личный ответ"));
        d.start_local("Второй личный вопрос");
        d.finish_local(Err("Личная ошибка"));
        let s = d.hub.shtab();
        assert!(!s.agents.iter().any(|a| a.id == private));
        assert!(!s.events.iter().any(|e| e.agent_id == private));
        let suggested = d.hub.recent_user_prompts(10);
        assert_eq!(suggested.len(), 1);
        assert_eq!(suggested[0].text, "Вопрос в общей ленте");
        assert_eq!(s.shared.talk.len(), 2);
        assert_eq!(s.shared.talk[1]["re"], group);
        let rows = &s.shared.direct["claude"];
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2]["re"], one);
        assert_eq!(rows[2]["text"], "Первый личный ответ");
        assert_eq!(rows[1]["id"], two);
        assert_eq!(rows[1]["to"][0]["error"], "Личная ошибка");
        d.reopen();
        assert_eq!(d.hub.shtab().shared, s.shared);
        d.hub.preferences.lock().unwrap().max_concurrent_agents = Some(1);
        d.hub.turns.lock().unwrap().running = 1;
        send(&d, "claude", "Продолжение");
        send(&d, "codex", "Другая переписка");
        assert_eq!(direct_room(&d, AgentId::Claude), private);
        let other = direct_room(&d, AgentId::Codex);
        assert_ne!(private, other);
        assert_eq!(d.hub.messages(&other).unwrap().len(), 1);
        assert_eq!(d.hub.shtab().shared.direct["codex"][0]["text"], "Другая переписка");
        assert_eq!(d.hub.shtab().shared.direct["claude"].len(), 4);
    }

    #[test]
    fn shtab_group_everyone_has_a_distinct_turn_and_reply() {
        use serde_json::json;
        let d = Desk::queued();
        let (id, _) = d.hub.talk_say(&json!({"op":"say","to":["claude","codex"],"text":"Для всех"})).unwrap();
        d.start_local("Для всех");
        {
            let mut rooms = d.hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&d.rooms[0]).unwrap();
            let (cursor, mut fresh) = codex_prompt::fresh_messages(st, AgentId::Codex);
            let (request, more) = d.hub.desk_segment(st, AgentId::Codex, &mut fresh);
            assert!(!more);
            assert_eq!(fresh.len(), 1);
            assert_eq!(fresh[0].text, "Для всех");
            let run = d.hub.begin_run(st, AgentId::Codex, cursor, None);
            d.hub.bind_desk_run(&d.rooms[0], AgentId::Codex, request.unwrap(), &run);
            d.hub.push(st, Author::Codex, MessageKind::Chat, "Ответ Codex".into());
            d.hub.end_run(st, AgentId::Codex, RunStatus::Ok, None, None);
        }
        d.finish_local(Ok("Ответ Claude"));
        let rows = d.hub.shtab().shared.talk;
        assert_eq!(rows.len(), 3);
        assert!(rows[0]["to"].as_array().unwrap().iter().all(|target| target["state"] == "done"));
        assert_eq!(rows[1]["re"], id);
        assert_eq!(rows[2]["re"], id);
        assert_ne!(rows[1]["run"], rows[2]["run"]);
        assert_eq!(rows[1]["text"], "Ответ Codex");
        assert_eq!(rows[2]["text"], "Ответ Claude");
    }

    #[test]
    fn shtab_overlapping_tasks_and_group_chat_keep_their_own_replies_and_errors() {
        let d = Desk::queued();
        let a = d.assign("АЛЬФА");
        d.start_local("АЛЬФА");
        let b = d.assign("БЕТА");
        let one = d.ask("первый");
        let two = d.ask("второй");
        let c = d.assign("ГАММА");
        let three = d.ask("третий");
        d.finish_local(Ok("Итог АЛЬФА"));
        for (request, answer) in [
            ("БЕТА", Ok("Итог БЕТА")), ("первый", Ok("один")), ("второй", Ok("два")),
            ("ГАММА", Err("Сбой ГАММА")), ("третий", Err("Сбой номер три")),
        ] {
            d.start_local(request);
            d.finish_local(answer);
        }
        let state = d.hub.shtab();
        let s = &state.shared;
        assert_eq!(s.results[&a][0]["text"], "Итог АЛЬФА");
        assert_eq!(s.results[&b][0]["text"], "Итог БЕТА");
        assert_ne!(s.results[&a][0]["run"], s.results[&b][0]["run"]);
        assert_eq!(s.results[&c][0]["text"], "Сбой ГАММА");
        assert!(state.events.iter().any(|e| e.task_id.as_deref() == Some(&a) && e.kind == Some(FeedEventKind::Finished) && e.text == "Итог АЛЬФА"));
        assert!(state.events.iter().any(|e| e.task_id.as_deref() == Some(&c) && e.kind == Some(FeedEventKind::Error)));
        assert_eq!(state.tasks[2].status, TaskStatus::Review);
        assert!(s.chat_seq.is_empty());
        assert_eq!(s.talk.iter().find(|r| r["re"] == one).unwrap()["text"], "один");
        assert_eq!(s.talk.iter().find(|r| r["re"] == two).unwrap()["text"], "два");
        assert_eq!(s.talk.iter().find(|r| r["id"] == three).unwrap()["to"][0]["error"], "Сбой номер три");
        assert_eq!(d.hub.shtab().shared, *s);
    }

    #[test]
    fn shtab_old_requests_without_run_bindings_do_not_take_arbitrary_replies() {
        let mut d = Desk::queued();
        let task = d.assign("Старое поручение");
        d.ask("Старый вопрос");
        d.hub.change_desk(|s| {
            s.local_turns.clear();
            s.shared.talk[0]["to"].as_array_mut().unwrap().push(serde_json::json!({"id":"dot","state":"wait"}));
            Ok(())
        }).unwrap();
        d.say(0, Author::Claude, MessageKind::Chat, "Чужой результат");
        d.reopen();
        let s = d.hub.shtab();
        assert_eq!(s.tasks[0].status, TaskStatus::Review);
        assert!(s.shared.chat_seq.is_empty());
        assert_eq!(s.shared.results[&task][0]["error"], true);
        assert_ne!(s.shared.results[&task][0]["text"], "Чужой результат");
        assert_eq!(s.shared.talk[0]["to"][0]["state"], "error");
        assert_eq!(s.shared.talk[0]["to"][1]["state"], "wait");
        d.reopen();
        assert_eq!(d.hub.shtab().shared, s.shared);
    }

    #[test]
    fn shtab_mixed_recipients_do_not_consume_each_others_requests() {
        let d = Desk::queued();
        d.ask("Только для Claude");
        d.hub.talk_say(&serde_json::json!({"to":["codex"],"text":"Только для Codex"})).unwrap();
        d.hub.send(&d.rooms[0], "Ещё одно сообщение", Default::default()).unwrap();
        let rooms = d.hub.rooms.lock().unwrap();
        let st = &rooms[&d.rooms[0]];
        for (agent, text, more) in [(AgentId::Claude, "Только для Claude", true), (AgentId::Codex, "Только для Codex", false)] {
            let (_, mut fresh) = codex_prompt::fresh_messages(st, agent);
            let (request, queued) = d.hub.desk_segment(st, agent, &mut fresh);
            assert_eq!(queued, more);
            assert_eq!(fresh.len(), 1);
            assert_eq!(fresh[0].text, text);
            assert_eq!(request, Some(fresh[0].seq));
        }
    }

    #[tokio::test]
    async fn shtab_failed_launch_leaves_the_next_turn_separate() {
        let d = Desk::queued();
        let task = d.assign("Задача");
        let question = d.ask("Отдельный вопрос");
        let seq = d.hub.messages(&d.rooms[0]).unwrap().last().unwrap().seq;
        {
            let mut rooms = d.hub.rooms.lock().unwrap();
            let mut turns = d.hub.turns.lock().unwrap();
            turns.running = 0;
            d.hub.dispatch_turns(&mut rooms, &mut turns);
        }
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            while d.hub.concurrency().running > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }).await.unwrap();
        let s = d.hub.shtab();
        assert_eq!(s.tasks[0].status, TaskStatus::Review);
        assert_eq!(s.shared.results[&task][0]["error"], true);
        let target = &s.shared.talk.iter().find(|r| r["id"] == question).unwrap()["to"][0];
        assert_eq!(target["state"], "error");
        assert_ne!(target["run"], s.shared.results[&task][0]["run"]);
        assert_eq!(d.hub.room(&d.rooms[0]).unwrap().room.cursors[&AgentId::Claude], seq);
    }

    #[test]
    fn shtab_question_stays_open_across_another_task_and_is_answered_exactly_once() {
        use serde_json::json;
        let mut d = Desk::queued();
        let a = d.assign("Цвет");
        d.start_local("Цвет");
        let b = d.assign("Размер");
        d.finish_local(Ok("Уточните.\n```mecode-question\n{\"question\":\"Какой цвет?\",\"options\":[\"Синий\",\"Белый\"]}\n```"));
        d.start_local("Размер");
        d.finish_local(Ok("20 см"));
        d.reopen();
        d.hub.preferences.lock().unwrap().max_concurrent_agents = Some(1);
        d.hub.turns.lock().unwrap().running = 1;
        let state = d.hub.shtab();
        let question = &state.shared.chat_questions[&a];
        assert_eq!(state.tasks[0].status, TaskStatus::Waiting);
        assert!(state.shared.chat_seq.contains_key(&a) && !state.shared.results.contains_key(&a));
        assert_eq!(state.shared.results[&b][0]["text"], "20 см");
        assert_eq!(question["text"], "Какой цвет?");
        assert_eq!(question["options"], json!(["Синий", "Белый"]));
        assert!(state.events.iter().any(|e| e.task_id.as_deref() == Some(&a) && e.kind == Some(FeedEventKind::Question) && e.text == "Какой цвет?"));
        let reply = json!({"id": a, "seq": question["seq"], "text":"Синий"});
        d.hub.answer_desk_chat(&reply).unwrap();
        assert!(d.hub.answer_desk_chat(&reply).is_err());
        assert_eq!(d.hub.shtab().tasks[0].status, TaskStatus::Working);
        d.start_local("Синий");
        d.finish_local(Ok("И ещё вопрос?"));
        assert!(d.hub.answer_desk_chat(&reply).is_err());
        d.hub.send(&d.rooms[0], "Да", Default::default()).unwrap();
        d.start_local("Да");
        d.finish_local(Ok("Принято"));
        let state = d.hub.shtab();
        assert!(state.shared.chat_questions.is_empty() && state.shared.chat_seq.is_empty());
        assert_eq!(state.tasks[0].status, TaskStatus::Done);
        assert_eq!(state.shared.results[&a].len(), 1);
        assert_eq!(state.shared.results[&a][0]["text"], "Принято");
    }

    #[test]
    fn group_chat_takes_each_answer_from_the_assigned_agent_only() {
        use serde_json::json;
        let d = Desk::queued();
        let one = d.ask("раз");
        d.start_local("раз");
        let two = d.ask("два");
        d.say(0, Author::Claude, MessageKind::Chat, "черновик");
        d.finish_local(Ok("ответ раз"));
        d.start_local("два");
        d.say(0, Author::Codex, MessageKind::Chat, "меня не спрашивали");
        let talk = || d.hub.shtab().shared.talk;
        let rows = talk();
        assert_eq!(rows[0]["to"][0]["state"], "done");
        assert_eq!(rows[1]["to"][0]["state"], "wait", "чужой ответ и ответ на прошлый вопрос не подходят");
        assert_eq!(rows.iter().filter(|r| r["author"] != "user").map(|r| (r["text"].as_str().unwrap(), r["re"].as_str().unwrap())).collect::<Vec<_>>(), [("ответ раз", one.as_str())]);
        // Dot без подписки вместо молчащего назначить нельзя, и вопрос остаётся у прежнего.
        assert!(d.hub.talk_move(&json!({"id": two, "from": "claude", "to": "dot"})).is_err());
        assert!(d.hub.talk_say(&json!({"text": "привет", "to": ["dot"]})).is_err());
        assert_eq!(talk()[1]["to"][0]["state"], "wait");
        d.finish_local(Err("нет связи"));
        let rows = talk();
        assert_eq!((rows[1]["to"][0]["state"].as_str(), rows[1]["to"][0]["error"].as_str()), (Some("error"), Some("нет связи")));
        assert_eq!(talk().len(), rows.len(), "ответ не переносится дважды");
    }

    #[test]
    fn chat_statuses_come_from_rooms_queue_questions_and_errors() {
        let desk = Desk::new();
        let idle = desk.agent(&desk.rooms[0]);
        assert_eq!(idle.status, AgentStatus::Idle, "свежий чат свободен: {idle:?}");
        assert_eq!(idle.id, desk.rooms[0], "у чата id равен room_id");
        assert_eq!(idle.room_id.as_deref(), Some(desk.rooms[0].as_str()));
        assert_eq!(idle.kind, AgentKind::Chat);
        assert!(idle.line.is_none() && idle.question.is_none() && idle.error.is_none());

        // Вопрос агента с вариантами — чат ждёт ответа человека.
        desk.say(0, Author::Claude, MessageKind::Chat, "Готово.\n```mecode-question\n{\"question\":\"Лететь к луне?\",\"options\":[\"Да\",\"Нет\"]}\n```");
        let waiting = desk.agent(&desk.rooms[0]);
        assert_eq!(waiting.status, AgentStatus::Waiting, "{waiting:?}");
        assert!(waiting.question.as_deref().unwrap_or_default().contains("Лететь к луне?"), "{waiting:?}");
        assert!(!waiting.line.as_deref().unwrap_or_default().contains("mecode-question"));

        assert!(waiting.by.is_empty(), "ждущий чат никто не ведёт");

        // Идущий ход важнее вопроса: чат работает.
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            rooms.get_mut(&desk.rooms[1]).unwrap().running.insert(AgentId::Codex, CancellationToken::new());
        }
        let busy = desk.agent(&desk.rooms[1]);
        assert_eq!(busy.status, AgentStatus::Working);
        assert_eq!(busy.by, [Runner { id: "codex".into(), name: "Codex".into() }], "видно, кто ведёт чат");
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            rooms.get_mut(&desk.rooms[1]).unwrap().running.clear();
        }

        // Ошибка запуска — тоже ожидание человека, а секреты и команды в строку не попадают.
        desk.say(2, Author::Claude, MessageKind::Error, "Не удалось запустить `claude`: пароль password=hunter2 и sk-123456");
        let failed = desk.agent(&desk.rooms[2]);
        assert_eq!(failed.status, AgentStatus::Waiting, "{failed:?}");
        let shown = failed.error.clone().unwrap_or_default();
        assert!(!shown.contains("hunter2") && !shown.contains("sk-123456") && !shown.contains("`claude`"), "{shown}");

        // Старый вопрос всё равно ждёт человека.
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            rooms.get_mut(&desk.rooms[0]).unwrap().room.created = Utc::now() - Duration::hours(STALE_AFTER_HOURS + 1);
        }
        assert_eq!(desk.agent(&desk.rooms[0]).status, AgentStatus::Waiting, "вопрос ждёт ответа даже в старом чате");
    }

    #[test]
    fn shtab_projects_use_the_workspace_even_when_folder_names_match() {
        let desk = Desk::new();
        let left = desk.dir.join("left").join("shared");
        let right = desk.dir.join("right").join("shared");
        for dir in [&left, &right] { std::fs::create_dir_all(dir).unwrap(); }
        let one = desk.hub.create_room("One", &left.to_string_lossy()).unwrap().id;
        let two = desk.hub.create_room("Two", &right.to_string_lossy()).unwrap().id;
        let three = desk.hub.create_room("Three", &left.to_string_lossy()).unwrap().id;
        let snapshot = desk.hub.shtab();
        let agent = |id: &str| snapshot.agents.iter().find(|agent| agent.id == id).unwrap();
        assert_eq!(agent(&one).project, agent(&two).project);
        assert_ne!(agent(&one).project_id, agent(&two).project_id);
        assert_eq!(agent(&one).project_id, agent(&three).project_id);
    }

    #[test]
    fn stale_chat_is_gray_and_service_duplicates_are_excluded() {
        let desk = Desk::new();
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&desk.rooms[1]).unwrap();
            st.room.created = Utc::now() - Duration::hours(STALE_AFTER_HOURS + 1);
        }
        assert_eq!(desk.agent(&desk.rooms[1]).status, AgentStatus::Stale);

        // Служебные чаты сценария и участника команды не показываются.
        let workflow = desk.hub.create_room("Сценарий", &desk.dir.to_string_lossy()).unwrap();
        let member = desk.hub.create_room("Участник", &desk.dir.to_string_lossy()).unwrap();
        {
            let mut rooms = desk.hub.rooms.lock().unwrap();
            rooms.get_mut(&workflow.id).unwrap().room.workflow = true;
            rooms.get_mut(&member.id).unwrap().room.team_task = true;
        }
        let snapshot = desk.hub.shtab();
        assert!(!snapshot.agents.iter().any(|a| a.id == workflow.id || a.id == member.id), "дублей нет: {:?}", snapshot.agents.iter().map(|a| &a.id).collect::<Vec<_>>());
    }

    #[test]
    fn dot_and_duet_are_disconnected_with_real_open_time_and_no_invented_reports() {
        let desk = Desk::new();
        let snapshot = desk.hub.shtab();
        for (id, kind, name) in [("dot", AgentKind::Dot, "Dot"), ("duet", AgentKind::Duet, "Duet")] {
            let agent = snapshot.agents.iter().find(|a| a.id == id).unwrap();
            assert_eq!((agent.kind, agent.name.as_str(), agent.status), (kind, name, AgentStatus::Disconnected));
            assert!(agent.room_id.is_none() && agent.last_opened_at.is_none() && agent.line.is_none() && agent.question.is_none() && agent.error.is_none());
            assert!(agent.updated_at.is_none() && agent.run_id.is_none());
        }
        assert!(snapshot.events.iter().all(|event| event.agent_id != "dot" && event.agent_id != "duet"), "у Dot и Duet нет выдуманных событий");

        let before = Utc::now();
        let saved = desk.hub.save_shtab(Draft { revision: desk.hub.shtab_revision(), tasks: None, opened: Some("dot".into()) }).unwrap();
        let dot = saved.agents.iter().find(|a| a.id == "dot").unwrap();
        let opened = dot.last_opened_at.expect("время открытия сайта записано");
        assert!(opened >= before && opened <= Utc::now(), "время фиксирует сервер: {opened}");
        assert_eq!(dot.status, AgentStatus::Disconnected, "открытие сайта не делает Dot подключённым");
        assert_eq!(dot.updated_at, dot.last_opened_at);
        let duet = saved.agents.iter().find(|a| a.id == "duet").unwrap();
        assert!(duet.last_opened_at.is_none());
        let bad = desk.hub.save_shtab(Draft { revision: saved.revision, tasks: None, opened: Some("claude".into()) });
        assert!(matches!(bad, Err(SaveError::Invalid(_))), "открыть можно только dot или duet");
        assert_eq!(desk.hub.shtab_revision(), saved.revision, "ошибка не меняет версию");
    }

    #[test]
    fn live_chat_changes_raise_revision_and_emit_shtab_changed() {
        let desk = Desk::new();
        let before = desk.hub.shtab_revision();
        let mut rx = desk.hub.subscribe();
        desk.say(0, Author::Claude, MessageKind::Chat, "Начал с колец");
        let mut changed = None;
        while let Ok(event) = rx.try_recv() {
            if let Event::ShtabChanged { revision } = event {
                changed = Some(revision);
            }
        }
        let after = desk.hub.shtab_revision();
        assert!(after > before, "живое изменение поднимает версию: {before} -> {after}");
        assert_eq!(changed, Some(after), "событие shtab_changed несёт новый номер");
        let json = serde_json::to_value(Event::ShtabChanged { revision: after }).unwrap();
        assert_eq!(json, serde_json::json!({"type":"shtab_changed","revision": after}));

        // Служебные сообщения (действия инструментов) строку работы и версию не меняют.
        let quiet = desk.hub.shtab_revision();
        desk.say(0, Author::Claude, MessageKind::Activity, "Bash rm -rf /tmp/x");
        assert_eq!(desk.hub.shtab_revision(), quiet, "команды не поднимают версию «Штаба»");
        let agent = desk.agent(&desk.rooms[0]);
        assert!(!agent.line.as_deref().unwrap_or_default().contains("rm -rf"), "команда не попала в строку: {agent:?}");
    }

    #[test]
    fn stale_revision_is_rejected_and_saved_state_survives_restart() {
        let mut desk = Desk::new();
        let revision = desk.hub.shtab_revision();
        let tasks = vec![TaskInput { id: "t1".into(), title: "Собрать кольца".into(), status: TaskStatus::Working, agent_id: Some(desk.rooms[0].clone()), updated_at: None }];
        let saved = desk.hub.save_shtab(Draft { revision, tasks: Some(tasks.clone()), opened: None }).unwrap();
        assert_eq!(saved.revision, revision + 1);
        assert_eq!(saved.version, 1);
        assert_eq!(saved.tasks[0].title, "Собрать кольца");
        assert_eq!(saved.tasks[0].status, TaskStatus::Working);
        assert!(saved.tasks[0].updated_at <= Utc::now());

        // Правка по прежней версии отклоняется и ничего не перезаписывает.
        let stale = desk.hub.save_shtab(Draft { revision, tasks: Some(vec![TaskInput { id: "t1".into(), title: "Затёрто".into(), status: TaskStatus::Done, agent_id: None, updated_at: None }]), opened: None });
        assert!(matches!(stale, Err(SaveError::Stale)));
        let unchanged = desk.hub.shtab();
        assert_eq!(unchanged.tasks[0].title, "Собрать кольца");
        assert_eq!(unchanged.revision, saved.revision);

        let opened = desk.hub.save_shtab(Draft { revision: saved.revision, tasks: None, opened: Some("duet".into()) }).unwrap();
        assert!(opened.agents.iter().any(|a| a.id == "duet" && a.last_opened_at.is_some()));
        let final_revision = opened.revision;

        desk.reopen();
        let restored = desk.hub.shtab();
        assert!(restored.revision >= final_revision, "версия переживает перезапуск и не становится меньше: {} < {final_revision}", restored.revision);
        assert_eq!(restored.tasks, opened.tasks);
        assert_eq!(
            restored.agents.iter().find(|a| a.id == "duet").unwrap().last_opened_at,
            opened.agents.iter().find(|a| a.id == "duet").unwrap().last_opened_at
        );
        // После перезапуска старая версия по-прежнему устарела.
        assert!(matches!(desk.hub.save_shtab(Draft { revision, tasks: None, opened: Some("dot".into()) }), Err(SaveError::Stale)));
    }

    #[test]
    fn two_windows_saving_at_once_do_not_overwrite_each_other() {
        let desk = Desk::new();
        let revision = desk.hub.shtab_revision();
        let hub = desk.hub.clone();
        let (one, two) = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                hub.save_shtab(Draft { revision, tasks: None, opened: Some("dot".into()) })
            });
            let second = scope.spawn(|| {
                hub.save_shtab(Draft { revision, tasks: None, opened: Some("duet".into()) })
            });
            (first.join().unwrap(), second.join().unwrap())
        });
        let outcomes = [one, two];
        assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1, "прошла ровно одна правка");
        assert_eq!(outcomes.iter().filter(|result| matches!(result, Err(SaveError::Stale))).count(), 1, "вторая получила конфликт");
        let snapshot = desk.hub.shtab();
        assert_eq!(snapshot.revision, revision + 1);
        let dot = snapshot.agents.iter().find(|a| a.id == "dot").unwrap().last_opened_at.is_some();
        let duet = snapshot.agents.iter().find(|a| a.id == "duet").unwrap().last_opened_at.is_some();
        assert!(dot ^ duet, "сохранилась только одна правка: dot={dot}, duet={duet}");
    }

    #[test]
    fn failed_shtab_reservation_is_retried_on_next_event() {
        let dir = std::env::temp_dir().join(format!("mecode-shtab-retry-{}", uuid::Uuid::new_v4()));
        let hub = Desk::open(&dir);
        let event = Event::AgentStatus { room_id: "r".into(), agent: AgentId::Claude, busy: true };
        let path = crate::shtab::file(&dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::create_dir_all(&tmp).unwrap();
        assert_eq!(hub.note_shtab_event(&event), Some(1));
        assert!(!path.exists());
        std::fs::remove_dir(&tmp).unwrap();
        let last = hub.note_shtab_event(&event).unwrap();
        assert_eq!(last, 2);
        drop(hub);
        let reopened = Desk::open(&dir);
        assert!(reopened.shtab_revision() >= last);
        drop(reopened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hundred_live_events_write_file_at_most_once() {
        let dir = std::env::temp_dir().join(format!("mecode-shtab-reserve-{}", uuid::Uuid::new_v4()));
        let hub = Desk::open(&dir);
        let event = Event::AgentStatus { room_id: "r".into(), agent: AgentId::Claude, busy: true };
        let mut last = 0;
        for _ in 0..100 {
            last = hub.note_shtab_event(&event).expect("живое событие");
        }
        assert_eq!(last, 100, "каждое событие поднимает номер в памяти");
        let path = crate::shtab::file(&dir);
        let raw = std::fs::read_to_string(&path).expect("файл записан при первом reserves");
        let saved: crate::shtab::Shtab = serde_json::from_str(&raw).unwrap();
        assert_eq!(saved.revision, 1, "сто событий пишут файл один раз, а не на каждое");
        assert!(saved.reserved >= 100, "запас номеров записан на диск: {}", saved.reserved);
        assert_eq!(hub.shtab_revision(), 100);

        // Задачи, сохранённые человеком, переживают перезапуск, а номер не становится меньше выданного.
        let tasks = vec![TaskInput {
            id: "t1".into(),
            title: "Собрать кольца".into(),
            status: TaskStatus::Working,
            agent_id: None,
            updated_at: None,
        }];
        let saved = hub.save_shtab(Draft { revision: hub.shtab_revision(), tasks: Some(tasks), opened: None }).unwrap();
        let final_revision = saved.revision;
        let final_tasks = saved.tasks.clone();
        drop(hub);
        let reopened = Desk::open(&dir);
        assert!(reopened.shtab_revision() >= final_revision, "после перезапуска номер не меньше последнего выданного");
        let restored = reopened.shtab();
        assert_eq!(restored.tasks, final_tasks, "задачи целы");
        let next = reopened.note_shtab_event(&event).expect("живое событие после перезапуска");
        assert!(next > final_revision, "новое событие продолжает выдачу номеров");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_events_restart_without_losing_revision_or_tasks() {
        let mut desk = Desk::new();
        let revision = desk.hub.shtab_revision();
        let tasks = vec![TaskInput { id: "t1".into(), title: "Кольца".into(), status: TaskStatus::Working, agent_id: None, updated_at: None }];
        let saved = desk.hub.save_shtab(Draft { revision, tasks: Some(tasks), opened: None }).unwrap();
        for step in 0..50 {
            desk.say(step % 3, Author::Claude, MessageKind::Chat, &format!("шаг {step}"));
        }
        let last = desk.hub.shtab_revision();
        let expected = desk.hub.shtab().tasks;
        assert!(last > saved.revision);
        desk.reopen();
        assert!(desk.hub.shtab_revision() >= last, "после перезапуска номер не меньше последнего выданного");
        assert_eq!(desk.hub.shtab().tasks, expected, "задачи целы");
    }
}
