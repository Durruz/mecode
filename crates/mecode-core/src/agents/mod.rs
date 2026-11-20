//! Запуск агентов через их CLI (`claude -p`, `codex exec`) с потоковым JSONL-выводом.
//! Работают по подпискам пользователя, API-ключи не нужны.

pub mod acp;
pub mod claude;
pub mod codex;
pub mod info;

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::model::{AgentId, AgentSettings, Limits};

/// Что агент сообщает во время хода.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    /// ID сессии CLI, чтобы следующий ход продолжил тот же разговор.
    Session(String),
    /// Кусок текста, который агент печатает сейчас (до готовой реплики `Text`).
    Delta(String),
    /// Реплика в чат.
    Text(String),
    /// Действие: команда, правка файла, инструмент.
    Activity(String),
    Error(String),
    /// Заполненность контекста; `None` = это поле не изменилось.
    Context { used: Option<u64>, window: Option<u64> },
    Limits(Limits),
}

/// Один ход агента.
#[derive(Clone, Debug)]
pub struct TurnSpec {
    pub agent: AgentId,
    pub workspace: PathBuf,
    /// Сессия для продолжения; `None` = новая.
    pub session: Option<String>,
    /// Новые сообщения чата, оформленные для агента.
    pub prompt: String,
    /// Правила группового чата.
    pub system: String,
    /// Модель, рассуждение, разрешения.
    pub settings: AgentSettings,
    /// Картинки из новых сообщений (Codex получает их через `-i`).
    pub images: Vec<PathBuf>,
    /// Папки вложений (Claude получает к ним доступ через `--add-dir`).
    pub extra_dirs: Vec<PathBuf>,
    /// Повторы только временно неудавшегося запуска процесса.
    pub launch_retries: u8,
    /// Параметры запуска провайдеров из настроек.
    pub options: crate::model::ProviderOptions,
    /// Переменные среды из настроек (общие и проектные).
    pub env: Vec<(String, String)>,
}

pub async fn run_turn(
    cfg: &Config,
    spec: TurnSpec,
    tx: UnboundedSender<AgentEvent>,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    match spec.agent {
        AgentId::Acp => {
            let acp = acp::AcpConfig {
                bin: cfg.acp.bin.clone(),
                args: cfg.acp.extra_args.clone(),
                env: spec.env.clone(),
            };
            // Mecode не ограничивает ACP-агента песочницей: «только чтение» отклоняет все его запросы.
            let allow_tools = spec.settings.permission != crate::model::Permission::Read;
            let prompt = if spec.system.is_empty() { spec.prompt.clone() } else { format!("{}

{}", spec.system, spec.prompt) };
            let turn = acp::AcpTurn { workspace: spec.workspace.clone(), session: spec.session.clone(), prompt, allow_tools };
            acp::run_turn(&acp, turn, tx, cancel).await
        }
        AgentId::Claude => {
            let (cmd, stdin) = claude::command(&cfg.claude, &spec);
            run_jsonl(cmd, stdin, |v| claude::parse_line(&v), &tx, cancel, spec.launch_retries).await
        }
        AgentId::Codex => {
            let (cmd, stdin) = codex::command(&cfg.codex, &spec);
            let session = std::sync::Mutex::new(spec.session.clone());
            let res = run_jsonl(
                cmd,
                stdin,
                |v| {
                    let evs = codex::parse_line(&v);
                    for ev in &evs {
                        if let AgentEvent::Session(id) = ev {
                            *session.lock().unwrap() = Some(id.clone());
                        }
                    }
                    evs
                },
                &tx,
                cancel,
                spec.launch_retries,
            )
            .await;
            // `codex exec --json` не сообщает контекст и лимиты, они есть в файле сессии.
            if let Some(id) = session.into_inner().unwrap() {
                if let Ok(evs) = tokio::task::spawn_blocking(move || codex::read_rollout_stats(&id)).await {
                    for ev in evs {
                        let _ = tx.send(ev);
                    }
                }
            }
            res
        }
    }
}

/// Запускает процесс, пишет промпт в stdin (без лимита длины командной строки Windows),
/// читает JSONL из stdout и переводит строки в события.
async fn run_jsonl(
    mut cmd: Command,
    stdin_text: String,
    parse: impl Fn(Value) -> Vec<AgentEvent>,
    tx: &UnboundedSender<AgentEvent>,
    cancel: CancellationToken,
    launch_retries: u8,
) -> anyhow::Result<()> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: из GUI-приложения не всплывают консольные окна.
        cmd.creation_flags(0x0800_0000);
    }

    let program = cmd.as_std().get_program().to_string_lossy().into_owned();
    let child = spawn_with_retry(|| cmd.spawn(), &cancel, launch_retries, |attempt| {
        let _ = tx.send(AgentEvent::Activity(format!(
            "Временная ошибка запуска. Повтор {attempt} из {launch_retries}."
        )));
    })
    .await
    .with_context(|| format!("не удалось запустить `{program}`: установлен ли он и есть ли в PATH?"))?;
    let Some(mut child) = child else { return Ok(()) };

    let mut stdin = child.stdin.take().context("нет stdin")?;
    let writer = tokio::spawn(async move {
        let _ = stdin.write_all(stdin_text.as_bytes()).await;
        let _ = stdin.shutdown().await;
    });

    let mut stderr = child.stderr.take().context("нет stderr")?;
    let stderr_task = tokio::spawn(async move {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf).await;
        buf
    });

    let mut lines = BufReader::new(child.stdout.take().context("нет stdout")?).lines();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                return Ok(());
            }
            line = lines.next_line() => {
                let Some(line) = line? else { break };
                let line = line.trim();
                if line.is_empty() { continue; }
                match serde_json::from_str::<Value>(line) {
                    Ok(v) => for ev in parse(v) { let _ = tx.send(ev); },
                    Err(_) => tracing::debug!("не JSON: {line}"),
                }
            }
        }
    }

    let status = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            return Ok(());
        }
        result = child.wait() => result?,
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), writer).await;
    // Внук процесса может держать stderr открытым: не ждём дольше нескольких секунд.
    let stderr = match tokio::time::timeout(std::time::Duration::from_secs(3), stderr_task).await {
        Ok(Ok(text)) => text,
        _ => String::new(),
    };
    if !status.success() {
        let tail: String = stderr.lines().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        bail!("`{program}` завершился с кодом {:?}\n{tail}", status.code());
    }
    Ok(())
}

fn transient_spawn_error(error: &io::Error) -> bool {
    if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION и ERROR_LOCK_VIOLATION.
        matches!(error.raw_os_error(), Some(32 | 33))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Как только spawn вернул процесс, повторы заканчиваются: он уже может изменить проект.
async fn spawn_with_retry<T>(
    mut spawn: impl FnMut() -> io::Result<T>,
    cancel: &CancellationToken,
    max_retries: u8,
    mut on_retry: impl FnMut(u8),
) -> io::Result<Option<T>> {
    const BACKOFF_MS: [u64; 3] = [250, 500, 1_000];
    let mut delays = BACKOFF_MS.into_iter().take(max_retries.into()).enumerate();
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match spawn() {
            Ok(process) => return Ok(Some(process)),
            Err(error) => {
                if !transient_spawn_error(&error) {
                    return Err(error);
                }
                let Some((index, delay)) = delays.next() else { return Err(error) };
                on_retry((index + 1) as u8);
                tokio::select! {
                    _ = cancel.cancelled() => return Ok(None),
                    _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                }
            }
        }
    }
}

/// Обрезает строку по символам, а не по байтам.
pub(crate) fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn retries_transient_launch_error_then_stops_after_spawn() {
        let mut calls = 0;
        let mut retries = Vec::new();
        let result = spawn_with_retry(
            || {
                calls += 1;
                if calls == 1 { Err(io::ErrorKind::WouldBlock.into()) } else { Ok(123) }
            },
            &CancellationToken::new(),
            2,
            |attempt| retries.push(attempt),
        ).await.unwrap();
        assert_eq!(result, Some(123));
        assert_eq!(calls, 2);
        assert_eq!(retries, [1]);
    }

    #[tokio::test]
    async fn does_not_retry_permanent_failure_and_cancels_backoff() {
        let cancel = CancellationToken::new();
        let error = spawn_with_retry(
            || Err::<(), _>(io::ErrorKind::NotFound.into()),
            &cancel,
            3,
            |_| panic!("permanent failure was retried"),
        ).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let mut calls = 0;
        let result = spawn_with_retry(
            || {
                calls += 1;
                Err::<(), _>(io::ErrorKind::Interrupted.into())
            },
            &cancel,
            3,
            |_| cancel.cancel(),
        ).await.unwrap();
        assert!(result.is_none());
        assert_eq!(calls, 1);
    }
}
