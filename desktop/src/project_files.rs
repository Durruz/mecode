//! P4: общие файлы проекта.
//!
//! Копии лежат в папке данных Mecode и привязаны к канонической рабочей папке.
//! Один и тот же файл виден чатам с этой папкой и не виден другим проектам.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use mecode_core::Hub;
use serde::{Deserialize, Serialize};
use tauri::State;

const FORMAT: &str = "mecode.project-files";
const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FILES: usize = 64;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectFile {
    id: String,
    name: String,
    size: u64,
    stored: String,
    added_at: DateTime<Utc>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileDocument {
    format: String,
    version: u32,
    projects: BTreeMap<String, Vec<ProjectFile>>,
}

pub struct ProjectFiles {
    path: PathBuf,
    directory: PathBuf,
    lock: Mutex<()>,
}

impl ProjectFiles {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("project-files.json"),
            directory: data_dir.join("project-files"),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<FileDocument, String> {
        if !self.path.exists() {
            return Ok(FileDocument {
                format: FORMAT.into(),
                version: VERSION,
                projects: BTreeMap::new(),
            });
        }
        let bytes = std::fs::read(&self.path)
            .map_err(|_| "Не удалось прочитать файлы проектов".to_string())?;
        let document: FileDocument = serde_json::from_slice(&bytes)
            .map_err(|_| "Файл проектных файлов повреждён".to_string())?;
        if document.format != FORMAT || document.version != VERSION {
            return Err("Неизвестный формат файлов проектов".into());
        }
        Ok(document)
    }

    fn write(&self, document: &FileDocument) -> Result<(), String> {
        let parent = self.path.parent().ok_or("У файла проектов нет папки")?;
        std::fs::create_dir_all(parent)
            .map_err(|_| "Не удалось создать папку проектов".to_string())?;
        let bytes = serde_json::to_vec_pretty(document)
            .map_err(|_| "Не удалось сохранить список файлов".to_string())?;
        let temp = parent.join(format!(".project-files-{}.tmp", uuid::Uuid::new_v4()));
        {
            let mut file = std::fs::File::create(&temp)
                .map_err(|_| "Не удалось сохранить список файлов".to_string())?;
            file.write_all(&bytes)
                .map_err(|_| "Не удалось сохранить список файлов".to_string())?;
            file.sync_all()
                .map_err(|_| "Не удалось сохранить список файлов".to_string())?;
        }
        if std::fs::rename(&temp, &self.path).is_err() {
            let _ = std::fs::remove_file(&self.path);
            std::fs::rename(&temp, &self.path)
                .map_err(|_| "Не удалось заменить список файлов".to_string())?;
        }
        Ok(())
    }
}

fn project_key(workspace: &str) -> Result<String, String> {
    let path = Path::new(workspace);
    if !path.is_absolute() {
        return Err("Рабочая папка проекта должна быть абсолютной".into());
    }
    let canonical = path
        .canonicalize()
        .map_err(|_| "Рабочая папка проекта недоступна".to_string())?;
    if !canonical.is_dir() {
        return Err("Рабочая папка проекта недоступна".into());
    }
    let text = canonical.to_string_lossy();
    #[cfg(windows)]
    {
        Ok(text
            .strip_prefix(r"\\?\")
            .unwrap_or(&text)
            .replace('/', "\\")
            .to_lowercase())
    }
    #[cfg(not(windows))]
    {
        Ok(text.into_owned())
    }
}

fn safe_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 160 || name.chars().any(char::is_control) {
        return Err("Недопустимое имя файла".into());
    }
    if name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err("Имя файла не должно содержать путь".into());
    }
    Ok(name.to_owned())
}

#[tauri::command]
pub fn project_files_list(
    files: State<'_, ProjectFiles>,
    workspace: String,
) -> Result<Vec<ProjectFile>, String> {
    let key = project_key(&workspace)?;
    let _lock = files
        .lock
        .lock()
        .map_err(|_| "Список файлов занят".to_string())?;
    Ok(files
        .read()?
        .projects
        .get(&key)
        .cloned()
        .unwrap_or_default())
}

#[tauri::command]
pub fn project_file_add(
    files: State<'_, ProjectFiles>,
    workspace: String,
    source: String,
) -> Result<ProjectFile, String> {
    let key = project_key(&workspace)?;
    let source_path = Path::new(&source);
    if !source_path.is_absolute() {
        return Err("Выберите файл по абсолютному пути".into());
    }
    let meta = std::fs::symlink_metadata(source_path).map_err(|_| "Файл недоступен".to_string())?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err("Выберите обычный файл до 8 МиБ".into());
    }
    let name = safe_name(
        source_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default(),
    )?;
    let _lock = files
        .lock
        .lock()
        .map_err(|_| "Список файлов занят".to_string())?;
    let mut document = files.read()?;
    let entries = document.projects.entry(key).or_default();
    if entries.len() >= MAX_FILES {
        return Err(format!("В проекте уже {MAX_FILES} файлов"));
    }
    std::fs::create_dir_all(&files.directory)
        .map_err(|_| "Не удалось создать хранилище файлов".to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    let extension = source_path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            extension.len() <= 12 && extension.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default();
    let stored = files.directory.join(format!("{id}{extension}"));
    std::fs::copy(source_path, &stored).map_err(|_| "Не удалось скопировать файл".to_string())?;
    let entry = ProjectFile {
        id,
        name,
        size: meta.len(),
        stored: stored.display().to_string(),
        added_at: Utc::now(),
    };
    entries.push(entry.clone());
    files.write(&document)?;
    Ok(entry)
}

#[tauri::command]
pub fn project_file_remove(
    files: State<'_, ProjectFiles>,
    workspace: String,
    file_id: String,
) -> Result<(), String> {
    let key = project_key(&workspace)?;
    let _lock = files
        .lock
        .lock()
        .map_err(|_| "Список файлов занят".to_string())?;
    let mut document = files.read()?;
    let entries = document.projects.entry(key).or_default();
    let Some(index) = entries.iter().position(|entry| entry.id == file_id) else {
        return Err("Файл не найден".into());
    };
    let removed = entries.remove(index);
    let _ = std::fs::remove_file(removed.stored);
    files.write(&document)
}

#[tauri::command]
pub fn project_file_attach(
    hub: State<'_, Arc<Hub>>,
    files: State<'_, ProjectFiles>,
    workspace: String,
    file_id: String,
    room_id: String,
) -> Result<mecode_core::Attachment, String> {
    let key = project_key(&workspace)?;
    let _lock = files
        .lock
        .lock()
        .map_err(|_| "Список файлов занят".to_string())?;
    let document = files.read()?;
    let entry = document
        .projects
        .get(&key)
        .and_then(|entries| entries.iter().find(|entry| entry.id == file_id))
        .cloned()
        .ok_or("Файл проекта не найден")?;
    let bytes = std::fs::read(&entry.stored).map_err(|_| "Файл проекта недоступен".to_string())?;
    hub.add_attachment(&room_id, &entry.name, &bytes)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> (PathBuf, ProjectFiles) {
        let dir =
            std::env::temp_dir().join(format!("mecode-project-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = ProjectFiles::new(&dir);
        (dir, files)
    }

    #[test]
    fn project_key_separates_projects_and_accepts_same_workspace() {
        let (dir, _files) = temp();
        let other = temp();
        let a = project_key(&dir.display().to_string()).unwrap();
        assert_eq!(a, project_key(&dir.display().to_string()).unwrap());
        assert_ne!(a, project_key(&other.0.display().to_string()).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(other.0).unwrap();
    }

    #[test]
    fn rejects_path_in_file_name() {
        assert!(safe_name("../secret").is_err());
        assert!(safe_name("note.md").is_ok());
    }
}
