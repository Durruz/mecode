use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tauri::State;

use mecode_core::ui_config::Action;

const MAX_CATALOG_BYTES: u64 = 512 * 1024;
const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CATALOGS: usize = 12;
const MAX_PLUGINS_PER_CATALOG: usize = 32;
const MAX_INSTALLED: usize = 64;
const MAX_PROMPTS_PER_PLUGIN: usize = 32;
const MAX_PROMPT_BYTES: usize = 24 * 1024;
const MAX_PANELS_PER_PLUGIN: usize = 8;
const MAX_BLOCKS_PER_PANEL: usize = 32;
const MAX_COMMANDS_PER_PLUGIN: usize = 32;
const MAX_CODE_BYTES: usize = 64 * 1024;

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
    #[serde(default)]
    prompts: Vec<PromptTemplate>,
    #[serde(default)]
    panels: Vec<PluginPanel>,
    #[serde(default)]
    commands: Vec<PluginCommand>,
    /// Относительное имя JS-файла рядом с каталогом. Загружается, но не исполняется.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    /// Содержимое файла `code`, прочитанное при импорте каталога.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code_source: Option<String>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct PromptTemplate {
    id: String,
    title: String,
    text: String,
}

/// Декларативная панель плагина. Код для её отрисовки не нужен.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct PluginPanel {
    id: String,
    title: String,
    #[serde(default)]
    blocks: Vec<PluginBlock>,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum PluginBlock {
    Heading { text: String },
    Text { text: String },
    Button { label: String, action: Action },
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct PluginCommand {
    id: String,
    title: String,
    action: Action,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Installed {
    catalog_id: String,
    plugin: Package,
    enabled: bool,
    /// Исходник дополнительного вида. Хранится, но не исполняется до явного включения.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code_source: Option<String>,
    #[serde(default)]
    code_enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    commands_enabled: bool,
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
        if self.prompts.len() > MAX_PROMPTS_PER_PLUGIN {
            return Err(format!(
                "Пакет поддерживает до {MAX_PROMPTS_PER_PLUGIN} шаблонов"
            ));
        }
        if self.prompts.is_empty() && self.panels.is_empty() && self.commands.is_empty() {
            return Err("Пакет должен содержать шаблон, панель или команду".into());
        }
        let mut ids = HashSet::new();
        for prompt in &mut self.prompts {
            validate_id(&prompt.id)?;
            if !ids.insert(prompt.id.as_str()) {
                return Err("Идентификаторы шаблонов внутри пакета должны быть уникальны".into());
            }
            validate_label(&mut prompt.title, 96, true)?;
            prompt.text = prompt.text.lines().collect::<Vec<_>>().join("\n");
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
        if self.panels.len() > MAX_PANELS_PER_PLUGIN {
            return Err(format!("Плагин поддерживает до {MAX_PANELS_PER_PLUGIN} панелей"));
        }
        let mut panel_ids = HashSet::new();
        for panel in &mut self.panels {
            validate_id(&panel.id)?;
            if !panel_ids.insert(panel.id.as_str()) {
                return Err("Идентификаторы панелей плагина должны быть уникальны".into());
            }
            validate_label(&mut panel.title, 96, true)?;
            if panel.blocks.len() > MAX_BLOCKS_PER_PANEL {
                return Err(format!("В панели не больше {MAX_BLOCKS_PER_PANEL} блоков"));
            }
            for block in &mut panel.blocks {
                match block {
                    PluginBlock::Heading { text } | PluginBlock::Text { text } => {
                        validate_label(text, 4096, true)?;
                    }
                    PluginBlock::Button { label, action } => {
                        validate_label(label, 96, true)?;
                        action.validate().map_err(|error| error.to_string())?;
                    }
                }
            }
        }
        if self.commands.len() > MAX_COMMANDS_PER_PLUGIN {
            return Err(format!("Плагин поддерживает до {MAX_COMMANDS_PER_PLUGIN} команд"));
        }
        let mut command_ids = HashSet::new();
        for command in &mut self.commands {
            validate_id(&command.id)?;
            if !command_ids.insert(command.id.as_str()) {
                return Err("Идентификаторы команд плагина должны быть уникальны".into());
            }
            validate_label(&mut command.title, 96, true)?;
            command.action.validate().map_err(|error| error.to_string())?;
        }
        if let Some(code) = &self.code {
            validate_code_path(code)?;
        }
        if let Some(source) = &self.code_source {
            if source.len() > MAX_CODE_BYTES {
                return Err("Код плагина больше 64 КиБ".into());
            }
        }
        Ok(())
    }
}

fn validate_code_path(code: &str) -> Result<(), String> {
    let path = Path::new(code);
    if code.is_empty()
        || code.len() > 200
        || code.chars().any(char::is_control)
        || path.is_absolute()
        // «C:/…» на Linux считается обычным именем, а каталог должен читаться везде одинаково.
        || code.contains(':')
        || path.components().any(|component| matches!(component, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)))
        || !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("js"))
    {
        return Err("Код плагина — относительный JS-файл без выхода из папки каталога".into());
    }
    Ok(())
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
            installed.code_source = package.code_source.clone();
            // Обновление кода не включает его автоматически: нужно явное действие.
            installed.code_enabled = false;
            installed.commands_enabled = false;
            return Ok(true);
        }
        if self.installed.len() >= MAX_INSTALLED {
            return Err(format!("Можно установить до {MAX_INSTALLED} расширений"));
        }
        self.installed.push(Installed {
            catalog_id: catalog_id.into(),
            plugin: package.clone(),
            enabled: true,
            code_source: package.code_source.clone(),
            code_enabled: false,
            commands_enabled: false,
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
        if !enabled {
            installed.code_enabled = false;
            installed.commands_enabled = false;
        }
        Ok(changed)
    }

    fn set_commands(&mut self, plugin_id: &str, enabled: bool) -> Result<bool, String> {
        let installed = self.installed.iter_mut().find(|i| i.plugin.id == plugin_id)
            .ok_or("Плагин не установлен")?;
        if enabled && (!installed.enabled || !installed.plugin.commands.iter().any(|c| matches!(c.action, Action::Command { .. }))) {
            return Err("Не найден включённый плагин с системными командами".into());
        }
        let changed = installed.commands_enabled != enabled;
        installed.commands_enabled = enabled;
        Ok(changed)
    }

    fn set_code_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<bool, String> {
        let installed = self
            .installed
            .iter_mut()
            .find(|installed| installed.plugin.id == plugin_id)
            .ok_or_else(|| "Расширение не установлено".to_string())?;
        if enabled && installed.code_source.is_none() {
            return Err("У этого плагина нет кода для включения".into());
        }
        if enabled && !installed.enabled {
            return Err("Сначала включите сам плагин".into());
        }
        let changed = installed.code_enabled != enabled;
        installed.code_enabled = enabled;
        Ok(changed)
    }

    fn uninstall(&mut self, plugin_id: &str) -> Result<bool, String> {
        let before = self.installed.len();
        self.installed.retain(|installed| installed.plugin.id != plugin_id);
        Ok(self.installed.len() != before)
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
    if let Some(root) = path.parent() {
        for package in &mut catalog.plugins {
            if let Some(code) = package.code.clone() {
                package.code_source = Some(load_code(root, &code)?);
            }
        }
    }
    catalog.validate()?;
    Ok(catalog)
}

/// Читает код плагина рядом с каталогом. Код только сохраняется: его исполнение
/// включается отдельным действием в настройках расширений.
fn load_code(root: &Path, code: &str) -> Result<String, String> {
    validate_code_path(code)?;
    let relative = Path::new(code);
    let base = fs::canonicalize(root).map_err(|_| "Папка каталога недоступна".to_string())?;
    let path = base.join(relative);
    let target = fs::canonicalize(&path).map_err(|_| format!("Файл кода «{code}» не найден"))?;
    if !target.starts_with(&base) {
        return Err("Код плагина выходит за пределы папки каталога".into());
    }
    let metadata = fs::symlink_metadata(&target).map_err(|_| format!("Файл кода «{code}» недоступен"))?;
    if !metadata.is_file() || metadata.len() > MAX_CODE_BYTES as u64 {
        return Err(format!("Файл кода «{code}» должен быть обычным файлом до 64 КиБ"));
    }
    let file = File::open(&target).map_err(|_| format!("Файл кода «{code}» недоступен"))?;
    let bytes = read_limited(file, MAX_CODE_BYTES as u64)
        .map_err(|_| format!("Не удалось прочитать код «{code}»"))?;
    String::from_utf8(bytes).map_err(|_| format!("Код «{code}» должен быть в UTF-8"))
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

    /// Действие объявленной команды установленного и включённого плагина.
    fn command_action(&self, plugin_id: &str, command_id: &str) -> Result<Action, String> {
        let _lock = self.lock()?;
        let state = self.read()?;
        let installed = state
            .installed
            .iter()
            .find(|installed| installed.plugin.id == plugin_id)
            .ok_or_else(|| "Плагин не установлен".to_string())?;
        if !installed.enabled {
            return Err("Плагин отключён".into());
        }
        if !installed.commands_enabled {
            return Err("Разрешите системные команды в настройках расширения".into());
        }
        installed
            .plugin
            .commands
            .iter()
            .find(|command| command.id == command_id)
            .map(|command| command.action.clone())
            .ok_or_else(|| "Команда плагина не найдена".into())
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

/// Явное включение кода плагина. Вызывается только после подтверждения в интерфейсе.
#[tauri::command]
pub async fn extensions_set_code_enabled(
    extensions: State<'_, Extensions>,
    plugin_id: String,
    enabled: bool,
) -> Result<ExtensionsSnapshot, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        extensions.change(|state| state.set_code_enabled(&plugin_id, enabled))
    })
    .await
    .map_err(|_| "Не удалось обновить состояние кода плагина".to_string())?
}

#[tauri::command]
pub async fn extensions_uninstall(
    extensions: State<'_, Extensions>,
    plugin_id: String,
) -> Result<ExtensionsSnapshot, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        extensions.change(|state| state.uninstall(&plugin_id))
    })
    .await
    .map_err(|_| "Не удалось удалить расширение".to_string())?
}

#[tauri::command]
pub async fn extensions_set_commands(
    extensions: State<'_, Extensions>, plugin_id: String, enabled: bool,
) -> Result<ExtensionsSnapshot, String> {
    let store = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.change(|state| state.set_commands(&plugin_id, enabled)))
        .await.map_err(|_| "Не удалось изменить права плагина".to_string())?
}

/// Выполняет команду плагина, объявленную в манифесте. Произвольный код
/// интерфейса плагина сюда не попадает: принимается только ID команды.
#[tauri::command]
pub async fn extensions_run_action(
    extensions: State<'_, Extensions>,
    plugin_id: String,
    command_id: String,
    workspace: String,
) -> Result<u32, String> {
    let extensions = extensions.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let action = extensions.command_action(&plugin_id, &command_id)?;
        crate::ui_config::run_action(&action, &workspace)
    })
    .await
    .map_err(|_| "Не удалось выполнить команду плагина".to_string())?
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
    fn command_permission_is_opt_in_and_resets_on_upgrade_and_disable() {
        let mut state = ExtensionsSnapshot::default();
        for version in ["1.0.0", "1.1.0"] {
            let mut catalog = example("mecode-local", version);
            catalog.plugins[0].commands.push(PluginCommand {
                id: "status".into(),
                title: "Status".into(),
                action: Action::Command { program: "git".into(), args: vec!["status".into()], cwd: None },
            });
            state.import(catalog).unwrap();
            state.install("mecode-local", "review").unwrap();
            assert!(!state.installed[0].commands_enabled);
            state.set_commands("review", true).unwrap();
            assert!(state.installed[0].commands_enabled);
        }
        state.set_enabled("review", false).unwrap();
        assert!(!state.installed[0].commands_enabled);
        assert!(state.set_commands("review", true).is_err());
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

    #[test]
    fn bundled_example_catalog_is_valid() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/plugins/hello-panel/catalog.json");
        let catalog = load_catalog(&path).unwrap();
        assert_eq!(catalog.plugins[0].id, "hello-panel");
        assert!(catalog.plugins[0].code_source.as_deref().is_some_and(|code| code.contains("mecode.heading")));
        assert_eq!(catalog.plugins[0].panels.len(), 1);
    }

    #[test]
    fn plugin_panels_and_commands_load_but_code_needs_explicit_enable() {
        let directory = std::env::temp_dir().join(format!("mecode-plugin-panel-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let catalog_path = directory.join("catalog.json");
        fs::write(directory.join("view.js"), "mecode.text('Привет из плагина')").unwrap();
        let catalog = serde_json::json!({
            "id": "local-plugins",
            "name": "Локальные плагины",
            "plugins": [{
                "id": "hello-panel",
                "name": "Приветственная панель",
                "version": "1.0.0",
                "panels": [{
                    "id": "hello",
                    "title": "Привет",
                    "blocks": [
                        {"type": "heading", "text": "Плагин работает"},
                        {"type": "button", "label": "Вставить приветствие", "action": {"kind": "prompt", "text": "Привет"}}
                    ]
                }],
                "commands": [{
                    "id": "greet",
                    "title": "Поздороваться",
                    "action": {"kind": "prompt", "text": "Здравствуйте"}
                }],
                "code": "view.js"
            }]
        });
        fs::write(&catalog_path, serde_json::to_vec(&catalog).unwrap()).unwrap();

        let loaded = load_catalog(&catalog_path).unwrap();
        assert_eq!(loaded.plugins[0].panels.len(), 1);
        assert_eq!(loaded.plugins[0].commands[0].id, "greet");
        assert_eq!(loaded.plugins[0].code_source.as_deref(), Some("mecode.text('Привет из плагина')"));

        let mut state = ExtensionsSnapshot::default();
        state.import(loaded).unwrap();
        state.install("local-plugins", "hello-panel").unwrap();
        assert!(!state.installed[0].code_enabled, "импорт не включает код");
        assert!(state.set_code_enabled("hello-panel", true).unwrap());
        assert!(state.installed[0].code_enabled);
        state.set_enabled("hello-panel", false).unwrap();
        assert!(!state.installed[0].code_enabled, "отключение плагина выключает код");
        assert!(state.set_code_enabled("hello-panel", true).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn plugin_code_path_cannot_escape_catalog_folder() {
        assert!(validate_code_path("../evil.js").is_err());
        assert!(validate_code_path("C:/Windows/evil.js").is_err());
        assert!(validate_code_path("view.txt").is_err());
        assert!(validate_code_path("view.js").is_ok());

        let directory = std::env::temp_dir().join(format!("mecode-plugin-escape-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        let catalog_path = directory.join("catalog.json");
        let catalog = serde_json::json!({
            "id": "local-plugins",
            "name": "Локальные плагины",
            "plugins": [{
                "id": "escape",
                "name": "Побег",
                "version": "1.0.0",
                "panels": [{"id": "p", "title": "P", "blocks": [{"type": "text", "text": "ok"}]}],
                "code": "../evil.js"
            }]
        });
        fs::write(&catalog_path, serde_json::to_vec(&catalog).unwrap()).unwrap();
        assert!(load_catalog(&catalog_path).is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
