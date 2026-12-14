use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mecode_core::{project_index, Hub};
use serde::{Deserialize, Serialize};
use tauri::State;

const MAX_PROJECTS: usize = 128;
const MAX_NAME_CHARS: usize = 120;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_CONTEXT_FILES: usize = 8;
/// Тот же предел, что у вложения в композере: файл контекста прикладывается к сообщению.
const MAX_CONTEXT_BYTES: u64 = 25 * 1024 * 1024;
const MAX_REGISTRY_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct Projects {
    index: Arc<project_index::Session>,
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
    /// Короткое описание для списка проектов. В ход агентов не попадает.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// Файлы контекста проекта. Хранятся только пути; читаются командой по номеру файла.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    context_files: Vec<PathBuf>,
}

#[derive(Serialize)]
pub struct ProjectView {
    id: String,
    name: String,
    workspace: PathBuf,
    description: Option<String>,
    context_files: Vec<PathBuf>,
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

fn validate_description(description: Option<&str>) -> Result<Option<String>, String> {
    let Some(description) = description.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "Описание проекта — до {MAX_DESCRIPTION_CHARS} символов"
        ));
    }
    if description.chars().any(|c| c.is_control() && c != '\n') {
        return Err("Описание проекта содержит недопустимые символы".into());
    }
    if crate::workspace::looks_sensitive(description) {
        return Err("Описание проекта содержит признаки пароля или ключа".into());
    }
    Ok(Some(description.to_owned()))
}

/// Проверка одного файла контекста: существует, обычный файл, не похож на секрет и влезает
/// в предел вложения. Файл может быть вне папки проекта — читается только сохранённый путь.
fn validate_context_file(file: &Path) -> Result<PathBuf, String> {
    if !local_absolute_path(file) {
        return Err("Выберите файл контекста на локальном диске".into());
    }
    let resolved = file
        .canonicalize()
        .map_err(|_| "Файл контекста не найден".to_string())?;
    if !resolved.is_file() {
        return Err("Файл контекста не найден".into());
    }
    if crate::workspace::is_sensitive_path(&resolved) {
        return Err("Файл похож на секрет: выберите другой файл контекста".into());
    }
    let size = fs::metadata(&resolved)
        .map_err(|_| "Не удалось прочитать файл контекста".to_string())?
        .len();
    if size > MAX_CONTEXT_BYTES {
        return Err("Файл контекста больше 25 МиБ".into());
    }
    Ok(resolved)
}

fn validate_context_files(files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if files.len() > MAX_CONTEXT_FILES {
        return Err(format!(
            "Можно выбрать до {MAX_CONTEXT_FILES} файлов контекста"
        ));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for file in files {
        let resolved = validate_context_file(file)?;
        if seen.insert(project_key(&resolved)) {
            out.push(resolved);
        }
    }
    Ok(out)
}

/// Свежая проверка сохранённого файла перед выдачей содержимого. Путь приходит только из
/// реестра проектов и адресуется номером, а не строкой от интерфейса.
fn read_context_file(project: &Project, index: usize) -> Result<Vec<u8>, String> {
    let stored = project
        .context_files
        .get(index)
        .ok_or_else(|| "Файл контекста не найден".to_string())?;
    let resolved = stored
        .canonicalize()
        .map_err(|_| "Файл контекста не найден".to_string())?;
    if project_key(&resolved) != project_key(stored) {
        return Err("Файл контекста изменился: выберите его заново".into());
    }
    if !resolved.is_file() {
        return Err("Файл контекста не найден".into());
    }
    if crate::workspace::is_sensitive_path(&resolved) {
        return Err("Файл похож на секрет и не открывается".into());
    }
    let file = File::open(&resolved).map_err(|_| "Не удалось прочитать файл контекста".to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_CONTEXT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать файл контекста".to_string())?;
    if bytes.len() as u64 > MAX_CONTEXT_BYTES {
        return Err("Файл контекста больше 25 МиБ".into());
    }
    Ok(bytes)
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
            let context_ok = project.context_files.len() <= MAX_CONTEXT_FILES
                && project.context_files.iter().all(|file| local_absolute_path(file))
                && project
                    .context_files
                    .iter()
                    .map(|file| project_key(file))
                    .collect::<HashSet<_>>()
                    .len()
                    == project.context_files.len();
            if project.id == 0
                || project.id >= self.next_id
                || !ids.insert(project.id)
                || !names.insert(validate_name(&project.name)?.to_lowercase())
                || !local_absolute_path(&project.workspace)
                || !workspaces.insert(project_key(&project.workspace))
                || validate_description(project.description.as_deref())? != project.description
                || !context_ok
            {
                return Err("Повреждён список проектов".into());
            }
        }
        Ok(())
    }

    fn register(
        &mut self,
        workspace: PathBuf,
        name: String,
        description: Option<String>,
        context_files: Vec<PathBuf>,
    ) -> Result<bool, String> {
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
        let description = validate_description(description.as_deref())?;
        let context_files = validate_context_files(&context_files)?;
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| "Исчерпаны идентификаторы проектов".to_string())?;
        self.projects.push(Project {
            id,
            name,
            workspace,
            description,
            context_files,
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
                    description: project.description,
                    context_files: project.context_files,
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
        Self {
            path,
            index: Arc::default(),
        }
    }

    fn memory_path(&self) -> PathBuf {
        self.path.with_file_name("project-memory-v1.sqlite")
    }

    fn index_path(&self, id: u64) -> PathBuf {
        self.path.with_file_name("source-index-v1").join(format!("project-{id}.sqlite"))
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

    /// Папка для проекта, созданного без выбранной рабочей папки: рядом с реестром проектов,
    /// чтобы ничего не писать в чужие рабочие папки.
    fn allocate_workspace(&self, name: &str) -> Result<PathBuf, String> {
        let root = self
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("project-workspaces");
        fs::create_dir_all(&root).map_err(|_| "Не удалось создать папку проекта".to_string())?;
        let slug: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { '-' })
            .take(40)
            .collect();
        let slug = slug.trim_matches('-').to_lowercase();
        let base = if slug.is_empty() {
            "project".to_string()
        } else {
            slug
        };
        for index in 0..100 {
            let candidate = root.join(if index == 0 {
                base.clone()
            } else {
                format!("{base}-{index}")
            });
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    return candidate
                        .canonicalize()
                        .map_err(|_| "Не удалось подготовить папку проекта".to_string())
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("Не удалось создать папку проекта".into()),
            }
        }
        Err("Не удалось подобрать папку для проекта".into())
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
pub fn project_index_reset(projects: State<'_, Projects>) -> u64 {
    projects.index.reset()
}

#[tauri::command]
pub fn project_index_pending(projects: State<'_, Projects>, token: u64) -> bool {
    projects.index.pending(token)
}

#[tauri::command]
pub async fn project_memory(
    projects: State<'_, Projects>,
    project_id: String,
    edit: Option<project_index::Memory>,
) -> Result<project_index::Memory, String> {
    let projects = projects.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let id = id_value(&project_id)?;
        let _lock = projects.lock()?;
        let registry = projects.load()?;
        let project = registry.projects.iter().find(|p| p.id == id)
            .ok_or_else(|| "Проект не найден".to_string())?;
        project_index::memory(&projects.memory_path(), id, &project_key(&project.workspace), edit)
            .map_err(|_| "Память недоступна или изменена. Скопируйте правки и откройте заново.".to_string())
    })
    .await
    .map_err(|_| "Ошибка памяти проекта".to_string())?
}

#[tauri::command]
pub async fn project_index_text(
    projects: State<'_, Projects>,
    token: u64,
    term: String,
) -> Result<project_index::Matches, String> {
    let index = projects.index.clone();
    tauri::async_runtime::spawn_blocking(move || index.text(token, &term))
        .await.map_err(|_| "Ошибка поиска".to_string())?
        .map_err(|_| "Поиск по тексту недоступен".to_string())
}

#[tauri::command]
pub async fn project_index_search(
    projects: State<'_, Projects>,
    token: u64,
    term: String,
    mode: Option<String>,
) -> Result<Vec<project_index::Hit>, String> {
    let index = projects.index.clone();
    tauri::async_runtime::spawn_blocking(move || match mode.as_deref() {
        Some("imports") => index.links(token, &term, false),
        Some("usedBy") => index.links(token, &term, true),
        _ => index.search(token, &term),
    })
        .await.map_err(|_| "Ошибка поиска".to_string())?
        .map_err(|_| "Индекс недоступен".to_string())
}

#[tauri::command]
pub async fn project_index_clear(
    projects: State<'_, Projects>,
    project_id: String,
) -> Result<(), String> {
    let projects = projects.inner().clone();
    let path = projects.index_path(id_value(&project_id)?);
    tauri::async_runtime::spawn_blocking(move || projects.index.clear(&path))
        .await.map_err(|_| "Ошибка удаления индекса".to_string())?
        .map_err(|_| "Не удалось удалить индекс".to_string())
}

#[tauri::command]
pub async fn project_index_scan(
    projects: State<'_, Projects>,
    project_id: String,
    token: u64,
    symbols: Option<bool>,
) -> Result<project_index::Summary, String> {
    let projects = projects.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let id = id_value(&project_id)?;
        let registry = projects.read()?;
        let project = registry
            .projects
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| "Проект не найден".to_string())?;
        let root = validate_workspace(&project.workspace)?;
        if project_key(&root) != project_key(&project.workspace) || root.parent().is_none() {
            return Err("Проверьте папку проекта".to_string());
        }
        let storage = symbols.unwrap_or(false).then(|| projects.index_path(id));
        projects.index.scan(token, &root, storage.as_deref()).map_err(|_| {
            "Не удалось обновить индекс. Проверьте доступ к файлам и правила .gitignore."
                .to_string()
        })
    })
    .await
    .map_err(|_| "Ошибка сканирования проекта".to_string())?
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
    workspace: Option<String>,
    name: Option<String>,
    description: Option<String>,
    context_files: Option<Vec<String>>,
) -> Result<Vec<ProjectView>, String> {
    let projects = projects.inner().clone();
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let provided_name = name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        // Независимые проверки до выделения папки: ошибка не оставит пустой каталог.
        let description = validate_description(description.as_deref())?;
        let context_files = validate_context_files(
            &context_files
                .unwrap_or_default()
                .into_iter()
                .map(PathBuf::from)
                .collect::<Vec<_>>(),
        )?;
        // Без папки проект получает свою пустую папку рядом с реестром: в чужие папки не пишем.
        let (workspace, created) = match workspace
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            Some(path) => (validate_workspace(Path::new(path))?, None),
            None => {
                let name = provided_name.ok_or("Укажите название проекта")?;
                let directory = projects.allocate_workspace(name)?;
                (validate_workspace(&directory)?, Some(directory))
            }
        };
        // Проверки после выделения папки и сама запись проходят через общую уборку.
        let outcome = (|| {
            let fallback = workspace
                .file_name()
                .unwrap_or(workspace.as_os_str())
                .to_string_lossy();
            let name = validate_name(provided_name.unwrap_or(&fallback))?.to_owned();
            projects.change(|registry| {
                registry.register(workspace.clone(), name, description, context_files)
            })
        })();
        if outcome.is_err() {
            if let Some(directory) = &created {
                let _ = fs::remove_dir(directory);
            }
        }
        outcome.map(|registry| registry.views(&hub))
    })
    .await
    .map_err(|_| "Не удалось зарегистрировать проект".to_string())?
}

#[tauri::command]
pub async fn projects_context_file(
    projects: State<'_, Projects>,
    project_id: String,
    index: usize,
) -> Result<tauri::ipc::Response, String> {
    let projects = projects.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let registry = projects.read()?;
        let id = id_value(&project_id)?;
        let project = registry
            .projects
            .iter()
            .find(|project| project.id == id)
            .ok_or_else(|| "Проект не найден".to_string())?;
        read_context_file(project, index).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|_| "Не удалось прочитать файл контекста".to_string())?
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
        projects.index.clear(&projects.index_path(id_value(&project_id)?))
            .map_err(|_| "Не удалось удалить индекс проекта".to_string())?;
        let _lock = projects.lock()?;
        let mut registry = projects.load()?;
        registry.remove(&project_id)?;
        projects.save(&registry)?;
        project_index::forget(&projects.memory_path(), id_value(&project_id)?)
            .map_err(|_| "Проект снят с регистрации, но память не удалена".to_string())?;
        drop(_lock);
        Ok(registry.views(&hub))
    })
    .await
    .map_err(|_| "Не удалось снять регистрацию проекта".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_directory(prefix: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "mecode-projects-{prefix}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn registration_persists_and_removal_keeps_files_and_chats() {
        let directory = temp_directory("registration");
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
            .change(|registry| registry.register(workspace.clone(), "Initial".into(), None, Vec::new()))
            .unwrap();
        assert!(store.read().unwrap().views(&hub)[0].room_ids.is_empty());
        let chat = hub
            .create_room("Existing chat", original.to_str().unwrap())
            .unwrap();
        let reopened = Projects::new(path);
        let view = reopened.read().unwrap().views(&hub).pop().unwrap();
        assert_eq!(view.room_ids.as_slice(), std::slice::from_ref(&chat.id));
        assert!(view.available);
        assert!(reopened
            .change(|registry| registry.register(workspace.clone(), "Different".into(), None, Vec::new()))
            .is_err());
        assert!(reopened
            .change(|registry| registry.register(validate_workspace(&other)?, "initial".into(), None, Vec::new()))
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

    #[test]
    fn description_and_context_files_survive_and_are_read_by_index() {
        let directory = temp_directory("context");
        let workspace = directory.join("workspace");
        let nearby = directory.join("notes");
        fs::create_dir(&workspace).unwrap();
        fs::create_dir(&nearby).unwrap();
        let rules = nearby.join("AGENTS.md");
        fs::write(&rules, "# Правила проекта").unwrap();
        let secret = nearby.join(".env");
        fs::write(&secret, "TOKEN=1").unwrap();
        let hub = Hub::new(mecode_core::Config::default(), &directory.join("hub")).unwrap();
        let path = directory.join("projects.json");
        let store = Projects::new(path.clone());
        let views = store
            .change(|registry| {
                registry.register(
                    validate_workspace(&workspace)?,
                    "App".into(),
                    Some("  Описание проекта  ".into()),
                    vec![rules.clone()],
                )
            })
            .unwrap()
            .views(&hub);
        assert_eq!(views[0].description.as_deref(), Some("Описание проекта"));
        assert_eq!(
            views[0].context_files,
            [rules.canonicalize().unwrap()],
            "файл вне папки проекта разрешён"
        );
        let registry = store.read().unwrap();
        let project = &registry.projects[0];
        assert_eq!(read_context_file(project, 0).unwrap(), "# Правила проекта".as_bytes());
        assert!(read_context_file(project, 1).is_err(), "номер за пределами списка");
        // Свежая проверка: удалённый файл больше не читается.
        fs::remove_file(&rules).unwrap();
        assert!(read_context_file(project, 0).is_err());
        // Секреты, дубли и превышение числа файлов отклоняются.
        assert!(validate_context_files(std::slice::from_ref(&secret)).is_err());
        let mut many = Vec::new();
        for index in 0..=MAX_CONTEXT_FILES {
            let file = nearby.join(format!("file-{index}.md"));
            fs::write(&file, "x").unwrap();
            many.push(file);
        }
        assert!(validate_context_files(&many).is_err());
        let mut duplicates = many.clone();
        duplicates.truncate(2);
        duplicates.push(duplicates[0].clone());
        assert_eq!(validate_context_files(&duplicates).unwrap().len(), 2);
        drop(hub);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn project_without_workspace_gets_its_own_empty_folder() {
        let directory = temp_directory("managed");
        let hub = Hub::new(mecode_core::Config::default(), &directory.join("hub")).unwrap();
        let store = Projects::new(directory.join("projects.json"));
        let first = store.allocate_workspace("Мой проект!").unwrap();
        let second = store.allocate_workspace("Мой проект!").unwrap();
        assert!(first.is_dir() && second.is_dir());
        assert_ne!(first, second, "одинаковые имена получают разные папки");
        assert!(first.starts_with(directory.canonicalize().unwrap().join("project-workspaces")));
        assert!(fs::read_dir(&first).unwrap().next().is_none(), "папка пустая");
        store
            .change(|registry| registry.register(first.clone(), "Мой проект".into(), None, Vec::new()))
            .unwrap();
        assert!(store
            .change(|registry| registry.register(second, "Второй".into(), None, Vec::new()))
            .is_ok());
        assert_eq!(store.read().unwrap().views(&hub).len(), 2);
        drop(hub);
        fs::remove_dir_all(directory).unwrap();
    }
}
