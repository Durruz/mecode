use std::collections::HashMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Агент, который участвует в чате.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum AgentId {
    Claude,
    Codex,
    /// Внешний агент по Agent Client Protocol; программа задаётся в настройках.
    Acp,
    AcpProfile(uuid::Uuid),
}

impl AgentId {
    pub const ALL: [AgentId; 3] = [AgentId::Claude, AgentId::Codex, AgentId::Acp];

    pub fn name(self) -> String {
        match self {
            AgentId::Claude => "claude".into(),
            AgentId::Codex => "codex".into(),
            AgentId::Acp => "acp".into(),
            AgentId::AcpProfile(id) => format!("acp-{id}"),
        }
    }

    pub fn display(self) -> &'static str {
        match self {
            AgentId::Claude => "Claude",
            AgentId::Codex => "Codex",
            AgentId::Acp | AgentId::AcpProfile(_) => "ACP",
        }
    }

    /// Собеседник, которого агент может позвать по умолчанию.
    pub fn other(self) -> AgentId {
        match self {
            AgentId::Claude => AgentId::Codex,
            AgentId::Codex => AgentId::Claude,
            AgentId::Acp | AgentId::AcpProfile(_) => AgentId::Claude,
        }
    }
}

impl TryFrom<String> for AgentId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            "acp" => Ok(Self::Acp),
            _ => value.strip_prefix("acp-")
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
                .map(Self::AcpProfile)
                .filter(|id| id.name() == value)
                .ok_or("неизвестный ID агента"),
        }
    }
}

impl From<AgentId> for String {
    fn from(agent: AgentId) -> Self {
        agent.name()
    }
}

/// Автор сообщения.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Author {
    User,
    Claude,
    Codex,
    Acp,
    AcpProfile(uuid::Uuid),
    System,
}

impl Author {
    pub fn name(self) -> String {
        match self {
            Author::User => "user".into(),
            Author::System => "system".into(),
            Author::Claude => AgentId::Claude.name(),
            Author::Codex => AgentId::Codex.name(),
            Author::Acp => AgentId::Acp.name(),
            Author::AcpProfile(id) => AgentId::AcpProfile(id).name(),
        }
    }
}

impl TryFrom<String> for Author {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "user" => Ok(Self::User),
            "system" => Ok(Self::System),
            _ => AgentId::try_from(value).map(Self::from),
        }
    }
}

impl From<Author> for String {
    fn from(author: Author) -> Self {
        author.name()
    }
}

impl From<AgentId> for Author {
    fn from(a: AgentId) -> Self {
        match a {
            AgentId::Claude => Author::Claude,
            AgentId::Codex => Author::Codex,
            AgentId::Acp => Author::Acp,
            AgentId::AcpProfile(id) => Author::AcpProfile(id),
        }
    }
}

/// Вид сообщения. Агентам пересылаются только `Chat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    /// Обычная реплика в чате.
    Chat,
    /// Действие агента: команда, правка файла, вызов инструмента.
    Activity,
    /// Ошибка запуска или работы агента.
    Error,
    /// Граница очистки контекста: агенты не видят всё, что было раньше.
    Clear,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    /// Порядковый номер внутри комнаты, начиная с 1.
    pub seq: u64,
    pub author: Author,
    pub kind: MessageKind,
    pub text: String,
    pub ts: DateTime<Utc>,
    /// Файлы, приложенные пользователем.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Режим плана: агенты только читают и предлагают план.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plan: bool,
}

/// Приложенный файл. Хранится в папке данных чата.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub is_image: bool,
}

/// Сохранённый промпт.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedPrompt {
    pub id: String,
    pub title: String,
    pub text: String,
}

/// Кому по умолчанию уходит сообщение пользователя без @упоминаний.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(try_from = "String", into = "String")]
pub enum Target {
    #[default]
    All,
    Claude,
    Codex,
    Acp,
    AcpProfile(uuid::Uuid),
}

impl Target {
    pub fn agent(self) -> Option<AgentId> {
        match self {
            Self::All => None,
            Self::Claude => Some(AgentId::Claude),
            Self::Codex => Some(AgentId::Codex),
            Self::Acp => Some(AgentId::Acp),
            Self::AcpProfile(id) => Some(AgentId::AcpProfile(id)),
        }
    }
}

impl From<AgentId> for Target {
    fn from(agent: AgentId) -> Self {
        match agent {
            AgentId::Claude => Self::Claude,
            AgentId::Codex => Self::Codex,
            AgentId::Acp => Self::Acp,
            AgentId::AcpProfile(id) => Self::AcpProfile(id),
        }
    }
}

impl TryFrom<String> for Target {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value == "all" {
            return Ok(Self::All);
        }
        AgentId::try_from(value).map(Self::from)
    }
}

impl From<Target> for String {
    fn from(target: Target) -> Self {
        target.agent().map(AgentId::name).unwrap_or_else(|| "all".into())
    }
}

/// Что агенту разрешено делать.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Только чтение.
    Read,
    /// Правит внутри папки проекта, остальное запрещено.
    #[default]
    Edits,
    /// Та же песочница, запросы за её пределы проверяются автоматически.
    Auto,
    /// Без песочницы и подтверждений.
    Full,
}

impl Permission {
    /// Строгость режима: Read < Edits < Auto < Full. Меньше = строже (жёстче).
    /// Используется, чтобы выбрать самый строгий максимум из совпадающих папок.
    pub fn strictness(self) -> u8 {
        match self {
            Permission::Read => 0,
            Permission::Edits => 1,
            Permission::Auto => 2,
            Permission::Full => 3,
        }
    }
}

/// Настройки агента в конкретном чате.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AgentSettings {
    /// "" = модель по умолчанию.
    pub model: String,
    /// "" = уровень рассуждения по умолчанию.
    pub effort: String,
    pub permission: Permission,
    /// Быстрый режим (сейчас только Codex: service_tier="priority", расходует лимит быстрее).
    pub fast: bool,
}

impl AgentSettings {
    /// Значения попадают в аргументы CLI, поэтому пропускаем только безопасные символы.
    pub fn validate(&self) -> anyhow::Result<()> {
        let ok = |s: &str, extra: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
        anyhow::ensure!(self.model.len() <= 100 && ok(&self.model, "._:-[]/"), "недопустимое имя модели");
        anyhow::ensure!(self.effort.len() <= 20 && ok(&self.effort, "_-"), "недопустимый уровень рассуждения");
        Ok(())
    }
}

/// Заполненность контекста агента в чате.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ContextUsage {
    pub used: u64,
    pub window: Option<u64>,
}

/// Дополнительные параметры запуска CLI-провайдеров (страницы Claude Code и Codex в настройках).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderOptions {
    /// Отключить автопамять Claude Code.
    pub claude_disable_memory: bool,
    /// Скрыть у Claude Code собственные субагенты.
    pub claude_disable_subagents: bool,
    /// Скрыть у Claude Code инструмент Workflow.
    pub claude_disable_workflow: bool,
    /// Отключить окно контекста в 1M токенов.
    pub claude_disable_1m: bool,
    /// Запускать Claude Code с браузерными инструментами Claude in Chrome.
    pub claude_chrome: bool,
    /// Выполнять Bash в песочнице Claude Code в режимах «Разрешать правки» и «Авто» (macOS, Linux, WSL2).
    pub claude_sandbox: bool,
    /// Включить память Codex (`features.memories`).
    pub codex_memories: bool,
    /// Запретить Codex собственные субагенты.
    pub codex_disable_subagents: bool,
    /// Не включать быстрый тариф Codex, даже если он сохранён в чате.
    pub codex_disable_fast: bool,
}

/// Заметка памяти проекта.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryNote {
    pub id: String,
    pub text: String,
}

/// Контекст проекта: инструкции, память и дополнительные папки. Попадает в каждый ход агента.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectContext {
    pub instructions: String,
    pub folders: Vec<String>,
    pub memory: Vec<MemoryNote>,
}

fn path_key(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("//?/").trim_end_matches('/').to_lowercase()
}

impl ProjectContext {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.instructions.len() <= 8 * 1024, "инструкции проекта больше 8 КиБ");
        anyhow::ensure!(self.folders.len() <= 16, "не больше 16 дополнительных папок");
        for folder in &self.folders {
            anyhow::ensure!(
                !folder.trim().is_empty() && folder.len() <= 500 && !folder.chars().any(char::is_control),
                "недопустимая дополнительная папка"
            );
        }
        anyhow::ensure!(self.memory.len() <= 100, "не больше 100 заметок памяти на проект");
        for note in &self.memory {
            anyhow::ensure!(
                !note.id.is_empty() && note.id.len() <= 64 && !note.text.trim().is_empty() && note.text.len() <= 2000,
                "недопустимая заметка памяти"
            );
        }
        Ok(())
    }

    /// Контексты проектов, чья папка содержит рабочую папку: внешние раньше вложенных.
    pub fn merged_for(
        contexts: &std::collections::BTreeMap<String, ProjectContext>,
        workspace: &std::path::Path,
    ) -> ProjectContext {
        let target = path_key(&workspace.to_string_lossy());
        let mut matching: Vec<(&String, &ProjectContext)> = contexts
            .iter()
            .filter(|(path, _)| {
                let base = path_key(path);
                !base.is_empty() && (target == base || target.starts_with(&format!("{base}/")))
            })
            .collect();
        matching.sort_by_key(|(path, _)| path.len());
        let mut merged = ProjectContext::default();
        for (_, ctx) in matching {
            if !ctx.instructions.trim().is_empty() {
                if !merged.instructions.is_empty() {
                    merged.instructions.push_str("\n\n");
                }
                merged.instructions.push_str(ctx.instructions.trim());
            }
            for folder in &ctx.folders {
                if !merged.folders.contains(folder) {
                    merged.folders.push(folder.clone());
                }
            }
            merged.memory.extend(ctx.memory.iter().cloned());
        }
        merged
    }

    /// Текст для системного промпта агента.
    pub fn prompt(&self) -> String {
        let mut out = String::new();
        if !self.instructions.trim().is_empty() {
            out.push_str("\nProject instructions (set by the user for this project):\n");
            out.push_str(self.instructions.trim());
            out.push('\n');
        }
        if !self.memory.is_empty() {
            out.push_str("\nProject memory (notes the user saved for this project):\n");
            for note in &self.memory {
                out.push_str("- ");
                out.push_str(&note.text.trim().replace('\n', " "));
                out.push('\n');
            }
        }
        if !self.folders.is_empty() {
            out.push_str("\nAdditional folders that belong to this project (you may read them):\n");
            for folder in &self.folders {
                out.push_str("- ");
                out.push_str(folder);
                out.push('\n');
            }
        }
        out
    }
}

/// Переменные среды для процессов агентов: общие и для отдельных проектов (по пути рабочей папки).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvironmentVars {
    pub global: std::collections::BTreeMap<String, String>,
    pub projects: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl EnvironmentVars {
    pub fn validate(&self) -> anyhow::Result<()> {
        let check = |vars: &std::collections::BTreeMap<String, String>| -> anyhow::Result<()> {
            anyhow::ensure!(vars.len() <= 100, "слишком много переменных");
            for (name, value) in vars {
                let mut chars = name.chars();
                let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
                anyhow::ensure!(
                    first_ok && name.len() <= 64 && chars.all(|c| c.is_ascii_alphanumeric() || c == '_'),
                    "недопустимое имя переменной «{name}»"
                );
                anyhow::ensure!(value.len() <= 4096 && !value.contains('\0'), "значение «{name}» недопустимо");
            }
            Ok(())
        };
        check(&self.global)?;
        anyhow::ensure!(self.projects.len() <= 100, "слишком много проектов");
        for (path, vars) in &self.projects {
            anyhow::ensure!(!path.trim().is_empty() && path.len() <= 1024, "недопустимый путь проекта");
            check(vars)?;
        }
        Ok(())
    }

    /// Общие переменные, затем переменные проектов, чья папка содержит рабочую папку (вложенные перекрывают).
    pub fn for_workspace(&self, workspace: &std::path::Path) -> Vec<(String, String)> {
        let norm = |p: &str| p.replace('\\', "/").trim_start_matches("//?/").trim_end_matches('/').to_lowercase();
        let target = norm(&workspace.to_string_lossy());
        let mut merged = self.global.clone();
        let mut matching: Vec<(&String, &std::collections::BTreeMap<String, String>)> = self
            .projects
            .iter()
            .filter(|(path, _)| {
                let base = norm(path);
                target == base || target.starts_with(&format!("{base}/"))
            })
            .collect();
        matching.sort_by_key(|(path, _)| path.len());
        for (_, vars) in matching {
            merged.extend(vars.clone());
        }
        merged.into_iter().collect()
    }
}

/// Автоматическая очистка чатов. `None` отключает правило.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retention {
    /// Архивировать чаты без активности столько дней.
    pub archive_after_days: Option<u32>,
    /// Безвозвратно удалять архивные чаты через столько дней после архивации.
    pub delete_archived_after_days: Option<u32>,
}

/// Окно лимита подписки (5 часов, 7 дней).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LimitWindow {
    /// "5h" | "7d"
    pub id: String,
    pub used_percent: f64,
    /// Unix-время сброса, секунды.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub plan: Option<String>,
    /// Почта аккаунта (для подписи в панели лимитов).
    #[serde(default)]
    pub account: Option<String>,
    pub windows: Vec<LimitWindow>,
    pub updated_at: DateTime<Utc>,
}

/// Комната (чат) с рабочей папкой проекта.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Имя выбрано автоматически при создании чата без введённого названия.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_title: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_from_first_message: bool,
    /// Отдельный чат последовательного запуска, где ходы назначает сценарий.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub workflow: bool,
    /// Чат убран из основного списка, но история сохранена.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// Когда чат отправлен в архив (для автоудаления).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<DateTime<Utc>>,
    /// Агенты, ход которых идёт сейчас. Остаётся непустым, если приложение закрыли посреди хода.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub in_flight: Vec<AgentId>,
    pub workspace: PathBuf,
    pub created: DateTime<Utc>,
    #[serde(default)]
    pub default_target: Target,
    /// ID сессий CLI, чтобы продолжать разговор, а не начинать заново.
    #[serde(default)]
    pub sessions: HashMap<AgentId, String>,
    /// Последнее сообщение, которое агент уже видел.
    #[serde(default)]
    pub cursors: HashMap<AgentId, u64>,
    /// Модель, рассуждение и разрешения каждого агента.
    #[serde(default)]
    pub agents: HashMap<AgentId, AgentSettings>,
    /// Сколько контекста занято у каждого агента (по последнему ходу).
    #[serde(default)]
    pub context: HashMap<AgentId, ContextUsage>,
}

/// События для интерфейса (уходят по WebSocket).
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    AcpProfilesChanged,
    Message { room_id: String, message: Message },
    AgentStatus { room_id: String, agent: AgentId, busy: bool },
    AgentQueued { room_id: String, agent: AgentId, queued: bool },
    RoomUpdated { room: Room },
    RoomDeleted { room_id: String },
    /// Текст, который агент печатает прямо сейчас (накопленный целиком). Не сохраняется.
    Delta { room_id: String, agent: AgentId, text: String },
    Limits { agent: AgentId, limits: Limits },
}
