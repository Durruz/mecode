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
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use super::{AgentEvent, clip};

const PROTOCOL_VERSION: u64 = 1;
const SETUP_TIMEOUT: Duration = Duration::from_secs(60);
const CANCEL_GRACE: Duration = Duration::from_secs(5);

/// Как запустить ACP-агента.
#[derive(Clone, Debug, Default)]
pub struct AcpConfig {
    pub bin: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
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
fn permission_outcome(params: &Value, allow: bool) -> (Value, String) {
    let title = params["toolCall"]["title"].as_str().unwrap_or("действие");
    let options = params["options"].as_array().cloned().unwrap_or_default();
    let wanted: &[&str] = if allow { &["allow_once", "allow_always"] } else { &["reject_once", "reject_always"] };
    let chosen = wanted
        .iter()
        .find_map(|kind| options.iter().find(|o| o["kind"].as_str() == Some(kind)))
        .and_then(|o| o["optionId"].as_str());
    match chosen {
        Some(id) => (
            json!({"outcome": {"outcome": "selected", "optionId": id}}),
            format!("{}: {}", if allow { "Разрешено" } else { "Отклонено" }, clip(title, 120)),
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
    match update["sessionUpdate"].as_str() {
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
            vec![AgentEvent::Activity(format!("Не удалось: {}", clip(title, 140)))]
        }
        Some("usage_update") => {
            let used = update["used"].as_u64();
            let window = update["size"].as_u64();
            if used.is_some() || window.is_some() { vec![AgentEvent::Context { used, window }] } else { vec![] }
        }
        _ => vec![],
    }
}

struct Session<'a, R> {
    rpc: Rpc,
    lines: Lines<R>,
    tx: &'a UnboundedSender<AgentEvent>,
    allow_tools: bool,
    message: String,
}

impl<R: AsyncBufRead + Unpin> Session<'_, R> {
    /// Читает строки, пока не придёт ответ на `wait_id`. Уведомления и запросы агента обрабатываются.
    /// `collect = false` отбрасывает `session/update` (история при `session/load`).
    async fn pump(&mut self, wait_id: u64, collect: bool) -> anyhow::Result<Value> {
        loop {
            let Some(line) = self.lines.next_line().await? else {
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
                        for event in update_events(&value["params"]["update"], &mut self.message) {
                            let _ = self.tx.send(event);
                        }
                    }
                }
                (Some("session/request_permission"), Some(id)) => {
                    let (outcome, note) = permission_outcome(&value["params"], self.allow_tools);
                    let _ = self.tx.send(AgentEvent::Activity(note));
                    self.rpc.respond(id, outcome).await?;
                }
                (Some(_), Some(id)) => self.rpc.fail(id, -32601, "Метод не поддерживается клиентом").await?,
                (Some(_), None) => {}
                (None, Some(id)) if id.as_u64() == Some(wait_id) => {
                    if let Some(error) = value.get("error") {
                        let text = error["message"].as_str().unwrap_or("неизвестная ошибка");
                        bail!("агент вернул ошибку: {text}");
                    }
                    return Ok(value["result"].clone());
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
        tokio::select! {
            _ = cancel.cancelled() => Ok(None),
            r = tokio::time::timeout(SETUP_TIMEOUT, self.pump(id, collect)) => {
                Ok(Some(r.map_err(|_| anyhow::anyhow!("агент не ответил на {method}"))??))
            }
        }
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
        let can_load = init["agentCapabilities"]["loadSession"].as_bool().unwrap_or(false);

        let session = match spec.session.as_deref().filter(|_| can_load) {
            Some(existing) => {
                let params = json!({"sessionId": existing, "cwd": cwd, "mcpServers": []});
                if self.setup("session/load", params, false, cancel).await?.is_none() {
                    return Ok(());
                }
                existing.to_string()
            }
            None => {
                let Some(created) = self.setup("session/new", json!({"cwd": cwd, "mcpServers": []}), false, cancel).await?
                else {
                    return Ok(());
                };
                created["sessionId"].as_str().context("агент не вернул sessionId")?.to_string()
            }
        };
        let _ = self.tx.send(AgentEvent::Session(session.clone()));

        let id = self
            .rpc
            .request("session/prompt", json!({"sessionId": session, "prompt": [{"type": "text", "text": spec.prompt}]}))
            .await?;
        let answer = {
            let work = self.pump(id, true);
            tokio::pin!(work);
            tokio::select! {
                r = &mut work => Some(r?),
                _ = cancel.cancelled() => None,
            }
        };
        let Some(answer) = answer else {
            // Просим агента остановиться и ждём недолго: часть ответа уже получена.
            let _ = self.rpc.notify("session/cancel", json!({"sessionId": session})).await;
            let _ = tokio::time::timeout(CANCEL_GRACE, self.pump(id, true)).await;
            return Ok(());
        };
        let reason = match answer["stopReason"].as_str() {
            Some("end_turn") | Some("cancelled") | None => return Ok(()),
            Some("max_tokens") => "достигнут лимит токенов".to_string(),
            Some("max_turn_requests") => "достигнут лимит шагов".to_string(),
            Some("refusal") => "агент отказался продолжать".to_string(),
            Some(other) => other.to_string(),
        };
        let _ = self.tx.send(AgentEvent::Error(format!("Агент остановился: {reason}")));
        Ok(())
    }
}

pub async fn run_turn(
    cfg: &AcpConfig,
    spec: AcpTurn,
    tx: UnboundedSender<AgentEvent>,
    cancel: CancellationToken,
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
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        cmd.spawn()
    };
    let mut started = spawn(&cfg.bin);
    // Скрипты npm на Windows лежат как `имя.cmd`: пробуем его, если голое имя не найдено.
    if cfg!(windows)
        && started.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        && !cfg.bin.contains(['.', '/', '\\'])
    {
        started = spawn(&format!("{}.cmd", cfg.bin));
    }
    let mut child = started
        .with_context(|| format!("не удалось запустить `{}`: установлен ли он и есть ли в PATH?", cfg.bin))?;
    let rpc = Rpc { stdin: child.stdin.take().context("нет stdin")?, next_id: 0 };
    let lines = BufReader::new(child.stdout.take().context("нет stdout")?).lines();
    let mut session = Session { rpc, lines, tx: &tx, allow_tools: spec.allow_tools, message: String::new() };

    let result = session.drive(&spec, &cancel).await;
    if !session.message.is_empty() {
        let _ = tx.send(AgentEvent::Text(std::mem::take(&mut session.message)));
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
        assert_eq!(permission_outcome(&params, true).0["outcome"]["optionId"], "o");
        assert_eq!(permission_outcome(&params, false).0["outcome"]["optionId"], "r");
        let none = json!({"options": [{"optionId": "a", "kind": "allow_always"}]});
        assert_eq!(permission_outcome(&none, false).0["outcome"]["outcome"], "cancelled");
    }

    const MOCK: &str = r#"
import json, sys
def send(o): sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw)
    meth = m.get("method"); i = m.get("id")
    if meth == "initialize":
        send({"jsonrpc":"2.0","id":i,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":False}}})
    elif meth == "session/new":
        send({"jsonrpc":"2.0","id":i,"result":{"sessionId":"s1"}})
    elif meth == "session/prompt":
        text = m["params"]["prompt"][0]["text"]
        if text == "hang":
            for raw2 in sys.stdin:
                if json.loads(raw2).get("method") == "session/cancel":
                    open(sys.argv[0] + ".cancelled", "w").write("1")
                    send({"jsonrpc":"2.0","id":i,"result":{"stopReason":"cancelled"}})
                    break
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
        };
        let spec = AcpTurn { workspace: dir.clone(), session: None, prompt: "hang".into(), allow_tools: false };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let trigger = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(800)).await;
            trigger.cancel();
        });
        let started = std::time::Instant::now();
        match run_turn(&cfg, spec, tx, cancel).await {
            Ok(()) => {
                assert!(started.elapsed() < Duration::from_secs(4));
                assert!(matches!(rx.try_recv(), Ok(AgentEvent::Session(_))));
                assert!(std::path::Path::new(&format!("{}.cancelled", script.display())).exists());
            }
            Err(error) if error.to_string().contains("не удалось запустить") => {}
            Err(error) => panic!("{error:#}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn run_mock(allow: bool) -> Option<Vec<AgentEvent>> {
        let dir = std::env::temp_dir().join(format!("mecode-acp-{}-{allow}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("mock.py");
        std::fs::write(&script, MOCK).unwrap();
        let cfg = AcpConfig {
            bin: if cfg!(windows) { "python".into() } else { "python3".into() },
            args: vec!["-X".into(), "utf8".into(), "-I".into(), script.to_string_lossy().into_owned()],
            env: vec![],
        };
        let spec = AcpTurn { workspace: dir.clone(), session: None, prompt: "привет".into(), allow_tools: allow };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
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
        let Some(events) = run_mock(true).await else { return };
        assert_eq!(events[0], AgentEvent::Session("s1".into()));
        assert!(events.contains(&AgentEvent::Activity("Правка".into())));
        assert!(events.contains(&AgentEvent::Activity("Разрешено: Правка".into())));
        assert_eq!(events.last(), Some(&AgentEvent::Text("Ответ: привет / y".into())));
    }

    #[tokio::test]
    async fn rejects_tool_requests_when_not_allowed() {
        let Some(events) = run_mock(false).await else { return };
        assert!(events.contains(&AgentEvent::Activity("Отклонено: Правка".into())));
        assert_eq!(events.last(), Some(&AgentEvent::Text("Ответ: привет / n".into())));
    }

    /// Ручная проверка на настоящем агенте: MECODE_ACP_BIN и MECODE_ACP_ARGS (через пробел).
    #[tokio::test]
    #[ignore]
    async fn live_agent_turn() {
        let bin = std::env::var("MECODE_ACP_BIN").expect("MECODE_ACP_BIN");
        let args = std::env::var("MECODE_ACP_ARGS").unwrap_or_default().split_whitespace().map(String::from).collect();
        let dir = std::env::temp_dir().join(format!("mecode-acp-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = AcpConfig { bin, args, env: vec![] };
        let spec = AcpTurn {
            workspace: dir.clone(),
            session: None,
            prompt: "Ответь одним словом: ок. Ничего не редактируй и не запускай.".into(),
            allow_tools: false,
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let result = tokio::time::timeout(Duration::from_secs(120), run_turn(&cfg, spec, tx, CancellationToken::new())).await;
        while let Ok(event) = rx.try_recv() {
            println!("EVENT {event:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
        println!("RESULT {result:?}");
        result.unwrap().unwrap();
    }
}
