use std::ffi::OsStr;

use serde::Serialize;
use tauri::Url;

use mecode_core::{AgentId, Hub, agents::claude_api::{CatalogModel, ClaudeApi, suggest_alias}};
use std::sync::Arc;

#[tauri::command]
pub async fn freehand_setup(hub: tauri::State<'_, Arc<Hub>>, login: bool) -> Result<serde_json::Value, String> {
    let mut status = mecode_core::agents::freehand::setup(hub.data_dir(), login).await.map_err(|error| format!("{error:#}"))?;
    for (name, value) in hub.preferences().environment.global {
        if !value.is_empty() && name.eq_ignore_ascii_case("OPENAI_API_KEY") { status["api_key"] = true.into(); }
        if !value.is_empty() && name.eq_ignore_ascii_case("MECODE_FREEHAND_CHAT_URL") { status["chat_url"] = true.into(); }
    }
    Ok(status)
}

#[tauri::command]
pub async fn freehand_models(hub: tauri::State<'_, Arc<Hub>>, room_id: Option<String>) -> Result<serde_json::Value, String> {
    let environment = hub.preferences().environment;
    let env = match room_id {
        Some(id) => environment.for_workspace(&hub.room(&id).map_err(|error| error.to_string())?.room.workspace),
        None => environment.global.into_iter().collect(),
    };
    mecode_core::agents::freehand::models(hub.data_dir(), env).await.map_err(|error| format!("{error:#}"))
}

#[tauri::command]
pub async fn claude_api_models(base_url: String, key: String) -> Result<Vec<CatalogModel>, String> {
    let api = ClaudeApi { base_url, ..Default::default() };
    api.catalog(&key).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn claude_api_profile_models(
    hub: tauri::State<'_, Arc<Hub>>,
    id: AgentId,
) -> Result<Vec<CatalogModel>, String> {
    let api = hub.preferences().acp_profiles.get(id).and_then(|profile| profile.claude_api.clone())
        .ok_or("Профиль Claude Code не найден")?;
    let key = api.load_key(id).map_err(|error| error.to_string())?;
    api.catalog(&key).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn claude_api_check(api: ClaudeApi, key: String) -> Result<String, String> {
    api.check_tools(&key).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn claude_api_save(
    hub: tauri::State<'_, Arc<Hub>>,
    mut api: ClaudeApi,
    key: String,
    name: String,
    alias: String,
) -> Result<(), String> {
    let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
    if api.model.trim().is_empty() {
        if let Some(first) = api.visible_models().first() {
            api.model = first.clone();
        }
    }
    api.check(&key).await.map_err(|error| error.to_string())?;
    let preferences = hub.preferences();
    let name = if name.trim().is_empty() { api.provider_name() } else { name.trim().to_owned() };
    let taken: Vec<String> = preferences.acp_profiles.iter()
        .filter(|(_, profile)| !profile.archived)
        .map(|(_, profile)| profile.alias.clone())
        .collect();
    let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
    let alias = if alias.trim().is_empty() {
        suggest_alias(&name, &api.base_url, &taken)
    } else {
        alias.trim().to_owned()
    };
    api.validate().map_err(|error| error.to_string())?;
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

/// Редактирование сохранённого API-профиля. При смене адреса обязателен новый ключ:
/// он проверяется до записи и хранится под новым адресом, прежний ключ туда не уходит.
/// Ошибка на любом шаге оставляет исходный профиль и ключ рабочими.
#[tauri::command]
pub async fn claude_api_profile_update(
    hub: tauri::State<'_, Arc<Hub>>,
    id: AgentId,
    mut api: ClaudeApi,
    name: String,
    alias: String,
    key: Option<String>,
) -> Result<(), String> {
    let (old_api, old_name, old_alias, taken) = {
        let preferences = hub.preferences();
        let profile = preferences.acp_profiles.get(id).ok_or("Профиль Claude Code не найден")?;
        let old_api = profile.claude_api.clone().ok_or("Профиль не использует Claude API")?;
        let taken: Vec<String> = preferences.acp_profiles.iter()
            .filter(|(other, profile)| *other != id && !profile.archived)
            .map(|(_, profile)| profile.alias.clone())
            .collect();
        (old_api, profile.name.clone(), profile.alias.clone(), taken)
    };
    if api.model.trim().is_empty() {
        if let Some(first) = api.visible_models().first() {
            api.model = first.clone();
        }
    }
    api.validate().map_err(|error| error.to_string())?;
    let name = if name.trim().is_empty() { api.provider_name() } else { name.trim().to_owned() };
    let alias = if alias.trim().is_empty() {
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        suggest_alias(&name, &api.base_url, &taken)
    } else {
        alias.trim().to_owned()
    };
    let endpoint_changed = old_api.normalized_base().ok() != api.normalized_base().ok();
    let key = key.map(|key| key.trim().to_owned()).filter(|key| !key.is_empty());
    if endpoint_changed && key.is_none() {
        return Err("Адрес API изменился. Введите ключ для нового адреса: старый ключ туда не отправляется.".into());
    }
    if let Some(key) = &key {
        api.check(key).await.map_err(|error| error.to_string())?;
    }
    if endpoint_changed {
        let key = key.expect("ключ проверен выше");
        api.store_key(id, &key).map_err(|error| error.to_string())?;
        if let Err(error) = hub.update_api_profile(id, name, alias, api.clone()) {
            // Новый ключ относится к несменённому профилю — убираем его.
            api.discard_new_key(id);
            return Err(error.to_string());
        }
        // Прежний ключ остаётся на прежнем адресе до успешной записи профиля.
        old_api.discard_new_key(id);
    } else {
        hub.update_api_profile(id, name, alias, api.clone()).map_err(|error| error.to_string())?;
        if let Some(key) = key {
            if let Err(error) = api.store_key(id, &key) {
                let _ = hub.update_api_profile(id, old_name, old_alias, old_api);
                return Err(error.to_string());
            }
        }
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
    let url = window.url().map_err(|error| error.to_string())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str() != Some("tauri.localhost")
        || url.port().is_some()
    {
        return Err("Разрешение доступно только для локальной страницы Mecode".into());
    }
    set_notification_permission(&window, &url, enabled).await
}

/// WebView2 refuses web notifications without asking, so the site has to be allowed in advance.
#[cfg(windows)]
pub(crate) async fn set_notification_permission(
    window: &tauri::WebviewWindow,
    site: &tauri::Url,
    enabled: bool,
) -> Result<(), String> {
    use tokio::sync::oneshot;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Profile4, ICoreWebView2_13, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
    };
    use webview2_com::SetPermissionStateCompletedHandler;
    use windows_core::{HSTRING, Interface, PCWSTR};

    let origin = HSTRING::from(site.origin().ascii_serialization());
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

// A sign-in URL is short-lived. Keep it out of Windows clipboard history
// and cloud sync, even if the default browser already has foreground focus.
#[cfg(windows)]
fn write_login_link(url: &str) -> windows::core::Result<bool> {
    use windows::ApplicationModel::DataTransfer::{Clipboard, ClipboardContentOptions, DataPackage};
    let text = DataPackage::new()?;
    text.SetText(&windows::core::HSTRING::from(url))?;
    let options = ClipboardContentOptions::new()?;
    options.SetIsAllowedInHistory(false)?;
    options.SetIsRoamable(false)?;
    Clipboard::SetContentWithOptions(&text, &options)
}

#[tauri::command]
pub async fn copy_login_link(window: tauri::WebviewWindow, url: String) -> Result<(), String> {
    const FAILED: &str = "Не удалось скопировать ссылку.";
    if window.label() != "main" || url.len() > 8192 || !url.starts_with("https://")
        || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(FAILED.into());
    }
    #[cfg(windows)]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        window.run_on_main_thread(move || {
            let _ = tx.send(write_login_link(&url).unwrap_or(false));
        }).map_err(|_| FAILED.to_owned())?;
        if rx.await.unwrap_or(false) {
            return Ok(());
        }
    }
    Err(FAILED.into())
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
