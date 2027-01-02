//! Separate «Штаб» window. It shows the same local page as the main window panel, but has its own
//! WebView, size and position. Navigation stays on that page; keys come from `api_access.js` only
//! in the top frame of a local origin and are never put into an address, event or log.
use mecode_core::Hub;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "shtab";
const PAGE: &str = "/shtab.html";
const MIN_WIDTH: f64 = 560.0;
const MIN_HEIGHT: f64 = 420.0;
const DEFAULT_WIDTH: f64 = 1080.0;
const DEFAULT_HEIGHT: f64 = 780.0;

/// Address and keys of the local API. They live in one place for both the main and the «Штаб» window.
pub struct Access {
    pub api: String,
    pub keys: mecode_server::ApiKeys,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Saved {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    scale: f64,
}

fn intersection(a: Rect, b: Rect) -> i64 {
    let left = a.x.max(b.x) as i64;
    let top = a.y.max(b.y) as i64;
    let right = (a.x as i64 + a.width as i64).min(b.x as i64 + b.width as i64);
    let bottom = (a.y as i64 + a.height as i64).min(b.y as i64 + b.height as i64);
    if right <= left || bottom <= top { 0 } else { (right - left) * (bottom - top) }
}

/// Fits a saved physical rectangle onto the monitors that are connected now. The apparent size
/// stays the same when the scale factor of the target monitor differs from the saved one, and the
/// window never ends up outside the visible work area.
fn fit_window(saved: Saved, monitors: &[WorkArea]) -> Option<Rect> {
    if saved.width == 0 || saved.height == 0 || !saved.scale.is_finite() || saved.scale <= 0.0 {
        return None;
    }
    let monitors: Vec<_> = monitors.iter().copied().filter(|m| m.width > 0 && m.height > 0 && m.scale > 0.0).collect();
    if monitors.is_empty() {
        return None;
    }
    let saved_rect = Rect { x: saved.x, y: saved.y, width: saved.width, height: saved.height };
    let target = monitors
        .iter()
        .max_by_key(|m| (intersection(saved_rect, Rect { x: m.x, y: m.y, width: m.width, height: m.height }), m.scale.to_bits()))
        .copied()
        .unwrap_or(monitors[0]);
    let scale = saved.scale;
    let ratio = target.scale / scale;
    let min_w = (MIN_WIDTH * target.scale).round() as u32;
    let min_h = (MIN_HEIGHT * target.scale).round() as u32;
    let want_w = (saved.width as f64 * ratio).round().max(1.0) as u32;
    let want_h = (saved.height as f64 * ratio).round().max(1.0) as u32;
    let width = want_w.max(min_w).min(target.width);
    let height = want_h.max(min_h).min(target.height);
    let max_x = target.x as i64 + target.width as i64 - width as i64;
    let max_y = target.y as i64 + target.height as i64 - height as i64;
    let x = (saved.x as f64).clamp(target.x as f64, max_x as f64) as i32;
    let y = (saved.y as f64).clamp(target.y as f64, max_y as f64) as i32;
    Some(Rect { x, y, width, height })
}

/// Передаёт странице состояние сворачивания окна. WebView2 не меняет `document.hidden`,
/// когда окно свёрнуто, поэтому клиент «Штаба» прячется и возвращается по этим событиям.
pub fn watch_minimized(window: &tauri::WebviewWindow) {
    use std::cell::Cell;
    let target = window.clone();
    let was_minimized = Cell::new(false);
    window.on_window_event(move |event| {
        if !matches!(event, tauri::WindowEvent::Resized(_)) {
            return;
        }
        let Ok(minimized) = target.is_minimized() else { return };
        if was_minimized.replace(minimized) == minimized {
            return;
        }
        let script = if minimized {
            "window.dispatchEvent(new Event('mecode-window-minimized'));"
        } else {
            "window.dispatchEvent(new Event('mecode-window-restored'));"
        };
        let _ = target.eval(script);
    });
}

fn path(hub: &Hub) -> std::path::PathBuf {
    hub.data_dir().join("shtab-window.json")
}

fn load(hub: &Hub) -> Option<Saved> {
    let bytes = std::fs::read(path(hub)).ok()?;
    let saved: Saved = serde_json::from_slice(&bytes).ok()?;
    (saved.width > 0 && saved.height > 0 && saved.scale.is_finite() && saved.scale > 0.0).then_some(saved)
}

fn save(hub: &Hub, saved: Saved) {
    if let Ok(bytes) = serde_json::to_vec(&saved) {
        let _ = std::fs::create_dir_all(hub.data_dir());
        let _ = std::fs::write(path(hub), bytes);
    }
}

/// Окно любого вида умеет сообщить своё место и размер.
pub(crate) trait Remembered {
    fn is_minimized(&self) -> bool;
    fn hub(&self) -> Option<Arc<Hub>>;
    fn placement(&self) -> Option<Saved>;
}

fn placement<P, S>(position: Result<P, tauri::Error>, size: Result<S, tauri::Error>, scale: Result<f64, tauri::Error>) -> Option<Saved>
where
    P: Into<tauri::PhysicalPosition<i32>>,
    S: Into<tauri::PhysicalSize<u32>>,
{
    let (Ok(position), Ok(size), Ok(scale)) = (position, size, scale) else { return None };
    let position: tauri::PhysicalPosition<i32> = position.into();
    let size: tauri::PhysicalSize<u32> = size.into();
    if size.width == 0 || size.height == 0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    Some(Saved { x: position.x, y: position.y, width: size.width, height: size.height, scale })
}

impl Remembered for tauri::Window {
    fn is_minimized(&self) -> bool { tauri::Window::is_minimized(self).unwrap_or(false) }
    fn hub(&self) -> Option<Arc<Hub>> { self.app_handle().try_state::<Arc<Hub>>().map(|hub| hub.inner().clone()) }
    fn placement(&self) -> Option<Saved> { placement(self.outer_position(), self.inner_size(), self.scale_factor()) }
}

impl Remembered for tauri::WebviewWindow {
    fn is_minimized(&self) -> bool { tauri::WebviewWindow::is_minimized(self).unwrap_or(false) }
    fn hub(&self) -> Option<Arc<Hub>> { self.app_handle().try_state::<Arc<Hub>>().map(|hub| hub.inner().clone()) }
    fn placement(&self) -> Option<Saved> { placement(self.outer_position(), self.inner_size(), self.scale_factor()) }
}

/// Remembers the current window geometry. Called on move/resize and again before the window closes.
pub(crate) fn remember<W: Remembered>(window: &W, force: bool) {
    if window.is_minimized() { return; }
    if !force {
        // Dragging sends many move events; the file is only rewritten every few hundred ms.
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap();
        let now = Instant::now();
        if last.is_some_and(|at| now.duration_since(at) < Duration::from_millis(350)) {
            return;
        }
        *last = Some(now);
    }
    let Some(hub) = window.hub() else { return };
    let Some(saved) = window.placement() else { return };
    save(&hub, saved);
}

fn monitors(window: &tauri::WebviewWindow) -> Vec<WorkArea> {
    window.available_monitors().unwrap_or_default().iter().map(|monitor| {
        let area = monitor.work_area();
        WorkArea {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width,
            height: area.size.height,
            scale: monitor.scale_factor(),
        }
    }).collect()
}

fn local_page(url: &tauri::Url) -> bool {
    matches!((url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")))
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == PAGE
}

fn raise(window: &tauri::WebviewWindow) -> Result<(), String> {
    let _ = window.unminimize();
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())
}

fn activate_main(app: &tauri::AppHandle) -> Result<tauri::WebviewWindow, String> {
    let main = app.get_webview_window("main").ok_or("Откройте Mecode на компьютере")?;
    let _ = main.unminimize();
    let _ = main.show();
    let _ = main.set_focus();
    Ok(main)
}

fn cloud_id(id: &str) -> Result<&str, String> {
    mecode_core::shtab::cloud_id(id).then_some(id).ok_or_else(|| "Неизвестный облачный агент".into())
}

/// Opens the single additional «Штаб» window or raises it when it already exists.
#[tauri::command]
pub async fn open_shtab(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    hub: State<'_, Arc<Hub>>,
    default_profile: State<'_, crate::notifications::DefaultProfile>,
    access: State<'_, Access>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Только для главного окна".into());
    }
    if let Some(existing) = app.get_webview_window(LABEL) {
        return raise(&existing);
    }
    let initial = load(&hub);
    let script = format!(
        "({})({}, {}, {});",
        include_str!("api_access.js").trim_end(),
        serde_json::json!(access.api),
        serde_json::to_string(&access.keys).map_err(|e| e.to_string())?,
        serde_json::Value::Null
    );
    let mut builder = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("shtab.html".into()))
        .title(mecode_core::words::say("Mecode · Штаб", "Mecode · Shtab"))
        .inner_size(DEFAULT_WIDTH, DEFAULT_HEIGHT)
        .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
        .visible(false)
        .disable_drag_drop_handler()
        .on_navigation(local_page)
        .initialization_script(&script);
    #[cfg(target_os = "linux")]
    {
        builder = builder.initialization_script("window.MECODE_OS = 'linux';");
    }
    if !default_profile.0 {
        builder = builder.data_directory(hub.data_dir().join("webview"));
        if let Ok(args) = std::env::var("MECODE_WEBVIEW2_ARGS") {
            builder = builder.additional_browser_args(&args);
        }
    }
    let opened = builder.build().map_err(|e| e.to_string())?;
    watch_minimized(&opened);
    #[cfg(target_os = "linux")]
    crate::linux_webview::install(&opened, false).map_err(|e| e.to_string())?;
    if let Some(rect) = initial.and_then(|saved| fit_window(saved, &monitors(&opened))) {
        let _ = opened.set_position(tauri::PhysicalPosition::new(rect.x, rect.y));
        let _ = opened.set_size(tauri::PhysicalSize::new(rect.width, rect.height));
    }
    opened.show().map_err(|e| e.to_string())?;
    let _ = opened.set_focus();
    Ok(())
}

/// Raises the «Штаб» window if it exists. The sidebar tile uses it so a second window is not created.
#[tauri::command]
pub fn focus_shtab(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<bool, String> {
    if !matches!(window.label(), "main" | LABEL) {
        return Err("Недоступно в этом окне".into());
    }
    let Some(existing) = app.get_webview_window(LABEL) else { return Ok(false) };
    raise(&existing)?;
    Ok(true)
}

/// Closes the separate window and brings the «Штаб» screen back to the main window.
#[tauri::command]
pub fn return_shtab(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("Только для окна Штаба".into());
    }
    // Окно закрывается командой, без CloseRequested: сохраняем место и размер сами.
    if let Some(separate) = app.get_webview_window(LABEL) {
        remember(&separate, true);
        let _ = separate.destroy();
    }
    let main = activate_main(&app)?;
    main.eval("window.mecodeShtab?.show?.();").map_err(|e| e.to_string())
}

/// Ready-made letter in the person's own mail program. Mecode sends nothing itself.
fn mail_link(to: &str, subject: &str, body: &str) -> String {
    let encode = |text: &str| text.bytes().map(|b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }
    }).collect::<String>();
    format!("mailto:{}?subject={}&body={}", encode(to).replace("%40", "@"), encode(subject), encode(body))
}

/// The address must already be saved for one of the Dots: a page cannot pick another recipient.
#[tauri::command]
pub fn shtab_mail(window: tauri::WebviewWindow, hub: State<'_, Arc<Hub>>, to: String, subject: String, body: String) -> Result<(), String> {
    if !matches!(window.label(), "main" | LABEL) || !hub.shtab().shared.mail.values().any(|mail| *mail == to) {
        return Err("Сначала сохраните почту этого Dot".into());
    }
    if subject.chars().count() > 200 || body.chars().count() > 300 {
        return Err("Письмо слишком длинное".into());
    }
    crate::settings::open_associated(std::ffi::OsStr::new(&mail_link(&to, &subject, &body)))
        .map_err(|_| "Не удалось открыть почту. Выберите почтовую программу в настройках Windows".into())
}

/// Opens a verified chat in the main window after a click in the separate «Штаб» window.
#[tauri::command]
pub fn shtab_open_room(app: tauri::AppHandle, window: tauri::WebviewWindow, hub: State<'_, Arc<Hub>>, room_id: String, files: Option<bool>) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("Только для окна Штаба".into());
    }
    if room_id.is_empty() || room_id.len() > 200 || hub.room(&room_id).is_err() {
        return Err("Чат не найден".into());
    }
    let main = activate_main(&app)?;
    let encoded = serde_json::to_string(&room_id).map_err(|e| e.to_string())?;
    if files.unwrap_or(false) {
        return main.eval(format!("window.mecodeShtab?.openFiles?.({encoded});")).map_err(|e| e.to_string());
    }
    main.eval(format!(
        "window.MECODE_OPEN_ROOM={encoded};window.dispatchEvent(new Event('mecode-open-room'));"
    )).map_err(|e| e.to_string())
}

/// Opens Dot or Claude Duet in the main window only. The separate window cannot navigate to their sites.
#[tauri::command]
pub fn shtab_open_cloud(app: tauri::AppHandle, window: tauri::WebviewWindow, id: String) -> Result<(), String> {
    if window.label() != LABEL {
        return Err("Только для окна Штаба".into());
    }
    let id = cloud_id(&id)?;
    let (name,_)=crate::cloud_agents::resolve(&app.state::<Arc<Hub>>(),id)?;
    let main = activate_main(&app)?;
    let encoded = serde_json::to_string(id).map_err(|e| e.to_string())?;
    let name = serde_json::to_string(&name).map_err(|e| e.to_string())?;
    main.eval(format!("window.mecodeCloud?.open({encoded},{name});")).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shtab_letter_cannot_gain_extra_fields() {
        let link = mail_link("dot+1@example.com", "Проверь & Штаб", "Раз\nдва?cc=x@y.z");
        assert!(link.starts_with("mailto:dot%2B1@example.com?subject=%D0%9F"), "{link}");
        assert!(link.contains("%20%26%20") && link.contains("%0A") && link.ends_with("%3Fcc%3Dx%40y.z"), "{link}");
        assert_eq!((link.matches('&').count(), link.matches('?').count()), (1, 1));
    }

    fn monitor(x: i32, y: i32, width: u32, height: u32, scale: f64) -> WorkArea {
        WorkArea { x, y, width, height, scale }
    }

    #[test]
    fn saved_window_stays_on_a_connected_monitor_of_another_scale() {
        let primary = monitor(0, 0, 1920, 1040, 1.0);
        let second = monitor(1920, 0, 2560, 1400, 1.5);
        let saved = Saved { x: 2100, y: 100, width: 900, height: 600, scale: 1.0 };
        let fitted = fit_window(saved, &[primary, second]).unwrap();
        assert_eq!(fitted, Rect { x: 2100, y: 100, width: 1350, height: 900 });
    }

    #[test]
    fn a_monitor_that_is_gone_is_not_used_and_the_window_is_clamped() {
        let primary = monitor(0, 0, 1280, 720, 1.25);
        let saved = Saved { x: 3000, y: 70, width: 1000, height: 800, scale: 1.0 };
        let fitted = fit_window(saved, &[primary]).unwrap();
        assert_eq!((fitted.x, fitted.y, fitted.width, fitted.height), (30, 0, 1250, 720));
    }

    #[test]
    fn minimum_size_and_bad_values_are_handled() {
        let primary = monitor(0, 0, 1920, 1040, 1.0);
        let tiny = Saved { x: 10, y: 20, width: 100, height: 80, scale: 1.0 };
        assert_eq!(fit_window(tiny, &[primary]).unwrap(), Rect { x: 10, y: 20, width: 560, height: 420 });
        assert!(fit_window(Saved { x: 0, y: 0, width: 0, height: 500, scale: 1.0 }, &[primary]).is_none());
        assert!(fit_window(Saved { x: 0, y: 0, width: 500, height: 500, scale: 0.0 }, &[primary]).is_none());
        assert!(fit_window(tiny, &[]).is_none());
    }

    #[test]
    fn only_local_shtab_page_is_navigable_and_fixed_cloud_ids_are_accepted() {
        let url = |raw: &str| raw.parse::<tauri::Url>().unwrap();
        assert!(local_page(&url("http://tauri.localhost/shtab.html")));
        assert!(local_page(&url("tauri://localhost/shtab.html")));
        assert!(!local_page(&url("http://tauri.localhost/index.html")));
        assert!(!local_page(&url("https://example.com/shtab.html")));
        assert!(!local_page(&url("tauri://other/shtab.html")));
        assert!(!local_page(&url("http://tauri.localhost:1/shtab.html")));
        assert_eq!(cloud_id("dot").unwrap(), "dot");
        assert_eq!(cloud_id("duet").unwrap(), "duet");
        assert!(cloud_id("https://example.com").is_err());
    }
}
