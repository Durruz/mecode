use super::{
    display_relative, is_sensitive_path, launcher, read_text_preview, room_workspace, TextPreview,
};
use mecode_core::Hub;
use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tauri::State;

const STORAGE_LIMIT: usize = 1500;

#[derive(Serialize)]
struct StoredEntry {
    path: String,
    label: String,
    folder: bool,
}

#[derive(Default, Serialize)]
pub struct StorageIndex {
    entries: Vec<StoredEntry>,
    truncated: bool,
}

pub(super) fn checked_file(root: &Path, path: &Path) -> Result<PathBuf, String> {
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
        || is_sensitive_path(path)
    {
        return Err("Выберите доступный файл внутри папки".into());
    }
    let root = root.canonicalize().map_err(|_| "Папка недоступна")?;
    let resolved = root
        .join(path)
        .canonicalize()
        .map_err(|_| "Файл отсутствует на диске")?;
    let relative = resolved
        .strip_prefix(&root)
        .map_err(|_| "Файл находится вне папки")?;
    if !resolved.is_file() || is_sensitive_path(relative) {
        return Err("Файл недоступен".into());
    }
    Ok(resolved)
}

fn storage_path(base: &Path, entry: &Path) -> Result<(PathBuf, PathBuf), String> {
    let mut components = entry.components();
    if let Some(Component::Normal(name)) = components.next() {
        if name == "attachments" || name == "artifacts" {
            let root = base.canonicalize().map_err(|_| "Хранилище недоступно")?;
            let folder = root
                .join(name)
                .canonicalize()
                .map_err(|_| "Папка хранилища недоступна")?;
            if folder.parent() == Some(root.as_path()) && folder.file_name() == Some(name) {
                return Ok((folder, components.as_path().to_owned()));
            }
        }
    }
    Err("Выберите файл из хранилища чата".into())
}

fn storage_base(hub: &Hub, room_id: &str) -> Result<PathBuf, String> {
    let base = hub
        .room_storage_path(room_id)
        .map_err(|error| error.to_string())?;
    let path = base.canonicalize().map_err(|_| "Хранилище недоступно")?;
    let parent = base.parent().and_then(|path| path.canonicalize().ok());
    if path.parent() != parent.as_deref() || path.file_name() != base.file_name() {
        return Err("Папка чата находится вне хранилища".into());
    }
    Ok(path)
}

fn index_storage(base: &Path) -> StorageIndex {
    let mut index = StorageIndex::default();
    let mut folders = Vec::new();
    for (folder, label) in [("attachments", "Вложения"), ("artifacts", "Файлы")] {
        index.entries.push(StoredEntry {
            path: folder.into(),
            label: label.into(),
            folder: true,
        });
        if let Ok((root, _)) = storage_path(base, Path::new(folder)) {
            folders.push(root);
        }
    }
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let Ok(relative) = path.strip_prefix(base) else {
                continue;
            };
            if (!kind.is_file() && !kind.is_dir()) || is_sensitive_path(relative) {
                continue;
            }
            if index.entries.len() == STORAGE_LIMIT {
                index.truncated = true;
                break;
            }
            let Ok(resolved) = path.canonicalize() else {
                continue;
            };
            if !resolved.starts_with(base) || resolved != path {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let label = if relative.starts_with("attachments") {
                name.split_once('-')
                    .filter(|(prefix, _)| {
                        prefix.len() == 12 && prefix.bytes().all(|b| b.is_ascii_hexdigit())
                    })
                    .map(|(_, label)| label.to_owned())
                    .unwrap_or(name)
            } else {
                name
            };
            index.entries.push(StoredEntry {
                path: display_relative(relative),
                label,
                folder: kind.is_dir(),
            });
            if kind.is_dir() {
                folders.push(resolved);
            }
        }
        if index.truncated {
            break;
        }
    }
    index.entries.sort_by(|a, b| a.path.cmp(&b.path));
    index
}

#[tauri::command]
pub async fn workspace_storage_list(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
) -> Result<StorageIndex, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || Ok(index_storage(&storage_base(&hub, &room_id)?)))
        .await
        .map_err(|_| "Не удалось загрузить хранилище".to_string())?
}

#[tauri::command]
pub async fn workspace_storage_read(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: String,
) -> Result<TextPreview, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (root, relative) = storage_path(&storage_base(&hub, &room_id)?, Path::new(&path))?;
        read_text_preview(&root, &relative)
    })
    .await
    .map_err(|_| "Не удалось прочитать файл".to_string())?
}

#[tauri::command]
pub async fn workspace_storage_open(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: Option<String>,
) -> Result<(), String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let base = storage_base(&hub, &room_id)?;
        if let Some(path) = path {
            let (root, relative) = storage_path(&base, Path::new(&path))?;
            return launcher::open_workspace_file(&checked_file(&root, &relative)?);
        }
        fs::create_dir_all(base.join("artifacts"))
            .map_err(|_| "Не удалось создать папку хранилища")?;
        let (folder, _) = storage_path(&base, Path::new("artifacts"))?;
        #[cfg(windows)]
        let folder = launcher::normal_windows_path(&folder);
        crate::settings::open_associated(folder.as_os_str())
            .map_err(|_| "Не удалось открыть папку хранилища".into())
    })
    .await
    .map_err(|_| "Не удалось открыть хранилище".to_string())?
}

#[tauri::command]
pub async fn workspace_open_git_file(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: String,
) -> Result<(), String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace = room_workspace(&hub, &room_id)?;
        let repo = super::repository::repository_root(&workspace)?;
        let file = checked_file(&repo, Path::new(&path))?;
        if !file.starts_with(workspace) {
            return Err("Файл находится вне рабочей папки".into());
        }
        launcher::open_workspace_file(&file)
    })
    .await
    .map_err(|_| "Не удалось открыть файл проекта".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_lists_only_artifacts_and_attachments_and_checks_relative_paths() {
        let base = std::env::temp_dir().join(format!("mecode-storage-{}", std::process::id()));
        fs::create_dir_all(base.join("artifacts/nested")).unwrap();
        fs::create_dir_all(base.join("attachments")).unwrap();
        fs::write(base.join("room.json"), "private chat metadata").unwrap();
        fs::write(base.join("artifacts/.env"), "fixture").unwrap();
        fs::write(base.join("artifacts/nested/report.txt"), "report").unwrap();
        fs::write(
            base.join("attachments/aabbccddeeff-reference.txt"),
            "reference",
        )
        .unwrap();
        let canonical = base.canonicalize().unwrap();
        let found = index_storage(&canonical);
        assert!(found
            .entries
            .iter()
            .any(|entry| entry.label == "reference.txt"));
        assert!(found
            .entries
            .iter()
            .any(|entry| entry.path == "artifacts/nested/report.txt"));
        assert!(!found
            .entries
            .iter()
            .any(|entry| entry.path.ends_with("room.json") || entry.path.ends_with(".env")));
        let (root, path) = storage_path(&canonical, Path::new("artifacts/../room.json")).unwrap();
        assert!(checked_file(&root, &path).is_err());
        assert!(storage_path(&canonical, Path::new("room.json")).is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
