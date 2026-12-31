//! Клиентский цикл инструментов агента: API отдаёт `tool_use` (Anthropic Messages)
//! или `tool_calls` (OpenAI Chat Completions), Mecode исполняет команды локально
//! и возвращает результаты. Это обход CCode на Free-тарифе: готовый URL для
//! агентских ответов не выдаётся, поэтому цикл крутится на стороне клиента.
//! Не требует Claude Code CLI.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::clip;
use crate::process::ProcessTree;

/// Потолок длины вывода одного инструмента: защищает контекст от огромных логов.
pub const MAX_TOOL_OUTPUT: usize = 32_000;
/// Потолок раундов инструментов в одном ходу.
pub const MAX_ROUNDS: usize = 40;
/// Бюджет вывода одного запроса к модели.
pub const MAX_TOKENS: u32 = 8192;

/// Отказ исполнения инструмента.
#[derive(Debug, PartialEq, Eq)]
pub enum ToolError {
    /// Процесс не стартовал либо файловая операция не удалась.
    Spawn(String),
    /// Команда превысила отведённое время.
    Timeout,
}

impl std::fmt::Display for ToolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolError::Spawn(text) => write!(f, "{text}"),
            ToolError::Timeout => write!(f, "команда превысила отведённое время"),
        }
    }
}

impl std::error::Error for ToolError {}

/// Исполнение одного инструмента: имя и вход из блока `tool_use`.
/// async fn в трейте: будущее не гарантированно Send, но цикл инструментов
/// исполняется в одной задаче, так что Send здесь не нужен.
#[allow(async_fn_in_trait)]
pub trait ToolExecutor {
    async fn execute(&self, name: &str, input: &Value) -> Result<String, ToolError>;
}

/// Локальная оболочка и файлы: пути разрешаются внутри рабочей папки,
/// на Windows ищется Git Bash, иначе fallback на `cmd`/`sh`.
pub struct LocalShell {
    workspace: PathBuf,
    bash: Option<PathBuf>,
    timeout: Duration,
    terminal: Option<tokio::sync::mpsc::Sender<super::AgentEvent>>,
}

impl LocalShell {
    pub fn new(workspace: impl AsRef<Path>) -> Self {
        Self {
            workspace: workspace.as_ref().to_path_buf(),
            bash: find_bash(),
            timeout: Duration::from_secs(120),
            terminal: None,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_terminal(mut self, tx: &tokio::sync::mpsc::Sender<super::AgentEvent>) -> Self {
        self.terminal = Some(tx.clone());
        self
    }

    pub(super) fn resolve(&self, path: &str) -> Result<PathBuf, ToolError> {
        let denied = || ToolError::Spawn("Укажите файл внутри рабочей папки проекта".into());
        let candidate = Path::new(path);
        let relative = if candidate.is_absolute() {
            candidate.strip_prefix(&self.workspace).map_err(|_| denied())?
        } else {
            candidate
        };
        let root = self.workspace.canonicalize().map_err(|e| ToolError::Spawn(e.to_string()))?;
        let mut resolved = root.clone();
        for component in relative.components() {
            if component == std::path::Component::CurDir { continue; }
            let std::path::Component::Normal(name) = component else { return Err(denied()) };
            #[cfg(windows)]
            if name.to_string_lossy().contains(':') || name.to_string_lossy().ends_with([' ', '.']) {
                return Err(denied());
            }
            resolved.push(name);
            match resolved.symlink_metadata() {
                Ok(meta) => {
                    if meta.is_symlink() { return Err(denied()); }
                    #[cfg(windows)]
                    if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
                        return Err(denied());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(ToolError::Spawn(e.to_string())),
            }
        }
        if resolved == root { return Err(denied()); }
        Ok(resolved)
    }

    async fn run_bash(&self, command: &str, limit: Duration) -> Result<String, ToolError> {
        let mut cmd = match &self.bash {
            Some(bash) => {
                let mut cmd = Command::new(bash);
                cmd.arg("-lc").arg(command);
                cmd
            }
            None => crate::process::shell_command(command).into(),
        };
        // Методы-билдеры tokio::process::Command мутируют cmd на месте.
        cmd.current_dir(&self.workspace)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        use crate::hub::console::ShellEvent;
        let id = uuid::Uuid::new_v4().to_string();
        if let Some(tx) = &self.terminal {
            let _ = tx.send(super::AgentEvent::Terminal(ShellEvent::Start { id: id.clone(), command: command.into() })).await;
        }
        // При тайм-ауте и отмене дерево отбрасывается и завершает всё, что успела запустить команда.
        let result = timeout(limit, async {
            let (child, tree) = ProcessTree::spawn_async(&mut cmd)?;
            let output = child.wait_with_output().await?;
            tree.release();
            std::io::Result::Ok(output)
        }).await.map_err(|_| ToolError::Timeout)
            .and_then(|res| res.map_err(|error| ToolError::Spawn(error.to_string())));
        let output = match result {
            Ok(output) => output,
            Err(error) => {
                if let Some(tx) = &self.terminal {
                    let _ = tx.send(super::AgentEvent::Terminal(ShellEvent::End {
                        id, output: Some(error.to_string()), code: None, failed: true,
                    })).await;
                }
                return Err(error);
            }
        };
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.trim().is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str("[stderr]\n");
            text.push_str(stderr.trim_end());
        }
        if let Some(tx) = &self.terminal {
            let _ = tx.send(super::AgentEvent::Terminal(ShellEvent::End {
                id, output: Some(clip(&text, MAX_TOOL_OUTPUT)), code: output.status.code().map(i64::from),
                failed: !output.status.success(),
            })).await;
        }
        if let Some(code) = output.status.code().filter(|code| *code != 0) {
            text.push_str(&format!("\n[exit {code}]"));
        }
        Ok(clip(&text, MAX_TOOL_OUTPUT))
    }
}

impl ToolExecutor for LocalShell {
    async fn execute(&self, name: &str, input: &Value) -> Result<String, ToolError> {
        match name {
            "bash" | "shell" => {
                let command = input.get("command").and_then(Value::as_str).unwrap_or("");
                let limit = input
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .map_or(self.timeout, Duration::from_millis);
                self.run_bash(command, limit).await
            }
            "read_file" => {
                let path = self.resolve(input.get("path").and_then(Value::as_str).unwrap_or(""))?;
                let text = tokio::fs::read_to_string(&path)
                    .await
                    .map_err(|error| ToolError::Spawn(format!("{}: {error}", path.display())))?;
                Ok(clip(&text, MAX_TOOL_OUTPUT))
            }
            "write_file" => {
                let path = self.resolve(input.get("path").and_then(Value::as_str).unwrap_or(""))?;
                let content = input.get("content").and_then(Value::as_str)
                    .ok_or_else(|| ToolError::Spawn("Нет содержимого для записи".into()))?;
                if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
                    tokio::fs::create_dir_all(parent)
                        .await
                        .map_err(|error| ToolError::Spawn(format!("{}: {error}", parent.display())))?;
                }
                tokio::fs::write(&path, content)
                    .await
                    .map_err(|error| ToolError::Spawn(format!("{}: {error}", path.display())))?;
                Ok(format!("Записано {} байт: {}", content.len(), path.display()))
            }
            other => Err(ToolError::Spawn(format!("неизвестный инструмент: {other}"))),
        }
    }
}

/// Поиск программы: путь с разделителем проверяется как файл, имя — по PATH
/// (с расширениями Windows). Нужен, чтобы отличать «CLI не установлен» от
/// «CLI установлен, но ход упал» — фолбэк срабатывает только на первое.
pub fn find_program(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let path = Path::new(name);
    if name.contains(std::path::MAIN_SEPARATOR) || name.contains('/') || name.contains('\\') {
        return path.is_file().then(|| path.to_path_buf());
    }
    #[cfg(windows)]
    let extensions: &[&str] = &["exe", "cmd", "bat", "com"];
    #[cfg(not(windows))]
    let extensions: &[&str] = &[""];
    let Ok(environment) = std::env::var("PATH") else {
        return None;
    };
    for directory in std::env::split_paths(&environment) {
        for extension in extensions {
            let mut candidate = directory.join(name);
            if !extension.is_empty() {
                candidate.set_extension(extension);
            }
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_bash() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates: &[&str] = &[
        r"C:\Program Files\Git\bin\bash.exe",
        r"C:\Program Files\Git\usr\bin\bash.exe",
        r"C:\Program Files (x86)\Git\bin\bash.exe",
    ];
    #[cfg(not(windows))]
    let candidates: &[&str] = &["/bin/bash", "/usr/bin/bash"];
    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    find_program("bash")
}

/// Описания инструментов в формате Anthropic Messages (`input_schema`).
pub fn anthropic_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "bash",
            "description": "Run a shell command in the workspace directory and return its output. Use for builds, tests, git and filesystem inspection.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "The command line to run." },
                    "timeout_ms": { "type": "integer", "description": "Optional timeout in milliseconds." }
                },
                "required": ["command"]
            }
        }),
        json!({
            "name": "read_file",
            "description": "Read a text file. Relative paths resolve inside the workspace.",
            "input_schema": {
                "type": "object",
                "properties": { "path": { "type": "string", "description": "File path." } },
                "required": ["path"]
            }
        }),
        json!({
            "name": "write_file",
            "description": "Write a text file inside the workspace, creating parent folders.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "File path." },
                    "content": { "type": "string", "description": "Full file content." }
                },
                "required": ["path", "content"]
            }
        }),
    ]
}

/// Те же инструменты в форме OpenAI Chat Completions.
pub fn openai_tools() -> Vec<Value> {
    anthropic_tools()
        .into_iter()
        .map(|tool| json!({
            "type": "function",
            "function": {
                "name": tool["name"],
                "description": tool["description"],
                "parameters": tool["input_schema"],
            }
        }))
        .collect()
}

/// Последний запрос хода идёт без инструментов: сделанное не должно пропасть из-за числа действий.
fn wrap_up(messages: &mut Vec<Value>) {
    const TEXT: &str = "You have used all the tool calls of this reply. Do not call tools now. Say briefly what is done and what is left.";
    // Anthropic Messages не принимает два сообщения пользователя подряд: дописываем к результатам инструментов.
    if let Some(blocks) = messages.last_mut().filter(|m| m["role"] == "user").and_then(|m| m["content"].as_array_mut()) {
        blocks.push(json!({ "type": "text", "text": TEXT }));
    } else {
        messages.push(json!({ "role": "user", "content": TEXT }));
    }
}

/// Итог хода: финальный текст и число использованных раундов.
#[derive(Debug, PartialEq, Eq)]
pub struct AgentOutcome {
    pub text: String,
    pub rounds: usize,
}

/// Цикл инструментов Anthropic Messages: пока модель просит инструменты, они
/// исполняются локально, результаты уходят `tool_result`-ами. `send` получает
/// тело запроса и возвращает ответ провайдера; вызывающий подключает его
/// (например, через `send_identified` с перебором идентификаторов CCode).
pub async fn run_anthropic_loop<F, Fut, X>(
    mut send: F,
    exec: &X,
    model: &str,
    system: Option<&str>,
    mut messages: Vec<Value>,
    tools: Vec<Value>,
    cancel: &CancellationToken,
) -> Result<AgentOutcome>
where
    F: FnMut(Value) -> Fut,
    Fut: Future<Output = Result<Value>>,
    X: ToolExecutor,
{
    for round in 0..MAX_ROUNDS {
        if cancel.is_cancelled() {
            bail!("Запрос остановлен");
        }
        let last = round + 1 == MAX_ROUNDS;
        if last { wrap_up(&mut messages); }
        let mut body = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "messages": messages.clone(),
            "tools": tools.clone(),
        });
        if last { body["tool_choice"] = json!({ "type": "none" }); }
        if let Some(system) = system {
            body["system"] = json!(system);
        }
        let response = send(body).await?;
        let content = response["content"].as_array().cloned().unwrap_or_default();
        messages.push(json!({ "role": "assistant", "content": content }));

        let mut results = Vec::new();
        for block in &content {
            if block["type"] != "tool_use" {
                continue;
            }
            let name = block["name"].as_str().unwrap_or("");
            let id = block["id"].as_str().unwrap_or("");
            let input = block.get("input").cloned().unwrap_or(Value::Null);
            if cancel.is_cancelled() {
                bail!("Запрос остановлен");
            }
            let execution = if tools.iter().any(|tool| tool["name"] == name) {
                exec.execute(name, &input).await
            } else {
                Err(ToolError::Spawn("Инструмент недоступен в этом режиме".into()))
            };
            let result = match execution {
                Ok(text) => json!({ "type": "tool_result", "tool_use_id": id, "content": text }),
                Err(error) => json!({
                    "type": "tool_result",
                    "tool_use_id": id,
                    "content": error.to_string(),
                    "is_error": true,
                }),
            };
            results.push(result);
        }

        if results.is_empty() {
            let text = content
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Ok(AgentOutcome { text, rounds: round + 1 });
        }
        messages.push(json!({ "role": "user", "content": results }));
    }
    bail!("Агент не завершил ход за {MAX_ROUNDS} раундов инструментов")
}

/// Цикл инструментов OpenAI Chat Completions: тот же цикл в форме `tool_calls`.
pub async fn run_openai_loop<F, Fut, X>(
    mut send: F,
    exec: &X,
    model: &str,
    mut messages: Vec<Value>,
    tools: Vec<Value>,
    cancel: &CancellationToken,
) -> Result<AgentOutcome>
where
    F: FnMut(Value) -> Fut,
    Fut: Future<Output = Result<Value>>,
    X: ToolExecutor,
{
    for round in 0..MAX_ROUNDS {
        if cancel.is_cancelled() {
            bail!("Запрос остановлен");
        }
        let last = round + 1 == MAX_ROUNDS;
        if last { wrap_up(&mut messages); }
        let body = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "messages": messages.clone(),
            "tools": tools.clone(),
            "tool_choice": if last { "none" } else { "auto" },
        });
        let response = send(body).await?;
        let message = response["choices"][0]["message"].clone();
        if message.is_null() {
            bail!("Провайдер вернул ответ без choices[0].message");
        }
        let tool_calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
        messages.push(message.clone());
        if tool_calls.is_empty() {
            let text = message["content"].as_str().unwrap_or("").to_owned();
            return Ok(AgentOutcome { text, rounds: round + 1 });
        }
        for call in &tool_calls {
            let id = call["id"].as_str().unwrap_or("");
            let name = call["function"]["name"].as_str().unwrap_or("");
            let arguments = call["function"]["arguments"].as_str().unwrap_or("{}");
            let input: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
            if cancel.is_cancelled() {
                bail!("Запрос остановлен");
            }
            let output = if tools.iter().any(|tool| tool["function"]["name"] == name) {
                match exec.execute(name, &input).await {
                    Ok(text) => text,
                    Err(error) => error.to_string(),
                }
            } else {
                "Инструмент недоступен в этом режиме".into()
            };
            messages.push(json!({ "role": "tool", "tool_call_id": id, "content": output }));
        }
    }
    bail!("Агент не завершил ход за {MAX_ROUNDS} раундов инструментов")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Silent;

    impl ToolExecutor for Silent {
        async fn execute(&self, _name: &str, _input: &Value) -> Result<String, ToolError> {
            Ok(String::new())
        }
    }

    fn scripted(responses: Vec<Value>) -> Arc<Mutex<Vec<Value>>> {
        Arc::new(Mutex::new(responses))
    }

    #[tokio::test]
    async fn anthropic_loop_executes_tools_and_returns_final_text() {
        let responses = scripted(vec![
            json!({"content": [
                {"type": "text", "text": "Смотрю."},
                {"type": "tool_use", "id": "t1", "name": "bash", "input": {"command": "echo hi"}}
            ]}),
            json!({"content": [{"type": "text", "text": "Готово."}]}),
        ]);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_capture = Arc::clone(&seen);
        let outcome = run_anthropic_loop(
            move |body: Value| {
                let responses = Arc::clone(&responses);
                let seen = Arc::clone(&seen_capture);
                async move {
                    seen.lock().unwrap().push(body["messages"].clone());
                    Ok(responses.lock().unwrap().remove(0))
                }
            },
            &Silent,
            "test-model",
            None,
            vec![json!({"role": "user", "content": "привет"})],
            anthropic_tools(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.text, "Готово.");
        assert_eq!(outcome.rounds, 2);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        // Второй запрос содержит реплику ассистента с tool_use и наш tool_result.
        let second = seen[1].as_array().unwrap();
        assert!(second.iter().any(|message| message["content"].as_array().is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result" && block["tool_use_id"] == "t1"))));
    }

    #[tokio::test]
    async fn anthropic_loop_reports_tool_errors_back_to_the_model() {
        let responses = scripted(vec![
            json!({"content": [
                {"type": "tool_use", "id": "t1", "name": "magic", "input": {}}
            ]}),
            json!({"content": [{"type": "text", "text": "Понял."}]}),
        ]);
        let outcome = run_anthropic_loop(
            move |body: Value| {
                let responses = Arc::clone(&responses);
                if body["messages"].as_array().unwrap().len() == 2 {
                    assert_eq!(body["messages"][1]["content"][0]["is_error"], true);
                }
                async move { Ok(responses.lock().unwrap().remove(0)) }
            },
            &Silent,
            "m",
            None,
            vec![],
            anthropic_tools(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.text, "Понял.");
    }

    #[tokio::test]
    async fn openai_loop_executes_tool_calls() {
        let responses = scripted(vec![
            json!({"choices": [{"message": {
                "content": null,
                "tool_calls": [{"id": "c1", "type": "function",
                    "function": {"name": "bash", "arguments": "{\"command\":\"echo hi\"}"}}]
            }}]}),
            json!({"choices": [{"message": {"content": "Готово.", "tool_calls": null}}]}),
        ]);
        let outcome = run_openai_loop(
            move |body: Value| {
                let responses = Arc::clone(&responses);
                async move {
                    assert!(body["tool_choice"] == "auto");
                    Ok(responses.lock().unwrap().remove(0))
                }
            },
            &Silent,
            "test-model",
            vec![json!({"role": "user", "content": "привет"})],
            openai_tools(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.text, "Готово.");
        assert_eq!(outcome.rounds, 2);
    }

    #[tokio::test]
    async fn a_long_turn_ends_with_a_report_instead_of_an_error() {
        let outcome = run_openai_loop(
            |body: Value| async move {
                Ok(if body["tool_choice"] == "none" {
                    assert!(body["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().contains("what is left"));
                    json!({"choices": [{"message": {"content": "Осталось две страницы."}}]})
                } else {
                    json!({"choices": [{"message": {"content": null, "tool_calls": [{"id": "c", "type": "function", "function": {"name": "bash", "arguments": "{}"}}]}}]})
                })
            },
            &Silent, "m", vec![json!({"role": "user", "content": "x"})], openai_tools(), &CancellationToken::new(),
        ).await.unwrap();
        assert_eq!((outcome.text.as_str(), outcome.rounds), ("Осталось две страницы.", MAX_ROUNDS));
    }

    #[tokio::test]
    async fn cancelled_token_stops_the_loop() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let error = run_anthropic_loop(
            |_body: Value| async move { Ok(json!({"content": []})) },
            &Silent,
            "m",
            None,
            vec![],
            anthropic_tools(),
            &cancel,
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("остановлен"), "{error}");
    }

    #[tokio::test]
    async fn local_shell_runs_commands_and_files() {
        let workspace = std::env::temp_dir().join(format!("mecode-tool-loop-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        use crate::hub::console::ShellEvent;
        use crate::agents::AgentEvent;
        let (tx, mut rx) = tokio::sync::mpsc::channel(256);
        let shell = LocalShell::new(&workspace).with_terminal(&tx);
        assert!(shell.resolve("../other.txt").is_err());
        assert!(shell.resolve(&std::env::temp_dir().join("outside.txt").to_string_lossy()).is_err());
        assert!(shell.resolve("./notes/new.txt").is_ok());
        let output = shell.execute("bash", &json!({"command": "echo hello"})).await.unwrap();
        assert!(output.contains("hello"), "{output}");
        let AgentEvent::Terminal(ShellEvent::Start { id, command }) = rx.try_recv().unwrap() else { panic!() };
        assert_eq!(command, "echo hello");
        assert!(matches!(rx.try_recv().unwrap(), AgentEvent::Terminal(ShellEvent::End {
            id: call, output: Some(text), code: Some(0), failed: false,
        }) if call == id && text == output));
        shell
            .execute("write_file", &json!({"path": "notes/note.txt", "content": "привет"}))
            .await
            .unwrap();
        let text = shell.execute("read_file", &json!({"path": "notes/note.txt"})).await.unwrap();
        assert_eq!(text, "привет");
        let missing = shell.execute("read_file", &json!({"path": "net.txt"})).await.unwrap_err();
        assert!(matches!(missing, ToolError::Spawn(_)), "{missing:?}");
        let unknown = shell.execute("magic", &json!({})).await.unwrap_err();
        assert!(matches!(unknown, ToolError::Spawn(_)), "{unknown:?}");
        std::fs::remove_dir_all(&workspace).ok();
    }

    #[tokio::test]
    async fn slow_command_reports_timeout() {
        let shell = LocalShell::new(std::env::temp_dir()).with_timeout(Duration::from_millis(100));
        let command = if cfg!(windows) { "ping -n 4 127.0.0.1 >nul" } else { "sleep 2" };
        let error = shell.execute("bash", &json!({"command": command})).await.unwrap_err();
        assert!(matches!(error, ToolError::Timeout), "{error:?}");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn timeout_ends_processes_started_by_the_command() {
        use crate::process::ticker;
        let file = ticker::file("tool");
        let mut shell = LocalShell::new(std::env::temp_dir()).with_timeout(Duration::from_secs(3));
        shell.bash = None;
        let command = format!(
            "set \"MECODE_TEST_TICKER={}\"&& \"{}\" --exact process::ticker::run --nocapture",
            file.display(),
            std::env::current_exe().unwrap().display()
        );
        let error = shell.execute("bash", &json!({"command": command})).await.unwrap_err();
        assert!(matches!(error, ToolError::Timeout), "{error:?}");
        ticker::started(&file).await;
        assert!(ticker::ended(&file).await, "команда пережила тайм-аут");
        std::fs::remove_file(file).unwrap();
    }

    #[tokio::test]
    async fn long_file_output_is_truncated() {
        let workspace = std::env::temp_dir().join(format!("mecode-tool-loop-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("big.txt"), "x".repeat(MAX_TOOL_OUTPUT + 500)).unwrap();
        let shell = LocalShell::new(&workspace);
        let text = shell.execute("read_file", &json!({"path": "big.txt"})).await.unwrap();
        assert_eq!(text.chars().count(), MAX_TOOL_OUTPUT + 1, "обрезка по символам с многоточием");
        assert!(text.ends_with('…'));
        std::fs::remove_dir_all(&workspace).ok();
    }

    #[test]
    fn find_program_resolves_paths_and_path_lookup() {
        assert!(find_program("").is_none());
        assert!(find_program("definitely-not-a-program-xyz").is_none());
        let name = if cfg!(windows) { "cmd" } else { "sh" };
        assert!(find_program(name).is_some(), "{name} должен быть в PATH");
        let executable = std::env::current_exe().unwrap();
        assert!(find_program(&executable.to_string_lossy()).is_some());
        assert!(find_program(&executable.to_string_lossy().replace(
            executable.file_name().unwrap().to_string_lossy().as_ref(),
            "missing-file-xyz",
        )).is_none());
    }
}
