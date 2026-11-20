use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mecode_core::Hub;
use serde::{Deserialize, Serialize};
use tauri::State;

const MAX_PROJECTS: usize = 128;
const MAX_NAME_CHARS: usize = 120;
const MAX_REGISTRY_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct Projects {
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    next_id: u64,
    projects: Vec<Project>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            next_id: 1,
            projects: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    id: u64,
    name: String,
    workspace: PathBuf,
}

#[derive(Serialize)]
pub struct ProjectView {
    id: String,
    name: String,
    workspace: PathBuf,
    room_ids: Vec<String>,
    available: bool,
}

fn local_absolute_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        matches!(
            path.components().next(),
            Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
        )
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn validate_workspace(path: &Path) -> Result<PathBuf, String> {
    if !local_absolute_path(path) {
        return Err("Выберите существующую папку на локальном диске".into());
    }
    let resolved = path
        .canonicalize()
        .map_err(|_| "Не удалось открыть папку проекта".to_string())?;
    if !resolved.is_dir() || !local_absolute_path(&resolved) {
        return Err("Выберите существующую папку на локальном диске".into());
    }
    Ok(resolved)
}

fn project_key(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    {
        path.strip_prefix(r"\\?\")
            .unwrap_or(&path)
            .replace('/', "\\")
            .to_lowercase()
    }
    #[cfg(not(windows))]
    {
        path.into_owned()
    }
}

fn validate_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "Укажите название проекта длиной до {MAX_NAME_CHARS} символов"
        ));
    }
    if crate::workspace::looks_sensitive(name) {
        return Err("Название проекта содержит признаки пароля или ключа".into());
    }
    Ok(name)
}

fn id_value(id: &str) -> Result<u64, String> {
    id.strip_prefix("project-")
        .and_then(|id| id.parse().ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| "Проект не найден".to_string())
}

impl Registry {
    fn validate(&self) -> Result<(), String> {
        if self.projects.len() > MAX_PROJECTS || self.next_id == 0 {
            return Err("Повреждён список проектов".into());
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut workspaces = HashSet::new();
        for project in &self.projects {
            if project.id == 0
                || project.id >= self.next_id
                || !ids.insert(project.id)
                || !names.insert(validate_name(&project.name)?.to_lowercase())
                || !local_absolute_path(&project.workspace)
                || !workspaces.insert(project_key(&project.workspace))
            {
                return Err("Повреждён список проектов".into());
            }
        }
        Ok(())
    }

    fn register(&mut self, workspace: PathBuf, name: String) -> Result<bool, String> {
        if self.projects.len() >= MAX_PROJECTS {
            return Err(format!("Можно зарегистрировать до {MAX_PROJECTS} проектов"));
        }
        let workspace_key = project_key(&workspace);
        if self
            .projects
            .iter()
            .any(|project| project_key(&project.workspace) == workspace_key)
        {
            return Err("Эта папка уже зарегистрирована как проект".into());
        }
        self.check_name(&name, None)?;
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| "Исчерпаны идентификаторы проектов".to_string())?;
        self.projects.push(Project {
            id,
            name,
            workspace,
        });
        Ok(true)
    }

    fn check_name(&self, name: &str, own_id: Option<u64>) -> Result<(), String> {
        let key = name.to_lowercase();
        if self
            .projects
            .iter()
            .any(|project| Some(project.id) != own_id && project.name.to_lowercase() == key)
        {
            return Err("Это название проекта уже занято".into());
        }
        Ok(())
    }

    fn rename(&mut self, project_id: &str, name: String) -> Result<bool, String> {
        let id = id_value(project_id)?;
        self.check_name(&name, Some(id))?;
        let project = self
            .projects
            .iter_mut()
            .find(|project| project.id == id)
            .ok_or_else(|| "Проект не найден".to_string())?;
        let changed = project.name != name;
        project.name = name;
        Ok(changed)
    }

    fn remove(&mut self, project_id: &str) -> Result<bool, String> {
        let id = id_value(project_id)?;
        let index = self
            .projects
            .iter()
            .position(|project| project.id == id)
            .ok_or_else(|| "Проект не найден".to_string())?;
        self.projects.remove(index);
        Ok(true)
    }

    fn views(self, hub: &Hub) -> Vec<ProjectView> {
        if self.projects.is_empty() {
            return Vec::new();
        }
        let mut rooms = HashMap::<_, Vec<_>>::new();
        for item in hub.list_rooms() {
            let room = item.room;
            let workspace = room.workspace.canonicalize().unwrap_or(room.workspace);
            rooms
                .entry(project_key(&workspace))
                .or_default()
                .push(room.id);
        }
        let mut views: Vec<_> = self
            .projects
            .into_iter()
            .map(|project| {
                let key = project_key(&project.workspace);
                ProjectView {
                    id: format!("project-{}", project.id),
                    name: project.name,
                    available: project.workspace.is_dir(),
                    workspace: project.workspace,
                    room_ids: rooms.remove(&key).unwrap_or_default(),
                }
            })
            .collect();
        views.sort_by_cached_key(|project| project.name.to_lowercase());
        views
    }
}

impl Projects {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn lock(&self) -> Result<File, String> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))
            .map_err(|_| "Не удалось открыть хранилище проектов".to_string())?;
        lock.lock()
            .map_err(|_| "Хранилище проектов недоступно".to_string())?;
        Ok(lock)
    }

    fn load(&self) -> Result<Registry, String> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Registry::default()),
            Err(_) => return Err("Не удалось открыть список проектов".into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_REGISTRY_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Не удалось прочитать список проектов".to_string())?;
        if bytes.len() as u64 > MAX_REGISTRY_BYTES {
            return Err("Список проектов превысил допустимый размер".into());
        }
        let registry: Registry =
            serde_json::from_slice(&bytes).map_err(|_| "Повреждён список проектов".to_string())?;
        registry.validate()?;
        Ok(registry)
    }

    fn save(&self, registry: &Registry) -> Result<(), String> {
        let bytes = serde_json::to_vec(registry)
            .map_err(|_| "Не удалось подготовить список проектов".to_string())?;
        if bytes.len() as u64 > MAX_REGISTRY_BYTES {
            return Err("Список проектов превысил допустимый размер".into());
        }
        let temp = self.path.with_extension("tmp");
        let mut file =
            File::create(&temp).map_err(|_| "Не удалось сохранить список проектов".to_string())?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        written
            .and_then(|_| fs::rename(&temp, &self.path))
            .map_err(|_| "Не удалось сохранить список проектов".to_string())
    }

    fn read(&self) -> Result<Registry, String> {
        let _lock = self.lock()?;
        self.load()
    }

    fn change(
        &self,
        action: impl FnOnce(&mut Registry) -> Result<bool, String>,
    ) -> Result<Registry, String> {
        let _lock = self.lock()?;
        let mut registry = self.load()?;
        if action(&mut registry)? {
            self.save(&registry)?;
        }
        Ok(registry)
    }
}

#[tauri::command]
pub async fn projects_list(
    projects: State<'_, Projects>,
    hub: State<'_, Arc<Hub>>,
) -> Result<Vec<ProjectView>, String> {
    let projects = projects.inner().clone();
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        projects.read().map(|registry| registry.views(&hub))
    })
    .await
    .map_err(|_| "Не удалось загрузить проекты".to_string())?
}

#[tauri::command]
pub async fn projects_register(
    projects: State<'_, Projects>,
    hub: State<'_, Arc<Hub>>,
    workspace: String,
    name: Option<String>,
) -> Result<Vec<ProjectView>, String> {
    let projects = projects.inner().clone();
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace = validate_workspace(Path::new(workspace.trim()))?;
        let fallback = workspace
            .file_name()
            .unwrap_or(workspace.as_os_str())
            .to_string_lossy();
        let name = validate_name(
            name.as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(&fallback),
        )?
        .to_owned();
        projects
            .change(|registry| registry.register(workspace, name))
            .map(|registry| registry.views(&hub))
    })
    .await
    .map_err(|_| "Не удалось зарегистрировать проект".to_string())?
}

#[tauri::command]
pub async fn projects_move_room(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    workspace: String,
) -> Result<(), String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let workspace = validate_workspace(Path::new(workspace.trim()))?;
        hub.set_room_workspace(&room_id, workspace)
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "Не удалось перенести чат".to_string())?
}

#[tauri::command]
pub async fn projects_rename(
    projects: State<'_, Projects>,
    hub: State<'_, Arc<Hub>>,
    project_id: String,
    name: String,
) -> Result<Vec<ProjectView>, String> {
    let projects = projects.inner().clone();
    let hub = hub.inner().clone();
    let name = validate_name(&name)?.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        projects
            .change(|registry| registry.rename(&project_id, name))
            .map(|registry| registry.views(&hub))
    })
    .await
    .map_err(|_| "Не удалось переименовать проект".to_string())?
}

#[tauri::command]
pub async fn projects_remove(
    projects: State<'_, Projects>,
    hub: State<'_, Arc<Hub>>,
    project_id: String,
) -> Result<Vec<ProjectView>, String> {
    let projects = projects.inner().clone();
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        projects
            .change(|registry| registry.remove(&project_id))
            .map(|registry| registry.views(&hub))
    })
    .await
    .map_err(|_| "Не удалось снять регистрацию проекта".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_persists_and_removal_keeps_files_and_chats() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "mecode-projects-test-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let original = directory.join("workspace");
        let other = directory.join("other");
        fs::create_dir(&original).unwrap();
        fs::create_dir(&other).unwrap();
        let marker = original.join("marker.txt");
        fs::write(&marker, "test data").unwrap();
        let workspace = validate_workspace(&original).unwrap();
        assert!(validate_workspace(Path::new("relative")).is_err());
        assert!(validate_workspace(&marker).is_err());
        let hub = Hub::new(mecode_core::Config::default(), &directory.join("hub")).unwrap();
        let path = directory.join("projects.json");
        let store = Projects::new(path.clone());
        store
            .change(|registry| registry.register(workspace.clone(), "Initial".into()))
            .unwrap();
        assert!(store.read().unwrap().views(&hub)[0].room_ids.is_empty());
        let chat = hub
            .create_room("Existing chat", original.to_str().unwrap())
            .unwrap();
        let reopened = Projects::new(path);
        let view = reopened.read().unwrap().views(&hub).pop().unwrap();
        assert_eq!(view.room_ids, [chat.id.clone()]);
        assert!(view.available);
        assert!(reopened
            .change(|registry| registry.register(workspace.clone(), "Different".into()))
            .is_err());
        assert!(reopened
            .change(|registry| registry.register(validate_workspace(&other)?, "initial".into()))
            .is_err());
        reopened
            .change(|registry| registry.rename(&view.id, "Friendly".into()))
            .unwrap();
        assert_eq!(reopened.read().unwrap().projects[0].name, "Friendly");
        reopened
            .change(|registry| registry.remove(&view.id))
            .unwrap();
        assert!(reopened.read().unwrap().projects.is_empty());
        assert_eq!(fs::read_to_string(marker).unwrap(), "test data");
        assert!(hub.room(&chat.id).is_ok());
        drop(hub);
        fs::remove_dir_all(directory).unwrap();
    }
}
