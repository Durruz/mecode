//! Встроенное ядро Microsoft FreeHand. Профиль хранит ID моделей, а не путь к внешней команде.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, ensure};
use serde_json::{Value, json};
use tokio::process::Command;
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

use super::{AgentEvent, Permission, TurnSpec, run_jsonl};
use crate::tokens::TurnUsage;

mod bridge;

pub const PROFILE: &str = "mecode:freehand";

fn resources() -> anyhow::Result<PathBuf> {
    let mut path = std::env::current_exe()?;
    path.pop();
    // Tauri places resources in <prefix>/lib/mecode, also inside an AppDir.
    #[cfg(target_os = "linux")]
    if path.ends_with("bin") && !path.join("freehand/runner.py").is_file() {
        path.pop();
        path.push("lib/mecode");
    }
    path.push("freehand");
    #[cfg(debug_assertions)]
    if !path.join("runner.py").is_file() {
        path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/freehand");
    }
    ensure!(path.join("runner.py").is_file(), "Не найдено ядро FreeHand. Переустановите Mecode.");
    Ok(path)
}

fn command(data: &Path, mode: &str) -> anyhow::Result<Command> {
    let root = resources()?;
    let mut cmd = Command::new(if cfg!(windows) { "python.exe" } else { "python3" });
    cmd.args(["-I", "-B", "-X", "utf8"]).arg(root.join("runner.py")).arg(mode)
        .current_dir(root).env("FREEHAND_HOME", std::path::absolute(data)?.join("freehand"))
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    Ok(cmd)
}

/// Проверка окружения без запроса к модели. OAuth запускается только по нажатию кнопки.
pub async fn setup(data: &Path, login: bool) -> anyhow::Result<Value> {
    query(command(data, if login { "login" } else { "status" })?, if login { 200 } else { 15 }).await
}

/// Данные авторизации остаются в Python. Для шлюза используется только его собственный ключ.
pub async fn models(data: &Path, env: Vec<(String, String)>) -> anyhow::Result<Value> {
    let mut cmd = command(data, "models")?;
    for (name, value) in env {
        if matches!(name.to_ascii_uppercase().as_str(), "OPENAI_API_KEY" | "MECODE_FREEHAND_CHAT_URL" | "MECODE_FREEHAND_API_KEY") {
            cmd.env(name, value);
        }
    }
    // Не обрываем ротацию токена ChatGPT (тайм-аут 60 с) при получении каталога.
    bridge::catalog(&query(cmd, 80).await?)
}

async fn query(mut cmd: Command, seconds: u64) -> anyhow::Result<Value> {
    let timeout = Duration::from_secs(seconds);
    let output = tokio::time::timeout(timeout, cmd.stdin(Stdio::null()).output()).await
        .context("FreeHand не ответил вовремя")?.context("Для FreeHand нужен Python 3.10+ в PATH")?;
    ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr).trim());
    serde_json::from_slice(&output.stdout).context("Не удалось проверить FreeHand. Установите Python 3.10+, Git и Bash.")
}

pub(crate) async fn run(
    data: &Path, models: &[String], spec: TurnSpec, tuning: &super::tuning::Tuning, gate: &crate::pace::Gate, tx: Sender<AgentEvent>, cancel: CancellationToken,
) -> anyhow::Result<()> {
    ensure!(spec.settings.permission == Permission::Full,
        "FreeHand выполняет команды без песочницы. Для доверенного проекта выберите «Полный доступ» в чате. В режиме плана запуск недоступен.");
    // В профиле сохраняются модель по умолчанию и ручные ID, а не весь каталог аккаунта.
    let model = if spec.settings.model.is_empty() {
        models.first().context("Укажите модель в настройках FreeHand")?
    } else {
        &spec.settings.model
    };
    let request = json!({
        "mcp": bridge::mcp(&spec.mcp_servers), "pace": gate.request(), "tuning": tuning.request(),
        "plan_window": bridge::plan_window(model),
        "workspace": std::path::absolute(&spec.workspace)?, "session": spec.session, "model": model, "effort": spec.settings.effort,
        "prompt": format!("{}\n\n{}", spec.system, spec.prompt), "images": spec.images,
    });
    let mut cmd = command(data, "turn")?;
    for (key, value) in &spec.env {
        if !key.to_ascii_uppercase().starts_with("FREEHAND_") {
            cmd.env(key, value);
        }
    }
    run_jsonl(cmd, request.to_string(), events, &tx, cancel, spec.launch_retries).await
}

fn events(event: Value) -> Vec<AgentEvent> {
    let text = || event["text"].as_str().unwrap_or_default().to_owned();
    let count = |key: &str| event[key].as_u64().unwrap_or_default();
    match event["type"].as_str() {
        Some("session") => event["id"].as_str().map(|id| AgentEvent::Session(id.into())).into_iter().collect(),
        Some("tool_start") => bridge::tool_start(&event),
        Some("shell_end") => vec![bridge::shell_end(event["text"].as_str().unwrap_or_default())],
        Some("pace") => vec![crate::pace::waiting(count("until"), count("refused"))],
        Some("retry") => {
            let wait = event["wait_s"].as_f64().unwrap_or_default();
            vec![AgentEvent::Activity(format!("FreeHand: повтор запроса через {wait:.1} с"))]
        }
        Some("transcript_edit" | "compaction_start") => vec![AgentEvent::Activity("FreeHand: обновление контекста".into())],
        Some("delta") => vec![AgentEvent::Delta(text())],
        Some("text") => vec![AgentEvent::Text(text())],
        Some("error") => vec![AgentEvent::Error(text())],
        Some("usage") => {
            let read = count("cached_tokens");
            let write = count("cache_write_tokens");
            vec![AgentEvent::Context { used: event["used"].as_u64(), window: event["window"].as_u64() }, AgentEvent::Usage(TurnUsage {
                input_tokens: count("input_tokens").saturating_sub(read).saturating_sub(write),
                cache_read_tokens: read, cache_write_tokens: write, output_tokens: count("output_tokens"),
                model: event["model"].as_str().map(str::to_owned), ..Default::default()
            })]
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freehand_reports_cached_input_only_once() {
        let result = events(json!({"type":"usage", "input_tokens":50, "cached_tokens":20, "cache_write_tokens":9,
                                   "used":40, "model":"demo", "output_tokens":10}));
        assert_eq!(result[0], AgentEvent::Context { used: Some(40), window: None });
        let AgentEvent::Usage(ref usage) = result[1] else { panic!() };
        assert_eq!(usage.input_tokens, 21);
        assert_eq!(usage.total_input(), 50);
        assert_eq!(usage.output_tokens, 10);
    }
}
