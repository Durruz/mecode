//! Native companion window. Only fixed service routes on a loopback address.
use base64::{engine::general_purpose::STANDARD, Engine};
use mecode_core::{AgentId, Hub};
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;

fn loopback(raw: &str) -> Result<String, String> {
    let url = tauri::Url::parse(raw.trim()).map_err(|_| "Проверьте адрес сервера")?;
    let host = url.host_str().unwrap_or("");
    if !matches!(url.scheme(), "http" | "https")
        || !matches!(host, "127.0.0.1" | "localhost" | "[::1]")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "Для локального сервера укажите http://127.0.0.1:порт без ключей и параметров".into(),
        );
    }
    Ok(url.as_str().trim_end_matches('/').into())
}

#[tauri::command]
pub async fn open_local_services(
    app: tauri::AppHandle,
    hub: State<'_, Arc<Hub>>,
    default_profile: State<'_, crate::notifications::DefaultProfile>,
) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("services") {
        let _ = win.unminimize();
        win.show().map_err(|e| e.to_string())?;
        return win.set_focus().map_err(|e| e.to_string());
    }
    let mut builder =
        WebviewWindowBuilder::new(&app, "services", WebviewUrl::App("services.html".into()))
            .title(mecode_core::words::say("Mecode · Локальные сервисы", "Mecode · Local services"))
            .inner_size(960.0, 780.0)
            .min_inner_size(600.0, 500.0)
            .disable_drag_drop_handler()
            .on_navigation(|url| {
                (url.scheme() == "tauri"
                    || matches!(url.scheme(), "http" | "https")
                        && url.host_str() == Some("tauri.localhost")
                        && url.port().is_none())
                    && url.path() == "/services.html"
            });
    #[cfg(target_os = "linux")]
    { builder = builder.initialization_script("window.MECODE_OS = 'linux';"); }
    if !default_profile.0 {
        builder = builder.data_directory(hub.data_dir().join("webview"));
        if let Ok(args) = std::env::var("MECODE_WEBVIEW2_ARGS") {
            builder = builder.additional_browser_args(&args);
        }
    }
    let _window = builder.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    crate::linux_webview::install(&_window, false).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn local_profiles(hub: State<'_, Arc<Hub>>) -> Value {
    let mut entries = serde_json::Map::new();
    for (id, p) in hub.preferences().acp_profiles.iter() {
        let summary = if p
            .chat_api
            .as_ref()
            .is_some_and(|api| loopback(&api.base_url).is_ok())
        {
            json!(p)
        } else {
            json!({"alias":p.alias,"archived":p.archived})
        };
        entries.insert(id.name(), summary);
    }
    json!({"acp_profiles":{"entries":entries}})
}

#[tauri::command]
pub fn delete_connection(
    window: tauri::WebviewWindow,
    hub: State<'_, Arc<Hub>>,
    id: AgentId,
) -> Result<(), String> {
    match window.label() {
        "main" => {}
        "services" => {
            let prefs = hub.preferences();
            let api = prefs.acp_profiles.get(id).and_then(|p| p.chat_api.as_ref())
                .ok_or("Локальное подключение не найдено")?;
            loopback(&api.base_url)?;
        }
        _ => return Err("Удаление недоступно в этом окне".into()),
    }
    hub.delete_connection(id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn local_archive(hub: State<'_, Arc<Hub>>, id: AgentId, archived: bool) -> Result<(), String> {
    let prefs = hub.preferences();
    let api = prefs
        .acp_profiles
        .get(id)
        .and_then(|p| p.chat_api.as_ref())
        .ok_or("Профиль не найден")?;
    loopback(&api.base_url)?;
    hub.patch_preferences(json!({"acp_profiles":{"entries":{id.name():{"archived":archived}}}}))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

async fn read(req: RequestBuilder, max: usize) -> Result<Vec<u8>, String> {
    let mut r = req.send().await.map_err(|e| {
        if e.is_timeout() {
            "Время ожидания истекло"
        } else {
            "Не удалось подключиться. Проверьте адрес и запуск сервера."
        }
    })?;
    if !r.status().is_success() {
        return Err(format!(
            "Сервер вернул HTTP {}. Проверьте адрес, формат запроса и выбранную модель.",
            r.status().as_u16()
        ));
    }
    let mut out = Vec::new();
    while let Some(bytes) = r.chunk().await.map_err(|_| "Передача данных прервана")?
    {
        if out.len() + bytes.len() > max {
            return Err("Ответ сервера превышает лимит".into());
        }
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

pub(super) fn client(secs: u64) -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(secs))
        .build()
        .map_err(|_| "Не удалось создать клиент HTTP".into())
}

pub(super) async fn response(req: RequestBuilder) -> Result<Value, String> {
    serde_json::from_slice(&read(req, 8 * 1024 * 1024).await?)
        .map_err(|_| "Сервер не вернул JSON".into())
}

fn image_type(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("png")
    } else if bytes.starts_with(&[255, 216, 255]) {
        Ok("jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Ok("webp")
    } else {
        Err("Ожидалось изображение PNG, JPEG или WebP".into())
    }
}

#[tauri::command]
pub async fn comfy_request(address: String, action: String, data: Value) -> Result<Value, String> {
    let base = loopback(&address)?;
    let http = client(30)?;
    match action.as_str() {
        "models" => {
            let value =
                response(http.get(format!("{base}/object_info/CheckpointLoaderSimple"))).await?;
            let models = value["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"][0]
                .as_array()
                .ok_or("Ответ не содержит список моделей ComfyUI")?;
            Ok(json!(models))
        }
        "submit" => {
            if !data.is_object() || data.to_string().len() > 2_000_000 {
                return Err("Проверьте схему ComfyUI".into());
            }
            let v = response(
                http.post(format!("{base}/prompt"))
                    .json(&json!({"prompt":data})),
            )
            .await?;
            v["prompt_id"]
                .as_str()
                .map(|id| json!(id))
                .ok_or_else(|| "Сервер не принял задание".into())
        }
        "history" => {
            let id = data
                .as_str()
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 100
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                })
                .ok_or("Некорректный ID задания")?;
            let v = response(http.get(format!("{base}/history/{id}"))).await?;
            let job = &v[id];
            if job.is_null() {
                return Ok(Value::Null);
            }
            if job["status"]["status_str"] == "error" {
                return Err(
                    "ComfyUI остановил задание с ошибкой. Проверьте журнал сервера.".into(),
                );
            }
            for output in job["outputs"]
                .as_object()
                .into_iter()
                .flat_map(|o| o.values())
            {
                for img in output["images"].as_array().into_iter().flatten() {
                    let Some(name) = img["filename"].as_str() else {
                        continue;
                    };
                    let folder = img["subfolder"].as_str().unwrap_or("");
                    let kind = img["type"].as_str().unwrap_or("output");
                    if !matches!(kind, "output" | "temp")
                        || name.contains(['/', '\\', ':'])
                        || folder.contains("..")
                        || folder.starts_with(['/', '\\'])
                        || folder.contains(':')
                    {
                        continue;
                    }
                    let bytes = read(
                        http.get(format!("{base}/view")).query(&[
                            ("filename", name),
                            ("subfolder", folder),
                            ("type", kind),
                        ]),
                        20 * 1024 * 1024,
                    )
                    .await?;
                    return Ok(
                        json!({"format":image_type(&bytes)?,"bytes":STANDARD.encode(&bytes)}),
                    );
                }
            }
            if job["status"]["completed"] == true {
                return Err("Задание завершено без изображения. Проверьте узел SaveImage.".into());
            }
            Ok(Value::Null)
        }
        _ => Err("Неизвестная операция".into()),
    }
}

#[tauri::command]
pub async fn save_comfy_image(window: tauri::WebviewWindow, bytes: String) -> Result<bool, String> {
    if bytes.len() > 28 * 1024 * 1024 {
        return Err("Изображение слишком большое".into());
    }
    let data = STANDARD
        .decode(bytes)
        .map_err(|_| "Ошибка чтения изображения")?;
    let ext = image_type(&data)?;
    tauri::async_runtime::spawn_blocking(move || {
        use std::io::Write;
        let file = window
            .dialog()
            .file()
            .add_filter(mecode_core::words::say("Изображение", "Image"), &[ext])
            .set_file_name(format!(
                "Mecode-{}.{ext}",
                chrono::Local::now().format("%Y%m%d-%H%M%S")
            ))
            .blocking_save_file();
        let Some(file) = file else { return Ok(false) };
        let path = file
            .into_path()
            .map_err(|_| "Выберите файл на диске".to_string())?;
        if path
            .extension()
            .and_then(|s| s.to_str())
            .is_none_or(|s| !s.eq_ignore_ascii_case(ext))
        {
            return Err(format!("Укажите расширение .{ext}"));
        }
        let mut f = std::fs::File::create_new(path)
            .map_err(|_| "Выберите новое имя в доступной папке".to_string())?;
        f.write_all(&data)
            .map_err(|_| "Ошибка записи изображения".to_string())?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn whisper_request(
    address: String,
    language: String,
    audio: Option<String>,
) -> Result<String, String> {
    let base = loopback(&address)?;
    let base = base.strip_suffix("/inference").unwrap_or(&base);
    let Some(audio) = audio else {
        let body = read(client(8)?.get(format!("{base}/")), 2 * 1024 * 1024).await?;
        return if String::from_utf8_lossy(&body)
            .to_lowercase()
            .contains("whisper")
        {
            Ok("Сервер whisper.cpp доступен".into())
        } else {
            Ok("Сервер доступен. Для проверки распознавания отправьте аудио.".into())
        };
    };
    if !matches!(
        language.as_str(),
        "ru" | "en" | "auto" | "de" | "es" | "fr" | "uk"
    ) {
        return Err("Проверьте язык".into());
    }
    if audio.len() > 27 * 1024 * 1024 {
        return Err("Выберите запись до 10 минут".into());
    }
    let wav = STANDARD.decode(audio).map_err(|_| "Ошибка чтения аудио")?;
    if !wav.starts_with(b"RIFF") || wav.get(8..12) != Some(b"WAVE") || wav.len() <= 44 {
        return Err("Ожидалась запись WAV".into());
    }
    let boundary = uuid::Uuid::new_v4().simple().to_string();
    let mut body = Vec::new();
    for (key, value) in [("language", language.as_str()), ("response_format", "json")] {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
    body.extend_from_slice(&wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let result = response(
        client(600)?
            .post(format!("{base}/inference"))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body),
    )
    .await?;
    result["text"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .ok_or_else(|| "Речь не распознана".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_services_never_proxy_remote_addresses() {
        for raw in [
            "https://example.com",
            "http://localhost@evil.example",
            "http://localhost:80/?a=1",
            "file:///test",
            "http://127.0.0.1.example.org",
        ] {
            assert!(loopback(raw).is_err());
        }
        assert_eq!(
            loopback("http://127.0.0.1:8188/").unwrap(),
            "http://127.0.0.1:8188"
        );
        assert!(loopback("http://[::1]:8000").is_ok());
    }
    #[test]
    fn reject_html_instead_of_image() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\n").unwrap(), "png");
        assert!(image_type(b"<html>").is_err());
    }
}
