//! Переносимый конфиг Mecode: версионированный файл с интерфейсом, горячими
//! клавишами, общими настройками и профилями провайдеров.
//!
//! Экспорт собран по белому списку полей. API-ключи, токены, данные
//! авторизации и значения переменных среды в файл не попадают: у профилей
//! Claude API ключ вообще хранится в Credential Manager, а переменные среды
//! экспортируются только именами. Импорт сначала проверяет весь документ,
//! затем применяется явно и может быть откатан вызывающей стороной.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::mcp::McpServer;
use crate::model::{AgentId, CompactionPolicy, Permission, ProjectContext, Retention, Target};
use crate::preferences::{AcpLaunch, AcpProfiles, AgentDefaults, Preferences};
use crate::ui_config::UiConfig;

pub const FORMAT: &str = "mecode.config";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

/// SHA-256 содержимого файла: предпросмотр и применение обязаны видеть один
/// и тот же файл.
pub fn digest(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    format!("{:x}", sha2::Sha256::digest(bytes))
}

/// Корневой документ экспорта.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    pub created_at: DateTime<Utc>,
    pub app_version: String,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<PortableSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<PortableUi>,
    /// Расширенный графический конфиг (`ui-config.json`). В старых файлах
    /// поля нет — это штатная совместимость версии 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_config: Option<UiConfig>,
    #[serde(default)]
    pub omitted: Omitted,
}

/// Откуда сделан экспорт. Путь нужен для переназначения локальных папок.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Source {
    pub os: String,
    pub host: String,
    pub data_dir: String,
}

/// Что намеренно не переносится. Имена переменных показываются, значения — нет.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Omitted {
    pub environment_keys: Vec<String>,
    pub mcp_environment_keys: Vec<String>,
    pub note: String,
}

impl Omitted {
    fn secure_note() -> Self {
        Self {
            environment_keys: Vec::new(),
            mcp_environment_keys: Vec::new(),
            note: "API-ключи, токены, данные авторизации и значения переменных среды не экспортируются.".to_owned(),
        }
    }
}

/// Общие настройки без секретов. Поля перечислены явно: новое поле в
/// `Preferences` не попадёт в экспорт, пока его не добавят сюда осознанно.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortableSettings {
    pub custom_instructions: String,
    pub max_agent_hops: u32,
    pub max_concurrent_agents: Option<u32>,
    pub default_target: Target,
    pub agent_defaults: AgentDefaults,
    pub auto_title_rooms: bool,
    pub provider_start_retries: u8,
    pub provider_options: crate::model::ProviderOptions,
    pub resume_interrupted: bool,
    #[serde(default)]
    pub continue_after_limit: bool,
    #[serde(default)]
    pub auto_models: crate::auto_model::AutoModels,
    pub retention: Retention,
    pub disabled_agents: Vec<AgentId>,
    pub acp_agent: AcpLaunch,
    pub acp_profiles: AcpProfiles,
    pub project_context: BTreeMap<String, ProjectContext>,
    pub project_agent_permissions: BTreeMap<String, BTreeMap<AgentId, Permission>>,
    pub mcp_servers: BTreeMap<String, PortableMcpServer>,
    pub context_compaction: CompactionPolicy,
    pub memory_budget_chars: usize,
}

/// MCP-сервер без значений переменных среды.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortableMcpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub disabled: bool,
}

impl PortableSettings {
    /// Собирает безопасный снимок текущих настроек.
    pub fn from_preferences(preferences: &Preferences) -> (Self, Omitted) {
        let mut omitted = Omitted::secure_note();
        omitted.environment_keys = preferences.environment.global.keys().cloned().collect();
        omitted.environment_keys.extend(
            preferences
                .environment
                .projects
                .values()
                .flat_map(|vars| vars.keys().cloned()),
        );
        omitted.environment_keys.sort();
        omitted.environment_keys.dedup();

        let mcp_servers = preferences
            .mcp_servers
            .servers
            .iter()
            .map(|(id, server)| {
                omitted
                    .mcp_environment_keys
                    .extend(server.env.keys().cloned());
                (
                    id.clone(),
                    PortableMcpServer {
                        name: server.name.clone(),
                        command: server.command.clone(),
                        args: server.args.clone(),
                        disabled: server.disabled,
                    },
                )
            })
            .collect();
        omitted.mcp_environment_keys.sort();
        omitted.mcp_environment_keys.dedup();

        (
            Self {
                custom_instructions: preferences.custom_instructions.clone(),
                max_agent_hops: preferences.max_agent_hops,
                max_concurrent_agents: preferences.max_concurrent_agents,
                default_target: preferences.default_target,
                agent_defaults: preferences.agent_defaults.clone(),
                auto_title_rooms: preferences.auto_title_rooms,
                provider_start_retries: preferences.provider_start_retries,
                provider_options: preferences.provider_options.clone(),
                resume_interrupted: preferences.resume_interrupted,
                continue_after_limit: preferences.continue_after_limit,
                auto_models: preferences.auto_models.clone(),
                retention: preferences.retention.clone(),
                disabled_agents: preferences.disabled_agents.clone(),
                acp_agent: preferences.acp_agent.clone(),
                acp_profiles: preferences.acp_profiles.clone(),
                project_context: preferences.project_context.clone(),
                project_agent_permissions: preferences.project_agent_permissions.clone(),
                mcp_servers,
                context_compaction: preferences.context_compaction.clone(),
                memory_budget_chars: preferences.memory_budget_chars,
            },
            omitted,
        )
    }

    /// Проверяет документ до применения, не трогая текущие настройки.
    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.custom_instructions.len() <= 16 * 1024,
            "инструкции занимают больше 16 КиБ"
        );
        ensure!(
            self.max_concurrent_agents != Some(0),
            "лимит одновременных агентов должен быть больше нуля"
        );
        ensure!(
            self.provider_start_retries <= 3,
            "можно включить до трёх повторов запуска"
        );
        self.agent_defaults.claude.validate()?;
        self.agent_defaults.codex.validate()?;
        self.agent_defaults.acp.validate()?;
        for days in [
            self.retention.archive_after_days,
            self.retention.delete_archived_after_days,
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                (1..=3650).contains(&days),
                "срок хранения должен быть от 1 до 3650 дней"
            );
        }
        ensure!(
            ![AgentId::Claude, AgentId::Codex]
                .iter()
                .all(|agent| self.disabled_agents.contains(agent)),
            "нельзя отключить всех агентов"
        );
        self.acp_agent.validate()?;
        self.acp_profiles.validate()?;
        if let Some(agent @ AgentId::AcpProfile(_)) = self.default_target.agent() {
            ensure!(
                self.acp_profiles.get(agent).is_some(),
                "профиль ACP не найден"
            );
        }
        ensure!(self.project_context.len() <= 128, "слишком много проектов");
        for (path, context) in &self.project_context {
            ensure!(
                !path.trim().is_empty() && path.len() <= 1024,
                "недопустимый путь проекта"
            );
            context.validate()?;
        }
        ensure!(
            self.project_agent_permissions.len() <= 128,
            "слишком много проектов с правилами разрешений"
        );
        for (path, agents) in &self.project_agent_permissions {
            ensure!(
                !path.trim().is_empty()
                    && path.len() <= 1024
                    && !path.chars().any(char::is_control),
                "недопустимый путь проекта"
            );
            ensure!(!agents.is_empty(), "у проекта нет правил разрешений");
            for &agent in agents.keys() {
                if matches!(agent, AgentId::AcpProfile(_)) {
                    ensure!(
                        self.acp_profiles.get(agent).is_some(),
                        "профиль ACP не найден"
                    );
                }
            }
        }
        ensure!(self.mcp_servers.len() <= 32, "не больше 32 MCP-серверов");
        for (id, server) in &self.mcp_servers {
            ensure!(
                !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()),
                "недопустимый ID сервера"
            );
            ensure!(
                !server.name.trim().is_empty() && server.name.len() <= 100,
                "недопустимое имя MCP-сервера"
            );
            ensure!(
                !server.command.trim().is_empty() && server.command.len() <= 500,
                "недопустимая команда MCP-сервера"
            );
            ensure!(
                server.args.len() <= 64
                    && server
                        .args
                        .iter()
                        .all(|arg| !arg.is_empty() && arg.len() <= 500),
                "недопустимые аргументы MCP-сервера"
            );
        }
        self.context_compaction.validate()?;
        ensure!(
            self.memory_budget_chars <= 100_000,
            "бюджет заметок памяти больше 100 000 символов"
        );
        Ok(())
    }

    /// Применяет настройки к текущим. Переменные среды всегда остаются
    /// текущими: их значения в файле отсутствуют.
    pub fn apply_to(
        &self,
        current: &Preferences,
        options: &ApplyOptions,
    ) -> anyhow::Result<Preferences> {
        options.validate()?;
        let mut next = current.clone();
        next.custom_instructions = self.custom_instructions.clone();
        next.max_agent_hops = self.max_agent_hops;
        next.max_concurrent_agents = self.max_concurrent_agents;
        next.default_target = self.default_target;
        next.agent_defaults = self.agent_defaults.clone();
        next.auto_title_rooms = self.auto_title_rooms;
        next.provider_start_retries = self.provider_start_retries;
        next.provider_options = self.provider_options.clone();
        next.resume_interrupted = self.resume_interrupted;
        next.continue_after_limit = self.continue_after_limit;
        next.auto_models = self.auto_models.clone();
        next.retention = self.retention.clone();
        next.disabled_agents = self.disabled_agents.clone();
        next.acp_agent = remap_launch(&self.acp_agent, &options.command_map);
        next.context_compaction = self.context_compaction.clone();
        next.memory_budget_chars = self.memory_budget_chars;

        if options.replace_profiles {
            next.acp_profiles = self.acp_profiles.clone();
        } else {
            next.acp_profiles = current.acp_profiles.clone();
            for (id, profile) in &self.acp_profiles.entries {
                next.acp_profiles.entries.insert(*id, profile.clone());
            }
        }
        for profile in next.acp_profiles.entries.values_mut() {
            profile.launch = remap_launch(&profile.launch, &options.command_map);
        }

        next.project_context = current.project_context.clone();
        for (path, context) in &self.project_context {
            let path = remap_path(path, &options.path_map);
            let mut context = context.clone();
            context.folders = context
                .folders
                .iter()
                .map(|folder| remap_path(folder, &options.path_map))
                .collect();
            next.project_context.insert(path, context);
        }

        next.project_agent_permissions = current.project_agent_permissions.clone();
        for (path, agents) in &self.project_agent_permissions {
            next.project_agent_permissions
                .insert(remap_path(path, &options.path_map), agents.clone());
        }

        next.mcp_servers = current.mcp_servers.clone();
        for (id, server) in &self.mcp_servers {
            // Значения переменных среды не переносятся. Если сервер с таким ID
            // уже есть, его локальные значения остаются.
            let env = current
                .mcp_servers
                .servers
                .get(id)
                .map(|local| local.env.clone())
                .unwrap_or_default();
            next.mcp_servers.servers.insert(
                id.clone(),
                McpServer {
                    cli_agents: false, freehand: false,
                    name: server.name.clone(),
                    command: remap_command(&server.command, &options.command_map),
                    args: server.args.clone(),
                    env,
                    disabled: server.disabled,
                },
            );
        }

        next.validate()?;
        Ok(next)
    }

    /// Проекты и команды, которые стоит переназначить на этой машине.
    pub fn targets(&self) -> (Vec<String>, Vec<String>) {
        let mut projects: BTreeSet<String> = self.project_context.keys().cloned().collect();
        projects.extend(self.project_agent_permissions.keys().cloned());
        let mut commands: BTreeSet<String> = BTreeSet::new();
        if !self.acp_agent.bin.is_empty() {
            commands.insert(self.acp_agent.bin.clone());
        }
        for profile in self.acp_profiles.entries.values() {
            if !profile.launch.bin.is_empty() {
                commands.insert(profile.launch.bin.clone());
            }
        }
        for server in self.mcp_servers.values() {
            if !server.command.is_empty() {
                commands.insert(server.command.clone());
            }
        }
        (
            projects.into_iter().collect(),
            commands.into_iter().collect(),
        )
    }
}

/// Явные параметры импорта.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApplyOptions {
    /// Старый префикс пути → новый локальный путь.
    pub path_map: BTreeMap<String, String>,
    /// Старая команда → новая команда на этой машине.
    pub command_map: BTreeMap<String, String>,
    /// Заменить все профили провайдеров, а не обновить совпадающие по ID.
    pub replace_profiles: bool,
}

impl ApplyOptions {
    fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.path_map.len() <= 128,
            "слишком много переназначений путей"
        );
        for (from, to) in &self.path_map {
            ensure!(
                !from.trim().is_empty()
                    && from.len() <= 1024
                    && !from.chars().any(char::is_control),
                "недопустимый исходный путь"
            );
            ensure!(
                !to.trim().is_empty() && to.len() <= 1024 && !to.chars().any(char::is_control),
                "недопустимый новый путь"
            );
            ensure!(path_like_absolute(to), "новый путь должен быть абсолютным");
        }
        ensure!(
            self.command_map.len() <= 64,
            "слишком много переназначений команд"
        );
        for (from, to) in &self.command_map {
            ensure!(
                !from.trim().is_empty() && from.len() <= 500 && !from.chars().any(char::is_control),
                "недопустимая исходная команда"
            );
            ensure!(
                !to.trim().is_empty() && to.len() <= 500 && !to.chars().any(char::is_control),
                "недопустимая новая команда"
            );
        }
        Ok(())
    }
}

/// Пользовательский интерфейс в переносимом виде. Поля перечислены явно,
/// чтобы случайный ключ из localStorage не попал в файл.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PortableUi {
    pub preferences: UiPreferences,
    pub panel_widths: PanelWidths,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct UiPreferences {
    pub branch_prefix: String,
    pub theme: String,
    pub text_size: String,
    pub send_key: String,
    pub shortcuts: bool,
    pub show_activity: bool,
    pub self_host_url: String,
    pub color_mode: String,
    pub palette: String,
    pub navigate_on_create: bool,
    pub rewrite_localhost: bool,
    pub streamer_mode: bool,
    pub favicon_color: String,
    pub fade_inactive: bool,
    pub key_hints: bool,
    pub allow_fast: bool,
    pub archive_confirm: bool,
    pub copy_on_select: bool,
    pub terminal_font_size: u8,
    pub notify_level: String,
    pub show_before_clear: bool,
    pub summarize_shell: bool,
    pub command_descriptions: bool,
    pub shortcut_map: BTreeMap<String, String>,
    pub followup: String,
    pub collapse_claude: bool,
    pub collapse_codex: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            branch_prefix: "mecode/".to_owned(),
            theme: "graphite".to_owned(),
            text_size: "normal".to_owned(),
            send_key: "enter".to_owned(),
            shortcuts: true,
            show_activity: true,
            self_host_url: String::new(),
            color_mode: "system".to_owned(),
            palette: "default".to_owned(),
            navigate_on_create: true,
            rewrite_localhost: true,
            streamer_mode: false,
            favicon_color: "default".to_owned(),
            fade_inactive: true,
            key_hints: true,
            allow_fast: true,
            archive_confirm: true,
            copy_on_select: true,
            terminal_font_size: 13,
            notify_level: "off".to_owned(),
            show_before_clear: false,
            summarize_shell: true,
            command_descriptions: true,
            shortcut_map: BTreeMap::new(),
            followup: "queue".to_owned(),
            collapse_claude: true,
            collapse_codex: true,
        }
    }
}

impl UiPreferences {
    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            self.branch_prefix.chars().count() <= 60
                && !self.branch_prefix.chars().any(char::is_control),
            "недопустимый префикс ветки"
        );
        ensure!(
            matches!(self.theme.as_str(), "graphite" | "slate" | "warm"),
            "неизвестный фон тёмной темы"
        );
        ensure!(
            matches!(self.text_size.as_str(), "normal" | "large"),
            "неизвестный размер текста"
        );
        ensure!(
            matches!(self.send_key.as_str(), "enter" | "ctrl-enter"),
            "неизвестная клавиша отправки"
        );
        ensure!(
            matches!(self.color_mode.as_str(), "system" | "light" | "dark"),
            "неизвестный режим цвета"
        );
        ensure!(
            matches!(
                self.palette.as_str(),
                "default" | "nord" | "dracula" | "solarized" | "gruvbox" | "catppuccin"
            ),
            "неизвестная палитра"
        );
        ensure!(
            matches!(
                self.favicon_color.as_str(),
                "default"
                    | "red"
                    | "orange"
                    | "yellow"
                    | "green"
                    | "teal"
                    | "blue"
                    | "purple"
                    | "pink"
            ),
            "неизвестный цвет значка"
        );
        ensure!(
            matches!(self.notify_level.as_str(), "off" | "input" | "all"),
            "неизвестный уровень уведомлений"
        );
        ensure!(
            matches!(self.followup.as_str(), "queue" | "steer"),
            "неизвестное поведение Enter"
        );
        ensure!(
            (10..=24).contains(&self.terminal_font_size),
            "размер шрифта терминала — от 10 до 24"
        );
        ensure!(
            self.self_host_url.is_empty()
                || (self.self_host_url.len() <= 2048
                    && (self.self_host_url.starts_with("http://")
                        || self.self_host_url.starts_with("https://"))),
            "недопустимый адрес сервера"
        );
        ensure!(
            self.shortcut_map.len() <= 100,
            "слишком много горячих клавиш"
        );
        for (id, combo) in &self.shortcut_map {
            ensure!(
                !id.is_empty()
                    && id.len() <= 80
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
                "недопустимый идентификатор горячей клавиши"
            );
            ensure!(
                combo.len() <= 40 && !combo.chars().any(char::is_control),
                "недопустимое сочетание клавиш"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanelWidths {
    pub sidebar: Option<u16>,
    pub inspector: Option<u16>,
}

impl PanelWidths {
    pub fn validate(&self) -> anyhow::Result<()> {
        if let Some(width) = self.sidebar {
            ensure!(
                (180..=480).contains(&width),
                "ширина списка чатов должна быть от 180 до 480"
            );
        }
        if let Some(width) = self.inspector {
            ensure!(
                (260..=900).contains(&width),
                "ширина панели контекста должна быть от 260 до 900"
            );
        }
        Ok(())
    }
}

impl Bundle {
    /// Создаёт документ из текущих настроек.
    pub fn build(
        app_version: &str,
        source: Source,
        preferences: &Preferences,
        ui: Option<PortableUi>,
    ) -> Self {
        let (settings, omitted) = PortableSettings::from_preferences(preferences);
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            created_at: Utc::now(),
            app_version: app_version.to_owned(),
            source,
            settings: Some(settings),
            ui,
            ui_config: None,
            omitted,
        }
    }

    /// Читает и проверяет файл целиком, не изменяя состояние приложения.
    pub fn parse(bytes: &[u8]) -> anyhow::Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, "файл конфига больше 4 МиБ");
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        let bundle: Self = serde_json::from_slice(body).context("некорректный JSON конфига")?;
        bundle.validate()?;
        Ok(bundle)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(self.format == FORMAT, "неизвестный формат конфига Mecode");
        ensure!(
            self.version == VERSION,
            "неподдерживаемая версия конфига: нужна версия {VERSION}"
        );
        ensure!(
            self.app_version.len() <= 64,
            "недопустимая версия приложения"
        );
        ensure!(
            self.source.os.len() <= 64 && self.source.host.len() <= 256,
            "недопустимые данные источника"
        );
        ensure!(
            self.source.data_dir.is_empty() || self.source.data_dir.len() <= 1024,
            "недопустимый путь данных"
        );
        if let Some(settings) = &self.settings {
            settings.validate()?;
        }
        if let Some(ui) = &self.ui {
            ui.preferences.validate()?;
            ui.panel_widths.validate()?;
        }
        if let Some(ui_config) = &self.ui_config {
            ui_config.validate()?;
        }
        ensure!(
            self.omitted.note.len() <= 512,
            "некорректное пояснение о пропущенных данных"
        );
        Ok(())
    }

    /// Краткое описание для предпросмотра. Секретов не содержит.
    pub fn preview(&self) -> Preview {
        self.preview_with_digest("")
    }

    pub fn preview_with_digest(&self, digest: &str) -> Preview {
        let mut sections = BTreeMap::new();
        let (projects, commands) = self
            .settings
            .as_ref()
            .map(|settings| settings.targets())
            .unwrap_or_default();
        if let Some(settings) = &self.settings {
            sections.insert("profiles".to_owned(), settings.acp_profiles.entries.len());
            sections.insert("projects".to_owned(), settings.project_context.len());
            sections.insert("mcp_servers".to_owned(), settings.mcp_servers.len());
            sections.insert(
                "shortcuts".to_owned(),
                self.ui
                    .as_ref()
                    .map_or(0, |ui| ui.preferences.shortcut_map.len()),
            );
        }
        sections.insert("ui".to_owned(), usize::from(self.ui.is_some()));
        if self.ui_config.is_some() {
            sections.insert("ui_config".to_owned(), 1);
        }
        let mut warnings = Vec::new();
        if !projects.is_empty() {
            warnings.push(
                "Проверьте пути проектов: на другой машине их нужно переназначить.".to_owned(),
            );
        }
        if !commands.is_empty() {
            warnings
                .push("Проверьте команды запуска: пути к программам могут отличаться.".to_owned());
        }
        if !self.omitted.environment_keys.is_empty()
            || !self.omitted.mcp_environment_keys.is_empty()
        {
            warnings.push(self.omitted.note.clone());
        }
        if self.ui.is_some() {
            warnings.push(
                "Интерфейс применится отдельно и может быть отменён кнопкой отката.".to_owned(),
            );
        }
        if self.ui_config.is_some() {
            warnings.push(
                "Графическое оформление применится к ui-config.json с резервной копией.".to_owned(),
            );
        }
        Preview {
            format: self.format.clone(),
            version: self.version,
            created_at: self.created_at,
            app_version: self.app_version.clone(),
            source: self.source.clone(),
            sections,
            projects,
            commands,
            environment_keys: self.omitted.environment_keys.clone(),
            mcp_environment_keys: self.omitted.mcp_environment_keys.clone(),
            warnings,
            digest: digest.to_owned(),
        }
    }

    /// Похожие на секреты значения в аргументах, URL и свободном тексте.
    pub fn scan(&self) -> crate::portable_scan::Scan {
        crate::portable_scan::scan(self)
    }
}

/// Результат разбора файла для интерфейса.
#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    pub format: String,
    pub version: u32,
    pub created_at: DateTime<Utc>,
    pub app_version: String,
    pub source: Source,
    pub sections: BTreeMap<String, usize>,
    pub projects: Vec<String>,
    pub commands: Vec<String>,
    pub environment_keys: Vec<String>,
    pub mcp_environment_keys: Vec<String>,
    pub warnings: Vec<String>,
    /// SHA-256 исходного файла. Пустая строка для документа, собранного в памяти.
    pub digest: String,
}

fn remap_launch(launch: &AcpLaunch, commands: &BTreeMap<String, String>) -> AcpLaunch {
    AcpLaunch {
        bin: remap_command(&launch.bin, commands),
        args: launch.args.clone(),
    }
}

fn remap_command(command: &str, commands: &BTreeMap<String, String>) -> String {
    commands
        .get(command)
        .cloned()
        .unwrap_or_else(|| command.to_owned())
}

fn path_like_absolute(path: &str) -> bool {
    Path::new(path).is_absolute() || path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

/// Ищет самый длинный совпадающий префикс пути и заменяет его. Разделители
/// и регистр сравниваются без учёта, хвост сохраняется как есть.
fn remap_path(path: &str, map: &BTreeMap<String, String>) -> String {
    let normalized = path.replace('\\', "/");
    let target = if cfg!(windows) {
        normalized.to_lowercase()
    } else {
        normalized.clone()
    };
    let mut best: Option<(&String, &String, String)> = None;
    for (from, to) in map {
        let base = from.replace('\\', "/");
        let base_cmp = if cfg!(windows) {
            base.to_lowercase()
        } else {
            base.clone()
        };
        let matches = target == base_cmp
            || target
                .strip_prefix(&base_cmp)
                .is_some_and(|tail| tail.starts_with('/'));
        if matches
            && best
                .as_ref()
                .is_none_or(|(previous, _, _)| base_cmp.len() > previous.len())
        {
            let suffix = target.strip_prefix(&base_cmp).unwrap_or("").to_owned();
            best = Some((from, to, suffix));
        }
    }
    match best {
        Some((_, to, suffix)) => format!(
            "{}{}",
            to.trim_end_matches(['/', '\\']).replace('\\', "/"),
            suffix
        ),
        None => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentSettings, EnvironmentVars, ProviderOptions};

    fn preferences() -> Preferences {
        Preferences {
            persistent_mode_enabled: false,
            custom_instructions: "Отвечай кратко".into(),
            max_agent_hops: 4,
            max_concurrent_agents: Some(2),
            default_target: Target::All,
            agent_defaults: AgentDefaults {
                claude: AgentSettings::default(),
                codex: AgentSettings::default(),
                acp: AgentSettings::default(),
            },
            auto_title_rooms: true,
            provider_start_retries: 2,
            provider_options: ProviderOptions::default(),
            environment: EnvironmentVars {
                global: BTreeMap::from([("API_TOKEN".into(), "super-secret".into())]),
                projects: BTreeMap::from([(
                    "C:\\work\\app".into(),
                    BTreeMap::from([("DB_PASSWORD".into(), "hunter2".into())]),
                )]),
            },
            resume_interrupted: true,
            continue_after_limit: true,
            auto_models: Default::default(),
            computer: Default::default(),
            retention: Retention::default(),
            disabled_agents: vec![AgentId::Acp],
            acp_agent: AcpLaunch {
                bin: "C:\\old\\acp.exe".into(),
                args: vec!["--stdio".into()],
            },
            acp_profiles: AcpProfiles::default(),
            project_context: BTreeMap::from([(
                "C:\\work\\app".into(),
                ProjectContext {
                    instructions: "Проект".into(),
                    folders: vec!["C:\\work\\app\\src".into()],
                    ..Default::default()
                },
            )]),
            project_agent_permissions: BTreeMap::from([(
                "C:\\work\\app".into(),
                BTreeMap::from([(AgentId::Claude, Permission::Edits)]),
            )]),
            mcp_servers: Default::default(),
            context_compaction: CompactionPolicy::default(),
            memory_budget_chars: 1000,
            language: String::new(),
        }
    }

    fn ui() -> PortableUi {
        PortableUi {
            preferences: UiPreferences::default(),
            panel_widths: PanelWidths {
                sidebar: Some(240),
                inspector: Some(340),
            },
        }
    }

    #[test]
    fn export_never_contains_environment_values_or_secrets() {
        let bundle = Bundle::build("0.1.8", Source::default(), &preferences(), Some(ui()));
        let json = serde_json::to_string(&bundle).unwrap();
        assert!(
            !json.contains("super-secret"),
            "значение глобальной переменной не экспортируется"
        );
        assert!(
            !json.contains("hunter2"),
            "значение проектной переменной не экспортируется"
        );
        assert!(json.contains("API_TOKEN"), "имя переменной показывается");
        let parsed = Bundle::parse(json.as_bytes()).unwrap();
        assert_eq!(
            parsed.omitted.environment_keys,
            vec!["API_TOKEN", "DB_PASSWORD"]
        );
    }

    // Пути Windows: на Linux они не считаются полными.
    #[cfg(windows)]
    #[test]
    fn apply_remaps_paths_and_commands_and_keeps_local_environment() {
        let source = preferences();
        let (settings, _) = PortableSettings::from_preferences(&source);
        let mut current = source.clone();
        current
            .environment
            .global
            .insert("LOCAL".into(), "keep-me".into());
        current.project_context.clear();
        current.project_agent_permissions.clear();
        let options = ApplyOptions {
            path_map: BTreeMap::from([("C:\\work".into(), "D:\\projects".into())]),
            command_map: BTreeMap::from([("C:\\old\\acp.exe".into(), "D:\\tools\\acp.exe".into())]),
            replace_profiles: false,
        };
        let next = settings.apply_to(&current, &options).unwrap();
        assert_eq!(next.acp_agent.bin, "D:\\tools\\acp.exe");
        assert!(next.project_context.contains_key("D:/projects/app"));
        assert_eq!(
            next.project_context["D:/projects/app"].folders,
            vec!["D:/projects/app/src"]
        );
        assert!(
            next.project_agent_permissions
                .contains_key("D:/projects/app")
        );
        assert_eq!(
            next.environment.global.get("LOCAL").map(String::as_str),
            Some("keep-me")
        );
        assert_eq!(
            next.environment.global.get("API_TOKEN").map(String::as_str),
            Some("super-secret")
        );
    }

    #[test]
    fn invalid_files_are_rejected_before_apply() {
        let mut value = serde_json::to_value(Bundle::build(
            "0.1.8",
            Source::default(),
            &preferences(),
            None,
        ))
        .unwrap();
        value["format"] = serde_json::json!("other.format");
        assert!(Bundle::parse(serde_json::to_vec(&value).unwrap().as_slice()).is_err());

        let mut value = serde_json::to_value(Bundle::build(
            "0.1.8",
            Source::default(),
            &preferences(),
            None,
        ))
        .unwrap();
        value["version"] = serde_json::json!(99);
        assert!(Bundle::parse(serde_json::to_vec(&value).unwrap().as_slice()).is_err());

        assert!(Bundle::parse(b"{not json").is_err());
    }

    #[test]
    fn unknown_fields_and_ui_secrets_are_rejected() {
        let mut value = serde_json::to_value(Bundle::build(
            "0.1.8",
            Source::default(),
            &preferences(),
            Some(ui()),
        ))
        .unwrap();
        value["settings"]["codex_api_key"] = serde_json::json!("sk-secret");
        assert!(Bundle::parse(serde_json::to_vec(&value).unwrap().as_slice()).is_err());

        let mut value = serde_json::to_value(Bundle::build(
            "0.1.8",
            Source::default(),
            &preferences(),
            Some(ui()),
        ))
        .unwrap();
        value["ui"]["preferences"]["apiToken"] = serde_json::json!("sk-secret");
        assert!(Bundle::parse(serde_json::to_vec(&value).unwrap().as_slice()).is_err());
    }

    #[test]
    fn preview_lists_projects_and_commands_without_secrets() {
        let bundle = Bundle::build("0.1.8", Source::default(), &preferences(), Some(ui()));
        let preview = bundle.preview();
        assert_eq!(preview.projects, vec!["C:\\work\\app"]);
        assert_eq!(preview.commands, vec!["C:\\old\\acp.exe"]);
        assert_eq!(preview.environment_keys, vec!["API_TOKEN", "DB_PASSWORD"]);
        let json = serde_json::to_string(&preview).unwrap();
        assert!(!json.contains("super-secret"));
        assert!(!json.contains("hunter2"));
    }

    #[test]
    fn path_remap_prefers_longest_prefix_and_keeps_tail() {
        let map = BTreeMap::from([
            ("C:/work".to_owned(), "D:/projects".to_owned()),
            ("C:/work/app".to_owned(), "E:/special".to_owned()),
        ]);
        assert_eq!(remap_path("C:/work/app/src", &map), "E:/special/src");
        assert_eq!(remap_path("C:/work/other", &map), "D:/projects/other");
        assert_eq!(remap_path("C:/elsewhere", &map), "C:/elsewhere");
    }

    #[cfg(windows)]
    #[test]
    fn mcp_environment_values_are_omitted_and_local_values_survive() {
        use crate::mcp::{McpRegistry, McpServer};
        let mut source = preferences();
        source.mcp_servers = McpRegistry {
            servers: BTreeMap::from([(
                "srv1".into(),
                McpServer {
                    cli_agents: false, freehand: false,
                    name: "Filesystem".into(),
                    command: r"C:\tools\node.exe".into(),
                    args: vec!["server.js".into()],
                    env: BTreeMap::from([("MCP_TOKEN".into(), "do-not-export".into())]),
                    disabled: false,
                },
            )]),
        };
        let bundle = Bundle::build("0.1.8", Source::default(), &source, None);
        let json = serde_json::to_string(&bundle).unwrap();
        assert!(!json.contains("do-not-export"));
        assert!(json.contains("MCP_TOKEN"));

        let mut current = source.clone();
        current.mcp_servers.servers.get_mut("srv1").unwrap().env =
            BTreeMap::from([("MCP_TOKEN".into(), "local-value".into())]);
        let next = bundle
            .settings
            .unwrap()
            .apply_to(&current, &ApplyOptions::default())
            .unwrap();
        assert_eq!(
            next.mcp_servers.servers["srv1"]
                .env
                .get("MCP_TOKEN")
                .map(String::as_str),
            Some("local-value")
        );
    }
}
