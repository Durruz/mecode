//! Управление компьютером со стороны приложения: установка agent-desktop и полоса «Стоп» поверх других окон.
//! Правила и разрешения живут в ядре (`mecode_core::hub::computer`).
use crate::fetch::{client, download, hidden, Asset};
use mecode_core::{computer, hub::ComputerView, Event, Hub};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{atomic::AtomicBool, Arc},
};
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::broadcast::error::RecvError;

#[cfg(all(windows, target_arch = "x86_64"))]
const DRIVER: Option<Asset> = Some(Asset {
    url: "https://github.com/vercel-labs/agent-desktop/releases/download/v1.4.1/agent-desktop-v1.4.1-x86_64-pc-windows-msvc.tar.gz",
    file: "agent-desktop.tar.gz",
    bytes: 2_068_172,
    sha256: "6eedf935ad62b73bd8fe2ce029d870694455f9a0b26bc5a548d4e0eebf8a0f7d",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const DRIVER: Option<Asset> = Some(Asset {
    url: "https://github.com/vercel-labs/agent-desktop/releases/download/v1.4.1/agent-desktop-v1.4.1-x86_64-unknown-linux-gnu.tar.gz",
    file: "agent-desktop.tar.gz",
    bytes: 4_732_321,
    sha256: "c23fe4e4bcc59dc3775482a623c73c7984c62b2f8dd0ffdec0a92e6bebff6605",
});
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const DRIVER: Option<Asset> = Some(Asset {
    url: "https://github.com/vercel-labs/agent-desktop/releases/download/v1.4.1/agent-desktop-v1.4.1-aarch64-unknown-linux-gnu.tar.gz",
    file: "agent-desktop.tar.gz",
    bytes: 4_570_503,
    sha256: "f249f9fe0ed4018eca51803b10d59a97daf9187c18c86d6b7d395b39f7dadc06",
});
#[cfg(not(any(all(windows, target_arch = "x86_64"), all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))))]
const DRIVER: Option<Asset> = None;

fn main_only(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Действие доступно в главном окне".into());
    }
    Ok(())
}

/// Программу ставит только человек кнопкой в настройках. Файл принимается, если совпала контрольная сумма.
#[tauri::command]
pub async fn computer_install(window: tauri::WebviewWindow, hub: State<'_, Arc<Hub>>) -> Result<(), String> {
    main_only(&window)?;
    let program = computer::driver_path(hub.data_dir());
    if program.is_file() {
        return Ok(());
    }
    let asset = DRIVER.ok_or("Для этой системы управление компьютером пока не выпущено")?;
    let root = hub.data_dir().join("computer");
    fs::create_dir_all(&root).map_err(|e| format!("Не удалось создать папку. {e}"))?;
    let archive = download(&client()?, &root, &asset, &AtomicBool::new(false), |_| {}).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let done = unpack(&root, &archive, &program);
        let _ = fs::remove_file(archive);
        done
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn computer_remove(window: tauri::WebviewWindow, hub: State<'_, Arc<Hub>>) -> Result<(), String> {
    main_only(&window)?;
    if hub.computer_view().holder.is_some() {
        return Err("Сейчас компьютером управляет агент. Сначала остановите его".into());
    }
    let root = hub.data_dir().join("computer");
    match fs::remove_dir_all(root) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Не удалось удалить. {e}")),
        _ => Ok(()),
    }
}

/// «Стоп» на полосе и в чате.
#[tauri::command]
pub fn computer_stop(hub: State<'_, Arc<Hub>>) -> Result<(), String> {
    hub.stop_computer().map_err(|e| e.to_string())
}

fn unpack(root: &Path, archive: &Path, program: &Path) -> Result<(), String> {
    let fail = |_| "Не удалось распаковать agent-desktop".to_string();
    let dir = tempfile::Builder::new().prefix("unpack-").tempdir_in(root).map_err(fail)?;
    // В Windows есть свой tar. Относительное имя не даёт пути с русскими буквами попасть в командную строку.
    let tar = std::env::var_os("SystemRoot").map(|system| PathBuf::from(system).join("System32").join("tar.exe")).unwrap_or_else(|| "tar".into());
    let name = archive.file_name().and_then(|name| name.to_str()).ok_or("Не удалось распаковать agent-desktop")?;
    let done = hidden(&mut Command::new(tar))
        .current_dir(dir.path())
        .args(["-xzf", &format!("../{name}")])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status()
        .map_err(fail)?;
    let file = program.file_name().ok_or("Не удалось распаковать agent-desktop")?;
    let found = done.success().then(|| find(dir.path(), file, 3)).flatten().ok_or("Не удалось распаковать agent-desktop")?;
    let (from, to) = (found.parent().unwrap_or(dir.path()), program.parent().ok_or("Не удалось распаковать agent-desktop")?);
    if to.exists() {
        fs::remove_dir_all(to).map_err(fail)?;
    }
    fs::rename(from, to).map_err(fail)
}

/// Программа может лежать внутри папки архива.
fn find(dir: &Path, name: &std::ffi::OsStr, depth: usize) -> Option<PathBuf> {
    let entries: Vec<_> = fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path()).collect();
    entries.iter().find(|path| path.is_file() && path.file_name() == Some(name)).cloned().or_else(|| {
        (depth > 0).then(|| entries.iter().filter(|path| path.is_dir()).find_map(|path| find(path, name, depth - 1))).flatten()
    })
}

const STRIP: &str = "computer";
const SIZE: (f64, f64) = (430.0, 48.0);

/// Пока агент у компьютера, поверх всех окон висит полоса: кто управляет, чем и кнопка «Стоп».
pub fn watch(app: tauri::AppHandle, hub: Arc<Hub>, own_profile: bool) {
    let mut events = hub.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            let state = match events.recv().await {
                Ok(Event::Computer { state }) => state,
                Ok(_) => continue,
                Err(RecvError::Lagged(_)) => hub.computer_view(),
                Err(RecvError::Closed) => break,
            };
            if let Err(error) = show(&app, &hub, &state, own_profile) {
                eprintln!("полоса управления компьютером: {error}"); // i18n: слова ядра
            }
        }
    });
}

fn show(app: &tauri::AppHandle, hub: &Hub, state: &ComputerView, own_profile: bool) -> tauri::Result<()> {
    let strip = app.get_webview_window(STRIP);
    let Some(holder) = &state.holder else {
        return strip.map_or(Ok(()), |strip| strip.destroy());
    };
    let room = hub.list_rooms().into_iter().find(|view| view.room.id == holder.room_id).map(|view| view.room.title).unwrap_or_default();
    let name = hub.agent_name(holder.agent);
    let text = json!({
        "title": if holder.program.is_empty() { mecode_core::say_format!("{name} управляет компьютером", "{name} is using the computer") }
            else { format!("{name} · {}", holder.program) },
        "room": room,
        "stop": mecode_core::words::say("Стоп", "Stop"),
    });
    if let Some(strip) = strip {
        return strip.eval(format!("window.showComputer?.({text})"));
    }
    let mut builder = WebviewWindowBuilder::new(app, STRIP, WebviewUrl::App("computer-strip.html".into()))
        .title(mecode_core::words::say("Mecode · управление компьютером", "Mecode · computer control"))
        .initialization_script(format!("window.MECODE_COMPUTER={text};"))
        .inner_size(SIZE.0, SIZE.1)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false);
    if let Some(screen) = app.primary_monitor()? {
        let width = f64::from(screen.size().width) / screen.scale_factor();
        builder = builder.position((width - SIZE.0) / 2.0, 10.0);
    }
    if own_profile {
        builder = builder.data_directory(hub.data_dir().join("webview"));
        if let Ok(args) = std::env::var("MECODE_WEBVIEW2_ARGS") {
            builder = builder.additional_browser_args(&args);
        }
    }
    builder.build().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_is_found_inside_the_archive_folder() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("agent-desktop-1.4.1").join("bin");
        fs::create_dir_all(&inner).unwrap();
        fs::write(inner.join("agent-desktop.exe"), "x").unwrap();
        fs::write(dir.path().join("README.md"), "x").unwrap();
        assert_eq!(find(dir.path(), "agent-desktop.exe".as_ref(), 3), Some(inner.join("agent-desktop.exe")));
        assert_eq!(find(dir.path(), "agent-desktop.exe".as_ref(), 1), None);
        assert_eq!(find(dir.path(), "other.exe".as_ref(), 3), None);
    }

    #[cfg(windows)]
    #[test]
    fn archive_is_unpacked_next_to_the_data() {
        let dir = tempfile::tempdir().unwrap();
        let (root, source) = (dir.path().join("данные"), dir.path().join("agent"));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("agent-desktop.exe"), "программа").unwrap();
        let archive = root.join("agent-desktop.tar.gz");
        // Архив собираем под латинским именем: на английской Windows tar не открывает русский путь из командной строки.
        assert!(Command::new("tar").current_dir(dir.path()).args(["-czf", "agent-desktop.tar.gz", "agent"]).status().unwrap().success());
        fs::rename(dir.path().join("agent-desktop.tar.gz"), &archive).unwrap();
        let program = root.join("agent-desktop-1.4.1").join("agent-desktop.exe");
        unpack(&root, &archive, &program).unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "программа");
        // Временная папка не остаётся.
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    }
}
