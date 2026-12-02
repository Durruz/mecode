use std::ffi::OsStr;

use serde::Serialize;
use tauri::Url;

use mecode_core::{AgentId, Hub, agents::claude_api::ClaudeApi};
use std::sync::Arc;

#[tauri::command]
pub async fn claude_api_models(base_url: String, key: String) -> Result<Vec<String>, String> {
    let api = ClaudeApi { base_url, ..Default::default() };
    api.models(&key).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn claude_api_profile_models(
    hub: tauri::State<'_, Arc<Hub>>,
    id: AgentId,
) -> Result<Vec<String>, String> {
    let api = hub.preferences().acp_profiles.get(id).and_then(|profile| profile.claude_api.clone())
        .ok_or("Профиль Claude Code не найден")?;
    let key = api.load_key(id).map_err(|error| error.to_string())?;
    api.models(&key).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn claude_api_check(api: ClaudeApi, key: String) -> Result<(), String> {
    api.check(&key).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn claude_api_save(
    hub: tauri::State<'_, Arc<Hub>>,
    api: ClaudeApi,
    key: String,
    name: String,
    alias: String,
) -> Result<(), String> {
    let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
    api.check(&key).await.map_err(|error| error.to_string())?;
    let name = if name.is_empty() { api.model.chars().take(25).collect() } else { name };
    let alias = if alias.is_empty() {
        let base: String = api.model.to_ascii_lowercase().chars()
            .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '_' })
            .skip_while(|c| !c.is_ascii_lowercase()).take(22).collect();
        let base = base.trim_end_matches('_');
        let base = if base.is_empty() { "agent" } else { base };
        let preferences = hub.preferences();
        if matches!(base, "claude" | "codex" | "acp" | "all" | "both" | "user" | "system")
            || preferences.acp_profiles.iter().any(|(_, profile)| !profile.archived && profile.alias == base)
        {
            format!("{base}_{}", &id.name()[4..12])
        } else {
            base.to_owned()
        }
    } else {
        alias
    };
    api.store_key(id, &key).map_err(|error| error.to_string())?;
    let result = hub.patch_preferences(serde_json::json!({
        "acp_profiles": { "entries": { id.name(): {
            "name": name, "alias": alias, "launch": { "bin": "", "args": [] },
            "claude_api": api,
        }}}
    }));
    if let Err(error) = result {
        api.discard_new_key(id);
        return Err(error.to_string());
    }
    Ok(())
}

#[tauri::command]
pub async fn claude_api_replace_key(
    hub: tauri::State<'_, Arc<Hub>>,
    id: AgentId,
    key: String,
) -> Result<(), String> {
    let api = hub.preferences().acp_profiles.get(id).and_then(|profile| profile.claude_api.clone())
        .ok_or("Профиль Claude Code не найден")?;
    api.check(&key).await.map_err(|error| error.to_string())?;
    api.store_key(id, &key).map_err(|error| error.to_string())
}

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
#[cfg(windows)]
pub async fn settings_notification_permission(
    window: tauri::WebviewWindow,
    enabled: bool,
) -> Result<(), String> {
    use tokio::sync::oneshot;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile4, ICoreWebView2_13, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
    };
    use webview2_com::SetPermissionStateCompletedHandler;
    use windows_core::{HSTRING, Interface, PCWSTR};

    let url = window.url().map_err(|error| error.to_string())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str() != Some("tauri.localhost")
        || url.port().is_some()
    {
        return Err("Разрешение доступно только для локальной страницы Mecode".into());
    }
    let origin = HSTRING::from(url.origin().ascii_serialization());
    let state = if enabled {
        COREWEBVIEW2_PERMISSION_STATE_ALLOW
    } else {
        COREWEBVIEW2_PERMISSION_STATE_DEFAULT
    };
    let (start_tx, start_rx) = oneshot::channel();
    let (done_tx, done_rx) = oneshot::channel();
    window
        .with_webview(move |webview| {
            let done = SetPermissionStateCompletedHandler::create(Box::new(move |result| {
                let _ = done_tx.send(result.map_err(|error| error.to_string()));
                Ok(())
            }));
            // The controller and its profile are used only on the WebView2 UI thread.
            let result = unsafe {
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|core| core.cast::<ICoreWebView2_13>())
                    .and_then(|core| core.Profile())
                    .and_then(|profile| profile.cast::<ICoreWebView2Profile4>())
                    .and_then(|profile| {
                        profile.SetPermissionState(
                            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
                            PCWSTR(origin.as_ptr()),
                            state,
                            &done,
                        )
                    })
            };
            let _ = start_tx.send(result.map_err(|error| error.to_string()));
        })
        .map_err(|error| error.to_string())?;
    start_rx.await.map_err(|error| error.to_string())??;
    done_rx.await.map_err(|error| error.to_string())?
}

#[tauri::command]
#[cfg(not(windows))]
pub fn settings_notification_permission(enabled: bool) -> Result<(), String> {
    let _ = enabled;
    Err("Настройка разрешения WebView2 доступна в Windows".into())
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
