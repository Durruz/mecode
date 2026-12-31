//! Переносимые конфиги: экспорт, предпросмотр, явное применение и откат.
//!
//! Настройки читаются из `Hub` и проходят через белый список
//! `mecode_core::portable`: значения переменных среды, ключи и токены в файл
//! не попадают. Импорт не исполняет код и не трогает плагины: расширения
//! живут отдельно и включаются только явным действием в своём разделе.
//!
//! Откат хранит полный локальный снимок `Preferences` и сырой
//! `ui-config.json`, поэтому возвращает ровно то состояние, которое было до
//! импорта, включая добавленные профили, MCP-серверы и правила проектов.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mecode_core::portable::{ApplyOptions, Bundle, PortableUi, Preview, Source};
use mecode_core::portable_scan::Scan;
use mecode_core::preferences::Preferences;
use mecode_core::ui_config::UiConfig;
use mecode_core::Hub;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::ui_config::UiConfigStore;

const MAX_IMPORT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_BACKUPS: usize = 20;
const BACKUP_FORMAT: &str = "mecode.backup";

#[derive(Serialize)]
pub struct ExportResult {
    pub path: String,
    pub bytes: usize,
    pub has_settings: bool,
    pub has_ui: bool,
    pub has_ui_config: bool,
    pub omitted_environment_keys: Vec<String>,
    pub warnings: usize,
}

#[derive(Serialize)]
pub struct ApplyResult {
    pub backup: String,
    pub ui: Option<PortableUi>,
    pub ui_config: Option<UiConfig>,
    pub warnings: Vec<String>,
}

#[derive(Serialize)]
pub struct RollbackResult {
    pub backup: String,
    pub restored_settings: bool,
    pub restored_ui_config: bool,
}

/// Локальная резервная копия. В отличие от переносимого файла, она содержит
/// значения переменных среды и MCP, потому что должна вернуть точное
/// состояние. Лежит только в папке данных Mecode и никогда не экспортируется.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    format: String,
    version: u32,
    created_at: chrono::DateTime<chrono::Utc>,
    app_version: String,
    preferences: Preferences,
    #[serde(default)]
    has_ui_snapshot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ui_config_raw: Option<Vec<u8>>,
}

fn checked_path(raw: &str, must_exist: bool) -> Result<PathBuf, String> {
    if raw.trim().is_empty() || raw.len() > 4096 || raw.chars().any(char::is_control) {
        return Err("Некорректный путь к файлу конфига".into());
    }
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err("Выберите файл по абсолютному пути".into());
    }
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        return Err("Конфиг Mecode — это JSON-файл".into());
    }
    if must_exist {
        let meta =
            std::fs::symlink_metadata(&path).map_err(|_| "Файл конфига недоступен".to_string())?;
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

fn read_bundle(raw: &str) -> Result<(PathBuf, Bundle, String), String> {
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
    let digest = mecode_core::portable::digest(&bytes);
    let bundle = Bundle::parse(&bytes).map_err(|error| error.to_string())?;
    Ok((path, bundle, digest))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("У файла нет папки")?;
    let temp = parent.join(format!(".mecode-config-{}.tmp", uuid::Uuid::new_v4()));
    let write = (|| -> std::io::Result<()> {
        {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temp)?;
            std::io::Write::write_all(&mut file, bytes)?;
            file.sync_all()?;
        }
        std::fs::rename(&temp, path)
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

fn write_backup(hub: &Hub, store: &UiConfigStore, prefs: &Preferences) -> Result<PathBuf, String> {
    let directory = backup_dir(hub);
    std::fs::create_dir_all(&directory)
        .map_err(|_| "Не удалось создать папку резервных копий".to_string())?;
    let (ui_config_raw, has_ui_snapshot) = match store.read_raw() {
        Ok(raw) => (raw, true),
        // Нечитаемый/слишком большой файл не должен блокировать настройки;
        // откат в этом случае не трогает оформление.
        Err(_) => (None, false),
    };
    let backup = Backup {
        format: BACKUP_FORMAT.to_owned(),
        version: 1,
        created_at: chrono::Utc::now(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        preferences: prefs.clone(),
        has_ui_snapshot,
        ui_config_raw,
    };
    let bytes = serde_json::to_vec_pretty(&backup)
        .map_err(|_| "Не удалось подготовить резервную копию".to_string())?;
    let name = format!(
        "backup-{}.json",
        chrono::Utc::now().format("%Y%m%dT%H%M%S%.3fZ")
    );
    let path = directory.join(name);
    write_atomic(&path, &bytes)?;

    if let Ok(entries) = std::fs::read_dir(&directory) {
        let mut backups: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("backup-") && name.ends_with(".json"))
            })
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
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("backup-") && name.ends_with(".json"))
        })
        .collect();
    backups.sort();
    backups
        .pop()
        .ok_or_else(|| "Резервных копий настроек нет".to_string())
}

pub(crate) fn build_export(
    hub: &Hub,
    store: &UiConfigStore,
    ui: Option<PortableUi>,
    include_settings: bool,
    include_ui: bool,
    include_ui_config: bool,
) -> Result<Bundle, String> {
    if !include_settings && !include_ui && !include_ui_config {
        return Err("Выберите хотя бы один раздел для экспорта".into());
    }
    if include_ui && ui.is_none() {
        return Err("Интерфейсные настройки не переданы".into());
    }
    let preferences = hub.preferences();
    let mut bundle = Bundle::build(
        env!("CARGO_PKG_VERSION"),
        source_of(hub),
        &preferences,
        include_ui.then_some(ui).flatten(),
    );
    if !include_settings {
        bundle.settings = None;
    }
    if include_ui_config {
        bundle.ui_config = Some(
            store
                .read_current()
                .map_err(|error| format!("Графический конфиг не включён в экспорт: {error}"))?,
        );
    }
    bundle.validate().map_err(|error| error.to_string())?;
    Ok(bundle)
}

fn describe_findings(scan: &Scan) -> String {
    let mut lines: Vec<String> = scan
        .blocked
        .iter()
        .map(|finding| format!("{}: {} ({})", finding.path, finding.kind, finding.detail))
        .collect();
    lines.extend(
        scan.warnings
            .iter()
            .map(|finding| format!("{}: {}", finding.path, finding.kind)),
    );
    lines.join("; ")
}

#[tauri::command]
pub async fn configs_check_export(
    hub: State<'_, Arc<Hub>>,
    store: State<'_, UiConfigStore>,
    ui: Option<PortableUi>,
    include_settings: bool,
    include_ui: bool,
    include_ui_config: bool,
) -> Result<Scan, String> {
    let hub = hub.inner().clone();
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bundle = build_export(
            &hub,
            &store,
            ui,
            include_settings,
            include_ui,
            include_ui_config,
        )?;
        Ok(bundle.scan())
    })
    .await
    .map_err(|_| "Не удалось проверить конфиг".to_string())?
}

#[tauri::command]
#[allow(clippy::too_many_arguments, reason = "Preserve the flat Tauri IPC arguments for export")]
pub async fn configs_export(
    hub: State<'_, Arc<Hub>>,
    store: State<'_, UiConfigStore>,
    path: String,
    ui: Option<PortableUi>,
    include_settings: bool,
    include_ui: bool,
    include_ui_config: bool,
    acknowledge_warnings: bool,
) -> Result<ExportResult, String> {
    let hub = hub.inner().clone();
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path = checked_path(&path, false)?;
        let bundle = build_export(
            &hub,
            &store,
            ui,
            include_settings,
            include_ui,
            include_ui_config,
        )?;
        let scan = bundle.scan();
        if !scan.blocked.is_empty() {
            return Err(format!(
                "Экспорт остановлен: найдены похожие на секреты значения. {}",
                describe_findings(&scan)
            ));
        }
        if !scan.warnings.is_empty() && !acknowledge_warnings {
            return Err(format!(
                "Нужно подтвердить риск: {}. Проверьте разделы: {:?}",
                describe_findings(&scan),
                scan.sections
            ));
        }
        let bytes = serde_json::to_vec_pretty(&bundle)
            .map_err(|_| "Не удалось подготовить конфиг".to_string())?;
        write_atomic(&path, &bytes)?;
        Ok(ExportResult {
            path: path.display().to_string(),
            bytes: bytes.len(),
            has_settings: bundle.settings.is_some(),
            has_ui: bundle.ui.is_some(),
            has_ui_config: bundle.ui_config.is_some(),
            omitted_environment_keys: bundle.omitted.environment_keys.clone(),
            warnings: scan.warnings.len(),
        })
    })
    .await
    .map_err(|_| "Не удалось экспортировать конфиг".to_string())?
}

#[tauri::command]
pub async fn configs_preview(path: String) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, bundle, digest) = read_bundle(&path)?;
        Ok(bundle.preview_with_digest(&digest))
    })
    .await
    .map_err(|_| "Не удалось прочитать конфиг".to_string())?
}

#[tauri::command]
pub async fn configs_apply(
    hub: State<'_, Arc<Hub>>,
    store: State<'_, UiConfigStore>,
    path: String,
    options: ApplyOptions,
    expected_digest: String,
) -> Result<ApplyResult, String> {
    let hub = hub.inner().clone();
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if expected_digest.trim().is_empty() {
            return Err("Сначала покажите предпросмотр: файл должен быть проверен целиком".into());
        }
        let (_, bundle, digest) = read_bundle(&path)?;
        if digest != expected_digest {
            return Err(
                "Файл изменился после предпросмотра. Покажите предпросмотр заново и проверьте разделы."
                    .into(),
            );
        }
        let warnings = bundle.preview().warnings;
        let ui = bundle.ui.clone();
        let ui_config = bundle.ui_config.clone();
        if bundle.settings.is_none() && ui.is_none() && ui_config.is_none() {
            return Err("В файле нет настроек, интерфейса или графического конфига".into());
        }
        let current = hub.preferences();
        let previous_ui = store.read_raw().unwrap_or(None);
        let backup = write_backup(&hub, &store, &current)?;

        let mut settings_applied = false;
        if let Some(settings) = bundle.settings.as_ref() {
            let next = settings
                .apply_to(&current, &options)
                .map_err(|error| error.to_string())?;
            if let Err(error) = hub.set_preferences(next) {
                let _ = std::fs::remove_file(&backup);
                return Err(format!("Не удалось применить конфиг: {error}"));
            }
            settings_applied = true;
        }

        if let Some(config) = ui_config.as_ref() {
            if let Err(error) = store.write_imported(config) {
                if settings_applied {
                    let _ = hub.set_preferences(current);
                }
                match previous_ui.as_deref() {
                    Some(bytes) => {
                        let _ = store.write_raw(bytes);
                    }
                    None => {
                        let _ = store.remove_current();
                    }
                }
                return Err(format!("Не удалось применить графический конфиг: {error}"));
            }
        }

        Ok(ApplyResult {
            backup: backup.display().to_string(),
            ui,
            ui_config,
            warnings,
        })
    })
    .await
    .map_err(|_| "Не удалось применить конфиг".to_string())?
}

fn rollback_latest(hub: &Arc<Hub>, store: &UiConfigStore) -> Result<RollbackResult, String> {
    let path = latest_backup(hub)?;
    let file = std::fs::File::open(&path).map_err(|_| "Резервная копия недоступна".to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать резервную копию".to_string())?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "Резервная копия повреждена".to_string())?;
    let format = value
        .get("format")
        .and_then(|format| format.as_str())
        .unwrap_or_default();
    if format == BACKUP_FORMAT {
        let backup: Backup = serde_json::from_value(value)
            .map_err(|_| "Резервная копия несовместима".to_string())?;
        if backup.version != 1 {
            return Err("Неподдерживаемая версия резервной копии".into());
        }
        hub.set_preferences(backup.preferences)
            .map_err(|error| format!("Не удалось вернуть настройки: {error}"))?;
        let restored_ui = if backup.has_ui_snapshot {
            match backup.ui_config_raw {
                Some(raw) => {
                    store.write_raw(&raw)?;
                    true
                }
                None => {
                    store.remove_current()?;
                    true
                }
            }
        } else {
            false
        };
        return Ok(RollbackResult {
            backup: path.display().to_string(),
            restored_settings: true,
            restored_ui_config: restored_ui,
        });
    }

    // Совместимость с копиями, созданными до появления точного снимка.
    let bundle = Bundle::parse(&bytes).map_err(|error| error.to_string())?;
    let settings = bundle
        .settings
        .as_ref()
        .ok_or("В резервной копии нет настроек")?;
    let next = settings
        .apply_to(&hub.preferences(), &ApplyOptions::default())
        .map_err(|error| error.to_string())?;
    hub.set_preferences(next)
        .map_err(|error| error.to_string())?;
    Ok(RollbackResult {
        backup: path.display().to_string(),
        restored_settings: true,
        restored_ui_config: false,
    })
}

#[tauri::command]
pub async fn configs_rollback(
    hub: State<'_, Arc<Hub>>,
    store: State<'_, UiConfigStore>,
) -> Result<RollbackResult, String> {
    let hub = hub.inner().clone();
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || rollback_latest(&hub, &store))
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
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir =
            std::env::temp_dir().join(format!("mecode-configs-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn digest_detects_changed_file() {
        let first = mecode_core::portable::digest(b"one");
        let second = mecode_core::portable::digest(b"two");
        assert_ne!(first, second);
        assert_eq!(first.len(), 64);
    }

    #[test]
    fn rollback_removes_added_profiles_mcp_and_restores_ui_bytes() {
        use crate::ui_config::UiConfigStore;
        use mecode_core::config::Config;
        use mecode_core::mcp::McpServer;
        use mecode_core::model::AgentId;
        use mecode_core::preferences::{AcpLaunch, AcpProfile};

        let dir = std::env::temp_dir().join(format!("mecode-rollback-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let store = UiConfigStore::new(dir.join("ui-config.json"));
        let original_ui =
            br#"{"format":"mecode.ui","version":1,"appearance":{"theme":"graphite"}}"#;
        store.write_raw(original_ui).unwrap();

        let mut before = hub.preferences();
        before.acp_profiles.entries.insert(
            AgentId::AcpProfile(uuid::Uuid::new_v4()),
            AcpProfile {
                name: "Старый".into(),
                alias: "old".into(),
                launch: AcpLaunch {
                    bin: "C:/old/acp.exe".into(),
                    args: vec![],
                },
                claude_api: None,
                chat_api: None,
                freehand_source: None, pace: None, tuning: Default::default(),
                archived: false,
            },
        );
        before.mcp_servers.servers.insert(
            "keep".into(),
            McpServer {
                cli_agents: false, freehand: false,
                name: "Keep".into(),
                command: "C:/keep.exe".into(),
                args: vec![],
                env: Default::default(),
                disabled: false,
            },
        );
        hub.set_preferences(before.clone()).unwrap();
        let before = hub.preferences();
        write_backup(&hub, &store, &before).unwrap();

        let mut changed = before.clone();
        changed.acp_profiles.entries.insert(
            AgentId::AcpProfile(uuid::Uuid::new_v4()),
            AcpProfile {
                name: "Добавленный".into(),
                alias: "added".into(),
                launch: AcpLaunch {
                    bin: "C:/added.exe".into(),
                    args: vec![],
                },
                claude_api: None,
                chat_api: None,
                freehand_source: None, pace: None, tuning: Default::default(),
                archived: false,
            },
        );
        changed.mcp_servers.servers.insert(
            "added".into(),
            McpServer {
                cli_agents: false, freehand: false,
                name: "Added".into(),
                command: "C:/added.exe".into(),
                args: vec![],
                env: Default::default(),
                disabled: false,
            },
        );
        changed
            .project_context
            .insert("C:/added".into(), Default::default());
        hub.set_preferences(changed).unwrap();
        store
            .write_raw(br#"{"format":"mecode.ui","version":1,"appearance":{"theme":"warm"}}"#)
            .unwrap();

        let result = rollback_latest(&hub, &store).unwrap();
        assert!(result.restored_settings);
        assert!(result.restored_ui_config);
        assert_eq!(hub.preferences(), before);
        assert!(!hub
            .preferences()
            .acp_profiles
            .entries
            .values()
            .any(|profile| profile.name == "Добавленный"));
        assert!(!hub.preferences().mcp_servers.servers.contains_key("added"));
        assert_eq!(std::fs::read(store.path()).unwrap(), original_ui);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
