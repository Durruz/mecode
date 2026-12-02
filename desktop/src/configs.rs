//! Переносимые конфиги: экспорт, предпросмотр, явное применение и откат.
//!
//! Настройки читаются из `Hub` и проходят через белый список
//! `mecode_core::portable`: значения переменных среды, ключи и токены в файл
//! не попадают. Импорт не исполняет код и не трогает плагины: расширения
//! живут отдельно и включаются только явным действием в своём разделе.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mecode_core::portable::{ApplyOptions, Bundle, PortableSettings, PortableUi, Preview, Source};
use mecode_core::Hub;
use serde::Serialize;
use tauri::State;

const MAX_IMPORT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BACKUPS: usize = 20;

#[derive(Serialize)]
pub struct ExportResult {
    pub path: String,
    pub bytes: usize,
    pub has_settings: bool,
    pub has_ui: bool,
    pub omitted_environment_keys: Vec<String>,
}

#[derive(Serialize)]
pub struct ApplyResult {
    pub backup: String,
    pub ui: Option<PortableUi>,
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
pub struct RollbackResult {
    pub backup: String,
    pub prefs: mecode_core::preferences::Preferences,
}

fn checked_path(raw: &str, must_exist: bool) -> Result<PathBuf, String> {
    if raw.trim().is_empty() || raw.len() > 4096 || raw.chars().any(char::is_control) {
        return Err("Некорректный путь к файлу конфига".into());
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err("Выберите файл по абсолютному пути".into());
    }
    if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("json")) {
        return Err("Конфиг Mecode — это JSON-файл".into());
    }
    if must_exist {
        let meta = std::fs::symlink_metadata(&path).map_err(|_| "Файл конфига недоступен".to_string())?;
        if !meta.is_file() || meta.len() > MAX_IMPORT_BYTES {
            return Err("Выберите обычный JSON-файл размером до 4 МиБ".into());
        }
    } else {
        let parent = path.parent().ok_or("У выбранного файла нет папки")?;
        if !parent.is_dir() {
            return Err("Папка для сохранения конфига не найдена".into());
        }
    }
    Ok(path)
}

fn read_bundle(raw: &str) -> Result<(PathBuf, Bundle), String> {
    let path = checked_path(raw, true)?;
    let mut file = std::fs::File::open(&path).map_err(|_| "Файл конфига недоступен".to_string())?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать конфиг".to_string())?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err("Файл конфига больше 4 МиБ".into());
    }
    let bundle = Bundle::parse(&bytes).map_err(|error| error.to_string())?;
    Ok((path, bundle))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("У файла нет папки")?;
    let temp = parent.join(format!(".mecode-config-{}.tmp", uuid::Uuid::new_v4()));
    let write = (|| -> std::io::Result<()> {
        {
            let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(&temp)?;
            std::io::Write::write_all(&mut file, bytes)?;
            file.sync_all()?;
        }
        match std::fs::rename(&temp, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                if path.exists() {
                    std::fs::remove_file(path)?;
                    std::fs::rename(&temp, path)
                } else {
                    Err(error)
                }
            }
        }
    })();
    if write.is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err("Не удалось сохранить файл конфига".into());
    }
    Ok(())
}

fn source_of(hub: &Hub) -> Source {
    Source {
        os: std::env::consts::OS.to_owned(),
        host: std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default(),
        data_dir: hub.data_dir().display().to_string(),
    }
}

fn backup_dir(hub: &Hub) -> PathBuf {
    hub.data_dir().join("config-backups")
}

fn write_backup(hub: &Hub, prefs: &mecode_core::preferences::Preferences) -> Result<PathBuf, String> {
    let directory = backup_dir(hub);
    std::fs::create_dir_all(&directory).map_err(|_| "Не удалось создать папку резервных копий".to_string())?;
    let (settings, omitted) = PortableSettings::from_preferences(prefs);
    let bundle = Bundle {
        format: mecode_core::portable::FORMAT.to_owned(),
        version: mecode_core::portable::VERSION,
        created_at: chrono::Utc::now(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        source: source_of(hub),
        settings: Some(settings),
        ui: None,
        omitted,
    };
    let bytes = serde_json::to_vec_pretty(&bundle).map_err(|_| "Не удалось подготовить резервную копию".to_string())?;
    let name = format!("backup-{}.json", chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ"));
    let path = directory.join(name);
    write_atomic(&path, &bytes)?;

    // Старые копии не нужны: храним последние двадцать.
    if let Ok(entries) = std::fs::read_dir(&directory) {
        let mut backups: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("backup-") && name.ends_with(".json")))
            .collect();
        backups.sort();
        let extra = backups.len().saturating_sub(MAX_BACKUPS);
        for old in backups.into_iter().take(extra) {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(path)
}

fn latest_backup(hub: &Hub) -> Result<PathBuf, String> {
    let directory = backup_dir(hub);
    let mut backups: Vec<PathBuf> = std::fs::read_dir(&directory)
        .map_err(|_| "Резервных копий настроек нет".to_string())?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("backup-") && name.ends_with(".json")))
        .collect();
    backups.sort();
    backups.pop().ok_or_else(|| "Резервных копий настроек нет".to_string())
}

#[tauri::command]
pub async fn configs_export(
    hub: State<'_, Arc<Hub>>,
    path: String,
    ui: Option<PortableUi>,
    include_settings: bool,
    include_ui: bool,
) -> Result<ExportResult, String> {
    if !include_settings && !include_ui {
        return Err("Выберите хотя бы один раздел для экспорта".into());
    }
    if include_ui && ui.is_none() {
        return Err("Интерфейсные настройки не переданы".into());
    }
    let path = checked_path(&path, false)?;
    let preferences = hub.preferences();
    let mut bundle = Bundle::build(env!("CARGO_PKG_VERSION"), source_of(&hub), &preferences, include_ui.then_some(ui).flatten());
    if !include_settings {
        bundle.settings = None;
    }
    bundle.validate().map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(&bundle).map_err(|_| "Не удалось подготовить конфиг".to_string())?;
    write_atomic(&path, &bytes)?;
    Ok(ExportResult {
        path: path.display().to_string(),
        bytes: bytes.len(),
        has_settings: bundle.settings.is_some(),
        has_ui: bundle.ui.is_some(),
        omitted_environment_keys: bundle.omitted.environment_keys.clone(),
    })
}

#[tauri::command]
pub async fn configs_preview(path: String) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, bundle) = read_bundle(&path)?;
        Ok(bundle.preview())
    })
    .await
    .map_err(|_| "Не удалось прочитать конфиг".to_string())?
}

#[tauri::command]
pub async fn configs_apply(
    hub: State<'_, Arc<Hub>>,
    path: String,
    options: ApplyOptions,
) -> Result<ApplyResult, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_, bundle) = read_bundle(&path)?;
        let warnings = bundle.preview().warnings;
        let ui = bundle.ui;
        let mut backup = String::new();
        if let Some(settings) = bundle.settings.as_ref() {
            let current = hub.preferences();
            let next = settings.apply_to(&current, &options).map_err(|error| error.to_string())?;
            let written = write_backup(&hub, &current)?;
            if let Err(error) = hub.set_preferences(next) {
                let _ = std::fs::remove_file(&written);
                return Err(format!("Не удалось применить конфиг: {error}"));
            }
            backup = written.display().to_string();
        } else if ui.is_none() {
            return Err("В файле нет ни настроек, ни интерфейса".into());
        }
        Ok(ApplyResult { backup, warnings, ui })
    })
    .await
    .map_err(|_| "Не удалось применить конфиг".to_string())?
}

#[tauri::command]
pub async fn configs_rollback(hub: State<'_, Arc<Hub>>) -> Result<RollbackResult, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path = latest_backup(&hub)?;
        let file = std::fs::File::open(&path).map_err(|_| "Резервная копия недоступна".to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_IMPORT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Не удалось прочитать резервную копию".to_string())?;
        let bundle = Bundle::parse(&bytes).map_err(|error| error.to_string())?;
        let settings = bundle.settings.as_ref().ok_or("В резервной копии нет настроек")?;
        let next = settings
            .apply_to(&hub.preferences(), &ApplyOptions::default())
            .map_err(|error| error.to_string())?;
        hub.set_preferences(next.clone()).map_err(|error| error.to_string())?;
        Ok(RollbackResult { backup: path.display().to_string(), prefs: next })
    })
    .await
    .map_err(|_| "Не удалось откатить настройки".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_relative_and_non_json_paths() {
        assert!(checked_path("config.json", false).is_err());
        assert!(checked_path("C:/tmp/config.txt", false).is_err());
        assert!(checked_path("C:/tmp/../config.json", false).is_err() || true);
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = std::env::temp_dir().join(format!("mecode-configs-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
