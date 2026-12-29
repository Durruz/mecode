//! Signed desktop updates. The webview can select a release, never a path, URL,
//! installer argument, signature or verification key.
mod catalog;
mod guard;
#[cfg(target_os = "linux")]
mod linux;

fn supported() -> bool {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return linux::image().is_some();
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    cfg!(all(windows, target_arch = "x86_64"))
}
use catalog::Release;
use mecode_core::Hub;
use semver::Version;
use serde_json::{json, Value};
use std::io::{Read, Seek};
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::io::AsyncWriteExt;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const SIGNATURE_ERROR: &str = "Подпись или версия файла не совпадает. Установка отменена.";

struct Ready {
    update: Update,
    file: std::fs::File,
    rollback: bool,
}
#[derive(Default)]
struct State {
    releases: Vec<Release>,
    cancel: Option<tokio::sync::watch::Sender<bool>>,
    ready: Option<Ready>,
    received: u64,
    total: u64,
    checking: bool,
}
#[derive(Default)]
pub struct Updates {
    state: Mutex<State>,
    fetching: tokio::sync::Mutex<()>,
}

impl Updates {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, String> {
        self.state
            .lock()
            .map_err(|_| "Сервис обновлений занят".into())
    }
    async fn catalog(&self) -> Result<Value, String> {
        let _fetch = self.fetching.lock().await;
        let releases = catalog::list().await?;
        let current = catalog::version(CURRENT)?;
        let rows: Vec<_> = releases
            .iter()
            .map(|r| {
                let v = Version::parse(&r.version).expect("catalog version");
                let mut item = json!(r);
                item["newer"] = json!(v > current);
                item["rollback"] =
                    json!(r.signed && !r.preview && catalog::compatible(&current, &v));
                item
            })
            .collect();
        self.lock()?.releases = releases;
        Ok(json!(rows))
    }
    async fn download(
        &self,
        app: &tauri::AppHandle,
        v: &str,
        confirm: bool,
    ) -> Result<Value, String> {
        let current = catalog::version(CURRENT)?;
        let target = catalog::version(v)?;
        let rollback = target < current;
        if target == current || (rollback && (!confirm || !catalog::compatible(&current, &target)))
        {
            return Err("Эта версия недоступна для автоматической установки".into());
        }
        let (send, mut stop) = tokio::sync::watch::channel(false);
        let size = {
            let mut state = self.lock()?;
            if state.cancel.is_some() || state.ready.is_some() {
                return Err("Уже загружено или загружается другое обновление".into());
            }
            let info = state
                .releases
                .iter()
                .find(|r| r.version == v && r.signed && (!r.preview || (confirm && target > current)))
                .ok_or("Выберите подписанную версию и подтвердите установку предварительного выпуска")?;
            let size = info.size;
            state.total = size;
            state.received = 0;
            state.checking = false;
            state.cancel = Some(send);
            size
        };
        let result = tokio::select! {
            biased;
            _ = stop.changed() => Err("Загрузка отменена".into()),
            file = self.fetch(app,v,size,rollback) => file,
        };
        let mut state = self.lock()?;
        state.cancel = None;
        state.checking = false;
        if *stop.borrow() {
            return Err("Загрузка отменена".into());
        }
        state.ready = Some(result?);
        Ok(json!({"version":v,"rollback":rollback}))
    }
    async fn fetch<R: tauri::Runtime>(
        &self,
        app: &tauri::AppHandle<R>,
        v: &str,
        size: u64,
        rollback: bool,
    ) -> Result<Ready, String> {
        use std::env::temp_dir;
        guard::disk_space(&temp_dir(), size * 2 + 64 * 1024 * 1024)?;
        let update = catalog::update(app, v, rollback).await?;
        let mut response = catalog::request(update.download_url.as_str(), 180).await?;
        if response.content_length().is_some_and(|len| len != size) {
            return Err("Неверный размер установщика".into());
        }
        // Unnamed temporary file, removed even on cancellation or process exit.
        let mut file = tokio::fs::File::from_std(
            tempfile::tempfile().map_err(|_| "Не удалось создать временный файл")?,
        );
        let mut bytes = Vec::with_capacity(size as usize);
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Загрузка прервана. Попробуйте ещё раз.")?
        {
            if (bytes.len() + chunk.len()) as u64 > size {
                return Err("Превышен размер пакета".into());
            }
            file.write_all(&chunk)
                .await
                .map_err(|_| "Не удалось записать обновление. Проверьте место на диске.")?;
            bytes.extend_from_slice(&chunk);
            self.lock()?.received = bytes.len() as u64;
        }
        #[cfg(target_os = "linux")]
        let valid = linux::header(&bytes);
        #[cfg(not(target_os = "linux"))]
        let valid = bytes.starts_with(b"MZ");
        if bytes.len() as u64 != size || !valid {
            return Err("Неполный пакет или неверная платформа обновления".into());
        }
        file.flush()
            .await
            .map_err(|_| "Не удалось сохранить обновление")?;
        self.lock()?.checking = true;
        update.verify(&bytes).map_err(|_| SIGNATURE_ERROR)?;
        Ok(Ready {
            update,
            file: file.into_std().await,
            rollback,
        })
    }
    fn install(&self, app: &tauri::AppHandle, v: &str, confirm: bool) -> Result<Value, String> {
        if !supported() {
            return Err("Для обновления установите новую версию пакета Mecode.".into());
        }
        let mut state = self.lock()?;
        let ready = state
            .ready
            .as_mut()
            .filter(|r| r.update.version == v)
            .ok_or("Сначала загрузите обновление")?;
        if (guard::portable() || ready.rollback) && !confirm {
            return Err("Подтвердите установку выбранной версии".into());
        }
        let mut bytes = Vec::new();
        ready
            .file
            .rewind()
            .and_then(|_| ready.file.read_to_end(&mut bytes))
            .map_err(|_| "Не удалось прочитать пакет")?;
        ready.update.verify(&bytes).map_err(|_| SIGNATURE_ERROR)?;
        guard::disk_space(&std::env::temp_dir(), bytes.len() as u64 + 64 * 1024 * 1024)?;
        let result = guard::while_idle(app, |hub| -> Result<Value, String> {
            if ready.rollback {
                guard::backup(hub.data_dir())?;
            }
            // Tauri verifies the signed version again and only exits Windows
            // after ShellExecute has successfully launched the NSIS updater.
            #[cfg(target_os = "linux")]
            linux::replace(&linux::image().ok_or("Не найден AppImage")?, &bytes)?;
            #[cfg(not(target_os = "linux"))]
            ready
                .update
                .install(bytes)
                .map_err(|e| format!("Не удалось запустить обновление. {e}"))?;
            Ok(Value::Null)
        });
        #[cfg(target_os = "linux")]
        if matches!(result, Ok(Ok(_))) {
            drop(state);
            app.restart();
        }
        result.unwrap_or_else(|busy| Ok(json!({"busy":busy})))
    }
}

#[tauri::command]
pub async fn updates_control(
    window: tauri::WebviewWindow,
    action: String,
    version: Option<String>,
    confirm: Option<bool>,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("Обновления доступны в главном окне".into());
    }
    if action != "info" && !supported() {
        return Err("Для обновления установите новую версию пакета Mecode.".into());
    }
    let app = window.app_handle().clone();
    let service = app.state::<Updates>();
    let v = version.unwrap_or_default();
    let confirmed = confirm.unwrap_or(false);
    match action.as_str() {
        "info" => Ok(
            json!({"current":CURRENT,"manual":!supported(),"portable":guard::portable(),"defaultProfile":app.state::<crate::notifications::DefaultProfile>().0}),
        ),
        "list" => service.catalog().await,
        "download" => service.download(&app, &v, confirmed).await,
        "progress" => {
            let state = service.lock()?;
            Ok(
                json!({"received":state.received,"total":state.total,"checking":state.checking,"ready":state.ready.as_ref().map(|r|&r.update.version)}),
            )
        }
        "cancel" => {
            let mut state = service.lock()?;
            if let Some(tx) = state.cancel.as_mut() {
                // Keep the slot occupied until the downloader has dropped the
                // partial file. A second click cannot start a second request.
                let _ = tx.send(true);
            }
            state.ready = None;
            Ok(Value::Null)
        }
        "busy" => Ok(json!(guard::while_idle(&app, |_| ()).err())),
        "install" => {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                handle.state::<Updates>().install(&handle, &v, confirmed)
            })
            .await
            .map_err(|_| "Не удалось завершить подготовку обновления")?
        }
        _ => Err("Неизвестная операция обновления".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "checks the public release after publication, never installs it"]
    fn verify_published_update() {
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        context.config_mut().plugins = serde_json::from_value(config["plugins"].clone()).unwrap();
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        tauri::async_runtime::block_on(async {
            let service = Updates::default();
            let list = service.catalog().await.unwrap();
            let row = list
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["version"] == CURRENT)
                .unwrap();
            assert!(row["signed"] == true && row["preview"] == false);
            let mut download = service
                .fetch(app.handle(), CURRENT, row["size"].as_u64().unwrap(), false)
                .await
                .unwrap();
            let mut bytes = Vec::new();
            download.file.rewind().unwrap();
            download.file.read_to_end(&mut bytes).unwrap();
            download.update.verify(&bytes).unwrap();
            assert_eq!(service.lock().unwrap().received, bytes.len() as u64);
        });
    }
}
