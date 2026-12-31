//! Клиент Agent Client Protocol (v1): JSON-RPC 2.0 по stdin/stdout дочернего процесса.
//! Запускает внешний ACP-агент, ведёт сессию и переводит `session/update` в `AgentEvent`.
//! Файловые методы клиента (`fs/*`) и терминалы не объявляются: агент работает сам.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, Command};
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

use super::running::Running;
use super::{AgentEvent, clip};
use crate::plan::{PlanChange, PlanStep, StepState};
use crate::process::ProcessTree;

const PROTOCOL_VERSION: u64 = 1;
const SETUP_TIMEOUT: Duration = Duration::from_secs(60);
const CANCEL_GRACE: Duration = Duration::from_secs(5);
/// Молчание агента во время хода, если он не выполняет команду.
const TURN_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

use crate::mcp::McpServerConfig;

/// Как запустить ACP-агента.
#[derive(Clone, Debug, Default)]
pub struct AcpConfig {
    pub bin: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// MCP-серверы для передачи агенту.
    pub mcp_servers: Vec<McpServerConfig>,
}

/// Один ход ACP-агента.
#[derive(Clone, Debug)]
pub struct AcpTurn {
    pub workspace: PathBuf,
    /// Сессия для продолжения; `None` = новая.
    pub session: Option<String>,
    pub prompt: String,
    /// `true` = разрешать запросы агента один раз, `false` = отклонять.
    pub allow_tools: bool,
}

struct Rpc {
    stdin: ChildStdin,
    next_id: u64,
}

impl Rpc {
    async fn send(&mut self, value: Value) -> anyhow::Result<()> {
        let mut line = value.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.context("агент закрыл stdin")?;
        self.stdin.flush().await.context("агент закрыл stdin")
    }

    async fn request(&mut self, method: &str, params: Value) -> anyhow::Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        Ok(id)
    }

    async fn notify(&mut self, method: &str, params: Value) -> anyhow::Result<()> {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params})).await
    }

    async fn respond(&mut self, id: Value, result: Value) -> anyhow::Result<()> {
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result})).await
    }

    async fn fail(&mut self, id: Value, code: i64, message: &str) -> anyhow::Result<()> {
        self.send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})).await
    }
}

/// Выбирает вариант ответа на `session/request_permission`.
fn permission_outcome(params: &Value, allow: Option<bool>) -> (Value, String) {
    let title = params["toolCall"]["title"].as_str().unwrap_or("действие");
    let wanted: &[(&str, &str)] = match allow {
        Some(true) => &[("allow_once", "Разрешено"), ("allow_always", "Постоянное разрешение")],
        Some(false) => &[("reject_once", "Отклонено"), ("reject_always", "Постоянный отказ")],
        None => &[],
    };
    let chosen = params["options"].as_array().and_then(|options| {
        wanted.iter().find_map(|(kind, action)| {
            options.iter().filter(|option| option["kind"].as_str() == Some(kind))
                .find_map(|option| option["optionId"].as_str().map(|id| (id, *action)))
        })
    });
    match chosen {
        Some((id, action)) => (
            json!({"outcome": {"outcome": "selected", "optionId": id}}),
            format!("{action}: {}", clip(title, 120)),
        ),
        None => (json!({"outcome": {"outcome": "cancelled"}}), format!("Отменено: {}", clip(title, 120))),
    }
}

/// Текст из блока содержимого ACP.
fn content_text(content: &Value) -> Option<&str> {
    (content["type"].as_str() == Some("text")).then(|| content["text"].as_str()).flatten()
}

/// Переводит `session/update` в события. `message` копит ответ агента для итоговой реплики.
fn update_events(update: &Value, message: &mut String) -> Vec<AgentEvent> {
    let mut events = match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => match content_text(&update["content"]) {
            Some(text) if !text.is_empty() => {
                message.push_str(text);
                vec![AgentEvent::Delta(text.to_string())]
            }
            _ => vec![],
        },
        Some("tool_call") => {
            let title = update["title"].as_str().unwrap_or("Инструмент");
            vec![AgentEvent::Activity(clip(title, 160))]
        }
        Some("tool_call_update") if update["status"].as_str() == Some("failed") => {
            let title = update["title"].as_str().unwrap_or("Инструмент");
            vec![AgentEvent::Activity(format!("{}{}", super::claude::FAILED, clip(title, 140)))]
        }
        Some("plan") => {
            let steps = update["entries"].as_array().into_iter().flatten()
                .filter_map(|entry| Some(PlanStep::new(entry["content"].as_str()?, StepState::parse(entry["status"].as_str()?)?)))
                .collect();
            vec![AgentEvent::Plan(PlanChange::All { note: String::new(), steps })]
        }
        Some("usage_update") => {
            let used = update["used"].as_u64();
            let window = update["size"].as_u64();
            if used.is_some() || window.is_some() { vec![AgentEvent::Context { used, window }] } else { vec![] }
        }
        _ => vec![],
    };
    if matches!(update["sessionUpdate"].as_str(), Some("tool_call" | "tool_call_update"))
        && let Some(id) = update["toolCallId"].as_str() {
        use crate::hub::console::ShellEvent;
        let title = update["title"].as_str().unwrap_or_default();
        let command = update["rawInput"]["command"].as_str()
            .or_else(|| title.strip_prefix("Bash: ").or_else(|| title.strip_prefix("PowerShell: ")))
            .or_else(|| (update["kind"] == "execute").then_some(title));
        if let Some(command) = command.filter(|s| !s.is_empty()) {
            events.push(AgentEvent::Terminal(ShellEvent::Start { id: id.into(), command: command.into() }));
        }
        let raw = &update["rawOutput"];
        let text = update["content"].as_array().into_iter().flatten()
            .filter_map(|p| content_text(&p["content"])).collect::<Vec<_>>().join("\n");
        if matches!(update["status"].as_str(), Some("completed" | "failed")) {
            let output = if !text.is_empty() { text }
                else if let Some(output) = raw.as_str() { output.to_owned() }
                else { [raw["stdout"].as_str(), raw["stderr"].as_str()].into_iter().flatten().collect::<Vec<_>>().join("\n") };
            events.push(AgentEvent::Terminal(ShellEvent::End {
                id: id.into(), output: Some(output), code: raw["exitCode"].as_i64().or_else(|| raw["exit_code"].as_i64()),
                failed: update["status"] == "failed",
            }));
        } else if !text.is_empty() {
            events.push(AgentEvent::Terminal(ShellEvent::Delta { id: id.into(), text }));
        }
    }
    events
}

struct Session<'a, R> {
    rpc: Rpc,
    lines: Lines<R>,
    tx: &'a Sender<AgentEvent>,
    allow_tools: bool,
    message: String,
    mcp_servers: Vec<McpServerConfig>,
    running: Running,
    idle_limit: Duration,
}

impl<R: AsyncBufRead + Unpin> Session<'_, R> {
    /// Читает строки, пока не придёт ответ на `wait_id`. Уведомления и запросы агента обрабатываются.
    /// `collect = false` отбрасывает `session/update` во время подготовки сессии.
    /// Без токена читает остаток потока после отмены и закрывает запросы разрешения.
    async fn pump(&mut self, wait_id: u64, collect: bool, cancel: Option<&CancellationToken>) -> anyhow::Result<Option<Value>> {
        loop {
            // Подготовка ограничена `SETUP_TIMEOUT`, а команда может долго ничего не печатать.
            let limit = if collect && self.running.is_empty() { self.idle_limit } else { Duration::MAX };
            let line = match cancel {
                Some(token) => tokio::select! {
                    biased;
                    _ = token.cancelled() => return Ok(None),
                    line = tokio::time::timeout(limit, self.lines.next_line()) =>
                        line.map_err(|_| anyhow::anyhow!("Агент ACP не отвечал {} секунд", limit.as_secs()))??,
                },
                None => self.lines.next_line().await?,
            };
            let Some(line) = line else {
                bail!("агент закрыл соединение до ответа");
            };
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
                tracing::debug!("не JSON: {line}");
                continue;
            };
            let id = value.get("id").cloned().filter(|id| !id.is_null());
            match (value["method"].as_str(), id) {
                (Some("session/update"), None) => {
                    if collect {
                        self.running.acp_update(&value["params"]["update"]);
                        for event in update_events(&value["params"]["update"], &mut self.message) {
                            let _ = self.tx.send(event).await;
                        }
                    }
                }
                (Some("session/request_permission"), Some(id)) => {
                    let allow = cancel.filter(|token| !token.is_cancelled()).map(|_| self.allow_tools);
                    let (outcome, note) = permission_outcome(&value["params"], allow);
                    self.rpc.respond(id, outcome).await?;
                    let _ = self.tx.send(AgentEvent::Activity(note)).await;
                }
                (Some(_), Some(id)) => self.rpc.fail(id, -32601, "Метод не поддерживается клиентом").await?,
                (Some(_), None) => {}
                (None, Some(id)) if id.as_u64() == Some(wait_id) => {
                    if let Some(error) = value.get("error") {
                        let text = error["message"].as_str().unwrap_or("неизвестная ошибка");
                        bail!("агент вернул ошибку: {text}");
                    }
                    return Ok(Some(value["result"].clone()));
                }
                _ => {}
            }
        }
    }

    /// Запрос этапа подготовки: с таймаутом и отменой. `None` = пользователь отменил.
    async fn setup(
        &mut self,
        method: &str,
        params: Value,
        collect: bool,
        cancel: &CancellationToken,
    ) -> anyhow::Result<Option<Value>> {
        let id = self.rpc.request(method, params).await?;
        tokio::time::timeout(SETUP_TIMEOUT, self.pump(id, collect, Some(cancel)))
            .await.map_err(|_| anyhow::anyhow!("агент не ответил на {method}"))?
    }

    async fn drive(&mut self, spec: &AcpTurn, cancel: &CancellationToken) -> anyhow::Result<()> {
        let cwd = spec.workspace.to_string_lossy().into_owned();
        let Some(init) = self
            .setup("initialize", json!({"protocolVersion": PROTOCOL_VERSION, "clientCapabilities": {}}), false, cancel)
            .await?
        else {
            return Ok(());
        };
        let version = init["protocolVersion"].as_u64().unwrap_or(0);
        if version != PROTOCOL_VERSION {
            bail!("агент поддерживает ACP версии {version}, нужна {PROTOCOL_VERSION}");
        }
        let capabilities = &init["agentCapabilities"];
        let restore_method = if capabilities["loadSession"].as_bool() == Some(true) {
            Some("session/load")
        } else if capabilities["sessionCapabilities"]["resume"].is_object() {
            Some("session/resume")
        } else {
            None
        };

        let mcp_servers: Vec<serde_json::Value> = self.mcp_servers.iter().map(|s| {
            let env: Vec<_> = s.env.iter().map(|(name, value)| json!({ "name": name, "value": value })).collect();
            json!({"name": s.name, "command": s.command, "args": s.args, "env": env})
        }).collect();
        let session = match spec.session.as_deref().zip(restore_method) {
            Some((existing, method)) => {
                let params = json!({"sessionId": existing, "cwd": cwd, "mcpServers": mcp_servers});
                if self.setup(method, params, false, cancel).await?.is_none() {
                    return Ok(());
                }
                existing.to_string()
            }
            None => {
                let Some(created) = self.setup("session/new", json!({"cwd": cwd, "mcpServers": mcp_servers}), false, cancel).await?
                else {
                    return Ok(());
                };
                created["sessionId"].as_str().context("агент не вернул sessionId")?.to_string()
            }
        };
        let _ = self.tx.send(AgentEvent::Session(session.clone())).await;

        let id = self
            .rpc
            .request("session/prompt", json!({"sessionId": session, "prompt": [{"type": "text", "text": spec.prompt}]}))
            .await?;
        let Some(answer) = self.pump(id, true, Some(cancel)).await? else {
            // Просим агента остановиться и ждём недолго: часть ответа уже получена.
            let _ = tokio::time::timeout(CANCEL_GRACE, async {
                self.rpc.notify("session/cancel", json!({"sessionId": session})).await?;
                self.pump(id, true, None).await
            }).await;
            return Ok(());
        };
        let reason = match answer["stopReason"].as_str() {
            Some("end_turn") | Some("cancelled") | None => return Ok(()),
            Some("max_tokens") => "достигнут лимит токенов".to_string(),
            Some("max_turn_requests") => "достигнут лимит шагов".to_string(),
            Some("refusal") => "агент отказался продолжать".to_string(),
            Some(other) => other.to_string(),
        };
        let _ = self.tx.send(AgentEvent::Error(format!("Агент остановился: {reason}"))).await;
        Ok(())
    }
}

pub async fn run_turn(
    cfg: &AcpConfig,
    spec: AcpTurn,
    tx: Sender<AgentEvent>,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    run_turn_with_idle(cfg, spec, tx, cancel, TURN_IDLE_TIMEOUT).await
}

async fn run_turn_with_idle(
    cfg: &AcpConfig,
    spec: AcpTurn,
    tx: Sender<AgentEvent>,
    cancel: CancellationToken,
    idle_limit: Duration,
) -> anyhow::Result<()> {
    let spawn = |bin: &str| {
        let mut cmd = Command::new(bin);
        cmd.args(&cfg.args)
            .current_dir(&spec.workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for (key, value) in &cfg.env {
            cmd.env(key, value);
        }
        ProcessTree::spawn_async(&mut cmd)
    };
    let mut started = spawn(&cfg.bin);
    // Скрипты npm на Windows лежат как `имя.cmd`: пробуем его, если голое имя не найдено.
    if cfg!(windows)
        && started.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        && !cfg.bin.contains(['.', '/', '\\'])
    {
        started = spawn(&format!("{}.cmd", cfg.bin));
    }
    let (mut child, tree) = started
        .with_context(|| format!("не удалось запустить `{}`: установлен ли он и есть ли в PATH?", cfg.bin))?;
    let rpc = Rpc { stdin: child.stdin.take().context("нет stdin")?, next_id: 0 };
    let lines = BufReader::new(child.stdout.take().context("нет stdout")?).lines();
    let mut session = Session {
        rpc,
        lines,
        tx: &tx,
        allow_tools: spec.allow_tools,
        message: String::new(),
        mcp_servers: cfg.mcp_servers.clone(),
        running: Running::default(),
        idle_limit,
    };

    let result = session.drive(&spec, &cancel).await;
    if result.is_ok() && !cancel.is_cancelled() && !session.message.is_empty() {
        let _ = tx.send(AgentEvent::Text(std::mem::take(&mut session.message))).await;
    }
    if result.is_ok() && !cancel.is_cancelled() {
        // Агент закончил ход сам: процессы, которые он оставил в фоне, продолжают работать.
        tree.release();
    } else {
        tree.kill();
    }
    let _ = child.kill().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(update: Value) -> (Vec<AgentEvent>, String) {
        let mut message = String::new();
        let events = update_events(&update, &mut message);
        (events, message)
    }

    #[test]
    fn plan_update_lists_every_step() {
        let (events, message) = collect(json!({"sessionUpdate":"plan","entries":[
            {"content":"Раз","priority":"high","status":"completed"},{"content":"Два","priority":"low","status":"in_progress"}]}));
        assert_eq!(events, [AgentEvent::Plan(PlanChange::All { note: String::new(),
            steps: vec![PlanStep::new("Раз", StepState::Completed), PlanStep::new("Два", StepState::InProgress)] })]);
        assert!(message.is_empty());
    }

    #[test]
    fn terminal_updates_with_matching_call_id() {
        use crate::hub::console::ShellEvent;
        let (start, _) = collect(json!({"sessionUpdate":"tool_call","kind":"execute","title":"Shell",
            "toolCallId":"c1","rawInput":{"command":"cargo test"}}));
        assert!(matches!(start.last(), Some(AgentEvent::Terminal(ShellEvent::Start { command, .. })) if command=="cargo test"));
        let (done, _) = collect(json!({"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed",
            "content":[{"type":"content","content":{"type":"text","text":"passed"}}]}));
        assert!(matches!(done.last(), Some(AgentEvent::Terminal(ShellEvent::End { id, output: Some(text), .. })) if id=="c1" && text=="passed"));
    }

    #[test]
    fn maps_updates_to_events() {
        let (events, text) = collect(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "При"}}));
        assert_eq!(events, [AgentEvent::Delta("При".into())]);
        assert_eq!(text, "При");
        let (events, _) = collect(json!({"sessionUpdate": "tool_call", "title": "Чтение файла"}));
        assert_eq!(events, [AgentEvent::Activity("Чтение файла".into())]);
        let (events, _) = collect(json!({"sessionUpdate": "usage_update", "used": 10, "size": 100}));
        assert_eq!(events, [AgentEvent::Context { used: Some(10), window: Some(100) }]);
        let (events, _) = collect(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "..."}}));
        assert!(events.is_empty());
    }

    #[test]
    fn answers_permission_by_policy() {
        let params = json!({
            "toolCall": {"title": "rm -rf"},
            "options": [
                {"optionId": "a", "name": "Всегда", "kind": "allow_always"},
                {"optionId": "o", "name": "Один раз", "kind": "allow_once"},
                {"optionId": "r", "name": "Нет", "kind": "reject_once"}
            ]
        });
        assert_eq!(permission_outcome(&params, Some(true)).0["outcome"]["optionId"], "o");
        assert_eq!(permission_outcome(&params, Some(false)).0["outcome"]["optionId"], "r");
        let none = json!({"options": [{"optionId": "a", "kind": "allow_always"}]});
        assert_eq!(permission_outcome(&none, Some(false)).0["outcome"]["outcome"], "cancelled");
        assert_eq!(permission_outcome(&none, Some(true)).1, "Постоянное разрешение: действие");
        assert_eq!(permission_outcome(&params, None).0["outcome"]["outcome"], "cancelled");
    }

    const MOCK: &str = r#"
import json, os, subprocess, sys, time
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
resume = sys.argv[1:] == ["resume"]
for raw in sys.stdin:
    m = json.loads(raw)
    meth = m.get("method"); i = m.get("id")
    if meth == "initialize":
        capabilities = {"sessionCapabilities":{"resume":{}}} if resume else {}
        send({"jsonrpc":"2.0","id":i,"result":{"protocolVersion":1,"agentCapabilities":capabilities}})
    elif meth == "session/new":
        assert not resume, "expected session/resume instead of session/new"
        send({"jsonrpc":"2.0","id":i,"result":{"sessionId":"s1"}})
    elif meth == "session/resume":
        assert resume and m["params"]["sessionId"] == "s1"
        send({"jsonrpc":"2.0","id":i,"result":{}})
    elif meth == "session/prompt":
        text = m["params"]["prompt"][0]["text"]
        if text in ("quiet", "silent"):
            call = lambda kind, **kw: send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":dict(sessionUpdate=kind, toolCallId="c", title="Сборка", **kw)}})
            if text == "quiet": call("tool_call", status="in_progress")
            time.sleep(2.5)
            if text == "quiet": call("tool_call_update", status="completed")
            send({"jsonrpc":"2.0","id":i,"result":{"stopReason":"end_turn"}})
            continue
        if text == "hang":
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","title":"Ждём отмены"}}})
            if sys.argv[1:]:
                subprocess.Popen(sys.argv[2:], env=dict(os.environ, MECODE_TEST_TICKER=sys.argv[1]),
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            assert json.loads(sys.stdin.readline()).get("method") == "session/cancel"
            send({"jsonrpc":"2.0","id":901,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"title":"Правка после отмены"},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}})
            reply = json.loads(sys.stdin.readline())
            assert reply["id"] == 901 and reply["result"]["outcome"]["outcome"] == "cancelled"
            open(sys.argv[0] + ".cancelled", "w").write("1")
            send({"jsonrpc":"2.0","id":i,"result":{"stopReason":"cancelled"}})
            continue
        send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"tool_call","title":"Правка"}}})
        send({"jsonrpc":"2.0","id":900,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"title":"Правка"},"options":[{"optionId":"y","name":"Да","kind":"allow_once"},{"optionId":"n","name":"Нет","kind":"reject_once"}]}})
        reply = json.loads(sys.stdin.readline())
        picked = reply["result"]["outcome"]["optionId"]
        for part in ["Ответ: ", text, " / ", picked]:
            send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":part}}}})
        send({"jsonrpc":"2.0","id":i,"result":{"stopReason":"end_turn"}})
"#;

    #[tokio::test]
    async fn cancel_sends_session_cancel_and_stops() {
        let dir = std::env::temp_dir().join(format!("mecode-acp-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("mock.py");
        std::fs::write(&script, MOCK).unwrap();
        let cfg = AcpConfig {
            bin: if cfg!(windows) { "python".into() } else { "python3".into() },
            args: vec!["-X".into(), "utf8".into(), "-I".into(), script.to_string_lossy().into_owned()],
            env: vec![],
            mcp_servers: vec![],
        };
        let spec = AcpTurn { workspace: dir.clone(), session: None, prompt: "hang".into(), allow_tools: true };
        let (tx, mut rx) = tokio::sync::mpsc::channel(256);
        let cancel = CancellationToken::new();
        let trigger = cancel.clone();
        let observe = async {
            let mut events = Vec::new();
            while let Some(event) = rx.recv().await {
                if event == AgentEvent::Activity("Ждём отмены".into()) {
                    trigger.cancel();
                }
                events.push(event);
            }
            events
        };
        let (result, events) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(run_turn(&cfg, spec, tx, cancel), observe)
        }).await.expect("ACP не завершился после отмены");
        match result {
            Ok(()) => {
                assert!(events.contains(&AgentEvent::Activity("Отменено: Правка после отмены".into())));
                assert!(std::path::Path::new(&format!("{}.cancelled", script.display())).exists());
            }
            Err(error) if error.to_string().contains("не удалось запустить") => {}
            Err(error) => panic!("{error:#}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Папка с имитацией агента и её запуск.
    fn mock(name: &str) -> (PathBuf, AcpConfig) {
        let dir = std::env::temp_dir().join(format!("mecode-acp-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("mock.py");
        std::fs::write(&script, MOCK).unwrap();
        let cfg = AcpConfig {
            bin: if cfg!(windows) { "python".into() } else { "python3".into() },
            args: vec!["-X".into(), "utf8".into(), "-I".into(), script.to_string_lossy().into_owned()],
            env: vec![],
            mcp_servers: vec![],
        };
        (dir, cfg)
    }

    #[tokio::test]
    async fn silent_command_pauses_the_idle_limit() {
        for (prompt, finishes) in [("quiet", true), ("silent", false)] {
            let (dir, cfg) = mock(prompt);
            let spec = AcpTurn { workspace: dir.clone(), session: None, prompt: prompt.into(), allow_tools: true };
            let (tx, _rx) = tokio::sync::mpsc::channel(256);
            let result = run_turn_with_idle(&cfg, spec, tx, CancellationToken::new(), Duration::from_secs(1)).await;
            let _ = std::fs::remove_dir_all(&dir);
            match result {
                Ok(()) => assert!(finishes, "молчание без команды должно завершать ход"),
                Err(error) if error.to_string().contains("не удалось запустить") => return,
                Err(error) => assert!(!finishes && error.to_string().contains("не отвечал"), "{error:#}"),
            }
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn stop_ends_processes_started_by_the_agent() {
        use crate::process::ticker;
        let (dir, mut cfg) = mock("stop");
        let file = dir.join("ticker");
        cfg.args.extend([
            file.to_string_lossy().into_owned(),
            std::env::current_exe().unwrap().to_string_lossy().into_owned(),
            "--exact".into(), "process::ticker::run".into(), "--nocapture".into(),
        ]);
        let spec = AcpTurn { workspace: dir.clone(), session: None, prompt: "hang".into(), allow_tools: true };
        let (tx, _rx) = tokio::sync::mpsc::channel(256);
        let cancel = CancellationToken::new();
        let stop = async {
            ticker::started(&file).await;
            cancel.cancel();
        };
        let turn = run_turn(&cfg, spec, tx, cancel.clone());
        tokio::pin!(turn);
        let result = tokio::select! {
            result = &mut turn => result,
            () = stop => turn.await,
        };
        match result {
            Ok(()) => {}
            // Python не установлен: тест нельзя выполнить на этой машине.
            Err(error) if error.to_string().contains("не удалось запустить") => return,
            Err(error) => panic!("{error:#}"),
        }
        assert!(ticker::ended(&file).await, "команда агента пережила «Стоп»");
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn run_mock(allow: bool, resume: bool) -> Option<Vec<AgentEvent>> {
        let dir = std::env::temp_dir().join(format!("mecode-acp-{}-{allow}-{resume}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("mock.py");
        std::fs::write(&script, MOCK).unwrap();
        let mut cfg = AcpConfig {
            bin: if cfg!(windows) { "python".into() } else { "python3".into() },
            args: vec!["-X".into(), "utf8".into(), "-I".into(), script.to_string_lossy().into_owned()],
            env: vec![],
            mcp_servers: vec![],
        };
        if resume {
            cfg.args.push("resume".into());
        }
        let spec = AcpTurn { workspace: dir.clone(), session: resume.then(|| "s1".into()), prompt: "привет".into(), allow_tools: allow };
        let (tx, mut rx) = tokio::sync::mpsc::channel(256);
        let result = run_turn(&cfg, spec, tx, CancellationToken::new()).await;
        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        let _ = std::fs::remove_dir_all(&dir);
        match result {
            Ok(()) => Some(events),
            // Python не установлен: тест нельзя выполнить на этой машине.
            Err(error) if error.to_string().contains("не удалось запустить") => None,
            Err(error) => panic!("{error:#}"),
        }
    }

    #[tokio::test]
    async fn runs_a_full_turn_against_a_mock_agent() {
        let Some(events) = run_mock(true, false).await else { return };
        assert_eq!(events[0], AgentEvent::Session("s1".into()));
        assert!(events.contains(&AgentEvent::Activity("Правка".into())));
        assert!(events.contains(&AgentEvent::Activity("Разрешено: Правка".into())));
        assert_eq!(events.last(), Some(&AgentEvent::Text("Ответ: привет / y".into())));
    }

    #[tokio::test]
    async fn rejects_tool_requests_when_not_allowed() {
        let Some(events) = run_mock(false, false).await else { return };
        assert!(events.contains(&AgentEvent::Activity("Отклонено: Правка".into())));
        assert_eq!(events.last(), Some(&AgentEvent::Text("Ответ: привет / n".into())));
    }

    #[tokio::test]
    async fn resumes_an_agent_without_history_replay() {
        let Some(events) = run_mock(false, true).await else { return };
        assert_eq!(events.first(), Some(&AgentEvent::Session("s1".into())));
        assert_eq!(events.last(), Some(&AgentEvent::Text("Ответ: привет / n".into())));
    }

    /// Ручная проверка на настоящем агенте: MECODE_ACP_BIN и MECODE_ACP_ARGS (через пробел).
    #[tokio::test]
    #[ignore]
    async fn live_agent_turn() -> anyhow::Result<()> {
        let bin = std::env::var("MECODE_ACP_BIN").expect("MECODE_ACP_BIN");
        let args = std::env::var("MECODE_ACP_ARGS").unwrap_or_default().split_whitespace().map(String::from).collect();
        let dir = std::env::temp_dir().join(format!("mecode-acp-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let cfg = AcpConfig { bin, args, env: vec![], mcp_servers: vec![] };
        let result = async {
            let mut session = None;
            for prompt in ["Ответь одним словом: ок.", "Ответь одним словом: продолжено."] {
                let spec = AcpTurn {
                    workspace: dir.clone(),
                    session: session.clone(),
                    prompt: format!("{prompt} Ничего не редактируй и не запускай."),
                    allow_tools: false,
                };
                let (tx, mut rx) = tokio::sync::mpsc::channel(256);
                tokio::time::timeout(Duration::from_secs(120), run_turn(&cfg, spec, tx, CancellationToken::new())).await??;
                let mut reported_session = None;
                let mut streamed = String::new();
                let mut answer = None;
                while let Ok(event) = rx.try_recv() {
                    println!("EVENT {event:?}");
                    match event {
                        AgentEvent::Session(id) => reported_session = Some(id),
                        AgentEvent::Delta(text) => streamed.push_str(&text),
                        AgentEvent::Text(text) => answer = Some(text),
                        AgentEvent::Error(error) => bail!("{error}"),
                        _ => {}
                    }
                }
                let id = reported_session.filter(|id| !id.is_empty()).context("агент не сообщил ID сессии")?;
                anyhow::ensure!(!streamed.trim().is_empty(), "агент не прислал потоковый ответ");
                anyhow::ensure!(answer.as_deref() == Some(streamed.as_str()), "итоговый ответ отличается от потока");
                if let Some(previous) = &session {
                    anyhow::ensure!(&id == previous, "агент открыл новую сессию вместо продолжения {previous}");
                }
                session = Some(id);
            }
            Ok(())
        }.await;
        let _ = std::fs::remove_dir_all(&dir);
        result
    }
}
