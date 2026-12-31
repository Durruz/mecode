use super::*;
use std::fs;
use std::path::Path;

#[cfg(windows)]
pub(super) fn portable() -> bool {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let path = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Classes\dev.mecode.desktop")
        .and_then(|k| k.get_value::<String, _>("InstallPath"));
    let same = || -> std::io::Result<bool> {
        Ok(Path::new(&path?).canonicalize()? == std::env::current_exe()?.canonicalize()?)
    };
    !same().unwrap_or(false)
}

#[cfg(not(windows))]
pub(super) fn portable() -> bool {
    true
}

#[cfg(windows)]
pub(super) fn disk_space(dir: &Path, required: u64) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: path is UTF-16, NUL terminated. Only the first output is needed.
    if unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err("Не удалось проверить свободное место".into());
    }
    if free < required {
        return Err("Недостаточно места для обновления. Освободите место и повторите.".into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn disk_space(dir: &Path, required: u64) -> Result<(), String> {
    let stat = nix::sys::statvfs::statvfs(dir).map_err(|e| e.to_string())?;
    if stat.blocks_available().saturating_mul(stat.fragment_size()) < required {
        return Err("Недостаточно места для обновления. Освободите место и повторите.".into());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn disk_space(_: &Path, _: u64) -> Result<(), String> {
    Err("Обновление доступно в Windows x64".into())
}

#[cfg(windows)]
fn one_instance() -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
    };
    // SAFETY: a process snapshot is local to this scope. The entry is initialized
    // with the size required by ToolHelp and the handle is closed before return.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if handle == INVALID_HANDLE_VALUE {
            return Err("Не удалось проверить другие окна Mecode".into());
        }
        let mut item: PROCESSENTRY32W = std::mem::zeroed();
        item.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(handle, &mut item);
        let mut other = false;
        let started = ok != 0;
        while ok != 0 {
            let end = item
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(item.szExeFile.len());
            if item.th32ProcessID != std::process::id()
                && String::from_utf16_lossy(&item.szExeFile[..end])
                    .eq_ignore_ascii_case("mecode.exe")
            {
                other = true;
                break;
            }
            ok = Process32NextW(handle, &mut item);
        }
        CloseHandle(handle);
        if !started || other {
            return Err("Закройте другие экземпляры Mecode перед обновлением".into());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn one_instance() -> Result<(), String> {
    let processes = fs::read_dir("/proc").map_err(|e| e.to_string())?;
    for p in processes.flatten() {
        let Ok(pid) = p.file_name().to_string_lossy().parse::<u32>() else { continue };
        if pid != std::process::id() && fs::read_link(p.path().join("exe"))
            .is_ok_and(|exe| exe.file_name().is_some_and(|name| name == "mecode"))
        {
            return Err("Закройте другие экземпляры Mecode перед обновлением".into());
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn one_instance() -> Result<(), String> {
    Err("Требуется Windows x64".into())
}

pub(super) fn while_idle<T>(
    app: &tauri::AppHandle,
    task: impl FnOnce(&Hub) -> T,
) -> Result<T, String> {
    let hub = app.state::<Arc<Hub>>();
    let terminals = app.state::<crate::terminal::Terminals>();
    let workflows = app.state::<Arc<crate::workflows::WorkflowRuns>>();
    let servers = app.state::<crate::local_runtime::Servers>();
    let preview = app.state::<crate::preview::PreviewManager>();
    let _recovery = crate::recovery::LOCK
        .try_lock()
        .map_err(|_| "Дождитесь завершения импорта или резервного копирования")?;
    let _terminals = terminals.update_guard()?;
    let _workflows = workflows.update_guard()?;
    let _servers = servers.update_guard()?;
    let _preview = preview.update_guard()?;
    one_instance()?;
    hub.while_idle_for_update(|| task(&hub))
}

fn copy_tree(source: &Path, dest: &Path, depth: u8) -> Result<(), String> {
    if depth > 64 {
        return Err("Слишком глубокий каталог профиля".into());
    }
    let fail = |e: std::io::Error| format!("Не удалось создать копию профиля. {e}");
    for entry in fs::read_dir(source).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let name = entry.file_name();
        if depth == 0
            && matches!(
                name.to_str(),
                Some(
                    "mecode.lock" | "webview" | "update-backups" | "cli-accounts" | "recovery-v1"
                        | "speech" | "cloud-agents"
                )
            )
        {
            continue;
        }
        let meta = fs::symlink_metadata(entry.path()).map_err(fail)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("В профиле обнаружена ссылка. Откат отменён.".into());
            }
        }
        let target = dest.join(name);
        if meta.is_dir() {
            fs::create_dir(&target).map_err(fail)?;
            copy_tree(&entry.path(), &target, depth + 1)?;
        } else if meta.is_file() {
            if fs::copy(entry.path(), target).map_err(fail)? != meta.len() {
                return Err("Данные изменились во время копирования".into());
            }
        } else {
            return Err("Неизвестный объект в профиле. Откат отменён.".into());
        }
    }
    Ok(())
}

// Keep the backup private and separate from CLI sign-ins, webview and old copies.
pub(super) fn backup(root: &Path) -> Result<(), String> {
    let parent = root.join("update-backups");
    fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
    if parent.canonicalize().map_err(|e| e.to_string())?.parent()
        != Some(root.canonicalize().map_err(|e| e.to_string())?.as_path())
    {
        return Err("Недопустимый каталог резервных копий".into());
    }
    let dir = tempfile::Builder::new()
        .prefix(&format!("v{}-", env!("CARGO_PKG_VERSION")))
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    copy_tree(root, dir.path(), 0)?;
    let _ = dir.keep();
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn backup_preserves_chats_and_skips_signins() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in ["cli-accounts", "speech", "cloud-agents", "rooms/abc/attachments"] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        std::fs::write(root.join("rooms/abc/attachments/text"), b"hello").unwrap();
        std::fs::write(root.join("preferences.json"), b"{}").unwrap();
        super::backup(root).unwrap();
        let copy = root
            .join("update-backups")
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            std::fs::read(copy.join("rooms/abc/attachments/text")).unwrap(),
            b"hello"
        );
        assert!(copy.join("preferences.json").exists());
        for path in ["cli-accounts", "update-backups", "speech", "cloud-agents"] {
            assert!(!copy.join(path).exists(), "{path}");
        }
    }
}
