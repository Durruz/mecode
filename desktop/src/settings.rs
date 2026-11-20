use std::ffi::OsStr;

use serde::Serialize;
use tauri::Url;

#[derive(Serialize)]
pub struct EnvironmentStatus {
    name: &'static str,
    present: bool,
}

#[tauri::command]
pub fn settings_environment() -> Vec<EnvironmentStatus> {
    [
        "PATH",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NO_PROXY",
    ]
    .into_iter()
    .map(|name| EnvironmentStatus {
        name,
        present: std::env::var_os(name).is_some(),
    })
    .collect()
}

#[tauri::command]
pub fn settings_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[tauri::command]
pub fn settings_open_url(url: &str) -> Result<(), String> {
    if url.len() > 8192 {
        return Err("Адрес слишком длинный".into());
    }
    let url = Url::parse(url).map_err(|_| "Введите полный адрес HTTP или HTTPS")?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Введите адрес HTTP или HTTPS без учётных данных".into());
    }
    open_associated(OsStr::new(url.as_str()))
        .map_err(|_| "Не удалось открыть браузер по умолчанию".into())
}

#[cfg(windows)]
pub(super) fn open_associated(target: &OsStr) -> Result<(), ()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *const c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    let target: Vec<u16> = target.encode_wide().chain([0]).collect();
    let operation: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            null(),
            operation.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            1,
        )
    };
    if result <= 32 {
        return Err(());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn open_associated(target: &OsStr) -> Result<(), ()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|_| ())
}
