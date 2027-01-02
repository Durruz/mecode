//! «Штаб»: задачи, время открытия сайтов Dot и Duet и снимок состояния чатов.
//!
//! На диске лежит только то, что придумал человек или что запомнил сервер: задачи и даты
//! открытия сайтов. Состояние чатов не дублируется, а собирается из уже существующих
//! комнат, журнала запусков и очереди ходов. Файл `shtab.json` пишется через временный файл,
//! а испорченный файл откладывается в `shtab.broken.json` и не затирается.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, ensure};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Версия файла и снимка.
pub const VERSION: u32 = 1;
/// Сколько номеров версии «Штаб» резервирует на диске за один раз.
pub const RESERVED_STEP: u64 = 1000;
pub const MAX_TASKS: usize = 500;
pub const MAX_TITLE_CHARS: usize = 300;
const MAX_ID_CHARS: usize = 64;
pub(crate) const LINE_CHARS: usize = 160;
pub(crate) const QUESTION_CHARS: usize = 240;
pub(crate) const ERROR_CHARS: usize = 240;

/// Столбец доски задач.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Queued,
    Working,
    Review,
    Waiting,
    Done,
}

/// Задача на доске «Штаба».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub agent_id: Option<String>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<DateTime<Utc>>,
}

/// Задача из тела запроса: `updated_at` и `id` можно не присылать, сервер заполнит их сам.
#[derive(Clone, Debug, Deserialize)]
pub struct TaskInput {
    #[serde(default)]
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
}

/// Тело `PUT /api/shtab`: ровно одно из полей `tasks` или `opened`.
#[derive(Clone, Debug, Deserialize)]
pub struct Draft {
    pub revision: u64,
    #[serde(default)]
    pub tasks: Option<Vec<TaskInput>>,
    #[serde(default)]
    pub opened: Option<String>,
}

/// Почему сохранение не прошло.
#[derive(Debug)]
pub enum SaveError {
    /// Правка сделана по старой версии: ответ 409 со свежим снимком.
    Stale,
    /// Тело запроса не подошло: ответ 400.
    Invalid(anyhow::Error),
}

impl From<anyhow::Error> for SaveError {
    fn from(error: anyhow::Error) -> Self {
        Self::Invalid(error)
    }
}

/// Вид агента «Штаба».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Chat,
    Dot,
    Duet,
}

/// Состояние агента. У Dot и Duet пока всегда `disconnected`: связи с ними ещё нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStatus {
    Working,
    Waiting,
    Idle,
    Stale,
    Disconnected,
}

/// Строка агента в снимке. Необязательные поля выходят как `null`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub id: String,
    pub kind: AgentKind,
    pub name: String,
    pub status: AgentStatus,
    pub room_id: Option<String>,
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub line: Option<String>,
    pub question: Option<String>,
    pub error: Option<String>,
    pub last_opened_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub run_id: Option<String>,
    /// Кто сейчас работает в чате: Claude, Codex или подключение по API.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<Runner>,
    /// Dot или Duet подписан на сообщения общего чата.
    #[serde(default)]
    pub listens: bool,
    /// Когда начался идущий ход.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Runner {
    pub id: String,
    pub name: String,
}

/// Событие ленты агента.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeedEvent {
    pub id: String,
    pub agent_id: String,
    pub text: String,
    pub at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<FeedEventKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedEventKind {
    Started,
    Question,
    Finished,
    Error,
    Stopped,
}

/// Полный ответ `GET /api/shtab` и тело успешного `PUT /api/shtab`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub shared: Shared,
    pub version: u32,
    pub revision: u64,
    pub agents: Vec<Agent>,
    pub tasks: Vec<Task>,
    pub events: Vec<FeedEvent>,
}

/// Привязка поручения или реплики к запросу и его запуску. Живёт до ответа,
/// в том числе при перезапуске приложения. В снимок окна не попадает.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct LocalTurn {
    pub room: String,
    pub agent: crate::model::AgentId,
    pub seq: u64,
    pub run: Option<String>,
    pub owner: LocalOwner,
    pub question: Option<serde_json::Value>,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum LocalOwner {
    Task(String),
    Talk(String),
}

/// Содержимое `shtab.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shtab {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) local_turns: Vec<LocalTurn>,
    #[serde(default)]
    pub(crate) task_rev: BTreeMap<String,u64>,
    #[serde(default)]
    pub(crate) hook:Option<String>,
    /// Меняется, когда надо поднять номер снимка без другой правки.
    #[serde(skip)]
    pub(crate) pulse: bool,
    #[serde(default)]
    pub(crate) undo: Option<serde_json::Value>,
    #[serde(default)]
    pub(crate) access: BTreeMap<String,String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) drive: Option<crate::shtab_drive::Folder>,
    #[serde(default)]
    pub shared: Shared,
    pub version: u32,
    #[serde(default)]
    pub revision: u64,
    /// Докуда заранее выданы номера `revision`: живые события меняют номер в памяти,
    /// а на диск он попадает только при исчерпании запаса.
    #[serde(default)]
    pub reserved: u64,
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// Время последнего открытия сайта агента: `dot` или `duet`.
    #[serde(default)]
    pub opened: BTreeMap<String, DateTime<Utc>>,
}

impl Default for Shtab {
    fn default() -> Self {
        Self { local_turns:vec![], task_rev:BTreeMap::new(),hook:None, pulse:false, undo:None, access:BTreeMap::new(), drive:None, shared: Shared::default(), version: VERSION, revision: 0, reserved: 0, tasks: Vec::new(), opened: BTreeMap::new() }
    }
}

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("shtab.json")
}

impl Shtab {
    pub(crate) fn track_tasks(&mut self,old:&Self){
        self.task_rev.retain(|key,_|self.tasks.iter().any(|t|t.id==*key));
        self.shared.texts.retain(|key,_|self.tasks.iter().any(|t|t.id==*key));
        for t in &mut self.tasks {
            t.completed_at = if t.status == TaskStatus::Done {
                Some(old.tasks.iter().find(|before| before.id == t.id && before.status == TaskStatus::Done)
                    .map(|before| before.completed_at.unwrap_or(before.updated_at)).unwrap_or(t.updated_at))
            } else { None };
            if !old.tasks.contains(t){self.task_rev.insert(t.id.clone(),self.revision);}
        }
    }
    /// Испорченный файл откладывается в `shtab.broken.json`: задачи человека не должны пропасть.
    pub fn load(data_dir: &Path) -> Self {
        let path = file(data_dir);
        let text = match std::fs::read_to_string(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            text => text,
        };
        let parsed = text
            .map_err(anyhow::Error::from)
            .and_then(|text| serde_json::from_str::<Self>(&text).map_err(anyhow::Error::from))
            .and_then(|mut shtab| {
                ensure!(shtab.version == VERSION, "неизвестная версия файла «Штаба»: {}", shtab.version);
                // Номера, выданные до перезапуска, не должны оказаться впереди сохранённого.
                shtab.revision = shtab.revision.max(shtab.reserved);
                Ok(shtab)
            });
        match parsed {
            Ok(shtab) => shtab,
            Err(error) => {
                tracing::warn!("«Штаб» не прочитан: {error}");
                let broken = path.with_extension("broken.json");
                if let Err(rename) = std::fs::rename(&path, &broken) {
                    tracing::warn!("испорченный файл «Штаба» не отложен: {rename}");
                }
                Self::default()
            }
        }
    }

    /// Атомарная запись: сначала во временный файл, затем переименование.
    pub fn save(&self, data_dir: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(data_dir).context("нет папки данных")?;
        let path = file(data_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

/// Приводит присланные задачи к сохраняемому виду и проверяет поля.
pub fn normalize_tasks(input: Vec<TaskInput>, current: &[Task], now: DateTime<Utc>) -> anyhow::Result<Vec<Task>> {
    ensure!(input.len() <= MAX_TASKS, "в списке задач не больше {MAX_TASKS} строк");
    let mut ids = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(input.len());
    for (index, item) in input.into_iter().enumerate() {
        let id = if item.id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            item.id.trim().to_owned()
        };
        ensure!(
            (1..=MAX_ID_CHARS).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "некорректный ID задачи"
        );
        ensure!(ids.insert(id.clone()), "задача с ID {id} указана дважды");
        let title = item.title.trim().to_owned();
        ensure!(!title.is_empty(), "у задачи {index} нет названия");
        ensure!(title.chars().count() <= MAX_TITLE_CHARS, "название задачи длиннее {MAX_TITLE_CHARS} символов");
        let agent_id = item.agent_id.map(|id| id.trim().to_owned()).filter(|id| !id.is_empty());
        if let Some(agent) = &agent_id {
            ensure!(
                (1..=MAX_ID_CHARS).contains(&agent.len()) && agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "некорректный ID агента в задаче"
            );
        }
        let known = current.iter().find(|task| task.id == id);
        let unchanged = known.is_some_and(|task| task.title == title && task.status == item.status && task.agent_id == agent_id);
        let updated_at = if unchanged {
            known.map(|task| task.updated_at).unwrap_or(now)
        } else {
            item.updated_at.unwrap_or(now)
        };
        let completed_at = known.and_then(|task| task.completed_at);
        out.push(Task { id, title, status: item.status, agent_id, updated_at, completed_at });
    }
    Ok(out)
}

/// Имя программы стоит в кавычках кода, и `safe_line` его убирает. Без него ошибка была бы без подлежащего.
fn name_exit(text: &str) -> Option<String> {
    let rest = text.strip_prefix('`')?.split_once('`')?.1;
    if let Some(tail) = rest.strip_prefix(" завершился с кодом ") {
        return Some(format!("{}{tail}", crate::words::say("Агент завершился с кодом ", "The agent exited with code ")));
    }
    let tail = rest.strip_prefix(" завершился без кода выхода")?;
    Some(format!("{}{tail}", crate::words::say("Агент завершился без кода выхода", "The agent ended without an exit code")))
}

/// Убирает из строки работы секреты, содержимое файлов и команды. Строка остаётся короткой.
pub(crate) fn safe_line(text: &str, max: usize) -> String {
    let named = name_exit(text);
    let text = named.as_deref().unwrap_or(text);
    let mut body = String::new();
    let mut fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if ["$ ", "> ", "PS ", ">>> "].iter().any(|prefix| trimmed.starts_with(prefix)) {
            continue;
        }
        let mut inline = false;
        for c in line.chars() {
            if c == '`' {
                inline = !inline;
                continue;
            }
            if !inline {
                body.push(c);
            }
        }
        body.push(' ');
    }
    let mut words = Vec::new();
    let mut after_bearer = false;
    for word in body.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if after_bearer || looks_secret(&lower) {
            words.push("•••".to_owned());
            after_bearer = false;
            continue;
        }
        after_bearer = lower == "bearer";
        words.push(word.to_owned());
    }
    let joined = words.join(" ");
    let joined = joined.trim();
    if joined.is_empty() {
        return String::new();
    }
    if joined.chars().count() <= max {
        return joined.to_owned();
    }
    if max <= 1 {
        return joined.chars().take(max).collect();
    }
    let mut cut: String = joined.chars().take(max - 1).collect();
    cut.push('…');
    cut
}

pub(crate) fn looks_secret(lower: &str) -> bool {
    let trimmed = lower.trim_matches(|c: char| ",.;:!?()[]{}<>\"'".contains(c));
    if trimmed.is_empty() {
        return false;
    }
    let prefixes = ["sk-", "sk_", "ghp_", "gho_", "github_pat_", "xoxb-", "xoxp-", "xoxa-", "akia", "aiza", "eyj"];
    if prefixes.iter().any(|prefix| trimmed.starts_with(prefix)) {
        return true;
    }
    if ["token=", "secret=", "password=", "passwd=", "api_key=", "apikey=", "key=", "authorization="]
        .iter()
        .any(|needle| trimmed.contains(needle))
    {
        return true;
    }
    trimmed.len() >= 24 && trimmed.chars().all(|c| c.is_ascii_alphanumeric() || "+/_-=".contains(c))
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub kind: AgentKind,
    pub name: String,
    pub job: String,
    pub look: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shared {
    pub hooks:bool,
    pub external:BTreeMap<String,serde_json::Value>,
    pub memory:Vec<serde_json::Value>,
    pub files:BTreeMap<String,Vec<serde_json::Value>>,
    pub proposals:Vec<serde_json::Value>,
    pub week:Vec<serde_json::Value>,
    pub calendar_connected:bool,
    pub timeout:i64,
    pub runs:BTreeMap<String,serde_json::Value>,
    pub results:BTreeMap<String,Vec<serde_json::Value>>,
    pub active:BTreeMap<String,String>,
    pub chat_seq:BTreeMap<String,u64>,
    pub chat_questions:BTreeMap<String,serde_json::Value>,
    pub groups:BTreeMap<String,String>,
    pub pending:BTreeMap<String,String>,
    pub authors:BTreeMap<String,String>,
    pub prompts: BTreeMap<String,String>,
    pub permissions: BTreeMap<String,String>,
    pub reports: BTreeMap<String,DateTime<Utc>>,
    pub linked: Vec<String>,
    /// Адрес, с которым выдана ссылка агента. Сменился адрес Mecode — ссылка больше не открывается.
    pub bases: BTreeMap<String,String>,
    /// Общий чат: лента и чат Mecode, в котором отвечают Claude, Codex и модели API.
    pub talk: Vec<serde_json::Value>,
    pub talk_room: Option<String>,
    /// Личные диалоги доступны владельцу окна. В MCP виден только свой диалог.
    pub direct: BTreeMap<String, Vec<serde_json::Value>>,
    /// Почта Dot для письма «проверь Штаб». Письмо отправляет сам человек.
    pub mail: BTreeMap<String,String>,
    /// Полный текст длинной задачи. В `title` остаётся короткое начало.
    pub texts: BTreeMap<String,String>,
    pub profiles: Vec<Profile>,
}
impl Default for Shared {
    fn default() -> Self {
        Self {talk:vec![],talk_room:None,direct:BTreeMap::new(),hooks:false,external:BTreeMap::new(),memory:vec![], files:BTreeMap::new(), proposals:vec![],week:vec![],calendar_connected:false,timeout:120,
        runs:BTreeMap::new(), results:BTreeMap::new(),active:BTreeMap::new(),chat_seq:BTreeMap::new(),chat_questions:BTreeMap::new(),groups:BTreeMap::new(),
        pending:BTreeMap::new(),authors:BTreeMap::new(),prompts:BTreeMap::new(),permissions:BTreeMap::new(),reports:BTreeMap::new(),linked:vec![], bases:BTreeMap::new(), mail:BTreeMap::new(), texts:BTreeMap::new(), profiles: [("dot", AgentKind::Dot, "Dot"), ("duet", AgentKind::Duet, "Duet")]
            .into_iter().map(|(id,kind,name)| Profile {id:id.into(),kind,name:name.into(),job:String::new(),look:0}).collect() }
    }
}

pub fn cloud_id(id: &str) -> bool {
    matches!(id, "dot" | "duet") || id.strip_prefix("cloud-").is_some_and(|tail|
        tail.len()==32 && tail.bytes().all(|c| c.is_ascii_hexdigit()))
}

pub(crate) fn new_key() -> String {
    use sha2::{Sha256,Digest};
    let mut random=Sha256::new();
    for _ in 0..3 {random.update(uuid::Uuid::new_v4().as_bytes());}
    format!("{:x}",random.finalize())
}
pub(crate) fn digest(key:&str)->String {
    use sha2::{Sha256,Digest};
    format!("{:x}",Sha256::digest(key.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mecode-shtab-{label}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn task(id: &str, title: &str) -> TaskInput {
        TaskInput { id: id.into(), title: title.into(), status: TaskStatus::Queued, agent_id: None, updated_at: None }
    }

    #[test]
    fn shtab_file_roundtrip_keeps_version_revision_and_tasks() {
        let dir = temp_dir("roundtrip");
        let now = Utc::now();
        let mut shtab = Shtab::default();
        assert_eq!((shtab.version, shtab.revision), (VERSION, 0));
        shtab.revision = 3;
        shtab.tasks = normalize_tasks(vec![task("t1", "Собрать кольца")], &[], now).unwrap();
        shtab.opened.insert("dot".into(), now);
        shtab.save(&dir).unwrap();
        assert!(!dir.join("shtab.json.tmp").exists(), "временный файл убран после переименования");
        let loaded = Shtab::load(&dir);
        assert_eq!(loaded, shtab);
        assert_eq!(loaded.version, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn shtab_corrupt_file_is_set_aside_and_restarts_empty() {
        let dir = temp_dir("broken");
        std::fs::write(file(&dir), "{ не json").unwrap();
        let loaded = Shtab::load(&dir);
        assert_eq!(loaded, Shtab::default());
        assert!(!file(&dir).exists(), "испорченный файл не остался на месте");
        assert!(dir.join("shtab.broken.json").exists(), "испорченный файл отложен");
        assert_eq!(Shtab::load(&dir), Shtab::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn shtab_rejects_old_version_file_without_overwriting_it() {
        let dir = temp_dir("version");
        std::fs::write(file(&dir), r#"{"version":2,"revision":5,"tasks":[]}"#).unwrap();
        assert_eq!(Shtab::load(&dir), Shtab::default());
        assert!(dir.join("shtab.broken.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_file_without_reserved_is_read_as_before() {
        let dir = temp_dir("old");
        let now = Utc::now();
        let raw = format!(
            r#"{{"version":1,"revision":7,"tasks":[{{"id":"t1","title":"Старое","status":"queued","agent_id":null,"updated_at":"{}"}}],"opened":{{"dot":"{}"}}}}"#,
            now.to_rfc3339(),
            now.to_rfc3339()
        );
        std::fs::write(file(&dir), raw).unwrap();
        let loaded = Shtab::load(&dir);
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.revision, 7);
        assert_eq!(loaded.reserved, 0);
        assert_eq!(loaded.tasks.len(), 1);
        assert_eq!(loaded.tasks[0].title, "Старое");
        assert!(loaded.opened.contains_key("dot"));
        assert!(loaded.shared.bases.is_empty() && loaded.shared.mail.is_empty() && loaded.shared.texts.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reserved_is_kept_in_file_and_raises_revision_on_load() {
        let dir = temp_dir("reserved");
        let shtab = Shtab { revision: 5, reserved: 1000, ..Default::default() };
        shtab.save(&dir).unwrap();
        let loaded = Shtab::load(&dir);
        assert_eq!(loaded.revision, 1000, "после перезапуска номер не меньше выданного");
        assert_eq!(loaded.reserved, 1000);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tasks_are_validated_and_keep_time_of_change() {
        let now = Utc::now();
        let old = now - chrono::Duration::hours(2);
        let current = vec![Task { id: "a".into(), title: "Старое".into(), status: TaskStatus::Queued, agent_id: None, updated_at: old, completed_at: None }];
        let moved = normalize_tasks(vec![TaskInput { id: "a".into(), title: "Старое".into(), status: TaskStatus::Working, agent_id: Some("dot".into()), updated_at: None }], &current, now).unwrap();
        assert_eq!(moved[0].status, TaskStatus::Working);
        assert_eq!(moved[0].updated_at, now, "изменённой задаче ставится время сервера");
        let same = normalize_tasks(vec![task("a", "Старое")], &current, now).unwrap();
        assert_eq!(same[0].updated_at, old, "неизменённая задача сохраняет время");
        let generated = normalize_tasks(vec![TaskInput { id: "".into(), title: "Новая".into(), status: TaskStatus::Done, agent_id: None, updated_at: None }], &[], now).unwrap();
        assert!(!generated[0].id.is_empty());
        for bad in [vec![task("a", "")], vec![task("a", "x"), task("a", "y")], vec![task("плохой id", "x")]] {
            assert!(normalize_tasks(bad, &[], now).is_err());
        }
    }

    #[test]
    fn shtab_task_keeps_completion_time_when_renamed_and_clears_it_when_reopened() {
        let completed = Utc::now() - chrono::Duration::days(1);
        let task = Task { id: "a".into(), title: "Старое".into(), status: TaskStatus::Done, agent_id: None, updated_at: completed, completed_at: None };
        let old = Shtab { tasks: vec![task], ..Default::default() };
        let mut edited = old.clone();
        edited.tasks[0].title = "Новое имя".into();
        edited.tasks[0].updated_at = Utc::now();
        edited.track_tasks(&old);
        assert_eq!(edited.tasks[0].completed_at, Some(completed));
        let mut reopened = edited.clone();
        reopened.tasks[0].status = TaskStatus::Queued;
        reopened.track_tasks(&edited);
        assert_eq!(reopened.tasks[0].completed_at, None);
    }

    #[test]
    fn work_line_hides_secrets_file_blocks_and_commands() {
        let text = "Готово: кольца стоят.\n```\nсекретное содержимое файла\n```\nЗапустил `rm -rf /tmp/x` через sk-123456 и password=hunter2\n$ cat secret.txt\nВиден итог?";
        let line = safe_line(text, LINE_CHARS);
        assert!(line.contains("Готово: кольца стоят."), "{line}");
        assert!(!line.contains("секретное содержимое"), "{line}");
        assert!(!line.contains("rm -rf"), "команда из inline-кода убрана: {line}");
        assert!(!line.contains("sk-123456"), "ключ скрыт: {line}");
        assert!(!line.contains("hunter2"), "пароль скрыт: {line}");
        assert!(!line.contains("cat secret"), "команда оболочки убрана: {line}");
        assert!(line.contains("Виден итог?"), "{line}");
        let long = safe_line(&"я".repeat(1000), 40);
        assert!(long.chars().count() <= 40);
        assert_eq!(safe_line("   ", 40), "");
        assert_eq!(safe_line("`claude` завершился с кодом 3: нет сети", 80), "Агент завершился с кодом 3: нет сети");
    }
}
