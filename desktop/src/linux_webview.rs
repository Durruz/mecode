//! GTK callbacks stay on the main thread. The remote cloud views never get this bridge.
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use webkit2gtk::{FileChooserRequestExt, PermissionRequestExt, SettingsExt,
    UserMediaPermissionRequest, UserMediaPermissionRequestExt, WebViewExt};

thread_local! {
    static FILES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

fn local(uris: Vec<gio::glib::GString>) -> Vec<PathBuf> {
    uris.iter().filter_map(|uri| {
        let url = tauri::Url::parse(uri).ok()?;
        (url.scheme() == "file").then(|| url.to_file_path().ok()).flatten()
    }).collect()
}

fn match_files(mut paths: Vec<PathBuf>, names: &[String]) -> Option<Vec<PathBuf>> {
    names.iter().map(|name| {
        let i = paths.iter().position(|p| p.file_name().and_then(|n| n.to_str()) == Some(name))?;
        Some(paths.remove(i))
    }).collect()
}

#[tauri::command]
pub async fn linux_file_paths(window: tauri::WebviewWindow, names: Vec<String>, paste: bool) -> Result<Vec<PathBuf>, String> {
    if window.label() != "main" || names.is_empty() || names.len() > 512 {
        return Err("Недопустимый список файлов".into());
    }
    let (send, receive) = tokio::sync::oneshot::channel();
    window.run_on_main_thread(move || {
        let paths = if paste {
            local(gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).wait_for_uris())
        } else {
            FILES.with(|files| files.take())
        };
        let _ = send.send(match_files(paths, &names));
    }).map_err(|e| e.to_string())?;
    receive.await.map_err(|e| e.to_string())?.ok_or("Не удалось получить путь. Выберите локальный файл или папку через «+».".into())
}

pub fn install(window: &tauri::WebviewWindow, files: bool) -> tauri::Result<()> {
    window.with_webview(move |platform| {
        let view = platform.inner();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_enable_media_stream(true);
            settings.set_enable_webrtc(true);
        }
        let audio = Cell::new(false);
        view.connect_permission_request(move |web, request| {
            let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() else { return false };
            if !media.is_for_audio_device() || media.is_for_video_device() ||
                !web.uri().is_some_and(|uri| uri.starts_with("tauri://localhost/")) {
                request.deny();
                return true;
            }
            if !audio.get() {
                let parent = web.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok());
                let question = gtk::MessageDialog::new(parent.as_ref(), gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question, gtk::ButtonsType::YesNo,
                    mecode_core::words::say("Разрешить Mecode использовать микрофон до закрытия окна?", "Allow Mecode to use the microphone until this window closes?"));
                audio.set(question.run() == gtk::ResponseType::Yes);
                question.close();
            }
            if audio.get() { request.allow() } else { request.deny() }
            true
        });
        if !files { return; }
        view.connect_drag_data_received(|_,_,_,_,data,_,_| {
            let paths = local(data.uris());
            if !paths.is_empty() { FILES.with(|files| files.replace(paths)); }
        });
        view.connect_run_file_chooser(|web, request| {
            let parent = web.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok());
            let dialog = gtk::FileChooserNative::new(None, parent.as_ref(), gtk::FileChooserAction::Open, None, None);
            dialog.set_select_multiple(request.selects_multiple());
            if let Some(filter) = request.mime_types_filter() { dialog.add_filter(filter); }
            if dialog.run() == gtk::ResponseType::Accept {
                let paths = dialog.filenames();
                let names: Vec<_> = paths.iter().filter_map(|p| p.to_str()).collect();
                FILES.with(|files| files.replace(paths.clone()));
                request.select_files(&names);
            } else {
                request.cancel();
            }
            true
        });
    })
}

#[test]
fn linux_file_selection() {
    let paths = local(vec!["file:///tmp/a%20b".into(), "https://example.org/a".into(), "file:///tmp/B".into()]);
    assert_eq!(paths.len(), 2);
    assert_eq!(match_files(paths.clone(), &["a b".into()]).unwrap(), vec![PathBuf::from("/tmp/a b")]);
    assert!(match_files(paths, &["b".into()]).is_none());
}
