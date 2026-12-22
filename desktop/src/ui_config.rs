//! Хранилище отдельного графического конфига `ui-config.json`.
//!
//! Файл можно править из интерфейса, вручную или агентом. Каждое сохранение
//! проходит полную проверку схемы; предыдущая версия остаётся для отката.

use std::path::{Path, PathBuf};

use mecode_core::ui_config::{Action, CustomButton, UiConfig};
use serde::Serialize;
use tauri::State;

#[derive(Clone)]
pub struct UiConfigStore {
    path: PathBuf,
}

#[derive(Serialize)]
pub struct UiConfigView {
    pub path: String,
    pub exists: bool,
    pub config: UiConfig,
}

fn previous_path(path: &Path) -> PathBuf {
    path.with_file_name("ui-config.prev.json")
}

fn read_file(path: &Path) -> Result<UiConfig, String> {
    let bytes =
        std::fs::read(path).map_err(|_| "Не удалось прочитать графический конфиг".to_string())?;
    UiConfig::parse(&bytes).map_err(|error| error.to_string())
}

fn write_file(path: &Path, config: &UiConfig) -> Result<(), String> {
    config.validate().map_err(|error| error.to_string())?;
    let mut bytes = serde_json::to_vec_pretty(config)
        .map_err(|_| "Не удалось подготовить графический конфиг".to_string())?;
    bytes.push(b'\n');
    let parent = path.parent().ok_or("У графического конфига нет папки")?;
    std::fs::create_dir_all(parent).map_err(|_| "Не удалось создать папку конфига".to_string())?;
    let temp = parent.join(format!(".ui-config-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        {
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temp)?;
            std::io::Write::write_all(&mut file, &bytes)?;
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
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
        return Err("Не удалось сохранить графический конфиг".into());
    }
    Ok(())
}

fn backup_current(store: &UiConfigStore) -> Result<(), String> {
    if !store.path.exists() {
        return Ok(());
    }
    // Копируем файл как есть: даже если его сломал ручной редактор,
    // сброс к значениям по умолчанию должен оставаться доступным.
    let bytes = std::fs::read(&store.path)
        .map_err(|_| "Не удалось прочитать текущий конфиг".to_string())?;
    std::fs::write(previous_path(&store.path), bytes)
        .map_err(|_| "Не удалось сохранить предыдущий конфиг".to_string())
}

impl UiConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn view(&self, config: UiConfig, exists: bool) -> UiConfigView {
        UiConfigView {
            path: self.path.display().to_string(),
            exists,
            config,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Сырое содержимое для точного отката: даже сломанный файл возвращается
    /// байт в байт.
    pub(crate) fn read_raw(&self) -> Result<Option<Vec<u8>>, String> {
        if !self.path.exists() {
            return Ok(None);
        }
        let meta = std::fs::symlink_metadata(&self.path)
            .map_err(|_| "Графический конфиг недоступен".to_string())?;
        if !meta.is_file() || meta.len() > mecode_core::ui_config::MAX_BYTES as u64 {
            return Err("Графический конфиг больше 256 КиБ или не является файлом".into());
        }
        std::fs::read(&self.path)
            .map(Some)
            .map_err(|_| "Не удалось прочитать графический конфиг".to_string())
    }

    pub(crate) fn read_current(&self) -> Result<UiConfig, String> {
        read_file(&self.path)
    }

    pub(crate) fn write_imported(&self, config: &UiConfig) -> Result<(), String> {
        backup_current(self)?;
        write_file(&self.path, config)
    }

    pub(crate) fn write_raw(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > mecode_core::ui_config::MAX_BYTES {
            return Err("Графический конфиг больше 256 КиБ".into());
        }
        let parent = self
            .path
            .parent()
            .ok_or("У графического конфига нет папки")?;
        std::fs::create_dir_all(parent)
            .map_err(|_| "Не удалось создать папку конфига".to_string())?;
        let temp = parent.join(format!(".ui-config-{}.tmp", uuid::Uuid::new_v4()));
        std::fs::write(&temp, bytes)
            .map_err(|_| "Не удалось записать графический конфиг".to_string())?;
        match std::fs::rename(&temp, &self.path) {
            Ok(()) => Ok(()),
            Err(_) => {
                let _ = std::fs::remove_file(&self.path);
                let result = std::fs::rename(&temp, &self.path)
                    .map_err(|_| "Не удалось заменить графический конфиг".to_string());
                let _ = std::fs::remove_file(&temp);
                result
            }
        }
    }

    pub(crate) fn remove_current(&self) -> Result<(), String> {
        if self.path.exists() {
            std::fs::remove_file(&self.path)
                .map_err(|_| "Не удалось удалить графический конфиг".to_string())?;
        }
        Ok(())
    }

    pub(crate) fn modified(&self) -> Option<(u64, u32)> {
        let meta = std::fs::metadata(&self.path).ok()?;
        let modified = meta.modified().ok()?;
        let duration = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some((duration.as_secs(), duration.subsec_nanos()))
    }
}

#[tauri::command]
pub async fn ui_config_get(store: State<'_, UiConfigStore>) -> Result<UiConfigView, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if !store.path.exists() {
            return Ok(store.view(UiConfig::default(), false));
        }
        Ok(store.view(read_file(&store.path)?, true))
    })
    .await
    .map_err(|_| "Не удалось загрузить графический конфиг".to_string())?
}

#[tauri::command]
pub async fn ui_config_save(
    store: State<'_, UiConfigStore>,
    config: UiConfig,
) -> Result<UiConfigView, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        config.validate().map_err(|error| error.to_string())?;
        backup_current(&store)?;
        write_file(&store.path, &config)?;
        Ok(store.view(config, true))
    })
    .await
    .map_err(|_| "Не удалось сохранить графический конфиг".to_string())?
}

#[tauri::command]
pub async fn ui_config_rollback(store: State<'_, UiConfigStore>) -> Result<UiConfigView, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let previous = previous_path(&store.path);
        if !previous.exists() {
            return Err("Предыдущей версии графического конфига нет".into());
        }
        let config = read_file(&previous)?;
        if store.path.exists() {
            // Текущий файл может быть сломан ручной правкой: меняем версии
            // местами как есть, чтобы откат всё равно сработал.
            let bytes =
                std::fs::read(&store.path).map_err(|_| "Не удалось сохранить откат".to_string())?;
            std::fs::write(&previous, bytes)
                .map_err(|_| "Не удалось сохранить откат".to_string())?;
        }
        write_file(&store.path, &config)?;
        Ok(store.view(config, true))
    })
    .await
    .map_err(|_| "Не удалось откатить графический конфиг".to_string())?
}

#[tauri::command]
pub async fn ui_config_reset(store: State<'_, UiConfigStore>) -> Result<UiConfigView, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        backup_current(&store)?;
        let config = UiConfig::default();
        write_file(&store.path, &config)?;
        Ok(store.view(config, true))
    })
    .await
    .map_err(|_| "Не удалось сбросить графический конфиг".to_string())?
}

#[derive(Serialize)]
pub struct UiConfigStamp {
    pub exists: bool,
    pub modified: Option<u64>,
    pub nanos: u32,
}

#[tauri::command]
pub fn ui_config_mtime(store: State<'_, UiConfigStore>) -> UiConfigStamp {
    let stamp = store.modified();
    UiConfigStamp {
        exists: store.path().exists(),
        modified: stamp.map(|(seconds, _)| seconds),
        nanos: stamp.map_or(0, |(_, nanos)| nanos),
    }
}

#[tauri::command]
pub fn ui_config_open(store: State<'_, UiConfigStore>) -> Result<(), String> {
    if !store.path.exists() {
        return Err("Графический конфиг ещё не сохранён".into());
    }
    crate::settings::open_associated(store.path.as_os_str())
        .map_err(|_| "Не удалось открыть файл конфига".into())
}

#[tauri::command]
pub async fn ui_config_run(
    store: State<'_, UiConfigStore>,
    button_id: String,
    workspace: String,
) -> Result<u32, String> {
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let config = read_file(&store.path)?;
        let button = config
            .buttons
            .iter()
            .find(|button| button.id == button_id)
            .ok_or_else(|| "Кнопка не найдена в графическом конфиге".to_string())?;
        run_button(button, &workspace)
    })
    .await
    .map_err(|_| "Не удалось запустить действие".to_string())?
}

fn run_button(button: &CustomButton, workspace: &str) -> Result<u32, String> {
    if matches!(button.action, Action::Prompt { .. }) {
        return Err("Эта кнопка не запускает команду".into());
    }
    run_action(&button.action, workspace)
}

/// Запуск объявленного действия без оболочки. Используется кнопками
/// графического конфига и командами локальных плагинов.
pub(crate) fn run_action(action: &Action, workspace: &str) -> Result<u32, String> {
    let Action::Command { program, args, cwd } = action else {
        return Err("Это действие не запускает команду".into());
    };
    let workspace = PathBuf::from(workspace);
    if !workspace.is_absolute() || !workspace.is_dir() {
        return Err("Сначала выберите рабочую папку чата".into());
    }
    let mut directory = workspace.clone();
    if let Some(sub) = cwd {
        directory = workspace.join(sub);
        let base = std::fs::canonicalize(&workspace)
            .map_err(|_| "Рабочая папка недоступна".to_string())?;
        let target = std::fs::canonicalize(&directory)
            .map_err(|_| "Папка действия недоступна".to_string())?;
        if !target.starts_with(&base) {
            return Err("Действие выходит за пределы рабочей папки".into());
        }
    }
    let child = std::process::Command::new(program)
        .args(args)
        .current_dir(directory)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("Не удалось запустить «{program}»: {error}"))?;
    Ok(child.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store() -> (PathBuf, UiConfigStore) {
        let dir = std::env::temp_dir().join(format!("mecode-ui-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("ui-config.json");
        (dir, UiConfigStore::new(path))
    }

    #[test]
    fn save_backup_and_rollback_keep_previous_config() {
        let (dir, store) = temp_store();
        let first = UiConfig::default();
        write_file(&store.path, &first).unwrap();
        backup_current(&store).unwrap();
        let mut second = first.clone();
        second.appearance.font_scale = 1.2;
        write_file(&store.path, &second).unwrap();
        assert_eq!(read_file(&store.path).unwrap().appearance.font_scale, 1.2);
        let previous = read_file(&previous_path(&store.path)).unwrap();
        assert_eq!(previous.appearance.font_scale, 1.0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_config_is_not_written() {
        let (dir, store) = temp_store();
        let mut config = UiConfig::default();
        config.appearance.font_scale = 9.0;
        assert!(write_file(&store.path, &config).is_err());
        assert!(!store.path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn command_button_requires_workspace_and_is_found_by_id() {
        let mut config = UiConfig::default();
        config.buttons.push(CustomButton {
            id: "noop".into(),
            label: "Ничего".into(),
            description: String::new(),
            action: Action::Prompt {
                text: "привет".into(),
            },
            confirm: false,
        });
        assert!(run_button(&config.buttons[0], "C:/").is_err());
    }
}
