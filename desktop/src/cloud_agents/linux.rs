//! Plain WebKitGTK views. No Tauri handler, injected scripts or local API credentials.
use super::*;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use webkit2gtk::{
    NavigationPolicyDecision, NavigationPolicyDecisionExt, PolicyDecisionExt, PolicyDecisionType,
    URIRequestExt, WebContext, WebView, WebViewExt, WebsiteDataManager,
};

struct Panel {
    layer: gtk::Overlay,
    recent: Recent,
    views: HashMap<String, WebView>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

pub(super) fn forget(id:&str) {
    PANEL.with(|state| if let Some(panel)=state.borrow_mut().as_mut(){
        panel.recent.0.retain(|key|key!=id);
        if let Some(view)=panel.views.remove(id){ panel.layer.remove(&view); }
    });
}

fn restrict(view: &WebView) {
    view.connect_decide_policy(|_, policy, kind| {
        if !matches!(kind, PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction) {
            return false;
        }
        let url = policy.downcast_ref::<NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action()).and_then(|a| a.request())
            .and_then(|r| r.uri()).and_then(|s| Url::parse(&s).ok());
        if url.as_ref().is_some_and(navigable) { return false; }
        policy.ignore();
        true
    });
}

fn create(main: &tauri::WebviewWindow, context: &WebContext, id: &str, name: &'static str) -> WebView {
    let view = WebView::with_context(context);
    restrict(&view);
    let id = serde_json::Value::from(id);
    let handle = main.app_handle().clone();
    view.connect_uri_notify(move |v| {
        if let Some(window) = handle.get_webview_window("main") {
            let host = serde_json::Value::from(host(v).unwrap_or_default());
            let _ = window.eval(format!("window.mecodeCloud?.site({id},{host})"));
        }
    });
    view.connect_create(move |parent, action| {
        let url = action.request()?.uri()?.parse::<Url>().ok()?;
        if !stays_inside(&url) {
            if action.is_user_gesture() && url.scheme() == "https" {
                let _ = crate::settings::settings_open_url(url.as_str());
            }
            return None;
        }
        let popup = WebView::with_related_view(parent);
        restrict(&popup);
        let win = gtk::Window::new(gtk::WindowType::Toplevel);
        win.set_default_size(720, 660);
        win.set_title(&title(name, &url));
        if let Some(owner) = parent.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) {
            win.set_transient_for(Some(&owner));
            win.set_destroy_with_parent(true);
        }
        win.add(&popup);
        popup.connect_uri_notify(|v| {
            if let Some(w) = v.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) {
                if let Some(u) = v.uri().and_then(|s| Url::parse(&s).ok()) {
                    w.set_title(&title("Mecode", &u));
                }
            }
        });
        popup.connect_close(|v| {
            if let Some(w) = v.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) {
                w.close();
            }
        });
        win.show_all();
        Some(popup.upcast())
    });
    view.set_halign(gtk::Align::Start);
    view.set_valign(gtk::Align::Start);
    view
}

fn host(view: &WebView) -> Option<String> {
    Url::parse(&view.uri()?).ok()?.host_str().map(str::to_owned)
}

pub(super) fn place(
    main: WebView, window: tauri::WebviewWindow, dir: std::path::PathBuf,
    id: Option<String>, area: Option<Area>, focus: bool, reload: bool, live: usize,
) -> Result<Option<String>, String> {
    PANEL.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(panel) = state.as_ref() {
            for (key, site) in &panel.views {
                if area.is_none() || Some(key) != id.as_ref() { site.hide(); }
            }
        }
        let (Some(id), Some(area)) = (id, area) else { return Ok(None) };
        let (name, url) = resolve(&window.state::<Arc<Hub>>(),&id)?;
        let dir=profile_dir(&dir,&id);
        let scale = main.scale_factor().max(1);
        let Area { x, y, width, height } = area;
        if x < 0 || y < 0 || width < 1 || height < 1 ||
            x.saturating_add(width) > main.allocated_width() * scale + 2 ||
            y.saturating_add(height) > main.allocated_height() * scale + 2 {
            return Err("Недопустимый размер области".into());
        }
        if state.is_none() {
            let container = main.parent().and_then(|w| w.downcast::<gtk::Box>().ok())
                .ok_or("Не найдена область чата")?;
            let layer = gtk::Overlay::new();
            container.remove(&main);
            layer.add(&main);
            container.pack_start(&layer, true, true, 0);
            layer.show_all();
            *state = Some(Panel { layer, recent:Recent::default(), views: HashMap::new() });
        }
        let panel = state.as_mut().unwrap();
        for old in panel.recent.touch(&id, live) {
            if let Some(v)=panel.views.remove(&old){ panel.layer.remove(&v); }
        }
        let site = panel.views.entry(id.clone()).or_insert_with(|| {
            let data = WebsiteDataManager::builder()
                .base_data_directory(dir.join("data").to_string_lossy().as_ref())
                .base_cache_directory(dir.join("cache").to_string_lossy().as_ref()).build();
            let context = WebContext::with_website_data_manager(&data);
            let v = create(&window, &context, &id, name);
            panel.layer.add_overlay(&v);
            v
        });
        site.set_margin_start(x / scale);
        site.set_margin_top(y / scale);
        site.set_size_request((width / scale).max(1), (height / scale).max(1));
        site.show();
        if reload || site.uri().is_none() { site.load_uri(url.as_str()); }
        if focus { site.grab_focus(); }
        Ok(host(site))
    })
}
