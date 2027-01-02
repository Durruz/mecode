use super::{locate_command, room_workspace, storage::checked_file};
use mecode_core::Hub;
use serde::{Deserialize, Serialize};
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
        if reveal_only == Some(true) {
            let file = mecode_server::room_file(&hub, &room_id, &path)?;
            return reveal_file(&file);
        }
        let root = room_workspace(&hub, &room_id)?;
        let file = checked_reveal_path(&root, Path::new(&path))?;
        #[cfg(windows)]
        if launch_local_installer(&root, &file)? {
            return Ok(());
        }
        reveal_file(&file)
    })
    .await
    .map_err(|_| "Не удалось показать файл".to_string())?
}

/// Готовый файл из ответа агента: размер для карточки и что сделает щелчок.
#[derive(Serialize)]
pub struct ReadyFile {
    size: u64,
    opens: Opens,
}

/// Файлы, которые окно Mecode не показывает само.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Opens {
    /// Документ, архив, музыка: открывает программа по умолчанию.
    App,
    /// Программа или установщик: сначала вопрос человеку.
    Run,
    /// Остальное показываем в папке. Сюда же попадает всё, что запускается незаметно: ярлыки, .hta, .vbs, .reg.
    Folder,
}

fn opens(file: &Path) -> Opens {
    let extension = file.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "appimage" => Opens::Run,
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp" | "epub" | "fb2" | "djvu"
        | "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst"
        | "psd" | "ai" | "eps" | "tif" | "tiff" | "heic" | "blend" | "step" | "stp" | "3mf" | "dwg" | "dxf"
        | "mkv" | "avi" | "wmv" | "wma" | "mid" | "srt" | "ttf" | "otf" => Opens::App,
        _ => Opens::Folder,
    }
}

/// Сведения для карточек. Файла уже нет или он вне папок чата — на его месте пусто.
#[tauri::command]
pub async fn workspace_ready_files(hub: State<'_, Arc<Hub>>, room_id: String, paths: Vec<String>) -> Result<Vec<Option<ReadyFile>>, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        paths.iter().take(40).map(|path| {
            let file = mecode_server::room_file(&hub, &room_id, path).ok()?;
            Some(ReadyFile { size: file.metadata().ok()?.len(), opens: opens(&file) })
        }).collect()
    })
    .await
    .map_err(|error| error.to_string())
}

/// Щелчок по карточке. `ask` — это программа, и человек ещё не согласился её запустить.
#[tauri::command]
pub async fn workspace_open_ready(hub: State<'_, Arc<Hub>>, room_id: String, path: String, run: bool) -> Result<&'static str, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = mecode_server::room_file(&hub, &room_id, &path)?;
        #[cfg(windows)]
        if launch_local_installer(&room_workspace(&hub, &room_id)?, &file)? {
            return Ok("opened");
        }
        match opens(&file) {
            Opens::Run if !run => Ok("ask"),
            Opens::Run => start_program(&file).map(|()| "opened"),
            Opens::App => {
                #[cfg(windows)]
                let file = normal_windows_path(&file);
                crate::settings::open_associated(file.as_os_str()).map(|()| "opened")
                    .map_err(|()| "Не удалось открыть файл. Возможно, для него нет программы".into())
            }
            Opens::Folder => reveal_file(&file).map(|()| "shown"),
        }
    })
    .await
    .map_err(|_| "Не удалось открыть файл".to_string())?
}

#[cfg(windows)]
fn start_program(file: &Path) -> Result<(), String> {
    crate::settings::open_associated(normal_windows_path(file).as_os_str()).map_err(|()| "Программа не запустилась".into())
}

#[cfg(not(windows))]
fn start_program(file: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let fail = |error: std::io::Error| format!("Программа не запустилась: {error}");
    let mut access = file.metadata().map_err(fail)?.permissions();
    access.set_mode(access.mode() | 0o100);
    std::fs::set_permissions(file, access).map_err(fail)?;
    let mut child = Command::new(file).spawn().map_err(fail)?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

/// «Сохранить как»: копия готового файла туда, куда укажет человек.
#[tauri::command]
pub async fn workspace_save_copy(window: tauri::WebviewWindow, hub: State<'_, Arc<Hub>>, room_id: String, path: String) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = mecode_server::room_file(&hub, &room_id, &path)?;
        let name = file.file_name().ok_or("Файл недоступен")?.to_string_lossy().into_owned();
        let Some(target) = window.dialog().file().set_file_name(name).blocking_save_file() else { return Ok(false) };
        let target = target.into_path().map_err(|_| "Выберите папку на диске")?;
        if target.canonicalize().is_ok_and(|target| target == file) {
            return Ok(true);
        }
        std::fs::copy(&file, &target).map_err(|error| format!("Не удалось сохранить файл: {error}"))?;
        Ok(true)
    })
    .await
    .map_err(|_| "Не удалось сохранить файл".to_string())?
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
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName};

    let path = HSTRING::from(normal_windows_path(file).as_os_str());
    let shell_error = |error| format!("Не удалось открыть Проводник: {error}");
    // COM и выделенная оболочкой память освобождаются в том же потоке.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(shell_error)?;
        let mut item = std::ptr::null_mut();
        let result = SHParseDisplayName(&path, None, &mut item, 0, None)
            .and_then(|()| SHOpenFolderAndSelectItems(item, None, 0));
        CoTaskMemFree(Some(item.cast()));
        CoUninitialize();
        result.map_err(shell_error)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_asks_and_a_quiet_launcher_is_only_shown() {
        let how = |name: &str| opens(Path::new(name));
        for name in ["Отчёт.PDF", "Защита.pptx", "архив.7z", "песня.wma"] {
            assert_eq!(how(name), Opens::App, "{name}");
        }
        for name in ["setup.exe", "Mecode.MSI", "Mecode_0.15.1_x86_64.AppImage"] {
            assert_eq!(how(name), Opens::Run, "{name}");
        }
        // Такие файлы запускаются без вида программы: открываем только папку.
        for name in ["ярлык.lnk", "сайт.url", "a.hta", "a.vbs", "a.reg", "a.scr", "a.com", "a.cmd", "a.docm", "без расширения", "отчёт.pdf.lnk"] {
            assert_eq!(how(name), Opens::Folder, "{name}");
        }
    }
}
