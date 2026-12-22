//! Встроенный терминал: оболочка в псевдоконсоли (ConPTY на Windows). Вывод копится в буфере,
//! интерфейс забирает его командой `terminal_read`; события Tauri и их права не нужны.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use tauri::State;

#[tauri::command]
pub fn agent_terminal_read(
    hub: State<'_, Arc<mecode_core::Hub>>,
    room_id: String,
    since: u64,
) -> mecode_core::hub::console::Snapshot {
    hub.agent_terminal(&room_id, since)
}

/// Не копим больше 1 МиБ вывода, если интерфейс долго не читает.
const MAX_PENDING: usize = 1 << 20;
const MAX_SESSIONS: usize = 8;

#[derive(Default)]
struct Pending {
    data: Vec<u8>,
    exited: bool,
}

struct Session {
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    pending: Arc<Mutex<Pending>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[derive(Default)]
pub struct Terminals {
    next: AtomicU32,
    sessions: Mutex<HashMap<u32, Session>>,
}

impl Terminals {
    pub(crate) fn update_guard(&self) -> Result<impl Drop + '_, String> {
        let sessions = self.sessions.try_lock().map_err(|_| "Терминал занят")?;
        if !sessions.is_empty() { return Err("Закройте активные сеансы терминала".into()); }
        Ok(sessions)
    }
}

#[derive(Serialize)]
pub struct TerminalRead {
    data: String,
    exited: bool,
}

fn shell_command() -> CommandBuilder {
    #[cfg(windows)]
    {
        let mut command = CommandBuilder::new("powershell.exe");
        command.arg("-NoLogo");
        command
    }
    #[cfg(not(windows))]
    {
        CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()))
    }
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize { rows: rows.clamp(2, 500), cols: cols.clamp(10, 1000), pixel_width: 0, pixel_height: 0 }
}

#[tauri::command]
pub fn terminal_open(state: State<Terminals>, cwd: String, rows: u16, cols: u16) -> Result<u32, String> {
    open(&state, cwd, rows, cols)
}

fn open(state: &Terminals, cwd: String, rows: u16, cols: u16) -> Result<u32, String> {
    let dir = PathBuf::from(cwd.trim());
    if !dir.is_dir() {
        return Err("Рабочая папка чата не найдена".into());
    }
    let mut sessions = state.sessions.lock().unwrap();
    if sessions.len() >= MAX_SESSIONS {
        return Err("Открыто слишком много терминалов".into());
    }
    let pair = native_pty_system().openpty(size(rows, cols)).map_err(|e| format!("Не удалось открыть терминал: {e}"))?;
    let mut command = shell_command();
    command.cwd(dir);
    command.env("TERM", "xterm-256color");
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let child = pair.slave.spawn_command(command).map_err(|e| format!("Не удалось запустить оболочку: {e}"))?;
    drop(pair.slave);
    let pending = Arc::new(Mutex::new(Pending::default()));
    let sink = Arc::clone(&pending);
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let mut pending = sink.lock().unwrap();
                    pending.data.extend_from_slice(&buffer[..count]);
                    if pending.data.len() > MAX_PENDING {
                        let excess = pending.data.len() - MAX_PENDING;
                        pending.data.drain(..excess);
                    }
                }
            }
        }
        sink.lock().unwrap().exited = true;
    });
    let id = state.next.fetch_add(1, Ordering::Relaxed) + 1;
    sessions.insert(id, Session { master: Some(pair.master), writer, child, pending });
    Ok(id)
}

/// Забирает накопленный вывод. Незавершённый UTF-8 символ остаётся до следующего чтения.
#[tauri::command]
pub fn terminal_read(state: State<Terminals>, id: u32) -> Result<TerminalRead, String> {
    read(&state, id)
}

fn read(state: &Terminals, id: u32) -> Result<TerminalRead, String> {
    let mut sessions = state.sessions.lock().unwrap();
    let session = sessions.get_mut(&id).ok_or("Терминал закрыт")?;
    // ConPTY can keep the output pipe open until its master is closed.
    // Check the process as well as EOF and flush buffered output before closing.
    if session.master.is_some() && session.child.try_wait().map_err(|e| e.to_string())?.is_some() {
        session.master.take();
    }
    let mut pending = session.pending.lock().unwrap();
    let exited = pending.exited;
    let valid = match std::str::from_utf8(&pending.data) {
        Ok(_) => pending.data.len(),
        Err(error) if exited || error.error_len().is_some() => pending.data.len(),
        Err(error) => error.valid_up_to(),
    };
    let chunk: Vec<u8> = pending.data.drain(..valid).collect();
    let result = TerminalRead { data: String::from_utf8_lossy(&chunk).into_owned(), exited: exited && pending.data.is_empty() };
    drop(pending);
    if result.exited {
        sessions.remove(&id);
    }
    Ok(result)
}

#[tauri::command]
pub fn terminal_write(state: State<Terminals>, id: u32, data: String) -> Result<(), String> {
    if data.len() > 64 * 1024 {
        return Err("Слишком большой ввод".into());
    }
    let mut sessions = state.sessions.lock().unwrap();
    let session = sessions.get_mut(&id).ok_or("Терминал закрыт")?;
    session.writer.write_all(data.as_bytes()).and_then(|()| session.writer.flush()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn terminal_resize(state: State<Terminals>, id: u32, rows: u16, cols: u16) -> Result<(), String> {
    let sessions = state.sessions.lock().unwrap();
    let session = sessions.get(&id).ok_or("Терминал закрыт")?;
    session.master.as_ref().ok_or("Терминал закрыт")?.resize(size(rows, cols)).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn terminal_close(state: State<Terminals>, id: u32) {
    state.sessions.lock().unwrap().remove(&id);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn shell_outputs_result_and_releases_slot_after_exit() {
        let state = Terminals::default();
        let cwd = std::env::current_dir().unwrap();
        let id = open(&state, cwd.display().to_string(), 24, 80).unwrap();
        let mut output = String::new();
        let deadline = Instant::now() + Duration::from_secs(25);
        let mut sent = false;
        loop {
            let chunk = read(&state, id).unwrap();
            output.push_str(&chunk.data);
            if chunk.exited { break; }
            let mut sessions = state.sessions.lock().unwrap();
            let shell = sessions.get_mut(&id).unwrap();
            if chunk.data.contains("\x1b[6n") {
                shell.writer.write_all(b"\x1b[1;1R").unwrap();
            }
            if !sent && output.contains("PS ") {
                shell.writer.write_all(b"Write-Output (12345 * 17); exit\r").unwrap();
                shell.writer.flush().unwrap();
                sent = true;
            }
            drop(sessions);
            assert!(Instant::now() < deadline, "timeout, output {output:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(output.contains("209865"), "{output:?}");
        assert!(state.sessions.lock().unwrap().is_empty());
    }
}
