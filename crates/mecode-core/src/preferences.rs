//! Глобальные настройки приложения, которые можно изменить во время работы.

use std::io::Write;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::model::{AgentId, AgentSettings, EnvironmentVars, ProviderOptions, Retention, Target};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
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
    #[serde(default)]
    pub retention: Retention,
    /// Отключённые провайдеры: им не уходят сообщения и ходы.
    #[serde(default)]
    pub disabled_agents: Vec<AgentId>,
    /// Внешний ACP-агент; имеет приоритет над config.json.
    #[serde(default)]
    pub acp_agent: AcpLaunch,
    /// Контекст проектов по пути папки: инструкции, память, дополнительные папки.
    #[serde(default)]
    pub project_context: std::collections::BTreeMap<String, crate::model::ProjectContext>,
}

/// Запуск внешнего ACP-агента. Пустая программа = берётся `acp` из config.json.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AcpLaunch {
    pub bin: String,
    pub args: Vec<String>,
}

impl AcpLaunch {
    fn validate(&self) -> anyhow::Result<()> {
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
            AgentId::Acp => &self.acp,
        }
    }
}

impl Preferences {
    pub(crate) fn load(data_dir: &Path, cfg: &Config) -> anyhow::Result<Self> {
        let path = data_dir.join("preferences.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    custom_instructions: String::new(),
                    max_agent_hops: cfg.max_agent_hops,
                    max_concurrent_agents: None,
                    default_target: Target::All,
                    auto_title_rooms: false,
                    provider_start_retries: 0,
                    provider_options: ProviderOptions::default(),
                    environment: EnvironmentVars::default(),
                    resume_interrupted: false,
                    retention: Retention::default(),
                    disabled_agents: Vec::new(),
                    acp_agent: AcpLaunch::default(),
                    project_context: Default::default(),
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
        Ok(preferences)
    }

    fn validate(&self) -> anyhow::Result<()> {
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
        anyhow::ensure!(
            !self.agent_defaults.claude.fast,
            "Fast mode доступен только Codex"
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
        anyhow::ensure!(self.project_context.len() <= 128, "слишком много проектов");
        for (path, ctx) in &self.project_context {
            anyhow::ensure!(!path.trim().is_empty() && path.len() <= 1024, "недопустимый путь проекта");
            ctx.validate()?;
        }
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
        Ok(())
    }
}
