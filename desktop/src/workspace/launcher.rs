use super::{locate_command, room_workspace, storage::checked_file};
use mecode_core::Hub;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tauri::State;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceApp {
    VsCode,
    Default,
    Explorer,
    Powershell,
}

#[tauri::command]
pub async fn workspace_open_app(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    app: WorkspaceApp,
) -> Result<(), String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        open_app(&root, app)
    })
    .await
    .map_err(|_| "Не удалось открыть рабочую папку".to_string())?
}

#[tauri::command]
pub async fn workspace_reveal_file(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: String,
    reveal_only: Option<bool>,
) -> Result<(), String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        let file = checked_reveal_path(&root, Path::new(&path))?;
        if reveal_only == Some(true) {
            return reveal_file(&file);
        }
        #[cfg(windows)]
        if launch_local_installer(&root, &file)? {
            return Ok(());
        }
        reveal_file(&file)
    })
    .await
    .map_err(|_| "Не удалось показать файл".to_string())?
}

fn checked_reveal_path(root: &Path, path: &Path) -> Result<PathBuf, String> {
    #[cfg(windows)]
    let display_root = normal_windows_path(root);
    #[cfg(not(windows))]
    let display_root = root;
    let relative = path
        .strip_prefix(&display_root)
        .map_err(|_| "Файл находится вне рабочей папки чата")?;
    checked_file(root, relative)
}

// Only installers recorded by the local build, never an arbitrary executable
// or a checksum supplied by a project in the workspace.
#[cfg(windows)]
fn launch_local_installer(root: &Path, file: &Path) -> Result<bool, String> {
    use sha2::{Digest, Sha256};
    use std::os::windows::fs::OpenOptionsExt;
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let Some(name) = file.file_name().and_then(|n| n.to_str()) else { return Ok(false) };
    if !name.starts_with("Mecode_") || !name.ends_with("_x64-setup.exe")
        || file != root.canonicalize().map_err(|_| "Папка недоступна")?.join("dist").join(name)
    {
        return Ok(false);
    }
    let Ok(record) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Mecode\LocalInstallers")
        .and_then(|key| key.get_value::<String, _>(name))
    else { return Ok(false) };
    let Some((expected, path)) = record.split_once('|') else { return Ok(false) };
    let exe = normal_windows_path(file);
    if exe != Path::new(path) {
        return Ok(false);
    }
    // Keep write/delete sharing disabled until CreateProcess has opened the image.
    let mut handle = std::fs::OpenOptions::new().read(true).share_mode(1).open(file)
        .map_err(|e| format!("Не удалось открыть установщик: {e}"))?;
    let mut hash = Sha256::new();
    std::io::copy(&mut handle, &mut hash)
        .map_err(|e| format!("Не удалось проверить установщик: {e}"))?;
    if format!("{:x}", hash.finalize()) != expected {
        return Err("Установщик изменён после сборки. Запуск отменён.".into());
    }
    Command::new(&exe).current_dir(std::env::temp_dir()).spawn()
        .map_err(|e| format!("Не удалось запустить установщик: {e}"))?;
    Ok(true)
}

#[cfg(windows)]
fn reveal_file(file: &Path) -> Result<(), String> {
    use std::{ffi::OsString, os::windows::process::CommandExt};
    let windows = std::env::var_os("SystemRoot").ok_or("Не найден путь к Windows")?;
    let file = normal_windows_path(file);
    let mut argument = OsString::from("/select,\"");
    argument.push(file.as_os_str());
    argument.push("\"");
    Command::new(PathBuf::from(windows).join("explorer.exe"))
        .raw_arg(argument)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Не удалось открыть Проводник: {error}"))
}

#[cfg(not(windows))]
fn reveal_file(file: &Path) -> Result<(), String> {
    show_folder(file.parent().ok_or("Не найдена папка файла")?)
}

fn open_app(root: &Path, app: WorkspaceApp) -> Result<(), String> {
    let launch = |command: &mut Command| {
        command
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Не удалось открыть приложение: {error}"))
    };
    #[cfg(windows)]
    let root = normal_windows_path(root);
    match app {
        WorkspaceApp::VsCode => {
            let code = vscode().ok_or("VS Code не найден")?;
            launch(Command::new(code).arg(root))
        }
        WorkspaceApp::Default => crate::settings::open_associated(root.as_os_str())
            .map_err(|_| "Не удалось открыть папку в приложении по умолчанию".into()),
        WorkspaceApp::Explorer => show_folder(root.as_ref()),
        WorkspaceApp::Powershell => open_powershell(root.as_ref()),
    }
}

#[cfg(windows)]
pub(super) fn normal_windows_path(path: &Path) -> PathBuf {
    // ShellExecuteW и Explorer принимают обычный путь Windows к каталогу.
    if let Some(path) = path.to_str() {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
        if let Some(drive) = path.strip_prefix(r"\\?\") {
            if drive.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(drive);
            }
        }
    }
    path.to_path_buf()
}

#[cfg(windows)]
fn vscode() -> Option<PathBuf> {
    locate_command("Code").or_else(|| {
        std::env::var_os("PATH")
            .into_iter()
            .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
            .filter(|folder| folder.is_absolute() && folder.join("code.cmd").is_file())
            .filter_map(|folder| folder.parent().map(|parent| parent.join("Code.exe")))
            .chain(
                std::env::var_os("LOCALAPPDATA")
                    .map(|path| PathBuf::from(path).join("Programs/Microsoft VS Code/Code.exe")),
            )
            .chain(
                std::env::var_os("ProgramFiles")
                    .map(|path| PathBuf::from(path).join("Microsoft VS Code/Code.exe")),
            )
            .find(|candidate| candidate.is_absolute() && candidate.is_file())
    })
}

#[cfg(not(windows))]
fn vscode() -> Option<PathBuf> {
    locate_command("code")
}

pub(super) fn open_workspace_file(file: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let file = normal_windows_path(file);
    let extension = file
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "pdf"
    ) {
        return crate::settings::open_associated(file.as_os_str())
            .map_err(|_| "Не удалось открыть файл".into());
    }
    let code = vscode().ok_or(
        "Для открытия этого файла установите VS Code или используйте предпросмотр".to_string(),
    )?;
    Command::new(code)
        .arg(file)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Не удалось открыть VS Code: {error}"))
}

#[cfg(windows)]
fn show_folder(root: &Path) -> Result<(), String> {
    let windows = std::env::var_os("SystemRoot").ok_or("Не найден путь к Windows")?;
    Command::new(PathBuf::from(windows).join("explorer.exe"))
        .arg(root)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Не удалось открыть Проводник: {error}"))
}

#[cfg(not(windows))]
fn show_folder(root: &Path) -> Result<(), String> {
    crate::settings::open_associated(root.as_os_str())
        .map_err(|_| "Не удалось открыть файловый менеджер".into())
}

#[cfg(windows)]
fn open_powershell(root: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let windows = std::env::var_os("SystemRoot").ok_or("Не найден путь к Windows")?;
    Command::new(PathBuf::from(windows).join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        .current_dir(root)
        .arg("-NoLogo")
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Не удалось открыть PowerShell: {error}"))
}

#[cfg(target_os = "linux")]
fn open_powershell(root: &Path) -> Result<(), String> {
    for name in ["xdg-terminal-exec", "x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "kitty", "alacritty", "xterm"] {
        if let Some(program) = locate_command(name) {
            if let Ok(mut child) = Command::new(program).current_dir(root).spawn() {
                std::thread::spawn(move || { let _ = child.wait(); });
                return Ok(());
            }
        }
    }
    Err("Не найден внешний терминал. Используйте встроенный терминал Mecode.".into())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn open_powershell(_: &Path) -> Result<(), String> {
    Err("Пункт PowerShell доступен в Windows".into())
}
