//! Реестр MCP-серверов (Model Context Protocol).
//!
//! MCP-сервер — внешний процесс, который предоставляет инструменты агенту.
//! Сервер запускается агентом (ACP) при создании сессии; Mecode только хранит
//! конфигурацию и проверяет разрешения. Полный протокол MCP реализует агент;
//! Mecode передаёт список серверов через параметр `mcpServers` ACP-сессии.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Конфигурация одного MCP-сервера.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct McpServer {
    /// Название сервера (для отображения и журнала).
    pub name: String,
    /// Команда запуска (полный путь или имя в PATH).
    pub command: String,
    /// Аргументы командной строки.
    pub args: Vec<String>,
    /// Переменные среды (ключ — значение).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Отключён пользователем — инструменты не передаются агенту.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// FreeHand получает доступ только после отдельного согласия.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub freehand: bool,
    pub cli_agents: bool,
}


/// Реестр MCP-серверов.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpRegistry {
    /// Серверы по идентификатору (uuid).
    pub servers: BTreeMap<String, McpServer>,
}

impl McpRegistry {
    /// Валидация конфигурации.
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.servers.len() <= 32, "не больше 32 MCP-серверов");
        for (id, server) in &self.servers {
            anyhow::ensure!(!id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()), "недопустимый ID сервера");
            anyhow::ensure!(!server.name.trim().is_empty() && server.name.len() <= 100, "недопустимое имя MCP-сервера");
            anyhow::ensure!(!server.command.trim().is_empty() && server.command.len() <= 500, "недопустимая команда MCP-сервера");
            anyhow::ensure!(
                server.args.len() <= 64 && server.args.iter().all(|a| !a.is_empty() && a.len() <= 500),
                "недопустимые аргументы MCP-сервера"
            );
            anyhow::ensure!(server.env.len() <= 32, "не больше 32 переменных среды на сервер");
            for (key, value) in &server.env {
                anyhow::ensure!(!key.is_empty() && key.len() <= 64, "недопустимое имя переменной среды");
                anyhow::ensure!(value.len() <= 4096, "значение переменной среды слишком большое");
            }
        }
        Ok(())
    }

    /// Список включённых серверов для передачи агенту.
    pub fn enabled_servers(&self) -> Vec<&McpServer> {
        self.servers.values().filter(|s| !s.disabled).collect()
    }

    /// Список всех серверов (включённых и отключённых) для управления.
    pub fn list_all(&self) -> Vec<McpServer> {
        self.servers.values().cloned().collect()
    }

    /// Серверы вместе с идентификаторами для API и интерфейса.
    pub fn list_views(&self) -> Vec<McpServerView> {
        self.servers
            .iter()
            .map(|(id, server)| McpServerView { id: id.clone(), server: server.clone() })
            .collect()
    }

    /// Зарегистрировать или обновить сервер по ID.
    pub fn register(&mut self, id: String, server: McpServer) {
        self.servers.insert(id, server);
    }

    /// Удалить сервер по ID.
    pub fn remove(&mut self, id: &str) {
        self.servers.remove(id);
    }
}

/// Сервер вместе с идентификатором: то, что отдаёт API управления реестром.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpServerView {
    pub id: String,
    #[serde(flatten)]
    pub server: McpServer,
}

/// Формат передачи MCP-сервера в ACP-протокол (`mcpServers`).
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct McpServerConfig {
    pub name: String,
    pub freehand: bool,
    pub cli_agents: bool,
    pub command: String,
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl From<&McpServer> for McpServerConfig {
    fn from(server: &McpServer) -> Self {
        McpServerConfig {
            name: server.name.clone(),
            freehand: server.freehand,
            cli_agents: server.cli_agents,
            command: server.command.clone(),
            args: server.args.clone(),
            env: server.env.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_server_passes_validation() {
        let registry = McpRegistry {
            servers: BTreeMap::from([(
                "srv1".into(),
                McpServer {
                    name: "Filesystem".into(),
                    command: "npx".into(),
                    args: vec!["-y".into(), "@modelcontextprotocol/server-filesystem".into(), "/tmp".into()],
                    env: BTreeMap::new(),
                    disabled: false,
                    cli_agents: false, freehand: false,
                },
            )]),
        };
        assert!(registry.validate().is_ok());
    }

    #[test]
    fn empty_command_is_rejected() {
        let registry = McpRegistry {
            servers: BTreeMap::from([("bad".into(), McpServer { command: String::new(), ..Default::default() })]),
        };
        assert!(registry.validate().is_err());
    }

    #[test]
    fn disabled_servers_are_excluded() {
        let mut registry = McpRegistry::default();
        let mut enabled = McpServer { name: "Active".into(), command: "tool".into(), ..Default::default() };
        let disabled = McpServer { name: "Off".into(), command: "tool".into(), disabled: true, ..Default::default() };
        registry.servers.insert("a".into(), enabled.clone());
        enabled.name = "AlsoActive".into();
        registry.servers.insert("c".into(), enabled);
        registry.servers.insert("b".into(), disabled);
        assert_eq!(registry.enabled_servers().len(), 2);
    }

    #[test]
    fn server_converts_to_acp_config() {
        let server = McpServer {
            name: "Test".into(),
            command: "python".into(),
            args: vec!["server.py".into()],
            env: BTreeMap::from([("API_KEY".into(), "secret".into())]),
            disabled: false,
            cli_agents: false, freehand: false,
        };
        let config: McpServerConfig = (&server).into();
        assert_eq!(config.command, "python");
        assert_eq!(config.args, vec!["server.py"]);
        assert_eq!(config.env.get("API_KEY").unwrap(), "secret");
    }
}
