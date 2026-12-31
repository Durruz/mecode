//! Глобальные настройки приложения, которые можно изменить во время работы.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::agents::tuning::{Tuning, Tunings};
use crate::config::Config;
use crate::model::{AgentId, AgentSettings, EnvironmentVars, Permission, ProviderOptions, Retention, Target};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    /// Разрешить ручной запуск непрерывной работы (выключено по умолчанию).
    #[serde(default)]
    pub persistent_mode_enabled: bool,
    pub custom_instructions: String,
    pub max_agent_hops: u32,
    /// Число одновременно запущенных ходов во всех чатах. None сохраняет режим без лимита.
    pub max_concurrent_agents: Option<u32>,
    pub default_target: Target,
    pub agent_defaults: AgentDefaults,
    #[serde(default)]
    pub auto_title_rooms: bool,
    #[serde(default)]
    pub provider_start_retries: u8,
    #[serde(default)]
    pub provider_options: ProviderOptions,
    #[serde(default)]
    pub environment: EnvironmentVars,
    /// После перезапуска продолжать ходы, оборванные закрытием приложения.
    #[serde(default)]
    pub resume_interrupted: bool,
    /// Продолжать самому, когда обновится исчерпанный лимит.
    #[serde(default)]
    pub continue_after_limit: bool,
    /// «Подобрать самому»: какую модель брать для простых, обычных и сложных задач.
    #[serde(default)]
    pub auto_models: crate::auto_model::AutoModels,
    /// Управление программами на компьютере.
    #[serde(default)]
    pub computer: crate::computer::ComputerSettings,
    #[serde(default)]
    pub retention: Retention,
    /// Отключённые провайдеры: им не уходят сообщения и ходы.
    #[serde(default)]
    pub disabled_agents: Vec<AgentId>,
    /// Внешний ACP-агент; имеет приоритет над config.json.
    #[serde(default)]
    pub acp_agent: AcpLaunch,
    #[serde(default)]
    pub acp_profiles: AcpProfiles,
    /// Контекст проектов по пути папки: инструкции, память, дополнительные папки.
    #[serde(default)]
    pub project_context: std::collections::BTreeMap<String, crate::model::ProjectContext>,
    /// Максимальный режим разрешений агента по папке проекта: путь папки → агент → предел.
    #[serde(default)]
    pub project_agent_permissions: BTreeMap<String, BTreeMap<AgentId, Permission>>,
    /// Реестр MCP-серверов.
    #[serde(default)]
    pub mcp_servers: crate::mcp::McpRegistry,
    /// Автоматическое сжатие контекста по бюджету.
    #[serde(default)]
    pub context_compaction: crate::model::CompactionPolicy,
    /// Бюджет заметок памяти проекта в одном ходе, символов. 0 — значение по умолчанию (2000).
    #[serde(default)]
    pub memory_budget_chars: usize,
    /// Язык окна. Пустой — русский. От него зависят инструкции агентам, см. `words`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
}

/// Запуск внешнего ACP-агента. Пустая программа = берётся `acp` из config.json.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AcpLaunch {
    pub bin: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpProfiles {
    pub version: u8,
    pub entries: BTreeMap<AgentId, AcpProfile>,
    /// Только подписи старых сообщений. Адрес, модели и ключи здесь не хранятся.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed_names: BTreeMap<AgentId, String>,
}

impl Default for AcpProfiles {
    fn default() -> Self {
        Self { version: 1, entries: BTreeMap::new(), removed_names: BTreeMap::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpProfile {
    pub name: String,
    pub alias: String,
    pub launch: AcpLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_api: Option<crate::agents::claude_api::ClaudeApi>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_api: Option<crate::agents::chat_api::ChatApi>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freehand_source: Option<AgentId>,
    /// Сколько запросов и токенов в минуту пропускает сервис.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace: Option<crate::pace::Pace>,
    /// Настройка моделей: общая и своя у каждой.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tuning: Tunings,
    #[serde(default)]
    pub archived: bool,
}

impl AcpProfiles {
    pub fn get(&self, agent: AgentId) -> Option<&AcpProfile> {
        self.entries.get(&agent)
    }

    pub fn iter(&self) -> impl Iterator<Item = (AgentId, &AcpProfile)> {
        self.entries.iter().map(|(&id, profile)| (id, profile))
    }

    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.version == 1, "неподдерживаемая версия профилей ACP");
        let mut aliases = HashSet::new();
        let mut linked_connections = HashSet::new();
        for (id, profile) in &self.entries {
            anyhow::ensure!(matches!(id, AgentId::AcpProfile(_)), "недопустимый ID профиля ACP");
            anyhow::ensure!(
                !profile.name.trim().is_empty() && profile.name.chars().count() <= 100 && !profile.name.chars().any(char::is_control),
                "недопустимое имя профиля ACP"
            );
            let alias = profile.alias.as_str();
            anyhow::ensure!(
                alias.len() <= 32 && alias.starts_with(|c: char| c.is_ascii_lowercase())
                    && alias.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                    && !matches!(alias, "claude" | "codex" | "acp" | "all" | "both" | "user" | "system"),
                "недопустимый псевдоним профиля ACP"
            );
            anyhow::ensure!(profile.archived || aliases.insert(alias), "псевдоним @{alias} уже используется");
            profile.launch.validate()?;
            if let Some(pace) = &profile.pace { pace.validate(*id)?; }
            crate::agents::tuning::validate(&profile.tuning)?;
            if profile.launch.bin.trim() == crate::agents::freehand::PROFILE {
                anyhow::ensure!(profile.launch.bin == crate::agents::freehand::PROFILE
                    && (profile.freehand_source.is_some() || !profile.launch.args.is_empty()),
                    "укажите хотя бы одну модель FreeHand");
                for model in &profile.launch.args {
                    anyhow::ensure!(!model.is_empty(), "пустой ID модели FreeHand");
                    AgentSettings { model: model.clone(), ..Default::default() }.validate()?;
                }
            }
            if let Some(source) = profile.freehand_source {
                anyhow::ensure!(
                    profile.launch.bin == crate::agents::freehand::PROFILE
                        && self.get(source).is_some_and(|entry| entry.chat_api.is_some()),
                    "Для агента с инструментами выберите сохранённое подключение Chat Completions"
                );
                anyhow::ensure!(linked_connections.insert(source), "У этого подключения уже есть агент с инструментами");
            }
            if let Some(api) = &profile.chat_api {
                api.validate()?;
                anyhow::ensure!(profile.claude_api.is_none() && profile.launch.bin.is_empty() && profile.launch.args.is_empty(),
                    "У профиля Chat Completions не может быть внешней команды");
            } else if let Some(api) = &profile.claude_api {
                api.validate()?;
                anyhow::ensure!(profile.launch.bin.is_empty() && profile.launch.args.is_empty(), "профиль Claude Code использует штатный запуск");
            } else {
                anyhow::ensure!(!profile.launch.bin.trim().is_empty(), "укажите программу профиля ACP");
            }
        }
        Ok(())
    }
}

impl AcpProfile {
    /// Настройка этой модели, а если своей нет — общая. До версии с отдельной настройкой она лежала в самом подключении.
    pub(crate) fn tuning(&self, model: &str) -> Tuning {
        self.tuning.get(model).or_else(|| self.tuning.get("")).cloned()
            .or_else(|| self.chat_api.as_ref()?.generation.as_ref().map(crate::agents::chat_api::Generation::tuning)).unwrap_or_default()
    }
}

impl AcpLaunch {
    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        let clean = |text: &str| text.len() <= 500 && !text.chars().any(|c| c.is_control());
        anyhow::ensure!(clean(&self.bin), "недопустимая программа ACP-агента");
        anyhow::ensure!(self.args.len() <= 32 && self.args.iter().all(|arg| clean(arg)), "недопустимые аргументы ACP-агента");
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDefaults {
    pub claude: AgentSettings,
    pub codex: AgentSettings,
    #[serde(default)]
    pub acp: AgentSettings,
}

impl AgentDefaults {
    pub fn get(&self, agent: AgentId) -> &AgentSettings {
        match agent {
            AgentId::Claude => &self.claude,
            AgentId::Codex => &self.codex,
            AgentId::Acp | AgentId::AcpProfile(_) => &self.acp,
        }
    }
}

impl Preferences {
    pub(crate) fn room_agent_defaults(&self, agent: AgentId) -> AgentSettings {
        if self.acp_profiles.get(agent).is_some_and(|profile| profile.chat_api.is_some() || profile.claude_api.is_some()) {
            return AgentSettings { permission: Permission::Read, ..Default::default() };
        }
        self.agent_defaults.get(agent).clone()
    }

    pub(crate) fn resolve_chat_target(&self, target: Target) -> Target {
        target.agent().and_then(|id| self.acp_profiles.get(id)?.freehand_source)
            .map_or(target, Target::from)
    }

    pub(crate) fn load(data_dir: &Path, cfg: &Config) -> anyhow::Result<Self> {
        let path = data_dir.join("preferences.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    persistent_mode_enabled: false,
                    custom_instructions: String::new(),
                    max_agent_hops: cfg.max_agent_hops,
                    max_concurrent_agents: None,
                    default_target: Target::All,
                    auto_title_rooms: false,
                    provider_start_retries: 0,
                    provider_options: ProviderOptions::default(),
                    environment: EnvironmentVars::default(),
                    resume_interrupted: false,
                    continue_after_limit: false,
                    auto_models: Default::default(),
                    computer: Default::default(),
                    retention: Retention::default(),
                    disabled_agents: Vec::new(),
                    acp_agent: AcpLaunch::default(),
                    acp_profiles: AcpProfiles::default(),
                    project_context: Default::default(),
                    project_agent_permissions: Default::default(),
                    context_compaction: crate::model::CompactionPolicy::default(),
                    memory_budget_chars: 0,
                    language: String::new(),
                    mcp_servers: Default::default(),
                    agent_defaults: AgentDefaults {
                        claude: cfg.claude.defaults(),
                        codex: cfg.codex.defaults(),
                        acp: cfg.acp.defaults(),
                    },
                });
            }
            Err(error) => return Err(error).context("не удалось прочитать настройки Mecode"),
        };
        let preferences: Self = serde_json::from_slice(&bytes)
            .context("не удалось разобрать настройки Mecode")?;
        preferences.validate().context("некорректные настройки Mecode")?;
        crate::words::set_language(&preferences.language);
        Ok(preferences)
    }

    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.language.len() <= 16 && self.language.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'), "некорректный язык окна");
        self.auto_models.validate()?;
        self.computer.validate()?;
        anyhow::ensure!(
            self.custom_instructions.len() <= 16 * 1024,
            "инструкции занимают больше 16 КиБ"
        );
        anyhow::ensure!(
            self.max_concurrent_agents != Some(0),
            "лимит одновременных агентов должен быть больше нуля"
        );
        anyhow::ensure!(
            self.provider_start_retries <= 3,
            "можно включить до трёх повторов запуска"
        );
        for days in [self.retention.archive_after_days, self.retention.delete_archived_after_days].into_iter().flatten() {
            anyhow::ensure!((1..=3650).contains(&days), "срок хранения должен быть от 1 до 3650 дней");
        }
        anyhow::ensure!(
            ![AgentId::Claude, AgentId::Codex].iter().all(|agent| self.disabled_agents.contains(agent)),
            "нельзя отключить всех агентов"
        );
        self.environment.validate()?;
        self.agent_defaults.claude.validate()?;
        self.agent_defaults.codex.validate()?;
        self.agent_defaults.acp.validate()?;
        self.acp_agent.validate()?;
        self.acp_profiles.validate()?;
        if let Some(agent @ AgentId::AcpProfile(_)) = self.default_target.agent() {
            anyhow::ensure!(self.acp_profiles.get(agent).is_some(), "профиль ACP не найден");
        }
        anyhow::ensure!(self.project_context.len() <= 128, "слишком много проектов");
        for (path, ctx) in &self.project_context {
            anyhow::ensure!(!path.trim().is_empty() && path.len() <= 1024, "недопустимый путь проекта");
            ctx.validate()?;
        }
        anyhow::ensure!(
            self.project_agent_permissions.len() <= 128,
            "слишком много проектов с правилами разрешений"
        );
        for (path, agents) in &self.project_agent_permissions {
            anyhow::ensure!(
                !path.trim().is_empty() && path.len() <= 1024 && !path.chars().any(char::is_control),
                "недопустимый путь проекта"
            );
            anyhow::ensure!(Path::new(path).is_absolute(), "путь проекта должен быть абсолютным");
            anyhow::ensure!(!agents.is_empty(), "у проекта нет правил разрешений");
            for &agent in agents.keys() {
                self.check_permission_profile(agent)?;
            }
        }
        self.mcp_servers.validate()?;
        self.context_compaction.validate()?;
        anyhow::ensure!(
            self.provider_options.handoff_chars <= 100_000,
            "бюджет ответов агентов больше 100 000 символов"
        );
        let helper = &self.provider_options.claude_subagent_model;
        anyhow::ensure!(
            helper.len() <= 80 && helper.chars().all(|c| c.is_ascii_alphanumeric() || "-._[]".contains(c)),
            "недопустимое имя модели субагентов"
        );
        anyhow::ensure!(
            self.memory_budget_chars <= 100_000,
            "бюджет заметок памяти больше 100 000 символов"
        );
        Ok(())
    }

    pub(crate) fn save(&self, data_dir: &Path) -> anyhow::Result<()> {
        self.validate()?;
        let body = serde_json::to_vec_pretty(self)?;
        let dest = data_dir.join("preferences.json");
        let temp = data_dir.join(format!("preferences.{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> std::io::Result<()> {
            {
                let mut file = std::fs::File::create_new(&temp)?;
                file.write_all(&body)?;
                file.sync_all()?;
            }
            std::fs::rename(&temp, dest)
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_file(temp);
            return Err(error).context("не удалось сохранить настройки Mecode");
        }
        crate::words::set_language(&self.language);
        Ok(())
    }

    /// Максимальный режим разрешения агента для рабочей папки.
    /// Учитывает все совпадающие папки (внешние и вложенные) и возвращает самый строгий предел.
    pub fn project_permission(&self, workspace: &Path, agent: AgentId) -> Option<Permission> {
        self.permission_rules(workspace)
            .filter_map(|agents| agents.get(&agent).copied())
            .min_by_key(|permission| permission.strictness())
    }

    pub fn project_permissions(&self, workspace: &Path) -> BTreeMap<AgentId, Permission> {
        let mut limits = BTreeMap::new();
        for rule in self.permission_rules(workspace) {
            for (&agent, &permission) in rule {
                let entry = limits.entry(agent).or_insert(permission);
                if permission.strictness() < entry.strictness() {
                    *entry = permission;
                }
            }
        }
        limits
    }

    fn permission_rules(&self, workspace: &Path) -> impl Iterator<Item = &BTreeMap<AgentId, Permission>> {
        let target = normalize_path_key(&workspace.to_string_lossy());
        let physical = std::fs::canonicalize(workspace).ok()
            .map(|path| normalize_path_key(&path.to_string_lossy()));
        self.project_agent_permissions.iter().filter_map(move |(path, agents)| {
            let base = normalize_path_key(path);
            let matches = |base: &str, target: &str| {
                target == base || target.strip_prefix(base)
                    .is_some_and(|tail| base.ends_with('/') || tail.starts_with('/'))
            };
            (matches(&base, &target) || physical.as_ref().is_some_and(|target| {
                matches(&base, target) || std::fs::canonicalize(path).ok()
                    .is_some_and(|path| matches(&normalize_path_key(&path.to_string_lossy()), target))
            })).then_some(agents)
        })
    }

    fn check_permission_profile(&self, agent: AgentId) -> anyhow::Result<()> {
        if matches!(agent, AgentId::AcpProfile(_)) {
            anyhow::ensure!(self.acp_profiles.get(agent).is_some(), "профиль ACP не найден");
        }
        Ok(())
    }

    /// Установить (Some) или сбросить (None) правило максимума разрешений агента по папке проекта.
    pub fn set_project_permission(&mut self, workspace: &Path, agent: AgentId, permission: Option<Permission>) -> anyhow::Result<()> {
        anyhow::ensure!(workspace.is_absolute(), "путь проекта должен быть абсолютным");
        self.check_permission_profile(agent)?;
        let key = normalize_path_key(&workspace.to_string_lossy());
        self.project_agent_permissions.retain(|path, agents| {
            if normalize_path_key(path) == key {
                agents.remove(&agent);
            }
            !agents.is_empty()
        });
        if let Some(permission) = permission {
            self.project_agent_permissions.entry(key).or_default().insert(agent, permission);
        }
        Ok(())
    }
}

/// Ключ папки для совпадения: прямые/обратные разделители, verbatim `\\?\`, регистр Windows.
fn normalize_path_key(path: &str) -> String {
    let path = if cfg!(windows) {
        let path = path.replace('\\', "/").to_lowercase();
        if let Some(unc) = path.strip_prefix("//?/unc/") {
            format!("//{unc}")
        } else {
            path.strip_prefix("//?/").unwrap_or(&path).to_owned()
        }
    } else {
        path.to_owned()
    };
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() || cfg!(windows) && trimmed.ends_with(':') {
        format!("{trimmed}/")
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn test_prefs() -> Preferences {
        Preferences {
            context_compaction: crate::model::CompactionPolicy::default(),
            memory_budget_chars: 0,
            language: String::new(),
            persistent_mode_enabled: false,
                    custom_instructions: String::new(),
            max_agent_hops: 1,
            max_concurrent_agents: None,
            default_target: Target::All,
            agent_defaults: AgentDefaults {
                claude: AgentSettings::default(),
                codex: AgentSettings::default(),
                acp: AgentSettings::default(),
            },
            auto_title_rooms: false,
            provider_start_retries: 0,
            provider_options: ProviderOptions::default(),
            environment: EnvironmentVars::default(),
            resume_interrupted: false,
            continue_after_limit: false,
            auto_models: Default::default(),
            computer: Default::default(),
            retention: Retention::default(),
            disabled_agents: Vec::new(),
            acp_agent: AcpLaunch::default(),
            acp_profiles: AcpProfiles::default(),
            project_context: Default::default(),
            project_agent_permissions: Default::default(),
            mcp_servers: Default::default(),
        }
    }

    fn with_rule(path: &str, agent: AgentId, permission: Permission) -> Preferences {
        let mut prefs = test_prefs();
        let mut agents: BTreeMap<AgentId, Permission> = BTreeMap::new();
        agents.insert(agent, permission);
        prefs.project_agent_permissions.insert(path.to_string(), agents);
        prefs
    }

    #[test]
    fn legacy_settings_without_field_deserialize() {
        let prefs = test_prefs();
        let json = serde_json::to_string(&prefs).unwrap();
        // В старых настройках нового ключа нет — убираем его, как `project_context`.
        let old = json.replace(",\"project_agent_permissions\":{}", "");
        let restored: Preferences = serde_json::from_str(&old).unwrap();
        assert!(restored.project_agent_permissions.is_empty());
    }

    #[test]
    fn project_permission_picks_strictest_of_nested() {
        let mut prefs = with_rule("/app", AgentId::Claude, Permission::Edits);
        prefs.project_agent_permissions
            .insert("/app/sub".to_string(), {
                let mut m: BTreeMap<AgentId, Permission> = BTreeMap::new();
                m.insert(AgentId::Claude, Permission::Read);
                m
            });
        let workspace = Path::new("/app/sub/work");
        // Внешний (Edits) и вложенный (Read) совпадают — берём самый строгий.
        assert_eq!(
            prefs.project_permission(workspace, AgentId::Claude),
            Some(Permission::Read)
        );
        // Другой агент без правила не даёт ограничения.
        assert_eq!(prefs.project_permission(workspace, AgentId::Codex), None);
    }

    #[cfg(windows)]
    #[test]
    fn set_reset_normalizes_equivalent_paths() {
        let mut prefs = test_prefs();
        prefs.set_project_permission(Path::new("C:/App"), AgentId::Claude, Some(Permission::Edits)).unwrap();
        // Эквивалентный ключ (обратные разделители) — одна запись.
        assert_eq!(prefs.project_agent_permissions.len(), 1);
        assert_eq!(
            prefs.project_permission(Path::new("C:\\App"), AgentId::Claude),
            Some(Permission::Edits)
        );
        // Сброс.
        prefs.set_project_permission(Path::new("C:/App"), AgentId::Claude, None).unwrap();
        assert!(prefs.project_agent_permissions.is_empty());
    }

    #[test]
    fn validation_rejects_relative_and_empty() {
        // Относительный путь невалиден на любой ОС.
        let mut prefs = test_prefs();
        prefs.project_agent_permissions
            .insert("app".to_string(), BTreeMap::from([(AgentId::Claude, Permission::Read)]));
        assert!(prefs.validate().unwrap_err().to_string().contains("абсолютным"));

        // Пустой набор агентов невалиден; путь — абсолютный для текущей ОС.
        let abs = if cfg!(windows) { "C:/app" } else { "/app" };
        prefs.project_agent_permissions.clear();
        prefs.project_agent_permissions
            .insert(abs.to_string(), BTreeMap::new());
        assert!(prefs.validate().unwrap_err().to_string().contains("нет правил"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_verbatim_and_case() {
        let mut prefs = test_prefs();
        prefs.set_project_permission(Path::new(r"\\?\C:\APP"), AgentId::Codex, Some(Permission::Full)).unwrap();
        assert_eq!(prefs.project_agent_permissions.len(), 1);
        // Тот же путь без verbatim-префикса и с другим регистром.
        assert_eq!(
            prefs.project_permission(Path::new("C:/app"), AgentId::Codex),
            Some(Permission::Full)
        );
    }
    #[test]
    fn long_russian_profile_name_counts_characters_not_bytes() {
        let mut prefs = test_prefs();
        let name = "Внешний агент для длинных исследовательских задач и проверки меню".to_string();
        assert!(name.chars().count() <= 100 && name.len() > 100, "имя длиннее 100 байт, но короче 100 символов");
        prefs.acp_profiles.entries.insert(
            AgentId::AcpProfile(uuid::Uuid::new_v4()),
            AcpProfile { name, alias: "longname".into(), launch: AcpLaunch { bin: "node".into(), args: vec![] }, claude_api: None, chat_api: None, freehand_source: None, pace: None, tuning: Default::default(), archived: false },
        );
        assert!(prefs.validate().is_ok(), "кириллическое имя до 100 символов допустимо");
    }
}
