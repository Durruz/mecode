//! P2: локальный предпросмотр приложения из чата.
//!
//! Команда запуска задаётся явно, выполняется в рабочей папке чата и получает
//! отдельный процесс. Панель показывает состояние, логи и адрес; остановка
//! затрагивает только процесс этого чата. Сама панель ничего не запускает
//! при открытии.

use std::collections::{HashMap, VecDeque};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use mecode_core::process::{read_lines, shell_command, ProcessTree};
use mecode_core::Hub;
use serde::Serialize;
use tauri::State;

const MAX_LOG_LINES: usize = 400;
const MAX_LOG_LINE: usize = 2_000;

#[derive(Default)]
pub struct PreviewManager {
    processes: Mutex<HashMap<String, PreviewHandle>>,
}

impl PreviewManager {
    pub(crate) fn update_guard(&self) -> Result<impl Drop + '_, String> {
        let mut processes = self.processes.try_lock().map_err(|_| "Предпросмотр занят")?;
        if processes.values_mut().any(|h| h.child.try_wait().ok().flatten().is_none()) {
            return Err("Остановите запущенный предпросмотр проекта".into());
        }
        Ok(processes)
    }
}

impl Drop for PreviewManager {
    fn drop(&mut self) {
        if let Ok(mut processes) = self.processes.lock() {
            for (_, mut handle) in processes.drain() {
                handle.tree.kill();
                let _ = handle.child.kill();
                let _ = handle.child.wait();
            }
        }
    }
}

type Logs = Arc<Mutex<VecDeque<String>>>;

struct PreviewHandle {
    child: Child,
    tree: ProcessTree,
    logs: Logs,
    command: String,
    url: String,
    port: Option<u16>,
    started: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct PreviewStatus {
    room_id: String,
    running: bool,
    command: String,
    url: String,
    port: Option<u16>,
    started_at: Option<DateTime<Utc>>,
    exit_code: Option<i32>,
    error: Option<String>,
    logs: Vec<String>,
}

fn validate_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    if url.len() > 2_048 || url.chars().any(char::is_control) {
        return Err("Некорректный адрес предпросмотра".into());
    }
    let parsed = tauri::Url::parse(url).map_err(|_| "Проверьте адрес предпросмотра")?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !matches!(parsed.host_str(), Some("127.0.0.1" | "localhost"))
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || url.contains('\\')
    {
        return Err("Для сервера укажите HTTP или HTTPS на localhost или 127.0.0.1 без учётных данных".into());
    }
    Ok(url.to_owned())
}

fn port_is_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn launch(workspace: &Path, command: &str) -> Result<(Child, ProcessTree, Logs), String> {
    let mut child = shell_command(command)
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Не удалось запустить: {error}"))?;
    let tree = ProcessTree::of(&child);
    let logs = Logs::default();
    if let Some(stdout) = child.stdout.take() {
        read_stream(stdout, logs.clone(), "stdout");
    }
    if let Some(stderr) = child.stderr.take() {
        read_stream(stderr, logs.clone(), "stderr");
    }
    Ok((child, tree, logs))
}

fn push_log(logs: &Logs, stream: &str, line: String) {
    let text = format!(
        "[{stream}] {}",
        line.trim_end()
            .chars()
            .take(MAX_LOG_LINE)
            .collect::<String>()
    );
    if let Ok(mut logs) = logs.lock() {
        while logs.len() >= MAX_LOG_LINES {
            logs.pop_front();
        }
        logs.push_back(text);
    }
}

fn read_stream(
    reader: impl std::io::Read + Send + 'static,
    logs: Logs,
    stream: &'static str,
) {
    std::thread::spawn(move || read_lines(reader, |line| push_log(&logs, stream, line)));
}

fn status_of(
    room_id: &str,
    handle: Option<&PreviewHandle>,
    error: Option<String>,
) -> PreviewStatus {
    let logs = handle
        .map(|handle| {
            handle
                .logs
                .lock()
                .map(|logs| logs.iter().cloned().collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    PreviewStatus {
        room_id: room_id.to_owned(),
        running: handle.is_some() && error.is_none(),
        command: handle
            .map(|handle| handle.command.clone())
            .unwrap_or_default(),
        url: handle.map(|handle| handle.url.clone()).unwrap_or_default(),
        port: handle.and_then(|handle| handle.port),
        started_at: handle.map(|handle| handle.started),
        exit_code: None,
        error,
        logs,
    }
}

#[tauri::command]
pub fn preview_status(
    hub: State<'_, Arc<Hub>>,
    manager: State<'_, PreviewManager>,
    room_id: String,
) -> Result<PreviewStatus, String> {
    hub.room(&room_id).map_err(|error| error.to_string())?;
    let mut processes = manager
        .processes
        .lock()
        .map_err(|_| "Менеджер предпросмотра занят".to_string())?;
    let mut finished = None;
    if let Some(handle) = processes.get_mut(&room_id) {
        match handle.child.try_wait() {
            Ok(Some(status)) => finished = Some(status.code()),
            Ok(None) => {}
            Err(_) => {}
        }
    }
    if let Some(code) = finished {
        let handle = processes.remove(&room_id);
        // Команда закончилась сама: то, что она запустила в фоне, продолжает работать.
        if let Some(handle) = &handle {
            handle.tree.release();
        }
        let logs = handle
            .as_ref()
            .and_then(|handle| {
                handle
                    .logs
                    .lock()
                    .ok()
                    .map(|logs| logs.iter().cloned().collect::<Vec<_>>())
            })
            .unwrap_or_default();
        return Ok(PreviewStatus {
            room_id,
            running: false,
            command: handle
                .as_ref()
                .map(|handle| handle.command.clone())
                .unwrap_or_default(),
            url: handle
                .as_ref()
                .map(|handle| handle.url.clone())
                .unwrap_or_default(),
            port: handle.as_ref().and_then(|handle| handle.port),
            started_at: handle.as_ref().map(|handle| handle.started),
            exit_code: code,
            error: Some(
                if code.is_some() {
                    "Процесс завершился"
                } else {
                    "Процесс завершился без кода"
                }
                .into(),
            ),
            logs,
        });
    }
    Ok(status_of(&room_id, processes.get(&room_id), None))
}

#[tauri::command]
pub fn preview_start(
    hub: State<'_, Arc<Hub>>,
    manager: State<'_, PreviewManager>,
    room_id: String,
    command: String,
    url: Option<String>,
    port: Option<u16>,
) -> Result<PreviewStatus, String> {
    if command.trim().is_empty() || command.len() > 4_000 || command.chars().any(char::is_control) {
        return Err("Укажите команду запуска без управляющих символов".into());
    }
    let workspace = hub
        .room(&room_id)
        .map_err(|error| error.to_string())?
        .room
        .workspace;
    if !workspace.is_absolute() || !workspace.is_dir() {
        return Err("Рабочая папка чата недоступна".into());
    }
    if let Some(port) = port {
        if port == 0 || !port_is_free(port) {
            return Err(format!("Порт {port} уже занят"));
        }
    }
    let url = validate_url(url.as_deref().unwrap_or_default())?;
    let mut processes = manager
        .processes
        .lock()
        .map_err(|_| "Менеджер предпросмотра занят".to_string())?;
    if processes.contains_key(&room_id) {
        return Err("В этом чате уже запущен предпросмотр. Сначала остановите его.".into());
    }
    let (child, tree, logs) = launch(&workspace, command.trim())?;
    let url = if url.is_empty() {
        port.map(|port| format!("http://127.0.0.1:{port}"))
            .unwrap_or_default()
    } else {
        url
    };
    processes.insert(
        room_id.clone(),
        PreviewHandle {
            child,
            tree,
            logs,
            command: command.trim().to_owned(),
            url,
            port,
            started: Utc::now(),
        },
    );
    Ok(status_of(&room_id, processes.get(&room_id), None))
}

#[tauri::command]
pub fn preview_stop(
    manager: State<'_, PreviewManager>,
    room_id: String,
) -> Result<PreviewStatus, String> {
    let mut processes = manager
        .processes
        .lock()
        .map_err(|_| "Менеджер предпросмотра занят".to_string())?;
    let Some(mut handle) = processes.remove(&room_id) else {
        return Ok(PreviewStatus {
            room_id,
            running: false,
            command: String::new(),
            url: String::new(),
            port: None,
            started_at: None,
            exit_code: None,
            error: Some("Предпросмотр не запущен".into()),
            logs: Vec::new(),
        });
    };
    handle.tree.kill();
    let _ = handle.child.kill();
    let _ = handle.child.wait();
    let logs = handle
        .logs
        .lock()
        .map(|logs| logs.iter().cloned().collect())
        .unwrap_or_default();
    Ok(PreviewStatus {
        room_id,
        running: false,
        command: handle.command,
        url: handle.url,
        port: handle.port,
        started_at: Some(handle.started),
        exit_code: None,
        error: Some("Остановлено".into()),
        logs,
    })
}

#[tauri::command]
pub fn preview_open(url: String) -> Result<(), String> {
    let url = validate_url(&url)?;
    if url.is_empty() {
        return Err("Адрес предпросмотра не задан".into());
    }
    crate::settings::settings_open_url(&url).map_err(|_| "Не удалось открыть адрес".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_local_urls_and_rejects_remote() {
        assert_eq!(
            validate_url("http://127.0.0.1:3000/a").unwrap(),
            "http://127.0.0.1:3000/a"
        );
        assert_eq!(
            validate_url("http://localhost:5173").unwrap(),
            "http://localhost:5173"
        );
        assert!(validate_url("https://example.com").is_err());
        assert!(validate_url("http://user:pass@localhost").is_err());
        assert!(validate_url("http://localhost:bad").is_err());
        assert!(validate_url("http://localhost.example.com").is_err());
        assert!(validate_url("http://localhost@external.test").is_err());
        assert!(validate_url("file:///C:/secret").is_err());
    }

    #[test]
    fn launch_accepts_quoted_paths_and_keeps_all_output() {
        let dir = std::env::temp_dir().join(format!("mecode preview {}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // «Привет» в cp866: раньше чтение останавливалось на такой строке.
        std::fs::write(dir.join("foreign.txt"), b"\x8f\xe0\xa8\xa2\xa5\xe2\r\n").unwrap();
        std::fs::write(dir.join("dev server.cmd"), "@type foreign.txt\r\n@echo ready %~1\r\n").unwrap();
        std::fs::write(dir.join("dev server.sh"), "cat foreign.txt; echo ready $1\n").unwrap();
        let command = if cfg!(windows) {
            format!("\"{}\" \"a b\"", dir.join("dev server.cmd").display())
        } else {
            format!("sh \"{}\" \"a b\"", dir.join("dev server.sh").display())
        };
        let (mut child, _tree, logs) = launch(&dir, &command).unwrap();
        assert!(child.wait().unwrap().success());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while logs.lock().unwrap().len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let logs: Vec<_> = logs.lock().unwrap().iter().cloned().collect();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(logs.len(), 2, "{logs:?}");
        assert_eq!(logs[1], "[stdout] ready a b");
    }

    #[test]
    fn detects_busy_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(!port_is_free(port));
        drop(listener);
    }
}
