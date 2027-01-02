//! Dot and Claude Duet run in the cloud and have no public API, so Mecode shows their own sites in
//! place of the chat. claude.ai refuses to load in a frame, so each agent gets a native child window
//! laid over the chat area. These pages get no Mecode commands: Tauri rejects calls from remote
//! origins, and the capability file covers the main window only.
use mecode_core::Hub;
use std::sync::Arc;
use tauri::{Manager, Url};
#[cfg(windows)]
use tauri::{
    webview::{NewWindowResponse, PageLoadEvent},
    State, WebviewUrl, WebviewWindowBuilder,
};

fn profile_dir(root: &std::path::Path, id: &str) -> std::path::PathBuf {
    if matches!(id,"dot"|"duet") { root.join("cloud-agents") }
    else { root.join("cloud-profiles").join(id) }
}

#[derive(Default)]
struct Recent(Vec<String>);
impl Recent {
    /// Сайт стал последним открытым. Возвращает тех, кто не поместился в предел: их пора закрыть.
    fn touch(&mut self, id:&str, live:usize) -> Vec<String> {
        self.0.retain(|v| v!=id);
        self.0.push(id.into());
        let extra=self.0.len().saturating_sub(live);
        self.0.drain(..extra).collect()
    }
}
/// Сколько сайтов держать открытыми. Число приходит из настроек окна.
const LIVE: std::ops::RangeInclusive<usize> = 1..=5;
fn live_limit(wanted:Option<usize>)->usize { wanted.unwrap_or(3).clamp(*LIVE.start(),*LIVE.end()) }

/// Скрытые сайты. Номер отличает это скрытие от прежнего: страницу, которую успели показать, усыплять нельзя.
#[derive(Default)]
struct Hidden { next:u64, since:std::collections::BTreeMap<String,u64> }
impl Hidden {
    /// None, если сайт уже скрыт: отсчёт до сна не начинается заново.
    fn hide(&mut self,label:&str)->Option<u64>{
        if self.since.contains_key(label){return None;}
        self.next+=1;
        self.since.insert(label.into(),self.next);
        Some(self.next)
    }
    fn show(&mut self,label:&str){self.since.remove(label);}
    fn still(&self,label:&str,turn:u64)->bool{self.since.get(label)==Some(&turn)}
}
#[cfg(windows)]
static HIDDEN: std::sync::Mutex<Hidden> = std::sync::Mutex::new(Hidden{next:0,since:std::collections::BTreeMap::new()});
/// Меню и окна закрывают сайт на секунды, ради них усыплять страницу незачем.
#[cfg(windows)]
fn sleep_after()->std::time::Duration {
    std::time::Duration::from_millis(std::env::var("MECODE_CLOUD_SLEEP_MS").ok().and_then(|v|v.parse().ok()).unwrap_or(15_000))
}
#[cfg(windows)]
static RECENT: std::sync::Mutex<Recent> = std::sync::Mutex::new(Recent(Vec::new()));
/// Sites that take part in signing in. Their pop-ups have to stay connected to the agent's window.
#[cfg(any(windows, target_os = "linux", test))]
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
    let (name,url) = match id {
        "dot" => ("Dot","https://chatgpt.com/dots"),
        "duet" => ("Claude Duet","https://claude.ai/duet"),
        _ => return Err("Неизвестный облачный агент".into())
    };
    Ok((name, url.parse().expect("fixed address")))
}
#[cfg(any(windows, target_os = "linux", test))]
fn navigable(url: &Url) -> bool {
    matches!(url.scheme(), "https" | "blob") || url.as_str() == "about:blank"
}
#[cfg(any(windows, target_os = "linux", test))]
fn stays_inside(url: &Url) -> bool {
    url.as_str() == "about:blank"
        || url.scheme() == "https"
            && url.host_str().is_some_and(|host| {
                SIGN_IN.iter().any(|site| host == *site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.')))
            })
}
/// The page can lead anywhere during sign-in, so the title always names the site being shown.
#[cfg(any(windows, target_os = "linux", test))]
fn title(name: &str, url: &Url) -> String {
    match url.host_str() {
        Some(host) => format!("{name} · {host} — Mecode"),
        None => format!("{name} — Mecode"),
    }
}

pub(crate) fn resolve(hub: &Hub,id:&str)->Result<(&'static str,Url),String>{
    let profile=hub.cloud_profile(id).ok_or("Неизвестный облачный агент")?;
    agent(match profile.kind {
        mecode_core::shtab::AgentKind::Dot=>"dot",
        mecode_core::shtab::AgentKind::Duet=>"duet",
        _=>return Err("Неизвестный облачный агент".into())
    })
}

fn label(id: &str) -> String {
    format!("cloud-{id}")
}

pub fn close_all(app: &tauri::AppHandle) {
    for (key,window) in app.webview_windows() {
        if key.strip_prefix("cloud-").is_some_and(mecode_core::shtab::cloud_id) {
            let _ = window.destroy();
        }
    }
}

#[tauri::command]
pub async fn cloud_forget(window:tauri::WebviewWindow, hub:tauri::State<'_,Arc<Hub>>,
    default_profile:tauri::State<'_,crate::notifications::DefaultProfile>, id:String, erase:bool)->Result<(),String>{
    if !matches!(window.label(),"main"|"shtab") {return Err("Только для главного окна".into());}
    resolve(&hub,&id)?;
    if erase && matches!(id.as_str(),"dot"|"duet") {return Err("shared profile".into());}
    #[cfg(windows)]
    {
        if let Some(view)=window.app_handle().get_webview_window(&label(&id)){view.destroy().map_err(|e|e.to_string())?;}
        RECENT.lock().unwrap().0.retain(|key|key!=&id);
    }
    #[cfg(target_os="linux")]
    {
        let (send,recv)=tokio::sync::oneshot::channel();
        let key=id.clone();
        window.run_on_main_thread(move ||{linux::forget(&key);let _=send.send(());}).map_err(|e|e.to_string())?;
        recv.await.map_err(|e|e.to_string())?;
    }
    if erase {
        let root=crate::local_root(window.app_handle(),&hub,default_profile.0)?;
        let dir=profile_dir(&root,&id);
        if dir.exists(){
            let base=root.join("cloud-profiles");
            if base.symlink_metadata().map_err(|e|e.to_string())?.is_symlink() || dir.canonicalize().map_err(|e|e.to_string())?.parent()!=Some(base.canonicalize().map_err(|e|e.to_string())?.as_path()){return Err("profile path".into());}
            std::fs::remove_dir_all(dir).map_err(|e|e.to_string())?;
        }
    }
    Ok(())
}

/// Opens the agent's site in the default browser.
#[tauri::command]
pub fn cloud_agent_browser(window: tauri::WebviewWindow, id: String) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Только для главного окна".into());
    }
    crate::settings::settings_open_url(resolve(&window.state::<Arc<Hub>>(),&id)?.1.as_str())
}

#[cfg(windows)]
fn site_window<'a>(
    app: &'a tauri::AppHandle,
    label: &str,
    name: &str,
    url: &Url,
    root: std::path::PathBuf,
    default_profile: bool,
) -> WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle> {
    // Sign-ins are kept apart from the project browser, which opens arbitrary pages.
    let profile = profile_dir(&root,label.strip_prefix("cloud-").unwrap());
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
#[cfg(windows)]
async fn allow_notifications(opened: &tauri::WebviewWindow, url: &Url) -> Result<(), String> {
    crate::settings::set_notification_permission(opened, url, true)
        .await
        .map_err(|e| format!("Агент открыт, но уведомления не включились: {e}"))?;
    Ok(())
}

/// Part of the main window in physical pixels.
#[derive(Clone, Copy, serde::Deserialize)]
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// Lays the agent over the given part of the main window and hides the other one. Without an area both
/// are hidden. A hidden page falls asleep after a while and wakes up without signing in again.
/// Returns the site shown there, if known.
#[cfg(windows)]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cloud_agent_embed(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    hub: State<'_, Arc<Hub>>,
    default_profile: State<'_, crate::notifications::DefaultProfile>,
    id: Option<String>,
    area: Option<Area>,
    focus: bool,
    reload: bool,
    live: Option<usize>,
) -> Result<Option<String>, String> {
    if window.label() != "main" {
        return Err("Только для главного окна".into());
    }
    if area.is_some_and(|a| a.width < 1 || a.height < 1) {
        return Err("Недопустимый размер области".into());
    }
    let shown = id.as_deref().map(|id| resolve(&hub,id).map(|found| (id, found))).transpose()?;
    for (key,view) in app.webview_windows() {
        if let Some(other)=key.strip_prefix("cloud-").filter(|s|mecode_core::shtab::cloud_id(s)) {
            if area.is_none() || id.as_deref()!=Some(other) { place(&view,None,false)?; }
        }
    }
    let Some((id, (name, url))) = shown else { return Ok(None) };
    if area.is_some() {
        let old=RECENT.lock().unwrap().touch(id,live_limit(live));
        for view in old.iter().filter_map(|key|app.get_webview_window(&label(key))) {
            HIDDEN.lock().unwrap().show(view.label());
            view.destroy().map_err(|e|e.to_string())?;
        }
    }
    if let Some(view) = app.get_webview_window(&label(id)) {
        if reload {
            view.navigate(url).map_err(|e| e.to_string())?;
        }
        // Before the first response WebView2 still shows about:blank. Leave the
        // loading message visible until ContentLoading asks the panel to sync.
        let host = view.url().map_err(|e| e.to_string())?.host_str().map(str::to_owned);
        if area.is_some() && host.is_some() {
            place(&view, area, focus)?;
        }
        return Ok(host);
    }
    if area.is_none() {
        return Ok(None);
    }
    let root = crate::local_root(&app, &hub, default_profile.0)?;
    let agent_id = id.to_owned();
    let view = site_window(&app, &label(id), name, &url, root, default_profile.0)
        .parent_raw(window.hwnd().map_err(|e| e.to_string())?)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        // There is no title bar here, so the panel header names the site being shown.
        .on_page_load(move |view, page| {
            if page.event() == PageLoadEvent::Started {
                if let Some(main) = view.app_handle().get_webview_window("main") {
                    let host = serde_json::Value::from(page.url().host_str().unwrap_or_default());
                    let id = serde_json::Value::from(agent_id.as_str());
                    let _ = main.eval(format!("window.mecodeCloud?.site({id},{host})"));
                }
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    // Keep the new window hidden. Only the main page knows whether this
    // agent is still selected and which part of the panel is unobstructed.
    allow_notifications(&view, &url).await.map(|_| None)
}

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cloud_agent_embed(
    window: tauri::WebviewWindow,
    hub: tauri::State<'_, std::sync::Arc<mecode_core::Hub>>,
    default_profile: tauri::State<'_, crate::notifications::DefaultProfile>,
    id: Option<String>,
    area: Option<Area>,
    focus: bool,
    reload: bool,
    live: Option<usize>,
) -> Result<Option<String>, String> {
    if window.label() != "main" { return Err("Только для главного окна".into()); }
    let dir = crate::local_root(window.app_handle(), &hub, default_profile.0)?;
    if let Some(key)=&id {resolve(&hub,key)?;}
    let (send, receive) = tokio::sync::oneshot::channel();
    let main = window.clone();
    window.with_webview(move |platform| {
        let _ = send.send(linux::place(platform.inner(), main, dir, id, area, focus, reload, live_limit(live)));
    }).map_err(|e| e.to_string())?;
    receive.await.map_err(|e| e.to_string())?
}

#[cfg(not(any(windows, target_os = "linux")))]
#[tauri::command]
pub async fn cloud_agent_embed(
    id: Option<String>,
    area: Option<Area>,
    focus: bool,
    reload: bool,
    live: Option<usize>,
) -> Result<Option<String>, String> {
    let _ = (id, focus, reload, live);
    area.map_or(Ok(None), |_| Err("Dot и Claude Duet внутри Mecode доступны в Windows".into()))
}

/// Страница останавливается и отдаёт память. WebView2 откажет, если она, например, проигрывает звук: тогда хватит второго шага.
#[cfg(windows)]
fn doze(controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller) {
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, TrySuspendCompletedHandler};
    use windows_core::Interface;
    // SAFETY: вызывается на потоке окна внутри with_webview. Старый WebView2 без этих интерфейсов просто не уснёт.
    unsafe {
        let Ok(core) = controller.CoreWebView2() else { return };
        if let Ok(core) = core.cast::<ICoreWebView2_19>() {
            let _ = core.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
        if let Ok(core) = core.cast::<ICoreWebView2_3>() {
            let _ = core.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
        }
    }
}
#[cfg(windows)]
fn wake(controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller) {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use windows_core::Interface;
    // SAFETY: как в doze.
    unsafe {
        let Ok(core) = controller.CoreWebView2() else { return };
        if let Ok(core) = core.cast::<ICoreWebView2_3>() { let _ = core.Resume(); }
        if let Ok(core) = core.cast::<ICoreWebView2_19>() {
            let _ = core.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        }
    }
}

#[cfg(windows)]
fn place(view: &tauri::WebviewWindow, area: Option<Area>, focus: bool) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOP, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    };
    let handle = view.hwnd().map_err(|e| e.to_string())?.0 as isize;
    if area.is_some() {
        HIDDEN.lock().unwrap().show(view.label());
    } else if let Some(turn) = HIDDEN.lock().unwrap().hide(view.label()) {
        let view = view.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(sleep_after()).await;
            let still = view.label().to_owned();
            let _ = view.with_webview(move |webview| {
                if HIDDEN.lock().unwrap().still(&still, turn) { doze(&webview.controller()); }
            });
        });
    }
    view.with_webview(move |webview| {
        let controller = webview.controller();
        if area.is_some() { wake(&controller); }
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
    fn three_views_and_persistent_profiles(){
        let mut recent=Recent::default();
        for key in ["dot","duet","a","dot"] {assert!(recent.touch(key,live_limit(None)).is_empty());}
        assert_eq!(recent.touch("b",3),["duet"]);
        assert_eq!(recent.touch("a",2),["dot"]);
        assert_eq!(recent.touch("dot",1),["b","a"],"предел уменьшили: лишние закрываются сразу");
        assert_eq!([None,Some(0),Some(2),Some(4),Some(99)].map(live_limit),[3,1,2,4,5]);
        let root=std::path::Path::new("tmp");
        assert_eq!(profile_dir(root,"dot"),root.join("cloud-agents"));
        assert_ne!(profile_dir(root,"a"),profile_dir(root,"b"));
    }
    #[test]
    fn a_page_sleeps_only_if_it_stayed_hidden(){
        let mut hidden=Hidden::default();
        let first=hidden.hide("dot").unwrap();
        assert!(hidden.hide("dot").is_none(),"повторное скрытие не начинает отсчёт заново");
        assert!(hidden.still("dot",first));
        hidden.show("dot");
        assert!(!hidden.still("dot",first),"показали раньше срока");
        let second=hidden.hide("dot").unwrap();
        assert!(!hidden.still("dot",first) && hidden.still("dot",second),"старый отсчёт новую страницу не усыпит");
    }
    #[test]
    fn only_known_agents_with_https_addresses() {
        for id in ["dot","duet"] {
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
