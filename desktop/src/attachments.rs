//! Локальные ссылки: WebView2 знает пути только реально переданных пользователем File.
//! Содержимое больших файлов не читается и не передаётся по IPC или HTTP.
use std::{path::PathBuf, sync::Arc};

#[tauri::command]
pub async fn attach_local_reference(
    hub: tauri::State<'_, Arc<mecode_core::Hub>>,
    room_id: String,
    path: PathBuf,
) -> Result<mecode_core::Attachment, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || hub.add_local_reference(&room_id, path))
        .await.map_err(|e| e.to_string())?.map_err(|e| format!("{e:#}"))
}

/// HTML5 оставляет доступными превью, обычный выбор файлов и перетаскивание чатов.
/// Для крупных файлов и каталогов запрашиваем у WebView2 пути без чтения байтов.
#[cfg(windows)]
pub fn install(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2File, ICoreWebView2WebMessageReceivedEventArgs2};
    use windows_core::{Interface, HSTRING, PWSTR};

    window.with_webview(|webview| {
        // WebView2 вызывает обработчик на потоке окна; объекты COM его не покидают.
        let handler = WebMessageReceivedEventHandler::create(Box::new(|sender, args| unsafe {
            let (Some(core), Some(args)) = (sender, args) else { return Ok(()) };
            let mut raw = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut raw).is_err() { return Ok(()) }
            let message = take_pwstr(raw);
            let Some(id) = message.strip_prefix("mecode:paths:") else { return Ok(()) };
            if uuid::Uuid::parse_str(id).is_err() { return Ok(()) }
            args.Source(&mut raw)?;
            let source = take_pwstr(raw);
            let Ok(url) = tauri::Url::parse(&source) else { return Ok(()) };
            if !matches!(url.scheme(), "http" | "https") || url.host_str() != Some("tauri.localhost") || url.port().is_some() {
                return Ok(());
            }
            let objects = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?.AdditionalObjects()?;
            let mut count = 0;
            objects.Count(&mut count)?;
            let mut paths = Vec::new();
            for i in 0..count {
                let file = objects.GetValueAtIndex(i)?.cast::<ICoreWebView2File>()?;
                file.Path(&mut raw)?;
                paths.push(take_pwstr(raw));
            }
            let reply = serde_json::json!({"mecodePaths": id, "paths": paths});
            core.PostWebMessageAsJson(&HSTRING::from(reply.to_string()))
        }));
        let mut token = 0;
        let result = unsafe {
            webview.controller().CoreWebView2().and_then(|core| core.add_WebMessageReceived(&handler, &mut token))
        };
        if let Err(error) = result { eprintln!("WebView2: не удалось включить локальные вложения: {error}"); }
    })
}
