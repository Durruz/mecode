//! Dot and Claude Duet run in the cloud and have no public API, so Mecode shows their own sites:
//! Duet in place of the chat, Dot in a separate window. claude.ai refuses to load in a frame, so
//! Duet gets a native child window laid over the chat area. These pages get no Mecode commands:
//! Tauri rejects calls from remote origins, and the capability file covers the main window only.
use mecode_core::Hub;
use std::sync::Arc;
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    Manager, State, Url, WebviewUrl, WebviewWindowBuilder,
};

const AGENTS: [(&str, &str, &str); 2] = [
    ("dot", "Dot", "https://chatgpt.com/dots"),
    ("duet", "Claude Duet", "https://claude.ai/duet"),
];
/// Shown inside the main window, never on its own.
const EMBEDDED: &str = "duet";
/// Sites that take part in signing in. Their pop-ups have to stay connected to the agent's window.
const SIGN_IN: [&str; 9] = [
    "chatgpt.com",
    "openai.com",
    "claude.ai",
    "claude.com",
    "anthropic.com",
    "accounts.google.com",
    "appleid.apple.com",
    "login.microsoftonline.com",
    "login.live.com",
];

fn agent(id: &str) -> Result<(&'static str, Url), String> {
    let (_, name, url) = AGENTS.iter().find(|a| a.0 == id).ok_or("Неизвестный облачный агент")?;
    Ok((name, url.parse().expect("fixed address")))
}
fn navigable(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "blob") || url.as_str() == "about:blank"
}
fn stays_inside(url: &Url) -> bool {
    url.as_str() == "about:blank"
        || url.scheme() == "https"
            && url.host_str().is_some_and(|host| {
                SIGN_IN.iter().any(|site| host == *site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.')))
            })
}
/// The page can lead anywhere during sign-in, so the title always names the site being shown.
fn title(name: &str, url: &Url) -> String {
    match url.host_str() {
        Some(host) => format!("{name} · {host} — Mecode"),
        None => format!("{name} — Mecode"),
    }
}

pub fn close_all(app: &tauri::AppHandle) {
    for (id, ..) in AGENTS {
        if let Some(window) = app.get_webview_window(&format!("cloud-{id}")) {
            let _ = window.destroy();
        }
    }
}

#[tauri::command]
pub async fn cloud_agent_open(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    hub: State<'_, Arc<Hub>>,
    default_profile: State<'_, crate::notifications::DefaultProfile>,
    id: String,
    external: bool,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Только для главного окна".into());
    }
    let (name, url) = agent(&id)?;
    if external {
        return crate::settings::settings_open_url(url.as_str());
    }
    if id == EMBEDDED {
        return Err("Claude Duet открывается внутри Mecode".into());
    }
    let label = format!("cloud-{id}");
    if let Some(open) = app.get_webview_window(&label) {
        let _ = open.unminimize();
        open.show().map_err(|e| e.to_string())?;
        return open.set_focus().map_err(|e| e.to_string());
    }
    let profile = crate::local_root(&app, &hub, default_profile.0)?;
    let opened = site_window(&app, &label, name, &url, profile, default_profile.0)
        .inner_size(1100.0, 820.0)
        .min_inner_size(420.0, 480.0)
        .on_page_load(move |window, page| {
            if page.event() == PageLoadEvent::Started {
                let _ = window.set_title(&title(name, page.url()));
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    allow_notifications(&opened, &url).await
}

fn site_window<'a>(
    app: &'a tauri::AppHandle,
    label: &str,
    name: &str,
    url: &Url,
    root: std::path::PathBuf,
    default_profile: bool,
) -> WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle> {
    // Sign-ins are kept apart from the project browser, which opens arbitrary pages.
    let profile = root.join("cloud-agents");
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url.clone()))
        .title(title(name, url))
        .disable_drag_drop_handler()
        .data_directory(profile)
        .on_navigation(navigable)
        .on_new_window(|url, _| {
            if stays_inside(&url) {
                return NewWindowResponse::Allow;
            }
            if url.scheme() == "https" {
                let _ = crate::settings::settings_open_url(url.as_str());
            }
            NewWindowResponse::Deny
        });
    // A separate variable: this browser profile cannot share the main window's debugging port.
    if !default_profile {
        if let Ok(args) = std::env::var("MECODE_CLOUD_WEBVIEW2_ARGS") {
            builder = builder.additional_browser_args(&args);
        }
    }
    builder
}

/// Only the agent's own site may notify, not the sign-in pages shown in the same window.
async fn allow_notifications(opened: &tauri::WebviewWindow, url: &Url) -> Result<(), String> {
    #[cfg(windows)]
    crate::settings::set_notification_permission(opened, url, true)
        .await
        .map_err(|e| format!("Агент открыт, но уведомления не включились: {e}"))?;
    #[cfg(not(windows))]
    let _ = (opened, url);
    Ok(())
}

/// Part of the main window in physical pixels.
#[derive(Clone, Copy, serde::Deserialize)]
pub struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// Lays Claude Duet over the given part of the main window. Without an area it is hidden but keeps
/// running, so new messages and notifications still arrive. Returns the site shown there, if known.
#[cfg(windows)]
#[tauri::command]
pub async fn cloud_agent_embed(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    hub: State<'_, Arc<Hub>>,
    default_profile: State<'_, crate::notifications::DefaultProfile>,
    area: Option<Area>,
    focus: bool,
    reload: bool,
) -> Result<Option<String>, String> {
    if window.label() != "main" {
        return Err("Только для главного окна".into());
    }
    if area.is_some_and(|a| a.width < 1 || a.height < 1) {
        return Err("Недопустимый размер области".into());
    }
    let (name, url) = agent(EMBEDDED)?;
    let label = format!("cloud-{EMBEDDED}");
    if let Some(view) = app.get_webview_window(&label) {
        if reload {
            view.navigate(url).map_err(|e| e.to_string())?;
        }
        place(&view, area, focus)?;
        return Ok(view.url().ok().and_then(|u| u.host_str().map(str::to_owned)));
    }
    let Some(area) = area else { return Ok(None) };
    let root = crate::local_root(&app, &hub, default_profile.0)?;
    let view = site_window(&app, &label, name, &url, root, default_profile.0)
        .parent_raw(window.hwnd().map_err(|e| e.to_string())?)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        // There is no title bar here, so the panel header names the site being shown.
        .on_page_load(|view, page| {
            if page.event() == PageLoadEvent::Started {
                if let Some(main) = view.app_handle().get_webview_window("main") {
                    let host = serde_json::Value::from(page.url().host_str().unwrap_or_default());
                    let _ = main.eval(format!("window.mecodeDuet?.site({host})"));
                }
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    place(&view, Some(area), focus)?;
    allow_notifications(&view, &url).await.map(|_| None)
}

#[cfg(not(windows))]
#[tauri::command]
pub async fn cloud_agent_embed(area: Option<Area>, focus: bool, reload: bool) -> Result<Option<String>, String> {
    let _ = (focus, reload);
    area.map_or(Ok(None), |_| Err("Claude Duet внутри Mecode доступен в Windows".into()))
}

#[cfg(windows)]
fn place(view: &tauri::WebviewWindow, area: Option<Area>, focus: bool) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOP, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    };
    let handle = view.hwnd().map_err(|e| e.to_string())?.0 as isize;
    view.with_webview(move |webview| {
        let controller = webview.controller();
        // The window and its controller are used only on the UI thread that owns them.
        unsafe {
            let handle = handle as *mut core::ffi::c_void;
            let _ = controller.SetIsVisible(area.is_some());
            let Some(a) = area else {
                ShowWindow(handle, SW_HIDE);
                return;
            };
            SetWindowPos(handle, HWND_TOP, a.x, a.y, a.width, a.height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            if focus {
                let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn url(raw: &str) -> Url {
        raw.parse().unwrap()
    }
    #[test]
    fn only_known_agents_with_https_addresses() {
        for (id, ..) in AGENTS {
            let (_, address) = agent(id).unwrap();
            assert!(navigable(&address) && stays_inside(&address));
        }
        assert!(agent("https://example.com").is_err());
    }
    #[test]
    fn sign_in_popups_stay_and_other_links_leave() {
        for good in ["about:blank", "https://accounts.google.com/o/oauth2", "https://auth.openai.com/log-in"] {
            assert!(stays_inside(&url(good)), "{good}");
        }
        for bad in ["https://example.com", "https://notclaude.ai", "https://claude.ai.example.com", "http://claude.ai", "https://google.com"] {
            assert!(!stays_inside(&url(bad)), "{bad}");
        }
    }
    #[test]
    fn local_and_custom_schemes_are_blocked() {
        for bad in ["http://127.0.0.1:4848/", "file:///C:/Windows/win.ini", "tauri://localhost/", "javascript:alert(1)", "ms-settings:privacy"] {
            assert!(!navigable(&url(bad)), "{bad}");
        }
    }
    #[test]
    fn title_shows_the_real_site() {
        assert_eq!(title("Dot", &url("https://accounts.google.com/x")), "Dot · accounts.google.com — Mecode");
    }
}
