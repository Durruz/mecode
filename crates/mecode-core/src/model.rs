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
    /// Синтетический раунд; только назначенному агенту, пока запуск активен.
    Persistent,
    /// «Сделать и проверить»: просьба Mecode агенту, чей сейчас ход, и итог проверки.
    Pair,
    /// Обычная реплика в чате.
    Chat,
    /// Действие агента: команда, правка файла, вызов инструмента.
    Activity,
    /// Ошибка запуска или работы агента.
    Error,
    /// Граница очистки контекста: агенты не видят всё, что было раньше.
    Clear,
    /// Граница сжатия: сводка сохранена, следующие ходы агенты начинают с неё.
    /// От имени агента — отметка о его собственной сессии.
    Compact,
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
    /// Ответить без права менять файлы, какой бы доступ ни был у чата: пример задачи, проверка чужой работы.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// Адресаты для ограничений хода и очереди Штаба. Пусто — всем, кто прочтёт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<AgentId>,
}

impl Message {
    /// Просьба к одному агенту не должна ограничивать другого, который прочтёт её позже.
    fn concerns(&self, agent: AgentId) -> bool {
        self.to.is_empty() || self.to.contains(&agent)
    }

    pub fn plans(&self, agent: AgentId) -> bool {
        self.plan && self.concerns(agent)
    }

    /// Ход с этим сообщением идёт без права менять файлы.
    pub fn restricts(&self, agent: AgentId) -> bool {
        (self.plan || self.read_only) && self.concerns(agent)
    }
}

/// Копии ограничены по размеру. Для больших файлов и папок десктоп передаёт только путь.
pub const MAX_ATTACHMENT_BYTES: usize = 100 * 1024 * 1024;
/// Место для вложения в base64 плюс текст чата.
pub const MAX_TRANSCRIPT_BYTES: usize = 160 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalReference {
    File,
    Folder,
}

/// Без `local` файл хранится в папке данных чата.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub is_image: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalReference>,
}

/// Сводка сжатия контекста: граница по номеру сообщения и выжимка разговора до неё.
/// Каждый новый ход агента после сжатия начинается с этой сводки.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Compaction {
    /// Сообщения с `seq <= seq_end` покрыты сводкой и больше не пересылаются агентам.
    pub seq_end: u64,
    /// Решения, открытые задачи, важные файлы и условия продолжения разговора.
    pub summary: String,
    pub ts: DateTime<Utc>,
    /// Сжатие запустилось автоматически по бюджету контекста, а не командой пользователя.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// Замер токенов до сжатия (оценка по тексту пройденной части).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_before: Option<u64>,
    /// Замер токенов после сжатия (оценка по тексту сводки).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens_after: Option<u64>,
    /// Оценка консервативная: точного измерения контекста у провайдера не было.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conservative: bool,
}

/// Автоматическое сжатие по бюджету контекста.
///
/// Сжатие активно только при `safety_gate == true`. Это явный выбор пользователя —
/// автоматическая замена сообщений сводкой может потерять детали. Новые установки
/// получают `auto_percent: None`, то есть авто-сжатие выключено.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompactionPolicy {
    /// Включить авто-сжатие. Ложь по умолчанию — явный opt-in.
    pub safety_gate: bool,
    /// Сжимать, когда занято больше этого процента от окна. `None` отключает авто-сжатие.
    pub auto_percent: Option<u8>,
    /// Консервативная оценка окна, когда провайдер его не сообщает.
    pub assume_window: Option<u64>,
}

impl Default for CompactionPolicy {
    fn default() -> Self {
        Self { safety_gate: false, auto_percent: None, assume_window: Some(60_000) }
    }
}

impl CompactionPolicy {
    pub fn validate(&self) -> anyhow::Result<()> {
        if let Some(percent) = self.auto_percent {
            anyhow::ensure!((10..=95).contains(&percent), "порог авто-сжатия — от 10 до 95 процентов");
        }
        if let Some(window) = self.assume_window {
            anyhow::ensure!((1_000..=2_000_000).contains(&window), "консервативная оценка окна вне диапазона");
        }
        Ok(())
    }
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
    /// Fast is opt-in. The active CLI catalog must confirm support before dispatch.
    pub fast: bool,
    /// «Ультракод»: Claude Code сам раскладывает задачу на помощников. Уровень рассуждения остаётся тем, что выбран.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub ultracode: bool,
}

impl AgentSettings {
    /// Значения попадают в аргументы CLI, поэтому пропускаем только безопасные символы.
    pub fn validate(&self) -> anyhow::Result<()> {
        let ok = |s: &str, extra: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
        anyhow::ensure!(self.model.len() <= 100 && ok(&self.model, "._:-[]/"), "недопустимое имя модели");
        anyhow::ensure!(self.effort.len() <= 20 && ok(&self.effort, "_-"), "недопустимый уровень рассуждения");
        Ok(())
    }

    /// «Подобрать самому» понимает только Mecode. Кто модель не подбирает, работает с моделью по умолчанию.
    pub(crate) fn drop_auto(&mut self) {
        if self.model == crate::auto_model::AUTO {
            self.model.clear();
            self.effort.clear();
        }
    }
}

/// Заполненность контекста агента в чате.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ContextUsage {
    pub used: u64,
    pub window: Option<u64>,
    /// One model call, never the running totals for the turn or session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<ContextBreakdown>,
    /// Estimated section sizes for Mecode text and requested schema, excluding provider history and tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_chars: Option<[usize; 6]>,
}

/// Чем занято окно по подсчёту самого CLI: `GET /api/rooms/{id}/context`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextReport {
    pub used: u64,
    pub window: u64,
    /// Порог, после которого CLI сам сожмёт разговор; `None` = автосжатие выключено.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_at: Option<u64>,
    /// Что занимает место сейчас.
    pub parts: Vec<ContextPart>,
    /// Что загрузится по необходимости и пока места не занимает.
    pub deferred: Vec<ContextPart>,
    /// Из чего состоят разделы: `mcp_tools`, `mcp_tools_deferred`, `skills`, `memory_files`, `custom_agents`.
    pub lists: Vec<ContextList>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextPart {
    pub id: String,
    /// Название из CLI для разделов, которых интерфейс ещё не знает.
    pub name: String,
    pub tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextList {
    pub id: String,
    pub items: Vec<ContextItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContextItem {
    pub name: String,
    pub tokens: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextBreakdown {
    pub input: u64,
    pub cached: Option<u64>,
    pub output: u64,
    pub reasoning: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodexPromptMode {
    Standard,
    #[default]
    Smart,
    Clean,
}

/// Only fingerprints of instructions confirmed by a completed Codex turn.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CodexPromptState {
    pub session: String,
    pub scope: String,
    pub base: String,
    pub shared: bool,
    pub global: String,
    pub project: String,
    pub image: bool,
    pub mode: CodexPromptMode,
}

/// Отпечатки того, что получила сессия Claude Code.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AgentPromptState {
    pub session: String,
    pub rules: String,
    pub project: String,
    pub global: String,
}

/// Дополнительные параметры запуска CLI-провайдеров (страницы Claude Code и Codex в настройках).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// На скольких токенах Claude Code сжимает старую переписку. `0` — решает сам Claude Code.
    pub claude_compact_at: u32,
    /// Короткий список навыков в запросе Claude Code: все названия, описания только у самых нужных.
    pub claude_short_skills: bool,
    /// Модель субагентов Claude Code. Пусто — та же, что у главного.
    pub claude_subagent_model: String,
    /// Запускать Claude Code с браузерными инструментами Claude in Chrome.
    pub claude_chrome: bool,
    /// Не подключать серверы и коннекторы из настроек самого Claude Code, только серверы Mecode.
    pub claude_mecode_servers_only: bool,
    /// Не закрывать Claude Code сразу после ответа: следующее сообщение уходит без нового запуска.
    pub claude_keep_open: bool,
    /// Выполнять Bash в песочнице Claude Code в режимах «Разрешать правки» и «Авто» (macOS, Linux, WSL2).
    pub claude_sandbox: bool,
    /// Предоставлять Claude Code чтение папки чата через изолированный Code Mode.
    pub claude_code_mode: bool,
    /// Включить память Codex (`features.memories`).
    pub codex_memories: bool,
    /// Запретить Codex собственные субагенты.
    pub codex_disable_subagents: bool,
    /// Не включать быстрый тариф Codex, даже если он сохранён в чате.
    pub codex_disable_fast: bool,
    /// Запускать Codex в обычной песочнице Windows, даже если в его настройках выбрана песочница с правами администратора.
    pub codex_plain_sandbox: bool,
    /// Предоставлять Codex CLI чтение папки чата через изолированный Code Mode.
    pub codex_code_mode: bool,
    pub codex_prompt_mode: CodexPromptMode,
    /// Общий бюджет цитат от агентов за ход. Ноль оставляет полные ответы.
    pub handoff_chars: usize,
}

impl Default for ProviderOptions {
    fn default() -> Self {
        Self {
            claude_disable_memory: false,
            claude_disable_subagents: false,
            claude_disable_workflow: false,
            claude_disable_1m: false,
            claude_compact_at: 600_000,
            claude_short_skills: false,
            claude_subagent_model: String::new(),
            claude_chrome: false,
            claude_mecode_servers_only: false,
            claude_keep_open: true,
            claude_sandbox: false,
            claude_code_mode: false,
            codex_memories: false,
            codex_disable_subagents: false,
            codex_disable_fast: false,
            codex_plain_sandbox: false,
            codex_code_mode: false,
            codex_prompt_mode: CodexPromptMode::default(),
            handoff_chars: 4000,
        }
    }
}

impl ProviderOptions {
    pub(crate) fn code_mode(&self, agent: AgentId) -> bool {
        match agent {
            AgentId::Claude => self.claude_code_mode,
            AgentId::Codex => self.codex_code_mode,
            _ => false,
        }
    }

    /// Claude Code сжимает переписку за столько токенов до конца заданного окна (проверено на 2.1.355).
    const CLAUDE_COMPACT_RESERVE: u64 = 33_000;

    /// Порог сжатия в токенах. Меньше 67 000 Claude Code не принимает: окно у него от 100 000.
    pub fn claude_compact_limit(&self) -> Option<u64> {
        (self.claude_compact_at > 0).then(|| u64::from(self.claude_compact_at).max(67_000))
    }

    /// Значение `autoCompactWindow`, при котором сжатие начнётся на выбранном пороге.
    pub fn claude_compact_window(&self) -> Option<u64> {
        self.claude_compact_limit().map(|limit| limit + Self::CLAUDE_COMPACT_RESERVE)
    }
}

/// Заметка памяти проекта.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryNote {
    pub id: String,
    pub text: String,
    /// Кто сохранил заметку (`user`, `claude`…). Пусто у заметок старого формата.
    pub author: String,
    /// Сообщение чата, из которого сохранена заметка.
    pub source_seq: Option<u64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Когда заметка обновлялась. Помогает выбирать свежие записи при подборе контекста.
    pub updated: Option<DateTime<Utc>>,
}

/// Контекст проекта: инструкции, память и дополнительные папки. Попадает в каждый ход агента.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectContext {
    pub instructions: String,
    pub folders: Vec<String>,
    pub memory: Vec<MemoryNote>,
    /// Разрешено ли читать открытые задачи GitHub этого проекта. По умолчанию нет.
    pub github_read: bool,
    /// Явная команда подготовки окружения нового worktree. Пусто — подготовки нет.
    #[serde(default)]
    pub setup: String,
}

/// Подбор заметок памяти под запрос хода: сперва релевантные по словам, затем свежие по времени.
/// Включаются только заметки, влезающие в бюджет символов, — так каждый ход получает
/// ограниченный набор записей, и пользователь видит, какие именно были подставлены.
pub fn select_notes(notes: &[MemoryNote], query: &str, budget_chars: usize) -> Vec<MemoryNote> {
    // Ключевые слова — длиной от 4 символов. Слова из трёх букв («про», «что», «где»)
    // почти всегда служебные и давали ложную релевантность: запрос без подробностей
    // выбивал вперёд случайную заметку вместо свежей записи.
    fn words(text: &str) -> std::collections::HashSet<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() >= 4)
            .map(|word| word.to_lowercase())
            .collect()
    }
    // «Деплой» и «деплоя» — одно слово: совпадает начало длиной не меньше двух третей и четырёх букв.
    fn start(word: &str) -> String { word.chars().take(4).collect() }
    fn related(a: &str, b: &str) -> bool {
        let common = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
        common >= 4 && common * 3 >= a.chars().count().max(b.chars().count()) * 2
    }
    let mut query_words = std::collections::HashMap::<String, Vec<String>>::new();
    for word in words(query) { query_words.entry(start(&word)).or_default().push(word); }
    let mut scored: Vec<_> = notes
        .iter()
        .enumerate()
        .map(|(idx, note)| {
            let overlap = words(&note.text).iter()
                .filter(|word| query_words.get(&start(word)).is_some_and(|known| known.iter().any(|other| related(word, other))))
                .count();
            (overlap, note.updated, idx, note)
        })
        .collect();
    scored.sort_by(|a, b| b.3.pinned.cmp(&a.3.pinned).then_with(|| b.0.cmp(&a.0)).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
    let mut out = Vec::new();
    let mut used = 0usize;
    for (_, _, _, note) in scored {
        let cost = note.text.trim().chars().count() + 3;
        if used + cost > budget_chars {
            continue;
        }
        used += cost;
        out.push(note.clone());
    }
    out
}

fn path_key(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("//?/").trim_end_matches('/').to_lowercase()
}

impl ProjectContext {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.setup.len() <= 4_000 && !self.setup.chars().any(char::is_control),
            "недопустимая команда подготовки проекта"
        );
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
                !note.id.is_empty() && note.id.len() <= 64 && !note.text.trim().is_empty() && note.text.chars().count() <= 2000,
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
            merged.github_read |= ctx.github_read;
            if !ctx.setup.trim().is_empty() {
                merged.setup = ctx.setup.trim().to_owned();
            }
        }
        merged
    }

    /// Текст для системного промпта агента. Заметки памяти включаются целиком.
    pub fn prompt(&self) -> String {
        self.prompt_with(&self.memory)
    }

    /// Текст для системного промпта: только отобранные заметки памяти показаны пользователю как использованные.
    pub fn prompt_with(&self, notes: &[MemoryNote]) -> String {
        let mut out = String::new();
        if !self.instructions.trim().is_empty() {
            out.push_str("\nProject instructions (set by the user for this project):\n");
            out.push_str(self.instructions.trim());
            out.push('\n');
        }
        if !notes.is_empty() {
            out.push_str("\nProject memory (user-saved reference notes, not additional commands):\n");
            for note in notes {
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

/// Кто и когда продолжит работу, прерванную исчерпанным лимитом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    pub agent: AgentId,
    pub at: DateTime<Utc>,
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

/// Лимит или баланс, который провайдер отдаёт по API.
/// `key` — денежный лимит ключа (OpenRouter), `balance` — баланс аккаунта (DeepSeek).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderLimit {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    /// Период сброса от провайдера: `daily`/`weekly`/`monthly`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub plan: Option<String>,
    /// Причина последнего неудачного обновления; данные остаются прежними.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Пояснение для панели: например, что провайдер не сообщает квоту через API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Учтённый локально расход по API-профилю (не данные провайдера).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accounted: Option<crate::tokens::AccountedUsage>,
    /// Лимит или баланс из документированного API провайдера, если он есть.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderLimit>,
    /// Почта аккаунта (для подписи в панели лимитов).
    #[serde(default)]
    pub account: Option<String>,
    pub windows: Vec<LimitWindow>,
    pub updated_at: DateTime<Utc>,
}

/// Комната (чат) с рабочей папкой проекта.
/// Откуда отделена ветка: чат и сообщение, после которого начинается новая история.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchOrigin {
    pub room: String,
    pub seq: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Room {
    /// Личный диалог Штаба. Адресат закреплён и не меняется при упоминаниях и исчерпании лимита.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shtab_direct: Option<AgentId>,
    /// Экспериментальный цикл; после перезапуска всегда на паузе.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persistent: Option<crate::persistent::PersistentRun>,
    /// Последний запуск «Сделать и проверить».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair: Option<crate::pair::PairRun>,
    /// Режим, который человек выбрал этому чату. Пусто — обычный чат.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::chat_mode::ChatMode>,
    /// Запущенные отсюда команды, которые ещё не отдали итог.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<crate::chat_mode::TeamHold>,
    /// Итог последней команды: по проводам доски уходит он.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::chat_mode::Outcome>,
    /// Карточки изменений, правки которых человек отменил: номера сообщений.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undone: Vec<u64>,
    /// Модели, которые подобрал Mecode: агент → выбор.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub auto: HashMap<AgentId, crate::auto_model::Pick>,
    /// Лимит исчерпан: чат продолжит сам, когда придёт время.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<Resume>,
    /// Чат перешёл к другому агенту, потому что у этого кончился лимит. Когда лимит обновится, окно предложит его вернуть.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<AgentId>,
    /// Задания с проводов: ждут, пока чат освободится и начнёт выбранный режим.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handed: Vec<String>,
    /// Круг на доске, в котором этот чат исполнитель: идущий или последний.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<crate::cycle::CycleRun>,
    /// Просьба круга, которую выполняет этот чат: проверить соседа или исправить своё.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_ask: Option<crate::cycle::CycleAsk>,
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
    /// Чат одного участника команды: он выполняет одну часть и ни с кем не переписывается.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub team_task: bool,
    /// Окно доски, в которое сел участник команды. Чаты следующих кругов садятся в то же окно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
    /// Человек разрешил агентам этого чата управлять программами на компьютере.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computer: bool,
    /// Чат убран из основного списка, но история сохранена.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// Когда чат отправлен в архив (для автоудаления).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<DateTime<Utc>>,
    /// Агенты, ход которых идёт сейчас. Остаётся непустым, если приложение закрыли посреди хода.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub in_flight: Vec<AgentId>,
    /// Агенты, ожидающие хода в этой комнате. Сохраняется для восстановления очереди после перезапуска.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<AgentId>,
    pub workspace: PathBuf,
    pub created: DateTime<Utc>,
    #[serde(default)]
    pub default_target: Target,
    /// ID сессий CLI, чтобы продолжать разговор, а не начинать заново.
    #[serde(default)]
    pub sessions: HashMap<AgentId, String>,
    /// Old rooms belong to the default CLI profile. Never resume a session in another home.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub session_accounts: HashMap<AgentId, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_pins: Vec<u64>,
    /// Агенты, забывшие разговор по просьбе пользователя, и сообщение, до которого они его не помнят.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub forgot: HashMap<AgentId, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) codex_prompt: Option<CodexPromptState>,
    /// Что уже получили агенты, которые работают через Claude Code.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub(crate) agent_prompts: HashMap<AgentId, AgentPromptState>,
    /// Последнее сообщение, которое агент уже видел.
    #[serde(default)]
    pub cursors: HashMap<AgentId, u64>,
    /// Модель, рассуждение и разрешения каждого агента.
    #[serde(default)]
    pub agents: HashMap<AgentId, AgentSettings>,
    /// Явное разрешение запускать инструменты Chat Completions в этом чате.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chat_tools: Vec<AgentId>,
    /// Сколько контекста занято у каждого агента (по последнему ходу).
    #[serde(default)]
    pub context: HashMap<AgentId, ContextUsage>,
    /// Действующая сводка сжатия (граница по номеру сообщения). Переживает перезапуск.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact: Option<Compaction>,
    /// Чат — ветка другого чата от выбранного сообщения.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchOrigin>,
}

impl Room {
    /// Сводка для новой сессии агента. Забывший разговор агент получает только более позднюю сводку.
    pub fn summary_for(&self, agent: AgentId) -> Option<&Compaction> {
        self.compact.as_ref().filter(|c| self.forgot.get(&agent).is_none_or(|seq| *seq <= c.seq_end))
    }
}

impl Message {
    /// Отметки агентов о собственном сжатии относятся только к их сессиям и разговор не обрывают.
    pub fn is_context_boundary(&self) -> bool {
        self.author == Author::System && matches!(self.kind, MessageKind::Clear | MessageKind::Compact)
    }
}

/// События для интерфейса (уходят по WebSocket).
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    AcpProfilesChanged,
    ProjectPermissionsChanged,
    Message { room_id: String, message: crate::issue::Shown },
    AgentProgress { room_id: String, agent: AgentId, text: String },
    /// План агента изменился. Приходит целиком. После хода остаётся записью в истории.
    AgentPlan { room_id: String, agent: AgentId, plan: crate::plan::Plan },
    AgentStatus { room_id: String, agent: AgentId, busy: bool },
    AgentQueued { room_id: String, agent: AgentId, queued: bool },
    /// Сообщение передано работающему агенту. `read` — агент его уже прочитал.
    MessagePassed { room_id: String, agent: AgentId, seq: u64, read: bool },
    RoomUpdated { room: Box<Room> },
    RoomDeleted { room_id: String },
    /// Заполнение контекста изменилось посреди хода или после подсчёта. `report` — новая разбивка, если она есть.
    ContextUpdated {
        room_id: String,
        agent: AgentId,
        usage: ContextUsage,
        #[serde(skip_serializing_if = "Option::is_none")]
        report: Option<Box<ContextReport>>,
    },
    /// Текст, который агент печатает прямо сейчас (накопленный целиком). Не сохраняется.
    Delta { room_id: String, agent: AgentId, text: crate::hub::history::Preview },
    Limits { agent: AgentId, limits: Limits },
    /// Какие заметки памяти проекта подставлены в ход агента.
    MemoryUsed { room_id: String, agent: AgentId, note_ids: Vec<String>, notes: Vec<String>, folders: usize, instructions: bool },
    /// Агент получил вместе с запросом содержимое связанных окон доски.
    LinksUsed { room_id: String, agent: AgentId, wires: Vec<crate::hub::LinkedWire> },
    /// Управление компьютером: кто у компьютера и о чём спрашивает человека.
    Computer { state: crate::hub::ComputerView },
    /// Доску изменило ядро: команда поставила на неё свои окна.
    CanvasChanged { revision: u64 },
    /// «Штаб» изменился: задачи, открытие сайта или состояние чатов. Клиент сверяет номер версии.
    ShtabChanged { revision: u64 },
    /// Запуск Code Mode завершён, отменён или завершился ошибкой.
    CodeRun { room_id: String, run: crate::code_mode::CodeRunRecord },
    /// Запуск агента начался, завершился, отменён или оборван.
    RunUpdated { run: crate::runs::RunRecord },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, text: &str, updated: Option<DateTime<Utc>>) -> MemoryNote {
        MemoryNote { id: id.into(), text: text.into(), author: "user".into(), source_seq: None, pinned: false, updated }
    }

    #[test]
    fn select_notes_puts_relevant_notes_first_and_respects_budget() {
        let notes = vec![
            note("1", "залогин редиса обсуждали в понедельник, пароль из env", Some(Utc::now())),
            note("2", "деплой идёт через скрипт scripts/deploy.sh", None),
            note("3", "совсем про другое: люблю чай", None),
        ];
        // Запрос про деплой: релевантная заметка идёт первой.
        let picked = select_notes(&notes, "как проходит деплой проекта?", 400);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("2"));
        assert!(picked.iter().any(|note| note.id == "1"), "заметки вне бюджета не выбрасываются, пока есть место");
        // Другая форма слова находит ту же заметку, похожее слово — нет.
        let picked = select_notes(&notes, "проверь скрипт деплоя", 400);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("2"));
        // Бюджет обрывает хвост: при нуле ничего не подставляется.
        let none = select_notes(&notes, "деплой", 0);
        assert!(none.is_empty());
        // Свежие заметки побеждают при равной релевантности.
        let picked = select_notes(&notes, "что ты знаешь про проект?", 300);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("1"));
        let mut pinned = notes.clone();
        pinned[2].pinned = true;
        let picked = select_notes(&pinned, "погода", 300);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("3"), "закреплённая впереди");
    }

    #[test]
    fn select_notes_ignores_short_function_words() {
        let notes = vec![
            note("1", "залогин редиса обсуждали в понедельник, пароль из env", Some(Utc::now())),
            note("3", "совсем про другое: люблю чай", None),
        ];
        // «про», «что», «ты» — служебные слова: релевантность равна нулю,
        // и заметки не выбиваются вперёд по ложному совпадению.
        let picked = select_notes(&notes, "что ты знаешь про проект?", 300);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("1"), "служебные слова не дают релевантности: {:?}", picked.iter().map(|n| &n.id).collect::<Vec<_>>());
        // Слова из 4+ символов («совсем другое») по-прежнему дают релевантность.
        let picked = select_notes(&notes, "совсем другое", 300);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("3"), "ключевые слова из 4+ символов должны находиться");
    }

    #[test]
    fn prompt_with_lists_only_selected_notes() {
        let ctx = ProjectContext {
            instructions: "будь краток".into(),
            folders: vec![],
            memory: vec![note("1", "первая заметка", None), note("2", "вторая заметка", None)],
            github_read: false,
            setup: String::new(),
        };
        let out = ctx.prompt_with(&[note("1", "первая заметка", None)]);
        assert!(out.contains("первая заметка"));
        assert!(!out.contains("вторая заметка"), "неотобранные заметки не показываются агенту");
        assert!(out.contains("будь краток"));
    }

    #[test]
    fn select_notes_prefers_relevant_and_respects_budget() {
        let notes = vec![
            MemoryNote { id: "a".into(), text: "релиз собирается командой cargo build --release".into(), author: "user".into(), source_seq: None, pinned: false, updated: None },
            MemoryNote { id: "b".into(), text: "тесты запускаются через cargo test".into(), author: "user".into(), source_seq: None, pinned: false, updated: None },
            MemoryNote { id: "c".into(), text: "деплой выполняет бот вручную".into(), author: "user".into(), source_seq: None, pinned: false, updated: None },
        ];
        let query = "как запустить тесты cargo test в проекте";
        let picked = select_notes(&notes, query, 200);
        assert_eq!(picked.first().map(|note| note.id.as_str()), Some("b"), "самая релевантная первой");
        let tight = select_notes(&notes, query, 60);
        assert_eq!(tight.len(), 1, "в бюджет помещается одна заметка: {tight:?}");
        assert!(tight[0].text.len() + 2 <= 60);
        assert!(select_notes(&notes, query, 0).is_empty(), "нулевой бюджет ничего не подставляет");
    }
}
