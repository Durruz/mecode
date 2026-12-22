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
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

use super::{AgentEvent, TurnSpec, codex};
use crate::config::AgentConfig;
use crate::model::{AgentSettings, Permission};

const IDLE_CAPACITY: usize = 4;
const MAX_IDLE_AGE: Duration = Duration::from_secs(300);
const SETUP_TIMEOUT: Duration = Duration::from_secs(4);
const ACK_TIMEOUT: Duration = Duration::from_secs(10);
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
    memories: bool,
    disable_subagents: bool,
    priority: bool,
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
            memories: spec.options.codex_memories,
            disable_subagents: spec.options.codex_disable_subagents,
            priority: spec.settings.fast && !spec.options.codex_disable_fast,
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
        if self.disable_subagents {
            config["features.multi_agent"] = json!(false);
            config["features.multi_agent_v2"] = json!(false);
        }
        if !self.settings.effort.is_empty() {
            config["model_reasoning_effort"] = json!(self.settings.effort);
        }
        let tier = if self.priority { "priority" } else { "default" };
        config["service_tier"] = json!(tier);
        let mut params =
            json!({ "cwd": cwd, "sandbox": sandbox, "approvalPolicy": policy,
                "approvalsReviewer": reviewer, "config": config, "serviceTier":tier });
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
        let launch = Launch::for_turn(cfg, spec)?;
        let prepare = async {
            if let Some(mut entry) = existing.filter(|entry| entry.launch == launch)
                && matches!(entry.server.child.try_wait(), Ok(None))
            {
                return Ok((entry.server, entry.session));
            }
            Server::open(&launch, spec.session.as_deref()).await
        };
        let prepared = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Some(Ok(())),
            result = tokio::time::timeout(SETUP_TIMEOUT, prepare) => result,
        };
        let (mut server, session) = match prepared {
            Ok(Ok(ready)) => ready,
            _ => {
                tracing::debug!("Codex app-server setup unavailable; using exec");
                return None;
            }
        };
        let prompt = codex::prompt(spec);
        let result = server.protocol.run(&session, &prompt, &spec.images, tx, cancel).await;
        if result.is_ok() && !cancel.is_cancelled() {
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
    protocol: Protocol<BufReader<ChildStdout>, ChildStdin>,
}

impl Server {
    async fn open(launch: &Launch, session: Option<&str>) -> anyhow::Result<(Self, String)> {
        let mut cmd = Command::new(&launch.bin);
        super::apply_account(&mut cmd, crate::AgentId::Codex, launch.account_home.as_deref());
        cmd.current_dir(&launch.workspace)
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd.spawn()?;
        let reader = BufReader::new(child.stdout.take().context("нет stdout Codex")?);
        let writer = child.stdin.take().context("нет stdin Codex")?;
        let mut protocol = Protocol::new(reader, writer);
        let session = protocol.prepare(launch, session).await?;
        Ok((Self { child, protocol }, session))
    }
}

struct Protocol<R, W> {
    lines: Lines<R>,
    writer: W,
    next_id: u64,
    /// Сколько интерактивных запросов отклонено: они видны в журнале хода.
    rejected: usize,
    model: Option<String>,
    effort: String,
    priority: bool,
    last_total: Option<u64>,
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
            last_total: None,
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
            let line = self.lines.next_line().await?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Codex app-server закрыл соединение",
                )
            })?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let (Some(id), Some(_)) = (message.get("id"), message.get("method")) {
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

    async fn prepare(&mut self, launch: &Launch, session: Option<&str>) -> anyhow::Result<String> {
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
        let method = if session.is_some() {
            "thread/resume"
        } else {
            "thread/start"
        };
        let result = self.call(method, launch.thread_params(session)?).await?;
        self.effort = launch.settings.effort.clone();
        self.priority = launch.priority;
        ensure!(launch.confirms_access(&result), "Codex не подтвердил режим доступа");
        let id = result["thread"]["id"]
            .as_str()
            .context("Codex не вернул ID сессии")?;
        ensure!(
            session.is_none_or(|session| session == id),
            "Codex вернул другую сессию"
        );
        self.model = result["model"].as_str().map(str::to_owned);
        Ok(id.to_owned())
    }

    async fn run(
        &mut self,
        session: &str,
        prompt: &str,
        images: &[PathBuf],
        tx: &Sender<AgentEvent>,
        cancel: &CancellationToken,
    ) -> anyhow::Result<()> {
        let mut turn = None;
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            result = self.run_active(session, prompt, images, tx, &mut turn) => Some(result),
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
        prompt: &str,
        images: &[PathBuf],
        tx: &Sender<AgentEvent>,
        turn: &mut Option<String>,
    ) -> anyhow::Result<()> {
        let mut pending = VecDeque::new();
        let start = tokio::time::timeout(ACK_TIMEOUT, async {
            let mut input: Vec<_> = images.iter()
                .map(|path| json!({"type":"localImage", "path":path}))
                .collect();
            input.push(json!({"type":"text", "text":prompt, "text_elements":[]}));
            let mut params = json!({
                "threadId":session, "turnTrigger":"exec",
                "serviceTier": if self.priority {"priority"} else {"default"},
                "input":input
            });
            if !self.effort.is_empty() {params["effort"] = json!(self.effort);}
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

        loop {
            let v = match pending.pop_front() {
                Some(message) => message,
                None => self.read_within(TURN_IDLE_TIMEOUT + resting_until.saturating_duration_since(Instant::now())).await?,
            };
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
                let _ = tx.send(AgentEvent::ContextCompacted).await;
            }
            if v["method"] == "turn/completed" && p["turn"]["id"] == id {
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
        "thread/tokenUsage/updated" => {
            let usage = &params["tokenUsage"];
            codex::context_event(&usage["last"], usage["modelContextWindow"].as_u64())
                .into_iter().collect()
        }
        "item/started" | "item/completed" => {
            let mut item = params["item"].clone();
            let kind = match item["type"].as_str() {
                Some("agentMessage") => "agent_message",
                Some("commandExecution") => "command_execution",
                Some("fileChange") => "file_change",
                Some("mcpToolCall") => "mcp_tool_call",
                Some("webSearch") => "web_search",
                Some("reasoning") => "reasoning",
                _ => return Vec::new(),
            };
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
                memories: false, disable_subagents: true, priority: false,
            };
            for session in [None, Some("previous")] {
                let params = launch.thread_params(session).unwrap();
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
            client.run("session", "first", &[], &tx, &cancel).await.unwrap();
            client.run("session", "second", &["тест.png".into()], &tx, &cancel).await.unwrap();
        };
        tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(mock, turns);
        })
        .await
        .unwrap();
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
        let run = client.run("session", "stop", &[], &tx, &cancel);
        let ((), result) =
            tokio::time::timeout(Duration::from_secs(2), async { tokio::join!(mock, run) })
                .await
                .unwrap();
        result.unwrap();
    }
}
