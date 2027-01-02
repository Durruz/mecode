//! Reuse an initialized Codex app-server for subsequent turns in the same session.

use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, bail, ensure};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc::{Sender, UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_util::sync::CancellationToken;

use super::door::{Inbox, Note};
use super::running::Running;
use super::{AgentEvent, Task, TurnSpec, codex};
use crate::plan::{PlanChange, PlanStep, StepState};
use crate::config::AgentConfig;
use crate::hub::CodexQuestions;
use crate::model::{AgentSettings, Permission};
use crate::process::ProcessTree;

const IDLE_CAPACITY: usize = 4;
/// Сжатие длинного разговора идёт одним запросом и до конца ничего не сообщает.
const COMPACT_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_IDLE_AGE: Duration = Duration::from_secs(300);
const SETUP_TIMEOUT: Duration = Duration::from_secs(4);
const SESSION_TIMEOUT: Duration = Duration::from_secs(40);
const ACK_TIMEOUT: Duration = Duration::from_secs(10);
/// Настройки Codex лежат в файле рядом. Без ответа обходимся своими правилами.
const CONFIG_TIMEOUT: Duration = Duration::from_secs(2);
/// Молчание app-server после запуска хода: ход считается оборванным.
const TURN_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct Pool {
    idle: Mutex<Vec<IdleServer>>,
}

struct IdleServer {
    server: Server,
    session: String,
    launch: Launch,
    since: Instant,
}

#[derive(PartialEq, Eq)]
struct Launch {
    bin: String,
    account_home: Option<PathBuf>,
    workspace: PathBuf,
    settings: AgentSettings,
    mcp: Value,
    developer: String,
    memories: bool,
    /// Запрет субагентов; `true` внутри — CLI знает `agents.enabled`.
    no_subagents: Option<bool>,
    priority: bool,
    windows_sandbox: Option<&'static str>,
    plan_tool: bool,
}

impl Launch {
    fn for_turn(cfg: &AgentConfig, spec: &TurnSpec) -> Option<Self> {
        if !cfg.extra_args.is_empty()
            || !spec.env.is_empty()
            || spec.images.iter().any(|path| path.to_str().is_none())
        {
            return None;
        }
        Some(Self {
            bin: cfg.bin.clone(),
            account_home: cfg.account_home.clone(),
            workspace: spec.workspace.clone(),
            settings: spec.settings.clone(),
            mcp: Value::Object(super::cli_servers(spec).into_iter().map(|(name, s)| {
                let mut server = json!({"command": s.command, "args": s.args, "env": s.env});
                if s.name == crate::computer::SERVER {
                    // Разрешения выдаёт Mecode, а вызов ждёт, пока человек ответит.
                    server["default_tools_approval_mode"] = json!("approve");
                    server["tool_timeout_sec"] = json!(600);
                }
                if crate::code_mode::mcp_address(s).is_some() {
                    server["default_tools_approval_mode"] = json!("approve");
                }
                (name, server)
            }).collect()),
            developer: spec.system.clone(),
            memories: spec.options.codex_memories,
            no_subagents: spec.options.codex_disable_subagents.then(|| codex::knows(cfg, codex::NO_AGENTS)),
            priority: spec.settings.fast && !spec.options.codex_disable_fast,
            windows_sandbox: codex::windows_sandbox(spec.settings.permission, cfg.account_home.as_deref(), &spec.workspace, spec.options.codex_plain_sandbox),
            plan_tool: codex::knows(cfg, codex::PLAN_TOOL),
        })
    }

    fn access(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        // Request and response spell sandbox names differently.
        match self.settings.permission {
            Permission::Read => ("read-only", "readOnly", "never", "user"),
            Permission::Edits => ("workspace-write", "workspaceWrite", "never", "user"),
            Permission::Auto => ("workspace-write", "workspaceWrite", "on-request", "auto_review"),
            Permission::Full => ("danger-full-access", "dangerFullAccess", "never", "user"),
        }
    }

    fn confirms_access(&self, result: &Value) -> bool {
        let (_, sandbox, policy, reviewer) = self.access();
        result["sandbox"]["type"] == sandbox
            && result["approvalPolicy"] == policy
            && (result["approvalsReviewer"] == reviewer
                || (policy == "never" && result["approvalsReviewer"].is_null()))
    }

    fn thread_params(&self, session: Option<&str>) -> anyhow::Result<Value> {
        let cwd = self.workspace.to_str().context("путь проекта не в UTF-8")?;
        let (sandbox, _, policy, reviewer) = self.access();
        let mut config = json!({ "features.memories": self.memories });
        if self.mcp.as_object().is_some_and(|m| !m.is_empty()) {
            config["mcp_servers"] = self.mcp.clone();
        }
        if let Some(sandbox) = self.windows_sandbox {
            config["windows.sandbox"] = json!(sandbox);
        }
        if self.plan_tool {
            config[codex::PLAN_TOOL.0] = json!(codex::PLAN_TOOL.1);
        }
        if let Some(known) = self.no_subagents {
            config["features.multi_agent"] = json!(false);
            config["features.multi_agent_v2"] = json!(false);
            if known { config[codex::NO_AGENTS.0] = json!(codex::NO_AGENTS.1); }
        }
        if !self.settings.effort.is_empty() {
            config["model_reasoning_effort"] = json!(self.settings.effort);
        }
        let tier = if self.priority { "priority" } else { "default" };
        config["service_tier"] = json!(tier);
        let mut params =
            json!({ "cwd": cwd, "sandbox": sandbox, "approvalPolicy": policy,
                "approvalsReviewer": reviewer, "config": config, "serviceTier":tier });
        if !self.developer.is_empty() {
            params["developerInstructions"] = json!(self.developer);
        }
        if !self.settings.model.is_empty() {
            params["model"] = json!(self.settings.model);
        }
        if let Some(session) = session {
            params["threadId"] = json!(session);
            params["excludeTurns"] = json!(true);
        }
        Ok(params)
    }
}

impl Pool {
    pub(crate) fn release_idle(&self) {
        self.idle.lock().unwrap().clear();
    }

    /// Release only the idle processes that still hold this profile's files.
    pub(crate) fn forget_home(&self, home: Option<&std::path::Path>) {
        self.idle.lock().unwrap().retain(|entry| {
            entry.launch.account_home.as_deref() != home
        });
    }

    /// None selects one-shot exec. Only preparation, before turn/start, can fall back.
    pub(crate) async fn run(
        &self,
        cfg: &AgentConfig,
        spec: &TurnSpec,
        inbox: Option<Inbox>,
        questions: Option<CodexQuestions>,
        tx: &Sender<AgentEvent>,
        cancel: &CancellationToken,
    ) -> Option<anyhow::Result<()>> {
        let existing = {
            let mut idle = self.idle.lock().unwrap();
            idle.retain(|entry| entry.since.elapsed() < MAX_IDLE_AGE);
            // Invalidate a cached session even if this turn uses exec.
            idle.iter()
                .position(|entry| Some(&entry.session) == spec.session.as_ref())
                .map(|index| idle.remove(index))
        };
        codex::learn_options(cfg).await;
        let launch = Launch::for_turn(cfg, spec)?;
        let aside = matches!(spec.task, Task::Aside | Task::Probe);
        // У обычного хода есть запасной путь через exec, у сжатия и копии сессии его нет.
        let setup = if spec.task == Task::Reply { SETUP_TIMEOUT } else { SESSION_TIMEOUT };
        let prepare = async {
            if aside {
                return Server::open(&launch, spec.session.as_deref(), true).await;
            }
            if let Some(mut entry) = existing.filter(|entry| entry.launch == launch)
                && matches!(entry.server.child.try_wait(), Ok(None))
            {
                return Ok((entry.server, entry.session));
            }
            Server::open(&launch, spec.session.as_deref(), false).await
        };
        let prepared = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Some(Ok(())),
            result = tokio::time::timeout(setup, prepare) => result,
        };
        let (mut server, session) = match prepared {
            Ok(Ok(ready)) => ready,
            // Запасной путь беднее: без живой печати и /btw. Причина должна остаться в журнале.
            Ok(Err(error)) => {
                tracing::warn!("Codex app-server недоступен, ход идёт через exec: {error:#}");
                return None;
            }
            Err(_) => {
                tracing::warn!("Codex app-server не ответил за {} с, ход идёт через exec", setup.as_secs());
                return None;
            }
        };
        server.tree.hold();
        server.protocol.pair_review = spec.pair_review;
        server.protocol.questions = questions;
        let result = if spec.task == Task::Compact {
            server.protocol.compact(&session, tx, cancel).await
        } else {
            server.protocol.run(&session, input(&turn_text(spec), &spec.images), inbox, tx, cancel).await
        };
        if aside || cancel.is_cancelled() || !server.protocol.finished {
            server.tree.kill();
        } else {
            // Codex закончил ход сам: фоновые процессы, которые он оставил, продолжают работать.
            server.tree.release();
        }
        if result.is_ok() && !aside && !cancel.is_cancelled() {
            let mut idle = self.idle.lock().unwrap();
            idle.push(IdleServer {
                server,
                session,
                launch,
                since: Instant::now(),
            });
            if idle.len() > IDLE_CAPACITY {
                idle.remove(0);
            }
        }
        Some(result)
    }
}

struct Server {
    child: Child,
    tree: ProcessTree,
    protocol: Protocol<BufReader<ChildStdout>, ChildStdin>,
}

impl Server {
    /// `aside` открывает временную копию разговора: сохранённая сессия не меняется.
    async fn open(launch: &Launch, session: Option<&str>, aside: bool) -> anyhow::Result<(Self, String)> {
        let mut cmd = Command::new(&launch.bin);
        super::apply_account(&mut cmd, crate::AgentId::Codex, launch.account_home.as_deref());
        cmd.current_dir(&launch.workspace)
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let (mut child, tree) = ProcessTree::spawn_async(&mut cmd)?;
        let reader = BufReader::new(child.stdout.take().context("нет stdout Codex")?);
        let writer = child.stdin.take().context("нет stdin Codex")?;
        let mut protocol = Protocol::new(reader, writer);
        let session = protocol.prepare(launch, session, aside).await?;
        Ok((Self { child, tree, protocol }, session))
    }
}

/// Codex записывает `developerInstructions` в разговор только при его начале: после `thread/resume`
/// новые правила до модели не доходят (проверено на 0.180.0-alpha.5.1). Поэтому изменившиеся идут текстом.
fn turn_text(spec: &TurnSpec) -> String {
    if spec.session.is_some() && spec.inline_rules && !spec.system.is_empty() {
        format!("{}\n\n---\n\n{}", spec.system, spec.prompt)
    } else {
        spec.prompt.clone()
    }
}

/// Номер вопроса Codex и ответ на него.
type Reply = (Value, Value);

struct Protocol<R, W> {
    lines: Lines<R>,
    writer: W,
    next_id: u64,
    /// Сколько интерактивных запросов отклонено: они видны в журнале хода.
    rejected: usize,
    model: Option<String>,
    effort: String,
    priority: bool,
    pair_review: bool,
    last_total: Option<u64>,
    /// Codex сам сообщил о конце хода.
    finished: bool,
    /// Кому передать вопрос Codex. Пусто — на вопросы отвечаем отказом.
    questions: Option<CodexQuestions>,
    /// Ответы человека: номер вопроса и что ответить. Пока он думает, ход идёт дальше.
    answers: (UnboundedSender<Reply>, UnboundedReceiver<Reply>),
}

impl<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin> Protocol<R, W> {
    fn new(reader: R, writer: W) -> Self {
        Self {
            lines: reader.lines(),
            writer,
            next_id: 0,
            rejected: 0,
            model: None,
            effort: String::new(),
            priority: false,
            pair_review: false,
            last_total: None,
            finished: false,
            questions: None,
            answers: unbounded_channel(),
        }
    }

    async fn write(&mut self, message: Value) -> anyhow::Result<()> {
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(b'\n');
        self.writer
            .write_all(&bytes)
            .await
            .context("не удалось отправить запрос Codex app-server")?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn request(&mut self, method: &str, params: Value) -> anyhow::Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}))
            .await?;
        Ok(id)
    }

    async fn read(&mut self) -> anyhow::Result<Value> {
        loop {
            let line = tokio::select! {
                line = self.lines.next_line() => line?.ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Codex app-server закрыл соединение",
                    )
                })?,
                Some((id, result)) = self.answers.1.recv() => {
                    self.write(json!({"jsonrpc":"2.0", "id":id, "result":result})).await?;
                    continue;
                }
            };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let (Some(id), Some(method)) = (message.get("id"), message.get("method")) {
                if method == "mcpServer/elicitation/request" && let Some(questions) = self.questions.clone() {
                    let (id, params, answers) = (id.clone(), message["params"].clone(), self.answers.0.clone());
                    tokio::spawn(async move {
                        let result = questions.answer(&params).await;
                        let _ = answers.send((id, result));
                    });
                    continue;
                }
                // This headless client cannot grant extra permissions or supply tool input.
                self.write(json!({"jsonrpc":"2.0", "id":id, "error":{
                    "code":-32601, "message":"Interactive requests are unavailable"
                }}))
                .await?;
                self.rejected += 1;
                continue;
            }
            return Ok(message);
        }
    }

    /// Чтение с ограничением молчания: зависший app-server не держит ход вечно.
    async fn read_within(&mut self, limit: Duration) -> anyhow::Result<Value> {
        match tokio::time::timeout(limit, self.read()).await {
            Ok(result) => result,
            Err(_) => bail!(
                "Codex не подаёт признаков жизни {} с — ход остановлен",
                limit.as_secs().max(1)
            ),
        }
    }

    fn take_rejected(&mut self) -> usize {
        std::mem::take(&mut self.rejected)
    }

    async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.request(method, params).await?;
        loop {
            if let Some(result) = response(self.read().await?, id)? {
                return Ok(result);
            }
        }
    }

    async fn prepare(&mut self, launch: &Launch, session: Option<&str>, aside: bool) -> anyhow::Result<String> {
        self.call(
            "initialize",
            json!({
                "clientInfo":{"name":"mecode", "version":env!("CARGO_PKG_VERSION")}
            }),
        )
        .await?;
        self.write(json!({"jsonrpc":"2.0", "method":"initialized"}))
            .await?;
        // Request the reviewer explicitly and check the effective policy on
        // the thread itself. This avoids an extra config/read round trip.
        let method = match session {
            Some(_) if aside => "thread/fork",
            Some(_) => "thread/resume",
            None => "thread/start",
        };
        let mut params = launch.thread_params(session)?;
        // Наши правила заменили бы `developer_instructions` из настроек Codex, поэтому идут после них.
        if let Some(ours) = params["developerInstructions"].as_str().map(str::to_owned)
            && let Ok(Ok(config)) = tokio::time::timeout(CONFIG_TIMEOUT,
                self.call("config/read", json!({"cwd":params["cwd"], "includeLayers":false}))).await
            && let Some(own) = config["config"]["developer_instructions"].as_str().map(str::trim).filter(|s| !s.is_empty())
        {
            params["developerInstructions"] = json!(format!("{own}\n\n{ours}"));
        }
        if aside {
            params["ephemeral"] = json!(true);
        }
        let result = self.call(method, params).await?;
        self.effort = launch.settings.effort.clone();
        self.priority = launch.priority;
        ensure!(launch.confirms_access(&result), "Codex не подтвердил режим доступа");
        let id = result["thread"]["id"]
            .as_str()
            .context("Codex не вернул ID сессии")?;
        ensure!(
            aside || session.is_none_or(|session| session == id),
            "Codex вернул другую сессию"
        );
        self.model = result["model"].as_str().map(str::to_owned);
        Ok(id.to_owned())
    }

    async fn run(
        &mut self,
        session: &str,
        input: Value,
        inbox: Option<Inbox>,
        tx: &Sender<AgentEvent>,
        cancel: &CancellationToken,
    ) -> anyhow::Result<()> {
        let mut turn = None;
        self.finished = false;
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            result = self.run_active(session, input, inbox, tx, &mut turn) => Some(result),
        };
        if let Some(result) = result {
            return result;
        }
        if let Some(turn) = turn {
            let _ =
                tokio::time::timeout(Duration::from_secs(1), self.interrupt(session, &turn)).await;
        }
        Ok(())
    }

    /// Сжатие силами самого Codex. Оно идёт отдельным ходом, но без запроса пользователя.
    async fn compact(
        &mut self,
        session: &str,
        tx: &Sender<AgentEvent>,
        cancel: &CancellationToken,
    ) -> anyhow::Result<()> {
        self.finished = false;
        let work = async {
            self.call("thread/compact/start", json!({"threadId":session})).await?;
            let mut after = None;
            loop {
                let v = self.read_within(COMPACT_TIMEOUT).await?;
                let p = &v["params"];
                if p["threadId"] != session {
                    continue;
                }
                match v["method"].as_str() {
                    Some("thread/tokenUsage/updated") => after = p["tokenUsage"]["last"]["totalTokens"].as_u64(),
                    Some("item/completed") if p["item"]["type"] == "contextCompaction" => {
                        let _ = tx.send(AgentEvent::ContextCompacted { before: None, after }).await;
                    }
                    Some("turn/completed") => {
                        self.finished = true;
                        let turn = &p["turn"];
                        ensure!(turn["status"] == "completed", "{}",
                            turn["error"]["message"].as_str().unwrap_or("Codex не сжал контекст"));
                        return Ok(());
                    }
                    _ => {}
                }
            }
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Ok(()),
            result = work => result,
        }
    }

    async fn interrupt(&mut self, session: &str, turn: &str) -> anyhow::Result<()> {
        self.request("turn/interrupt", json!({"threadId":session, "turnId":turn}))
            .await?;
        loop {
            let v = self.read().await?;
            if v["method"] == "turn/completed"
                && v["params"]["threadId"] == session
                && v["params"]["turn"]["id"] == turn
            {
                return Ok(());
            }
        }
    }

    async fn run_active(
        &mut self,
        session: &str,
        input: Value,
        mut inbox: Option<Inbox>,
        tx: &Sender<AgentEvent>,
        turn: &mut Option<String>,
    ) -> anyhow::Result<()> {
        let mut pending = VecDeque::new();
        let start = tokio::time::timeout(ACK_TIMEOUT, async {
            let mut params = json!({
                "threadId":session, "turnTrigger":"exec",
                "serviceTier": if self.priority {"priority"} else {"default"},
                "input":input
            });
            if !self.effort.is_empty() {params["effort"] = json!(self.effort);}
            if self.pair_review {
                params["outputSchema"] = crate::pair::review_schema();
            }
            let request = self.request("turn/start", params).await?;
            loop {
                let message = self.read().await?;
                if message["id"].as_u64() == Some(request) {
                    return response(message, request)?.context("нет ответа на turn/start");
                }
                if message["params"]["threadId"] == session
                    || message["method"] == "account/rateLimits/updated"
                {
                    pending.push_back(message);
                }
            }
        })
        .await
        .context("Codex не подтвердил запуск хода")??;
        let id = start["turn"]["id"]
            .as_str()
            .context("Codex не вернул ID хода")?;
        *turn = Some(id.to_owned());
        let _ = tx.send(AgentEvent::Session(session.to_owned())).await;
        let mut usage = crate::tokens::TurnUsage { model: self.model.clone(), ..Default::default() };
        let mut resting_until = Instant::now();
        let mut running = Running::default();
        // Переданы в Codex, но ещё не подтверждены: номер запроса и сообщение чата.
        let mut passed: Vec<(u64, u64)> = Vec::new();

        loop {
            let v = match pending.pop_front() {
                Some(message) => message,
                None => {
                    let next = async {
                        // Команда может долго ничего не печатать. «Стоп» и закрытие соединения действуют и здесь.
                        if !running.is_empty() { return self.read().await; }
                        self.read_within(TURN_IDLE_TIMEOUT + resting_until.saturating_duration_since(Instant::now())).await
                    };
                    tokio::select! {
                        biased;
                        note = Inbox::next(&mut inbox) => {
                            match note {
                                Some(Note { seq, text, images }) => {
                                    let request = self.request("turn/steer",
                                        json!({"threadId":session, "expectedTurnId":id, "input":self::input(&text, &images)})).await?;
                                    passed.push((request, seq));
                                }
                                None => inbox = None,
                            }
                            continue;
                        }
                        message = next => message?,
                    }
                }
            };
            if let Some(index) = passed.iter().position(|(request, _)| v["id"].as_u64() == Some(*request)) {
                let (_, seq) = passed.remove(index);
                // Отказ значит, что ход уже закрывается или Codex старый. Сообщение останется непрочитанным и получит свой ход.
                if v.get("error").is_none() {
                    let _ = tx.send(AgentEvent::Delivered(seq)).await;
                }
                continue;
            }
            if let Some(count) = Some(self.take_rejected()).filter(|count| *count > 0) {
                let _ = tx.send(AgentEvent::Activity(format!(
                    "Отклонён интерактивный запрос Codex: {count}; для подтверждений нужен запуск через CLI"
                ))).await;
            }
            let p = &v["params"];
            if v["method"] == "account/rateLimits/updated" {
                if let Some(limits) = codex::parse_rate_limits(
                    &p["rateLimits"],
                    "usedPercent",
                    "resetsAt",
                    "planType",
                ) {
                    let _ = tx.send(AgentEvent::Limits(Box::new(limits))).await;
                }
                continue;
            }
            if p["threadId"] != session {
                continue;
            }
            if v["method"] == "thread/compacted"
                || (v["method"] == "item/completed" && p["item"]["type"] == "contextCompaction") {
                let _ = tx.send(AgentEvent::ContextCompacted { before: None, after: None }).await;
            }
            if v["method"] == "turn/completed" && p["turn"]["id"] == id {
                self.finished = true;
                // Что пришло в последний момент, прочитает следующий ход.
                if let Some(inbox) = &mut inbox {
                    while inbox.last_call(true).is_some() {}
                }
                let t = &p["turn"];
                return match t["status"].as_str() {
                    Some("completed") => Ok(()),
                    Some("interrupted") => bail!("Codex прервал ход"),
                    _ => bail!(
                        "{}",
                        t["error"]["message"]
                            .as_str()
                            .unwrap_or("ход Codex не удался")
                    ),
                };
            }
            if p["turnId"] == id {
                if let Some(duration) = codex::rest_duration(v["method"].as_str(), &p["item"]) {
                    resting_until = Instant::now() + duration;
                }
                if let Some(kind @ ("item/started" | "item/completed")) = v["method"].as_str() {
                    running.codex_item(&p["item"], kind == "item/started");
                }
                if v["method"] == "thread/tokenUsage/updated"
                    && add_usage(&mut usage, &mut self.last_total, &p["tokenUsage"])
                {
                    let _ = tx.send(AgentEvent::Usage(usage.clone())).await;
                }
                for event in turn_events(v["method"].as_str().unwrap_or(""), p) {
                    let _ = tx.send(event).await;
                }
            }
        }
    }
}

/// Картинки отдельно, текст последним.
fn input(prompt: &str, images: &[PathBuf]) -> Value {
    images.iter().map(|path| json!({"type":"localImage", "path":path}))
        .chain([json!({"type":"text", "text":prompt, "text_elements":[]})])
        .collect()
}

fn response(mut message: Value, id: u64) -> anyhow::Result<Option<Value>> {
    if message["id"].as_u64() != Some(id) {
        return Ok(None);
    }
    if let Some(error) = message.get("error") {
        bail!(
            "Codex app-server: {}",
            error["message"].as_str().unwrap_or("ошибка протокола")
        );
    }
    Ok(Some(message["result"].take()))
}

// "total" spans the thread, including turns before resume. Use it only to
// identify repeated notifications. "last" describes a single model call.
fn add_usage(u: &mut crate::tokens::TurnUsage, previous: &mut Option<u64>, value: &Value) -> bool {
    let last = &value["last"];
    let (Some(total), Some(input), Some(output)) = (
        value["total"]["totalTokens"].as_u64(),
        last["inputTokens"].as_u64(),
        last["outputTokens"].as_u64(),
    ) else {
        return false;
    };
    if previous.is_some_and(|n| n >= total) || (input == 0 && output == 0) {
        return false;
    }
    *previous = Some(total);
    let read = last["cachedInputTokens"].as_u64().unwrap_or(0).min(input);
    u.input_tokens = u.input_tokens.saturating_add(input - read);
    u.cache_read_tokens = u.cache_read_tokens.saturating_add(read);
    u.output_tokens = u.output_tokens.saturating_add(output);
    true
}

#[cfg(test)]
#[test]
fn usage_deduplicates_thread_updates_and_resets_each_turn() {
    let mut previous = None;
    let mut usage = crate::tokens::TurnUsage::default();
    let update = |total| json!({"total":{"totalTokens":total},
        "last":{"inputTokens":90,"cachedInputTokens":30,"outputTokens":10}});
    assert!(add_usage(&mut usage, &mut previous, &update(500)));
    assert!(!add_usage(&mut usage, &mut previous, &update(500)));
    assert!(add_usage(&mut usage, &mut previous, &update(600)));
    assert_eq!((usage.total_input(),usage.cache_read_tokens,usage.output_tokens),(180,60,20));
    usage = Default::default();
    assert!(!add_usage(&mut usage, &mut previous, &update(600)));
    assert!(add_usage(&mut usage, &mut previous, &update(700)));
    assert_eq!(usage.total_input(),90);
}

fn turn_events(method: &str, params: &Value) -> Vec<AgentEvent> {
    match method {
        "item/commandExecution/outputDelta" => match (params["itemId"].as_str(), params["delta"].as_str()) {
            (Some(id), Some(text)) => vec![AgentEvent::Terminal(crate::hub::console::ShellEvent::Delta {
                id: id.into(), text: text.into(),
            })],
            _ => vec![],
        },
        "item/agentMessage/delta" => params["delta"]
            .as_str()
            .map(|delta| AgentEvent::Delta(delta.to_owned()))
            .into_iter()
            .collect(),
        "turn/plan/updated" => {
            let steps = params["plan"].as_array().into_iter().flatten()
                .filter_map(|item| Some(PlanStep::new(item["step"].as_str()?, StepState::parse(item["status"].as_str()?)?)))
                .collect();
            vec![AgentEvent::Plan(PlanChange::All { note: params["explanation"].as_str().unwrap_or_default().into(), steps })]
        }
        "thread/tokenUsage/updated" => {
            let usage = &params["tokenUsage"];
            codex::context_event(&usage["last"], usage["modelContextWindow"].as_u64())
                .into_iter().collect()
        }
        "item/started" | "item/completed" => {
            let kind = match params["item"]["type"].as_str() {
                Some("agentMessage") => "agent_message",
                Some("commandExecution") => "command_execution",
                Some("fileChange") => "file_change",
                Some("mcpToolCall") => "mcp_tool_call",
                Some("webSearch") => "web_search",
                Some("reasoning") => "reasoning",
                Some("imageGeneration") => "image_generation",
                _ => return Vec::new(),
            };
            let mut item = params["item"].clone();
            item["type"] = json!(kind);
            if kind == "command_execution" {
                item["exit_code"] = item["exitCode"].take();
            }
            let event = if method == "item/started" { "item.started" } else { "item.completed" };
            codex::parse_line(&json!({"type":event, "item":item}))
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, ReadHalf, WriteHalf};
    use tokio::sync::mpsc;

    #[test]
    fn access_must_match_before_sending_a_turn() {
        for (permission, requested, effective, policy, reviewer) in [
            (Permission::Read, "read-only", "readOnly", "never", "user"),
            (Permission::Edits, "workspace-write", "workspaceWrite", "never", "user"),
            (Permission::Auto, "workspace-write", "workspaceWrite", "on-request", "auto_review"),
            (Permission::Full, "danger-full-access", "dangerFullAccess", "never", "user"),
        ] {
            let launch = Launch {
                bin: "codex".into(), account_home: None, workspace: ".".into(),
                settings: AgentSettings { permission, ..Default::default() },
                developer: "trusted".into(), mcp: json!({}), memories: false, no_subagents: Some(permission == Permission::Full), priority: false, windows_sandbox: None, plan_tool: permission == Permission::Full,
            };
            for session in [None, Some("previous")] {
                let params = launch.thread_params(session).unwrap();
                for (key, _) in [codex::PLAN_TOOL, codex::NO_AGENTS] {
                    assert_eq!(params["config"].get(key).is_some(), permission == Permission::Full, "старый Codex настройку {key} не поймёт");
                }
                assert_eq!(params["developerInstructions"], "trusted");
                assert_eq!(params["sandbox"], requested);
                assert_eq!(params["approvalPolicy"], policy);
                assert_eq!(params["approvalsReviewer"], reviewer);
            }
            let response = json!({"sandbox":{"type":effective}, "approvalPolicy":policy, "approvalsReviewer":reviewer});
            assert!(launch.confirms_access(&response));
            for field in ["sandbox", "approvalPolicy", "approvalsReviewer"] {
                let mut mismatch = response.clone();
                mismatch[field] = json!("unexpected");
                assert!(!launch.confirms_access(&mismatch));
            }
            let mut legacy = response;
            legacy["approvalsReviewer"] = Value::Null;
            assert_eq!(launch.confirms_access(&legacy), permission != Permission::Auto);
        }
    }

    #[test]
    fn shell_notifications_stay_separate_from_chat() {
        use crate::hub::console::ShellEvent;
        let item = json!({"id":"i","type":"commandExecution","command":"echo hello"});
        let start = turn_events("item/started", &json!({"item": item}));
        assert!(matches!(&start[0], AgentEvent::Terminal(ShellEvent::Start { command, .. }) if command == "echo hello"));
        let chunk = turn_events("item/commandExecution/outputDelta", &json!({"itemId":"i","delta":"hello\n"}));
        assert!(matches!(&chunk[0], AgentEvent::Terminal(ShellEvent::Delta { text, .. }) if text == "hello\n"));
        let end = turn_events("item/completed", &json!({"item":{"id":"i","type":"commandExecution","command":"echo hello","aggregatedOutput":"hello\n","exitCode":0}}));
        assert!(matches!(end.last(), Some(AgentEvent::Terminal(ShellEvent::End { code: Some(0), output: Some(s), .. })) if s=="hello\n"));
    }

    #[test]
    fn live_progress_is_transient_and_message_text_is_emitted_once() {
        let cmd=json!({"item":{"type":"commandExecution","command":"cargo test"}});
        assert_eq!(turn_events("item/started",&cmd),[AgentEvent::Progress("$ cargo test".into())]);
        let done=json!({"item":{"type":"commandExecution","command":"cargo test","exitCode":1}});
        assert_eq!(turn_events("item/completed",&done),[AgentEvent::Activity("$ cargo test → 1".into())]);
        let file=json!({"item":{"type":"fileChange","changes":[{"kind":{"type":"add"},"path":"readme.md"}]}});
        assert_eq!(turn_events("item/started",&file),[AgentEvent::Progress("файлы: add readme.md".into())]);
        assert!(turn_events("item/started",&json!({"item":{"type":"agentMessage","text":"partial"}})).is_empty());
        assert_eq!(turn_events("item/started",&json!({"item":{"type":"reasoning","text":"private"}})),[AgentEvent::Progress(super::super::claude::THINKING.into())]);
    }

    #[test]
    fn generated_picture_reaches_the_chat() {
        use super::super::Picture;
        let item = |extra: Value| {
            let mut item = json!({"type":"imageGeneration","id":"exec-1","status":"completed","failure":null});
            item.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            turn_events("item/completed", &json!({"item":item}))
        };
        // Файл важнее содержимого: в событии приходит и то и другое.
        assert_eq!(item(json!({"savedPath":"C:\\codex\\exec-1.png","result":"iVBORw0KGgo="})),
            [AgentEvent::Image(Picture::File("C:\\codex\\exec-1.png".into()))]);
        assert_eq!(item(json!({"savedPath":null,"result":"iVBORw0KGgo="})),
            [AgentEvent::Image(Picture::Base64("iVBORw0KGgo=".into()))]);
        assert!(matches!(&item(json!({"result":""}))[..], [AgentEvent::Warning(_)]), "без картинки ход не падает");
        assert!(matches!(&item(json!({"failure":{"type":"usageLimitExceeded","limitId":"x"}}))[..],
            [AgentEvent::Warning(text)] if text.contains("лимит")));
        assert!(matches!(&turn_events("item/started", &json!({"item":{"type":"imageGeneration","id":"exec-1","status":"in_progress"}}))[..],
            [AgentEvent::Progress(_)]));
    }

    fn pair() -> (TestProtocol, TestProtocol) {
        let (client, server) = tokio::io::duplex(8192);
        let (client_read, client_write) = tokio::io::split(client);
        let (server_read, server_write) = tokio::io::split(server);
        (
            Protocol::new(BufReader::new(client_read), client_write),
            Protocol::new(BufReader::new(server_read), server_write),
        )
    }

    type TestProtocol = Protocol<BufReader<ReadHalf<DuplexStream>>, WriteHalf<DuplexStream>>;

    #[tokio::test]
    async fn silent_app_server_times_out() {
        let (mut client, _server) = pair();
        let error = client
            .read_within(Duration::from_millis(60))
            .await
            .expect_err("молчание должно завершаться ошибкой")
            .to_string();
        assert!(error.contains("признаков жизни"), "{error}");
    }

    #[tokio::test]
    async fn interactive_request_is_rejected_and_counted() -> anyhow::Result<()> {
        let (mut client, mut server) = pair();
        server
            .write(json!({"jsonrpc":"2.0","id":7,"method":"item/requestApproval","params":{}}))
            .await?;
        server.write(json!({"jsonrpc":"2.0","method":"turn/started","params":{}})).await?;
        let message = client.read().await?;
        assert_eq!(message["method"], "turn/started");
        assert_eq!(client.take_rejected(), 1, "отклонение посчитано для журнала");
        Ok(())
    }

    #[tokio::test]
    async fn computer_question_waits_for_the_person_while_the_turn_goes_on() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-codex-question-{}", uuid::Uuid::new_v4()));
        let hub = crate::Hub::new(crate::Config::default(), &dir)?;
        let room = hub.create_room("Чат", dir.to_str().unwrap())?.id;
        let (mut client, mut server) = pair();
        client.questions = Some(hub.codex_questions(&room));
        server.write(json!({"id":7,"method":"mcpServer/elicitation/request","params":{"mode":"form","message":"Use Notepad?","requestedSchema":{"properties":{}}}})).await?;
        server.write(json!({"method":"turn/started","params":{}})).await?;
        // Вопрос не задерживает остальное: следующее событие приходит сразу.
        assert_eq!(client.read().await?["method"], "turn/started");
        let ask = loop {
            if let Some(ask) = hub.computer_view().ask { break ask }
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        assert_eq!(ask.text, "Use Notepad?");
        hub.answer_computer(&ask.id, crate::hub::ComputerAnswer::Yes)?;
        let reply = tokio::select! { _ = client.read() => unreachable!(), line = server.lines.next_line() => line?.unwrap() };
        assert_eq!(serde_json::from_str::<Value>(&reply)?, json!({"jsonrpc":"2.0","id":7,"result":{"action":"accept","content":{}}}));
        assert_eq!(client.take_rejected(), 0);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    async fn receive(peer: &mut TestProtocol, method: &str) -> Value {
        let line = peer.lines.next_line().await.unwrap().unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["method"], method);
        request
    }

    #[tokio::test]
    async fn streams_before_final_reply_and_reuses_the_session() {
        let (mut client, mut peer) = pair();
        client.effort = "persistent".into();
        client.priority = true;
        let (tx, mut rx) = mpsc::channel(256);
        let cancel = CancellationToken::new();
        let mock = async {
            for prompt in ["first", "second"] {
                let request = receive(&mut peer, "turn/start").await;
                let params = &request["params"];
                assert_eq!(params["threadId"], "session");
                assert_eq!(params["effort"], "persistent");
                assert_eq!(params["serviceTier"], "priority");
                assert_eq!(params["input"].as_array().unwrap().last().unwrap()["text"], prompt);
                if prompt == "second" {
                    assert_eq!(params["input"][0], json!({"type":"localImage","path":"тест.png"}));
                } else {
                    assert_eq!(params["input"].as_array().unwrap().len(), 1);
                }
                // A notification arriving before the RPC acknowledgement must also reach the UI.
                for (method, params) in [
                    (
                        "item/agentMessage/delta",
                        json!({"threadId":"unrelated", "turnId":prompt, "delta":"ignore"}),
                    ),
                    (
                        "item/agentMessage/delta",
                        json!({"threadId":"session", "turnId":prompt, "delta":"po"}),
                    ),
                ] {
                    peer.write(json!({"method":method, "params":params}))
                        .await
                        .unwrap();
                }
                peer.write(json!({"id":request["id"], "result":{"turn":{"id":prompt}}}))
                    .await
                    .unwrap();
                assert_eq!(rx.recv().await, Some(AgentEvent::Session("session".into())));
                assert_eq!(rx.recv().await, Some(AgentEvent::Delta("po".into())));
                peer.write(json!({"method":"item/completed", "params":{
                    "threadId":"session","turnId":prompt,"item":{"type":"agentMessage","text":"pong"}
                }})).await.unwrap();
                peer.write(json!({"method":"turn/completed","params":{
                    "threadId":"session","turn":{"id":prompt,"status":"completed"}
                }}))
                .await
                .unwrap();
                assert_eq!(rx.recv().await, Some(AgentEvent::Text("pong".into())));
            }
        };
        let turns = async {
            client.run("session", input("first", &[]), None, &tx, &cancel).await.unwrap();
            client.run("session", input("second", &["тест.png".into()]), None, &tx, &cancel).await.unwrap();
        };
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(mock, turns);
        })
        .await
        .unwrap();
    }

    /// Время в тесте виртуальное: часы сразу переходят к ближайшему событию.
    #[tokio::test(start_paused = true)]
    async fn silent_command_pauses_the_turn_limit() {
        for hangs in [false, true] {
            let (mut client, mut peer) = pair();
            let (tx, _rx) = mpsc::channel(256);
            let cancel = CancellationToken::new();
            let mock = async {
                let request = receive(&mut peer, "turn/start").await;
                peer.write(json!({"id":request["id"],"result":{"turn":{"id":"t"}}})).await.unwrap();
                let item = |method: &str| json!({"method":method,"params":{
                    "threadId":"session","turnId":"t","item":{"id":"c","type":"commandExecution","command":"build"}
                }});
                peer.write(item("item/started")).await.unwrap();
                tokio::time::sleep(TURN_IDLE_TIMEOUT * 10).await;
                peer.write(item("item/completed")).await.unwrap();
                if hangs {
                    // Команда закончилась, а Codex молчит: отсчёт снова идёт.
                    tokio::time::sleep(TURN_IDLE_TIMEOUT * 2).await;
                }
                let _ = peer.write(json!({"method":"turn/completed","params":{
                    "threadId":"session","turn":{"id":"t","status":"completed"}
                }})).await;
            };
            let ((), result) = tokio::join!(mock, client.run("session", input("build", &[]), None, &tx, &cancel));
            assert_eq!(client.finished, !hangs);
            match result {
                Ok(()) => assert!(!hangs),
                Err(error) => assert!(hangs && error.to_string().contains("признаков жизни"), "{error}"),
            }
        }
    }

    #[tokio::test]
    async fn rules_reach_new_and_running_conversations() {
        let launch = Launch {
            bin: "codex".into(), account_home: None, workspace: ".".into(),
            settings: AgentSettings { permission: Permission::Read, ..Default::default() }, developer: "OURS".into(),
            mcp: json!({}), memories: false, no_subagents: None, priority: false, windows_sandbox: None, plan_tool: false,
        };
        for (own, expected) in [(json!("USER"), "USER\n\nOURS"), (Value::Null, "OURS")] {
            let (mut client, mut peer) = pair();
            let mock = async {
                for (method, result) in [("initialize", json!({})), ("config/read", json!({"config":{"developer_instructions":own}})),
                    ("thread/resume", json!({"thread":{"id":"s"},"sandbox":{"type":"readOnly"},"approvalPolicy":"never"}))] {
                    let request = receive(&mut peer, method).await;
                    if method == "initialize" { peer.write(json!({"id":request["id"],"result":result})).await.unwrap(); receive(&mut peer, "initialized").await; continue; }
                    if method == "thread/resume" { assert_eq!(request["params"]["developerInstructions"], expected); }
                    peer.write(json!({"id":request["id"],"result":result})).await.unwrap();
                }
            };
            let ((), session) = tokio::join!(mock, client.prepare(&launch, Some("s"), false));
            assert_eq!(session.unwrap(), "s");
        }
        let mut spec = TurnSpec {
            inline_rules: true, pair_review: false, agent: crate::AgentId::Codex, task: Default::default(), workspace: ".".into(),
            session: None, prompt: "TEXT".into(), system: "OURS".into(), settings: Default::default(), images: vec![], extra_dirs: vec![],
            launch_retries: 0, options: Default::default(), env: vec![], mcp_servers: vec![],
        };
        assert_eq!(turn_text(&spec), "TEXT", "новый разговор получает правила через developerInstructions");
        spec.session = Some("s".into());
        assert_eq!(turn_text(&spec), "OURS\n\n---\n\nTEXT", "в идущем разговоре Codex их не запишет");
        spec.inline_rules = false;
        assert_eq!(turn_text(&spec), "TEXT", "без изменений правила не повторяются");
    }

    /// Имитация `codex app-server`: в каждом ходе запускает фоновый процесс и по команде зависает.
    #[cfg(windows)]
    const APP_SERVER: &str = r#"
import json, os, subprocess, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); method = m.get("method"); i = m.get("id")
    if method in ("initialize", "config/read"): send({"id":i,"result":{}})
    elif method in ("thread/start", "thread/resume"):
        send({"id":i,"result":{"thread":{"id":"s"},"sandbox":{"type":"readOnly"},"approvalPolicy":"never","approvalsReviewer":"user"}})
    elif method == "turn/start":
        text = m["params"]["input"][-1]["text"]
        send({"id":i,"result":{"turn":{"id":"t"}}})
        exe, file = os.environ["MECODE_TEST_EXE"], os.path.join(os.path.dirname(sys.argv[0]), "hang" if "HANG" in text else "done")
        subprocess.Popen([exe, "--exact", "process::ticker::run", "--nocapture"], env=dict(os.environ, MECODE_TEST_TICKER=file),
                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if "HANG" not in text:
            send({"method":"turn/completed","params":{"threadId":"s","turn":{"id":"t","status":"completed"}}})
"#;

    #[cfg(windows)]
    #[tokio::test]
    async fn stop_ends_app_server_commands_but_a_finished_turn_keeps_them() {
        use crate::process::ticker;
        let dir = std::env::temp_dir().join(format!("mecode-app-server-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.py"), APP_SERVER).unwrap();
        let exe = std::env::current_exe().unwrap();
        // Codex из npm тоже запускается через .cmd: сам сервер здесь внук Mecode.
        std::fs::write(
            dir.join("codex.cmd"),
            format!("@chcp 65001 >nul\r\n@set \"MECODE_TEST_EXE={}\"\r\n@python -X utf8 -I \"%~dp0server.py\"\r\n", exe.display()),
        ).unwrap();
        let cfg = AgentConfig { bin: dir.join("codex.cmd").to_string_lossy().into_owned(), ..Default::default() };
        let spec = |prompt: &str| TurnSpec {
            inline_rules: false, pair_review: false,
            agent: crate::AgentId::Codex,
            task: Default::default(),
            workspace: dir.clone(),
            session: None,
            prompt: prompt.into(),
            system: String::new(),
            settings: AgentSettings { permission: Permission::Read, ..Default::default() },
            images: vec![],
            extra_dirs: vec![],
            launch_retries: 0,
            options: Default::default(),
            env: vec![],
            mcp_servers: vec![],
        };
        let (tx, _rx) = mpsc::channel(256);

        let pool = Pool::default();
        let Some(result) = pool.run(&cfg, &spec("DONE"), None, None, &tx, &CancellationToken::new()).await else {
            // Python не установлен: тест нельзя выполнить на этой машине.
            return;
        };
        result.unwrap();
        ticker::started(&dir.join("done")).await;
        drop(pool);
        assert!(ticker::alive(&dir.join("done")).await, "ход закончился сам: фоновый процесс остаётся");
        ticker::stop(&dir.join("done")).await;

        let pool = Pool::default();
        let cancel = CancellationToken::new();
        let stop = async {
            ticker::started(&dir.join("hang")).await;
            cancel.cancel();
        };
        let hanging = spec("HANG");
        let (result, ()) = tokio::join!(pool.run(&cfg, &hanging, None, None, &tx, &cancel), stop);
        result.unwrap().unwrap();
        assert!(ticker::ended(&dir.join("hang")).await, "команда Codex пережила «Стоп»");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn message_reaches_the_running_turn() {
        use crate::agents::door::{Passed, door};
        let (mut client, mut peer) = pair();
        let (tx, mut rx) = mpsc::channel(256);
        let cancel = CancellationToken::new();
        let (entry, inbox) = door();
        let mock = async {
            let request = receive(&mut peer, "turn/start").await;
            peer.write(json!({"id":request["id"],"result":{"turn":{"id":"t"}}})).await.unwrap();
            assert_eq!(rx.recv().await, Some(AgentEvent::Session("session".into())));
            assert_eq!(entry.pass(7, "ещё и тесты".into(), vec!["экран.png".into()]), Passed::Taken);
            let steer = receive(&mut peer, "turn/steer").await;
            assert_eq!(steer["params"], json!({"threadId":"session","expectedTurnId":"t","input":[
                {"type":"localImage","path":"экран.png"},{"type":"text","text":"ещё и тесты","text_elements":[]}]}));
            peer.write(json!({"id":steer["id"],"result":{"turnId":"t"}})).await.unwrap();
            assert_eq!(rx.recv().await, Some(AgentEvent::Delivered(7)));
            // Отказ Codex не обрывает ход: сообщение останется непрочитанным и получит следующий.
            assert_eq!(entry.pass(8, "поздно".into(), vec![]), Passed::Taken);
            let late = receive(&mut peer, "turn/steer").await;
            peer.write(json!({"id":late["id"],"error":{"code":-32600,"message":"no active turn"}})).await.unwrap();
            peer.write(json!({"method":"item/completed","params":{
                "threadId":"session","turnId":"t","item":{"type":"agentMessage","text":"готово"}}})).await.unwrap();
            assert_eq!(rx.recv().await, Some(AgentEvent::Text("готово".into())));
            peer.write(json!({"method":"turn/completed","params":{
                "threadId":"session","turn":{"id":"t","status":"completed"}}})).await.unwrap();
        };
        let run = client.run("session", input("работай", &[]), Some(inbox), &tx, &cancel);
        let ((), result) = tokio::time::timeout(Duration::from_secs(2), async { tokio::join!(mock, run) }).await.unwrap();
        result.unwrap();
        assert_eq!(entry.pass(9, "после конца".into(), vec![]), Passed::Answered);
    }

    #[tokio::test]
    async fn cancellation_interrupts_the_accepted_turn() {
        let (mut client, mut peer) = pair();
        let (tx, mut rx) = mpsc::channel(256);
        let cancel = CancellationToken::new();
        let mock = async {
            let request = receive(&mut peer, "turn/start").await;
            peer.write(json!({"id":request["id"],"result":{"turn":{"id":"active"}}}))
                .await
                .unwrap();
            assert_eq!(rx.recv().await, Some(AgentEvent::Session("session".into())));
            cancel.cancel();
            let interrupt = receive(&mut peer, "turn/interrupt").await;
            assert_eq!(
                interrupt["params"],
                json!({"threadId":"session","turnId":"active"})
            );
            peer.write(json!({"method":"turn/completed","params":{
                "threadId":"session","turn":{"id":"active","status":"interrupted"}
            }}))
            .await
            .unwrap();
        };
        let run = client.run("session", input("stop", &[]), None, &tx, &cancel);
        let ((), result) =
            tokio::time::timeout(Duration::from_secs(2), async { tokio::join!(mock, run) })
                .await
                .unwrap();
        result.unwrap();
    }
}
