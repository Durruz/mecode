//! P3: обзор задач проекта и подготовка окружения worktree.
//!
//! Обзор собирается из существующих чатов и Git-статуса. Подготовка — явная
//! команда проекта; её вывод показывается, а повторный запуск начинает заново.

use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mecode_core::model::ProjectContext;
use mecode_core::process::{read_lines, shell_command, ProcessTree};
use mecode_core::Hub;
use serde::Serialize;
use tauri::State;

#[derive(Serialize)]
pub struct TaskSummary {
    pub room_id: String,
    pub title: String,
    pub workspace: String,
    pub parent_id: Option<String>,
    pub agent: String,
    pub branch: Option<String>,
    pub busy: bool,
    pub queued: bool,
    pub status: String,
    pub last_error: Option<String>,
    pub setup: String,
}

#[tauri::command]
pub fn tasks_overview(hub: State<'_, Arc<Hub>>, compact: Option<bool>) -> Vec<TaskSummary> {
    // На главном экране нужны только состояния запусков. Не запускаем Git для каждой комнаты.
    let compact = compact.unwrap_or(false);
    hub.inner()
        .list_rooms()
        .into_iter()
        .filter(|room| !room.room.archived)
        .map(|room| {
            let (branch, setup) = if compact {
                (None, String::new())
            } else {
                let git = crate::workspace::git_status(&room.room.workspace);
                let context = ProjectContext::merged_for(
                    &hub.inner().preferences().project_context,
                    &room.room.workspace,
                );
                (git.branch_name().map(str::to_owned), context.setup)
            };
            let runs = hub.runs(Some(&room.room.id), 1);
            let last = runs.first();
            let status = if !room.busy.is_empty() {
                "working"
            } else if !room.queued.is_empty() {
                "queued"
            } else {
                last.map_or("idle", |run| match run.status {
                    mecode_core::runs::RunStatus::Running => "working",
                    mecode_core::runs::RunStatus::Ok => "done",
                    mecode_core::runs::RunStatus::Failed => "failed",
                    mecode_core::runs::RunStatus::Canceled => "canceled",
                    mecode_core::runs::RunStatus::Interrupted => "interrupted",
                })
            };
            TaskSummary {
                room_id: room.room.id.clone(),
                title: room.room.title.clone(),
                workspace: room.room.workspace.display().to_string(),
                parent_id: room.room.parent_id.clone(),
                agent: room
                    .room
                    .default_target
                    .agent()
                    .map(|agent| agent.name())
                    .unwrap_or_else(|| "all".into()),
                branch,
                busy: !room.busy.is_empty(),
                queued: !room.queued.is_empty(),
                status: status.into(),
                last_error: last.and_then(|run| run.error.clone()),
                setup,
            }
        })
        .collect()
}

#[tauri::command]
pub fn tasks_set_setup(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    command: String,
) -> Result<String, String> {
    if command.len() > 4_000 || command.chars().any(char::is_control) {
        return Err("Команда подготовки должна быть одной строкой до 4000 символов".into());
    }
    let workspace = hub
        .room(&room_id)
        .map_err(|error| error.to_string())?
        .room
        .workspace;
    let key = workspace.display().to_string();
    let mut prefs = hub.preferences();
    prefs.project_context.entry(key.clone()).or_default().setup = command.trim().to_owned();
    prefs
        .project_context
        .get(&key)
        .ok_or("Проект не найден")?
        .validate()
        .map_err(|error| error.to_string())?;
    hub.set_preferences(prefs)
        .map_err(|error| error.to_string())?;
    Ok(key)
}

const PREPARE_LIMIT: Duration = Duration::from_secs(180);

#[derive(Serialize)]
pub struct PrepareResult {
    pub command: String,
    pub success: bool,
    pub code: Option<i32>,
    pub timed_out: bool,
    pub output: String,
}

fn run_prepare(workspace: &std::path::Path, command: &str, limit: Duration) -> Result<PrepareResult, String> {
    run_watched(workspace, command, limit, false, &|| false)
}

/// `tail` хранит конец длинного вывода, а не начало: итог тестов стоит последним. `stopped` прерывает команду вместе с тем, что она запустила.
pub(crate) fn run_watched(workspace: &std::path::Path, command: &str, limit: Duration, tail: bool, stopped: &dyn Fn() -> bool) -> Result<PrepareResult, String> {
    let (mut child, tree) = ProcessTree::spawn(shell_command(command)
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped()))
        .map_err(|error| format!("Не удалось запустить подготовку: {error}"))?;
    let output = Arc::new(Mutex::new(String::new()));
    for (reader, prefix) in [
        (
            child
                .stdout
                .take()
                .map(|r| Box::new(r) as Box<dyn std::io::Read + Send>),
            "out",
        ),
        (
            child
                .stderr
                .take()
                .map(|r| Box::new(r) as Box<dyn std::io::Read + Send>),
            "err",
        ),
    ] {
        let Some(reader) = reader else { continue };
        let output = output.clone();
        std::thread::spawn(move || {
            read_lines(reader, |line| {
                if let Ok(mut text) = output.lock() {
                    if tail && text.len() > 48_000 {
                        let cut = text.ceil_char_boundary(24_000);
                        text.drain(..cut);
                    }
                    if tail || text.len() < 32_000 {
                        text.push_str(&format!("[{prefix}] {line}\n"));
                    }
                }
            });
        });
    }
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                tree.release();
                break Some(status);
            }
            Ok(None) if started.elapsed() > limit || stopped() => {
                timed_out = started.elapsed() > limit;
                tree.kill();
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    std::thread::sleep(Duration::from_millis(80));
    let output = output.lock().map(|text| text.clone()).unwrap_or_default();
    Ok(PrepareResult {
        command: command.to_owned(),
        success: status.is_some_and(|status| status.success()),
        code: status.and_then(|status| status.code()),
        timed_out,
        output,
    })
}

#[tauri::command]
pub fn tasks_prepare(hub: State<'_, Arc<Hub>>, room_id: String) -> Result<PrepareResult, String> {
    let room = hub.room(&room_id).map_err(|error| error.to_string())?;
    let workspace = room.room.workspace;
    if !workspace.is_dir() {
        return Err("Рабочая папка задачи недоступна".into());
    }
    let context = ProjectContext::merged_for(&hub.preferences().project_context, &workspace);
    if context.setup.trim().is_empty() {
        return Err("Для проекта не задана команда подготовки".into());
    }
    run_prepare(&workspace, context.setup.trim(), PREPARE_LIMIT)
}

/// Run only a named, user-selected check for the current trusted workspace.
/// Never accept an arbitrary command or a working directory from a chat.
#[tauri::command]
pub async fn project_check(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    workspace: String,
    kind: String,
) -> Result<PrepareResult, String> {
    let room = hub.room(&room_id).map_err(|error| error.to_string())?;
    if room.room.workspace != std::path::Path::new(&workspace)
        || !room.room.workspace.is_dir() || !room.busy.is_empty() || !room.queued.is_empty() {
        return Err("Папка изменилась или агент ещё работает.".into());
    }
    let command = match kind.as_str() {
        "diff" => "git diff --check",
        "staged" => "git diff --cached --check",
        "format" => "cargo fmt --all -- --check",
        "rust" => "cargo test --locked",
        "node" => "npm test",
        _ => return Err("Неизвестная проверка".into()),
    };
    tauri::async_runtime::spawn_blocking(move ||run_prepare(&room.room.workspace, command, PREPARE_LIMIT))
        .await.map_err(|_| "Проверка прервана".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_runs_command_in_workspace_and_reports_output() {
        let dir = std::env::temp_dir().join(format!("mecode-tasks-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let command = "echo prepare-ok";
        let result = run_prepare(&dir, command, PREPARE_LIMIT).unwrap();
        assert!(result.success, "{}", result.output);
        assert!(result.output.contains("prepare-ok"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn prepare_accepts_quotes_and_ends_the_whole_command_on_timeout() {
        let dir = std::env::temp_dir().join(format!("mecode tasks {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("foreign.txt"), b"\x8f\xe0\xa8\xa2\xa5\xe2\r\n").unwrap();
        std::fs::write(dir.join("set up.cmd"), "@type foreign.txt\r\n@echo done %~1\r\n").unwrap();
        let command = format!("\"{}\" \"a b\"", dir.join("set up.cmd").display());
        let result = run_prepare(&dir, &command, PREPARE_LIMIT).unwrap();
        assert!(result.success, "{}", result.output);
        assert!(result.output.ends_with("[out] done a b\n"), "{}", result.output);

        // Внутренний cmd пишет в файл раз в секунду: после тайм-аута файл не должен расти.
        std::fs::write(dir.join("loop.cmd"), "@echo off\r\n:next\r\necho tick>>ticks.txt\r\nping -n 2 127.0.0.1 >nul\r\ngoto next\r\n").unwrap();
        let result = run_prepare(&dir, "cmd /D /C .\\loop.cmd", Duration::from_secs(2)).unwrap();
        assert!(result.timed_out, "{}", result.output);
        let size = || std::fs::metadata(dir.join("ticks.txt")).unwrap().len();
        let before = size();
        std::thread::sleep(Duration::from_millis(2_500));
        assert_eq!(size(), before, "команда пережила тайм-аут");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn setup_command_is_part_of_project_context_and_validated() {
        let mut context = ProjectContext { setup: "npm ci".into(), ..Default::default() };
        context.validate().unwrap();
        context.setup = "line
break"
            .into();
        assert!(context.validate().is_err());
    }
}
