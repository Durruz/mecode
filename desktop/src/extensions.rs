use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tauri::State;

const MAX_CATALOG_BYTES: u64 = 512 * 1024;
const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CATALOGS: usize = 12;
const MAX_PLUGINS_PER_CATALOG: usize = 32;
const MAX_INSTALLED: usize = 64;
const MAX_PROMPTS_PER_PLUGIN: usize = 32;
const MAX_PROMPT_BYTES: usize = 24 * 1024;

#[derive(Clone)]
pub struct Extensions {
    path: PathBuf,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionsSnapshot {
    catalogs: Vec<Catalog>,
    installed: Vec<Installed>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    id: String,
    name: String,
    plugins: Vec<Package>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Package {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    prompts: Vec<PromptTemplate>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct PromptTemplate {
    id: String,
    title: String,
    text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Installed {
    catalog_id: String,
    plugin: Package,
    enabled: bool,
}

fn validate_id(id: &str) -> Result<(), String> {
    let is_word = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    if id.is_empty()
        || id.len() > 64
        || !id
            .split(['-', '_'])
            .all(|part| !part.is_empty() && part.bytes().all(is_word))
        || crate::workspace::looks_sensitive(id)
    {
        return Err("Идентификатор должен содержать строчные латинские буквы или цифры, разделённые дефисами или подчёркиваниями".into());
    }
    Ok(())
}

fn parse_version(version: &str) -> Result<[u32; 3], String> {
    let invalid = || "Укажите версию в формате MAJOR.MINOR.PATCH".to_string();
    let mut parts = version.split('.');
    let mut ordered = [0; 3];
    for number in &mut ordered {
        let part = parts.next().ok_or_else(invalid)?;
        if part.is_empty()
            || !part.bytes().all(|byte| byte.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return Err(invalid());
        }
        *number = part.parse().map_err(|_| invalid())?;
    }
    if parts.next().is_some() {
        return Err(invalid());
    }
    Ok(ordered)
}

fn validate_label(label: &mut String, max_chars: usize, required: bool) -> Result<(), String> {
    let trimmed = label.trim();
    if (required && trimmed.is_empty())
        || trimmed.chars().count() > max_chars
        || trimmed.chars().any(char::is_control)
    {
        return Err(format!("Название или описание слишком длинное, пустое или содержит управляющие символы (предел: {max_chars})"));
    }
    if crate::workspace::looks_sensitive(trimmed) {
        return Err("Название или описание содержит признаки пароля или ключа".into());
    }
    *label = trimmed.to_owned();
    Ok(())
}

impl Package {
    fn validate(&mut self) -> Result<(), String> {
        validate_id(&self.id)?;
        parse_version(&self.version)?;
        validate_label(&mut self.name, 96, true)?;
        validate_label(&mut self.description, 512, false)?;
        if !(1..=MAX_PROMPTS_PER_PLUGIN).contains(&self.prompts.len()) {
            return Err(format!(
                "Пакет должен содержать от 1 до {MAX_PROMPTS_PER_PLUGIN} шаблонов"
            ));
        }
        let mut ids = HashSet::new();
        for prompt in &mut self.prompts {
            validate_id(&prompt.id)?;
            if !ids.insert(prompt.id.as_str()) {
                return Err("Идентификаторы шаблонов внутри пакета должны быть уникальны".into());
            }
            validate_label(&mut prompt.title, 96, true)?;
            prompt.text = prompt.text.replace("\r\n", "\n");
            if prompt.text.trim().is_empty()
                || prompt.text.len() > MAX_PROMPT_BYTES
                || prompt
                    .text
                    .chars()
                    .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
            {
                return Err("Введите текст шаблона размером до 24 КиБ".into());
            }
            if crate::workspace::looks_sensitive(&prompt.text) {
                return Err(
                    "Шаблон содержит признаки пароля или ключа. Уберите их перед импортом.".into(),
                );
            }
        }
        Ok(())
    }
}

impl Catalog {
    fn validate(&mut self) -> Result<(), String> {
        validate_id(&self.id)?;
        validate_label(&mut self.name, 96, true)?;
        if self.plugins.len() > MAX_PLUGINS_PER_CATALOG {
            return Err(format!(
                "Каталог поддерживает до {MAX_PLUGINS_PER_CATALOG} пакетов"
            ));
        }
        let mut ids = HashSet::new();
        for package in &mut self.plugins {
            package.validate()?;
            if !ids.insert(package.id.as_str()) {
                return Err("Идентификаторы пакетов внутри каталога должны быть уникальны".into());
            }
        }
        Ok(())
    }
}

impl ExtensionsSnapshot {
    fn validate(&mut self) -> Result<(), String> {
        if self.catalogs.len() > MAX_CATALOGS || self.installed.len() > MAX_INSTALLED {
            return Err("Превышен лимит расширений или каталогов".into());
        }
        let mut catalogs = HashSet::new();
        for catalog in &mut self.catalogs {
            catalog.validate()?;
            if !catalogs.insert(catalog.id.as_str()) {
                return Err("Идентификаторы каталогов должны быть уникальны".into());
            }
        }
        let mut plugins = HashSet::new();
        for installed in &mut self.installed {
            installed.plugin.validate()?;
            if !catalogs.contains(installed.catalog_id.as_str())
                || !plugins.insert(installed.plugin.id.as_str())
            {
                return Err("Нарушена связь установленного расширения с каталогом".into());
            }
        }
        Ok(())
    }

    fn import(&mut self, catalog: Catalog) -> Result<bool, String> {
        if let Some(previous) = self
            .catalogs
            .iter_mut()
            .find(|previous| previous.id == catalog.id)
        {
            *previous = catalog;
            return Ok(true);
        }
        if self.catalogs.len() >= MAX_CATALOGS {
            return Err(format!("Можно импортировать до {MAX_CATALOGS} каталогов"));
        }
        self.catalogs.push(catalog);
        Ok(true)
    }

    fn install(&mut self, catalog_id: &str, plugin_id: &str) -> Result<bool, String> {
        let package = self
            .catalogs
            .iter()
            .find(|catalog| catalog.id == catalog_id)
            .and_then(|catalog| {
                catalog
                    .plugins
                    .iter()
                    .find(|package| package.id == plugin_id)
            })
            .ok_or_else(|| "Пакет не найден в выбранном каталоге".to_string())?;
        if let Some(installed) = self
            .installed
            .iter_mut()
            .find(|installed| installed.plugin.id == plugin_id)
        {
            if installed.catalog_id != catalog_id {
                return Err(
                    "Расширение с таким идентификатором установлено из другого каталога".into(),
                );
            }
            let current = parse_version(&installed.plugin.version)?;
            let candidate = parse_version(&package.version)?;
            if candidate < current || (candidate == current && package != &installed.plugin) {
                return Err("Для обновления пакета нужна более новая версия".into());
            }
            if candidate == current {
                return Ok(false);
            }
            installed.plugin = package.clone();
            return Ok(true);
        }
        if self.installed.len() >= MAX_INSTALLED {
            return Err(format!("Можно установить до {MAX_INSTALLED} расширений"));
        }
        self.installed.push(Installed {
            catalog_id: catalog_id.into(),
            plugin: package.clone(),
            enabled: true,
        });
        Ok(true)
    }

    fn set_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<bool, String> {
        let installed = self
            .installed
            .iter_mut()
            .find(|installed| installed.plugin.id == plugin_id)
            .ok_or_else(|| "Расширение не установлено".to_string())?;
        let changed = installed.enabled != enabled;
        installed.enabled = enabled;
        Ok(changed)
    }
}

fn read_limited(file: File, limit: u64) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    file.take(limit + 1).read_to_end(&mut output)?;
    if output.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "document is too large",
        ));
    }
    Ok(output)
}

fn load_catalog(path: &Path) -> Result<Catalog, String> {
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        return Err("Выберите JSON-файл локального каталога".into());
    }
    #[cfg(windows)]
    if !matches!(
        path.components().next(),
        Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_))
    ) {
        return Err("Выберите JSON-файл каталога на локальном диске".into());
    }
    let metadata =
        fs::symlink_metadata(path).map_err(|_| "Файл каталога недоступен".to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_CATALOG_BYTES {
        return Err("Выберите обычный JSON-файл размером до 512 КиБ".into());
    }
    let file = File::open(path).map_err(|_| "Файл каталога недоступен".to_string())?;
    let bytes = read_limited(file, MAX_CATALOG_BYTES)
        .map_err(|_| "Не удалось прочитать каталог размером до 512 КиБ".to_string())?;
    let contents = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let mut catalog: Catalog = serde_json::from_slice(contents).map_err(|error| {
        format!(
            "Некорректный JSON или схема каталога (строка {}, столбец {})",
            error.line(),
            error.column()
        )
    })?;
    catalog.validate()?;
    Ok(catalog)
}

impl Extensions {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn lock(&self) -> Result<File, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))
            .map_err(|_| "Хранилище расширений недоступно".to_string())?;
        file.lock()
            .map_err(|_| "Не удалось открыть хранилище расширений".to_string())?;
        Ok(file)
    }

    fn read(&self) -> Result<ExtensionsSnapshot, String> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(ExtensionsSnapshot::default())
            }
            Err(_) => return Err("Хранилище расширений недоступно".into()),
        };
        let bytes = read_limited(file, MAX_STATE_BYTES)
            .map_err(|_| "Не удалось прочитать хранилище расширений".to_string())?;
        let mut state: ExtensionsSnapshot = serde_json::from_slice(&bytes)
            .map_err(|_| "Повреждено хранилище расширений".to_string())?;
        state.validate()?;
        Ok(state)
    }

    fn write(&self, state: &ExtensionsSnapshot) -> Result<(), String> {
        static NEXT_WRITE: AtomicU64 = AtomicU64::new(0);
        let bytes = serde_json::to_vec(state)
            .map_err(|_| "Не удалось подготовить хранилище расширений".to_string())?;
        if bytes.len() as u64 > MAX_STATE_BYTES {
            return Err("Превышен размер хранилища расширений (4 МиБ)".into());
        }
        let temp = self.path.with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            NEXT_WRITE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .map_err(|_| "Не удалось подготовить сохранение расширений".to_string())?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temp, &self.path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
            return Err("Не удалось сохранить настройки расширений".into());
        }
        Ok(())
    }

    #[cfg(test)]
    fn snapshot(&self) -> Result<ExtensionsSnapshot, String> {
        let _lock = self.lock()?;
        self.read()
    }

    fn change(
        &self,
        change: impl FnOnce(&mut ExtensionsSnapshot) -> Result<bool, String>,
    ) -> Result<ExtensionsSnapshot, String> {
        let _lock = self.lock()?;
        let mut state = self.read()?;
        if change(&mut state)? {
            self.write(&state)?;
        }
        Ok(state)
    }
}

const BUILTIN_CATALOG: &str = include_str!("builtin_catalog.json");

fn builtin_catalog() -> Result<Catalog, String> {
    let mut catalog: Catalog =
        serde_json::from_str(BUILTIN_CATALOG).map_err(|_| "Повреждён встроенный каталог".to_string())?;
    catalog.validate()?;
    Ok(catalog)
}

/// Добавляет или обновляет встроенный каталог. `true`, если состояние изменилось.
fn ensure_builtin(state: &mut ExtensionsSnapshot) -> Result<bool, String> {
    let builtin = builtin_catalog()?;
    if state
        .catalogs
        .iter()
        .any(|catalog| catalog.id == builtin.id && catalog.plugins == builtin.plugins && catalog.name == builtin.name)
    {
        return Ok(false);
    }
    state.import(builtin)
}

#[tauri::command]
pub async fn extensions_list(
    extensions: State<'_, Extensions>,
) -> Result<ExtensionsSnapshot, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || extensions.change(ensure_builtin))
        .await
        .map_err(|_| "Не удалось загрузить расширения".to_string())?
}

#[tauri::command]
pub async fn extensions_import_catalog(
    extensions: State<'_, Extensions>,
    path: String,
) -> Result<ExtensionsSnapshot, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let catalog = load_catalog(Path::new(&path))?;
        extensions.change(move |state| state.import(catalog))
    })
    .await
    .map_err(|_| "Не удалось импортировать каталог".to_string())?
}

#[tauri::command]
pub async fn extensions_install(
    extensions: State<'_, Extensions>,
    catalog_id: String,
    plugin_id: String,
) -> Result<ExtensionsSnapshot, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        extensions.change(|state| state.install(&catalog_id, &plugin_id))
    })
    .await
    .map_err(|_| "Не удалось установить расширение".to_string())?
}

#[tauri::command]
pub async fn extensions_set_enabled(
    extensions: State<'_, Extensions>,
    plugin_id: String,
    enabled: bool,
) -> Result<ExtensionsSnapshot, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        extensions.change(|state| state.set_enabled(&plugin_id, enabled))
    })
    .await
    .map_err(|_| "Не удалось обновить состояние расширения".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(catalog_id: &str, version: &str) -> Catalog {
        let mut catalog: Catalog = serde_json::from_value(serde_json::json!({
            "id": catalog_id,
            "name": " Стартовые шаблоны ",
            "plugins": [{
                "id":"review", "name":"Ревью", "version":version,
                "prompts":[{"id":"read", "title":" Проверь код ", "text":"Первая строка\r\nВторая строка"}]
            }]
        })).unwrap();
        catalog.validate().unwrap();
        catalog
    }

    #[test]
    fn builtin_catalog_is_valid_and_gets_installed_into_state_once() {
        let catalog = builtin_catalog().unwrap();
        assert!(catalog.plugins.len() >= 5);
        let mut state = ExtensionsSnapshot::default();
        assert!(ensure_builtin(&mut state).unwrap());
        assert!(!ensure_builtin(&mut state).unwrap(), "повторно ничего не меняется");
        state.install("mecode-builtin", "code-review").unwrap();
        assert_eq!(state.installed.len(), 1);
    }

    #[test]
    fn normalizes_text_and_rejects_executable_unknown_fields() {
        let catalog = example("mecode-local", "1.0.0");
        assert_eq!(catalog.name, "Стартовые шаблоны");
        assert_eq!(
            catalog.plugins[0].prompts[0].text,
            "Первая строка\nВторая строка"
        );
        assert!(validate_id("Review").is_err());
        assert!(parse_version("1.02.0").is_err());
        let mut value = serde_json::to_value(catalog).unwrap();
        value["plugins"][0]["entry"] = serde_json::json!("plugin.js");
        assert!(serde_json::from_value::<Catalog>(value).is_err());
    }

    #[test]
    fn installing_is_explicit_and_update_preserves_disabled_state() {
        let mut state = ExtensionsSnapshot::default();
        state.import(example("mecode-local", "1.9.0")).unwrap();
        assert!(state.installed.is_empty());
        state.install("mecode-local", "review").unwrap();
        state.set_enabled("review", false).unwrap();
        state.import(example("mecode-local", "1.10.0")).unwrap();
        assert_eq!(state.installed[0].plugin.version, "1.9.0");
        state.install("mecode-local", "review").unwrap();
        assert_eq!(state.installed[0].plugin.version, "1.10.0");
        assert!(!state.installed[0].enabled);
        state.import(example("mecode-local", "1.8.0")).unwrap();
        assert!(state.install("mecode-local", "review").is_err());
        state.import(example("another-catalog", "2.0.0")).unwrap();
        assert!(state.install("another-catalog", "review").is_err());
    }

    #[test]
    fn imports_from_disk_and_preserves_state_across_instances() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "mecode-extensions-test-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let catalog_path = directory.join("catalog.json");
        let state_path = directory.join("extensions.json");
        let mut bytes = vec![0xef, 0xbb, 0xbf];
        bytes.extend(serde_json::to_vec(&example("mecode-local", "1.0.0")).unwrap());
        fs::write(&catalog_path, bytes).unwrap();
        let store = Extensions::new(state_path.clone());
        let imported = load_catalog(&catalog_path).unwrap();
        store.change(|state| state.import(imported)).unwrap();
        store
            .change(|state| state.install("mecode-local", "review"))
            .unwrap();
        store
            .change(|state| state.set_enabled("review", false))
            .unwrap();

        let reloaded = Extensions::new(state_path.clone()).snapshot().unwrap();
        assert_eq!(reloaded.catalogs.len(), 1);
        assert_eq!(reloaded.installed[0].plugin.id, "review");
        assert!(!reloaded.installed[0].enabled);
        fs::remove_file(catalog_path).unwrap();
        fs::remove_file(&state_path).unwrap();
        fs::remove_file(state_path.with_extension("lock")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
