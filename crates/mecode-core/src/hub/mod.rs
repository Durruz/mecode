//! Оркестратор общего чата.
//!
//! Как это работает:
//! - У каждого агента своя сессия CLI. В каждый ход он получает только те сообщения чата,
//!   которых ещё не видел (курсор `room.cursors`), с подписью автора: `[user]`, `[codex]`…
//! - Сообщение пользователя будит агентов по @упоминанию, иначе — по `default_target` комнаты.
//! - Ответ агента с `@другой` будит другого агента. Цепочка без участия пользователя
//!   ограничена `max_agent_hops`, чтобы агенты не переписывались бесконечно.
//! - Если агент занят, новые сообщения для него копятся, и он отвечает сразу после текущего хода.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::agents::info::ModelInfo;
use crate::agents::{self, Adapter, AgentEvent, Capabilities, Task, TurnSpec};
use crate::config::Config;
use crate::model::{
    AgentId, AgentSettings, Attachment, Author, ContextUsage, Event, Limits, Message, MessageKind, Permission, ProviderLimit, Room,
    SavedPrompt, Target,
};
use crate::preferences::Preferences;
use crate::router;
use crate::store::Store;
use crate::{say_format, words::say};

/// Комната для списка в интерфейсе: данные + кто сейчас работает.
#[derive(Clone, Debug, Serialize)]
pub struct RoomView {
    #[serde(flatten)]
    pub room: Room,
    pub busy: Vec<AgentId>,
    pub queued: Vec<AgentId>,
    pub project_permissions: BTreeMap<AgentId, Permission>,
    /// Время последнего содержательного сообщения: по нему список сортируется «по активности».
    /// Границы очистки и сжатия контекста активностью не считаются.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity: Option<chrono::DateTime<Utc>>,
}

struct PendingUpload {
    attachment: Attachment,
    // Ключ принадлежит только неотправленному файлу и не используется как имя на диске.
    retry: Option<(uuid::Uuid, [u8; 32])>,
}

pub(crate) struct RoomState {
    room: Room,
    messages: cache::History,
    running: HashMap<AgentId, CancellationToken>,
    /// Сколько раз подряд агенты разбудили друг друга после последнего сообщения пользователя.
    hops: u32,
    /// Загруженные, но ещё не отправленные вложения.
    uploads: HashMap<String, PendingUpload>,
    workflow_turn: Option<WorkflowSignals>,
    /// ID выполняющегося запуска по агенту: журнал связывает старт и завершение.
    run_ids: HashMap<AgentId, String>,
    /// Повтор, ожидающий очереди: агент → запуск, который повторяют.
    retry: HashMap<AgentId, String>,
    /// Ходы, которые принимают сообщения не останавливаясь.
    open: HashMap<AgentId, OpenTurn>,
    /// Что агент получил по проводам доски в текущем ходе. Засчитывается, когда ход удался.
    linked: HashMap<AgentId, Vec<canvas::Mark>>,
    /// Сколько раз подряд агента остановил лимит.
    limit_tries: HashMap<AgentId, u8>,
    /// Агент, вместо которого новый чат начал другой: у него кончился лимит.
    detour: Option<AgentId>,
}

struct OpenTurn {
    door: agents::door::Door,
    /// Другая модель или доступ требуют нового хода.
    settings: AgentSettings,
    plan: bool,
    folders: Vec<PathBuf>,
    /// Последнее переданное сообщение, 0 — их не было. Прочитанное отмечает курсор.
    passed: u64,
}

pub struct WorkflowTurn {
    pub started: oneshot::Receiver<()>,
    pub outcome: oneshot::Receiver<WorkflowOutcome>,
}

pub enum WorkflowOutcome {
    Completed,
    Failed(String),
    Canceled,
}

struct WorkflowSignals {
    started: Option<oneshot::Sender<()>>,
    outcome: oneshot::Sender<WorkflowOutcome>,
    failure: Option<String>,
    /// Лимит сервиса занят надолго: часть возьмёт запасное подключение, ждать не нужно.
    leaves: bool,
}

impl RoomState {
    fn next_seq(&self) -> u64 {
        self.messages.last().map_or(1, |m| m.seq + 1)
    }

    /// Загруженные файлы для сообщения. Ошибка одного ID не забирает остальные из черновика:
    /// из `uploads` они уходят, только когда сообщение сохранено.
    fn take_uploads(&self, ids: &[String]) -> anyhow::Result<Vec<Attachment>> {
        let mut unique = std::collections::HashSet::new();
        ids.iter().map(|id| {
            anyhow::ensure!(unique.insert(id), "вложение {id} указано дважды");
            Ok(self.uploads.get(id).with_context(|| format!("вложение {id} не найдено"))?.attachment.clone())
        }).collect()
    }

    fn view(&self, turns: &TurnQueue, preferences: &Preferences) -> RoomView {
        let mut busy: Vec<AgentId> = self.running.keys().copied().collect();
        busy.sort_by_key(|a| a.name());
        let queued = turns.waiting.iter()
            .filter_map(|(id, agent)| (id == &self.room.id).then_some(*agent))
            .collect();
        let project_permissions = preferences.project_permissions(&self.room.workspace);
        let last_activity = self.messages.activity();
        RoomView { room: self.room.clone(), busy, queued, project_permissions, last_activity }
    }
}

/// Список моделей обоих агентов (для `GET /api/models`).
#[derive(Clone, Debug, Serialize)]
pub struct Models {
    pub claude: Vec<ModelInfo>,
    pub codex: Vec<ModelInfo>,
}

#[derive(Debug, Serialize)]
pub struct ProviderInfo {
    pub local: bool,
    pub id: AgentId,
    pub name: String,
    pub alias: String,
    pub enabled: bool,
    pub adapter: Adapter,
    pub freehand: bool,
    pub chat_api: bool,
    /// Профиль Anthropic Messages: в чате доступны режимы «Только текст»,
    /// «Только чтение», «Разрешать правки», «Автопроверка» и «Полный доступ».
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub claude_api: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub model_names: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub model_efforts: BTreeMap<String, Vec<String>>,
    /// Предел запросов в минуту и счётчик, в который они идут.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<crate::pace::Limit>,
    pub capabilities: Capabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_models: Option<Vec<String>>,
}

/// Последние известные лимиты подписок и учтённый расход API-профилей.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AllLimits {
    #[serde(default)]
    owners: BTreeMap<AgentId, String>,
    pub claude: Option<Limits>,
    pub codex: Option<Limits>,
    /// Профили Claude API (например, Entrim): ключ — `acp-<uuid>`.
    #[serde(default)]
    pub profiles: BTreeMap<String, Limits>,
}

#[derive(Debug, Serialize)]
pub struct LimitsRefresh {
    #[serde(flatten)]
    pub limits: AllLimits,
    pub failed: Vec<AgentId>,
}

#[derive(Deserialize)]
pub struct HandoffModel {
    pub agent: AgentId,
    pub model: String,
    pub effort: String,
    pub fast: bool,
}

/// Недавний запрос пользователя для диалога «Промпты».
#[derive(Clone, Debug, Serialize)]
pub struct RecentPrompt {
    pub text: String,
    pub room_title: String,
    pub ts: chrono::DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ConcurrencyStatus {
    pub running: usize,
    pub queued: usize,
}

#[derive(Serialize)]
pub struct MessageMatch {
    pub room_id: String,
    pub room_title: String,
    pub seq: u64,
    pub author: Author,
    pub ts: chrono::DateTime<Utc>,
    pub excerpt: String,
}

#[derive(Default)]
pub(crate) struct TurnQueue {
    running: usize,
    waiting: VecDeque<(String, AgentId)>,
    /// Чаты, чья работа оборвалась без ответа: `dispatch_turns` снимет ходы, которые ждут их по проводам доски.
    cut: Vec<String>,
    /// Кому в чате понадобился человек: агент сорвался, его остановили или он задал вопрос. `None` — не начался режим или оборвалась
    /// команда. Дальше по проводам работа не идёт, пока тот же агент не ответит.
    halted: HashMap<String, HashSet<Option<AgentId>>>,
    /// Чаты, где режим прямо сейчас берётся за задание с провода.
    launching: HashSet<String>,
}

impl TurnQueue {
    fn halt(&mut self, room_id: &str, who: Option<AgentId>) {
        self.halted.entry(room_id.to_owned()).or_default().insert(who);
    }

    fn cancel_waiting(&mut self, room_id: &str) -> Vec<AgentId> {
        let mut cancelled = Vec::new();
        self.waiting.retain(|(id, agent)| {
            if id == room_id {
                cancelled.push(*agent);
                false
            } else {
                true
            }
        });
        cancelled
    }
}

/// Сколько держать в памяти список моделей Codex.
const MODELS_TTL: Duration = Duration::from_secs(600);
/// Проценты старше 15 минут считаются неизвестными, поэтому обновляем их чуть раньше.
const LIMITS_REFRESH_INTERVAL: Duration = Duration::from_secs(12 * 60);

type ModelCache = tokio::sync::Mutex<Option<(Instant, u64, Vec<ModelInfo>)>>;

pub struct Hub {
    cfg: Config,
    preferences: Mutex<Preferences>,
    data_dir: PathBuf,
    store: Store,
    rooms: Mutex<HashMap<String, RoomState>>,
    previews: Mutex<HashMap<(String, AgentId), history::Preview>>,
    // Берём после rooms.
    plans: Mutex<HashMap<(String, AgentId), crate::plan::Plan>>,
    console: Mutex<console::Console>,
    // Когда нужны оба замка, сперва берём rooms, затем turns.
    turns: Mutex<TurnQueue>,
    limits: Mutex<AllLimits>,
    accounts: Mutex<accounts::Accounts>,
    claude_refresh: tokio::sync::Mutex<Option<(Instant, Option<String>)>>,
    codex_refresh: tokio::sync::Mutex<Option<(Instant, Option<String>)>>,
    codex_servers: agents::codex_server::Pool,
    claude_live: agents::claude_live::Pool,
    /// Папка проекта перед каждым запуском «Сделать и проверить».
    pair_files: Mutex<HashMap<String, changes::Baseline>>,
    models: [ModelCache; 2],
    /// Один подсчёт заполнения окна Claude за раз.
    context_probe: tokio::sync::Mutex<()>,
    tx: broadcast::Sender<Event>,
    prompts_lock: Mutex<()>,
    /// Действующие запуски Code Mode: ID → отмена дерева процессов.
    code_runs: Mutex<HashMap<String, CancellationToken>>,
    code_access: Mutex<HashMap<(String, AgentId), code_tools::Access>>,
    /// Журнал вызовов Code Mode: сохранённые записи и выполняющиеся сейчас.
    code_records: Mutex<Vec<crate::code_mode::CodeRunRecord>>,
    /// Журнал запусков агентов: последние записи по всем чатам.
    runs: Mutex<Vec<crate::runs::RunRecord>>,
    /// Что чаты передавали друг другу: из этого собирается запись прогона.
    passes: Mutex<Vec<replay::PassRecord>>,
    /// Кто управляет компьютером. Вместе с другими замками не берём.
    computer: Mutex<computer::Desk>,
    /// Доска чатов. Берём после rooms.
    canvas: Mutex<crate::canvas::Canvas>,
    /// «Штаб»: задачи, время открытия сайтов и номер версии для синхронизации.
    shtab: Mutex<crate::shtab::Shtab>,
    listeners: talk::Listeners,
    /// Одновременно пришедшие первые вопросы должны создать один общий чат.
    talk_dispatch: Mutex<()>,
    /// Запускает команду. Она живёт в приложении для Windows, ядро её не знает.
    pub team_starter: std::sync::OnceLock<TeamStarter>,
    /// Проверяет цель командой. Живёт там же, вместе с «Командой до цели».
    pub goal_checker: std::sync::OnceLock<GoalChecker>,
    /// Расписания и планировщик: работают, пока запущен процесс Mecode.
    automations: crate::automations::AutomationStore,
    /// Держит блокировку папки данных, пока жив Hub: второй экземпляр не должен трогать те же чаты.
    _data_lock: std::fs::File,
}

impl Hub {
    pub fn new(cfg: Config, data_dir: &Path) -> anyhow::Result<Arc<Self>> {
        let store = Store::new(data_dir)?;
        let data_lock = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(data_dir.join("mecode.lock"))
            .context("не удалось открыть файл блокировки данных")?;
        // Прежняя копия могла ещё закрываться: после обновления новая стартует раньше, чем старая отпустит папку.
        let patience = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while let Err(error) = data_lock.try_lock() {
            match error {
                std::fs::TryLockError::WouldBlock if std::time::Instant::now() < patience => std::thread::sleep(std::time::Duration::from_millis(25)),
                std::fs::TryLockError::WouldBlock => {
                    bail!("Mecode уже запущен с этой папкой данных ({}). Закройте другой экземпляр.", data_dir.display())
                }
                std::fs::TryLockError::Error(error) => return Err(error).context("не удалось заблокировать папку данных"),
            }
        }
        let preferences = Preferences::load(data_dir, &cfg)?;
        let mut rooms = HashMap::new();
        let mut cut = Vec::new();
        for (mut room, messages) in store.load_mapped(cache::History::from)? {
            room.default_target = preferences.resolve_chat_target(room.default_target);
            if let Some(run) = room.persistent.as_mut().filter(|run| run.active() || run.inflight) {
                let agent = run.agent;
                if run.active() {
                    run.settle(crate::persistent::PersistentStatus::Paused, "Mecode был перезапущен. Нажмите «Продолжить».");
                    room.queued.retain(|id| *id != agent);
                }
                run.inflight = false;
                room.in_flight.retain(|id| *id != agent);
                store.save_room(&room)?;
                cut.push(room.id.clone());
            }
            if pair::interrupted(&mut room) | cycle::interrupted(&mut room) {
                store.save_room(&room)?;
            }
            // Чаты из старых версий: дописываем настройки агентов по умолчанию.
            for a in AgentId::ALL {
                room.agents.entry(a).or_insert_with(|| preferences.room_agent_defaults(a));
            }
            rooms.insert(
                room.id.clone(),
                RoomState { room, messages, running: HashMap::new(), hops: 0, uploads: HashMap::new(), workflow_turn: None, run_ids: HashMap::new(), retry: HashMap::new(), open: HashMap::new(), linked: HashMap::new(), limit_tries: HashMap::new(), detour: None },
            );
        }
        let mut limits: AllLimits = std::fs::read_to_string(data_dir.join("limits.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let accounts = accounts::Accounts::load(data_dir, &mut limits)?;
        // API-профили получают карточку лимитов сразу: квоту провайдер не отдаёт,
        // поэтому показываем локально учтённый расход и честное пояснение.
        for (agent, profile) in preferences.acp_profiles.iter() {
            let Some(api) = profile.claude_api.as_ref() else { continue };
            let note = format!(
                "Лимит {} ещё не проверялся. Ниже — расход, учтённый Mecode.",
                api.display_name(&profile.name)
            );
            limits.profiles.entry(agent.name()).or_insert_with(|| Limits {
                plan: None,
                error: None,
                note: Some(note),
                accounted: None,
                provider: None,
                account: None,
                windows: Vec::new(),
                updated_at: chrono::DateTime::<Utc>::UNIX_EPOCH,
            });
        }
        let (tx, _) = broadcast::channel(1024);
        let mut code_records: Vec<crate::code_mode::CodeRunRecord> = std::fs::read_to_string(data_dir.join("code-runs.jsonl"))
            .ok()
            .map(|text| text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
            .unwrap_or_default();
        // Запуски, пережившие закрытие приложения, помечаются оборванными.
        let mut runs: Vec<crate::runs::RunRecord> = crate::runs::read(&data_dir.join("runs.jsonl"), None, 500);
        for run in runs.iter_mut().filter(|run| !run.status.is_terminal()) {
            run.status = crate::runs::RunStatus::Interrupted;
            run.finished = Some(Utc::now());
            crate::runs::append(&data_dir.join("runs.jsonl"), run);
        }
        // Журнал читается новыми вперёд, а новые ходы дописываются в конец.
        runs.reverse();
        // В памяти держим только свежие записи журнала.
        let extra = code_records.len().saturating_sub(200);
        code_records.drain(..extra);
        let hub = Arc::new(Self {
            cfg,
            preferences: Mutex::new(preferences),
            data_dir: data_dir.to_path_buf(),
            store,
            rooms: Mutex::new(rooms),
            previews: Mutex::default(),
            plans: Mutex::default(),
            console: Mutex::default(),
            turns: Mutex::new(TurnQueue { cut, ..TurnQueue::default() }),
            limits: Mutex::new(limits),
            accounts: Mutex::new(accounts),
            claude_refresh: tokio::sync::Mutex::new(None),
            codex_refresh: tokio::sync::Mutex::new(None),
            codex_servers: agents::codex_server::Pool::default(),
            claude_live: agents::claude_live::Pool::default(),
            pair_files: Mutex::default(),
            models: Default::default(),
            context_probe: tokio::sync::Mutex::default(),
            prompts_lock: Mutex::new(()),
            code_runs: Mutex::new(HashMap::new()),
            code_access: Mutex::new(HashMap::new()),
            code_records: Mutex::new(code_records),
            runs: Mutex::new(runs),
            passes: Mutex::new(replay::load(data_dir)),
            computer: Mutex::default(),
            canvas: Mutex::new(crate::canvas::Canvas::load(data_dir)),
            shtab: Mutex::new(crate::shtab::Shtab::load(data_dir)),
            listeners: Default::default(),
            talk_dispatch: Mutex::default(),
            team_starter: std::sync::OnceLock::new(),
            goal_checker: std::sync::OnceLock::new(),
            automations: crate::automations::AutomationStore::new(data_dir.join("automations.json")),
            tx,
            _data_lock: data_lock,
        });
        hub.recover_unbound_desk_chats();
        Ok(hub)
    }

    /// Разбирает ходы, оборванные закрытием приложения: либо продолжает их, либо только сообщает о сбое.
    pub fn recover_interrupted(self: &Arc<Self>) {
        let resume = self.preferences().resume_interrupted;
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let preferences = self.preferences();
        for st in rooms.values_mut() {
            if !st.running.is_empty() {
                continue;
            }
            let has_pending = !st.room.in_flight.is_empty() || !st.room.queued.is_empty();
            if !has_pending {
                continue;
            }
            let agents: Vec<AgentId> = std::mem::take(&mut st.room.in_flight).into_iter()
                .filter(|&agent| self.agent_enabled(&preferences, agent)).collect();
            if st.room.workflow || (agents.is_empty() && st.room.queued.is_empty()) {
                let _ = self.store.save_room(&st.room);
                continue;
            }
            if resume {
                for &agent in &agents {
                    if !st.room.queued.contains(&agent) {
                        st.room.queued.push(agent);
                    }
                }
            }
            for &agent in st.room.queued.iter().filter(|&&a| self.agent_enabled(&preferences, a)) {
                self.queue_turn(&mut turns, &st.room.id, agent);
            }
            let _ = self.store.save_room(&st.room);
            if !agents.is_empty() {
                let names = agents.iter().map(|a| a.name()).collect::<Vec<_>>().join(", ");
                if resume {
                    self.push(st, Author::System, MessageKind::Chat, say_format!("Работа ({names}) была прервана перезапуском Mecode. Продолжи с того места, где остановился.",
                        "The work ({names}) was interrupted by a Mecode restart. Continue from where you stopped."));
                    st.hops = 0;
                } else {
                    self.push(st, Author::System, MessageKind::Chat, format!("Ход ({names}) был прерван перезапуском Mecode."));
                    turns.cut.push(st.room.id.clone());
                }
            }
        }
        self.dispatch_turns(&mut rooms, &mut turns);
    }

    /// Архивирует давно неактивные чаты и удаляет давно архивные, если это включено в настройках.
    /// Решение и действие выполняются под одним замком комнат, чтобы не удалить чат, в котором
    /// только что появилась работа.
    pub fn apply_retention(self: &Arc<Self>) {
        let rules = self.preferences().retention;
        if rules.archive_after_days.is_none() && rules.delete_archived_after_days.is_none() {
            return;
        }
        let now = Utc::now();
        let mut rooms = self.rooms.lock().unwrap();
        let waiting: Vec<String> = self.turns.lock().unwrap().waiting.iter().map(|(id, _)| id.clone()).collect();
        let mut remove = Vec::new();
        for (id, st) in rooms.iter_mut() {
            if st.room.workflow
                || !st.running.is_empty()
                || st.workflow_turn.is_some()
                || !st.room.in_flight.is_empty()
                || !st.room.queued.is_empty()
                || waiting.contains(id)
            {
                continue;
            }
            let last = st.messages.tail().unwrap_or(st.room.created);
            if st.room.archived {
                match (rules.delete_archived_after_days, st.room.archived_at) {
                    (Some(days), Some(at)) if last <= at && now - at > chrono::Duration::days(i64::from(days)) => remove.push(id.clone()),
                    // Чат заархивирован до появления отметки времени: начинаем отсчёт с этого момента.
                    (Some(_), None) => {
                        st.room.archived_at = Some(now);
                        let _ = self.store.save_room(&st.room);
                    }
                    _ => {}
                }
            } else if let Some(days) = rules.archive_after_days
                && now - last > chrono::Duration::days(i64::from(days))
            {
                st.room.archived = true;
                st.room.archived_at = Some(now);
                if self.store.save_room(&st.room).is_ok() {
                    self.emit(Event::RoomUpdated { room: Box::new(st.room.clone()) });
                }
            }
        }
        for id in remove {
            if let Some(st) = rooms.remove(&id) {
                self.console.lock().unwrap().forget(&id);
                self.cancel_waiting(&id);
                if self.store.delete_room(&st.room.id).is_ok() {
                    crate::artifacts::remove(self, &st.room.id);
                    crate::checkpoints::remove(self, &st.room.id);
                    self.emit(Event::RoomDeleted { room_id: st.room.id });
                } else {
                    rooms.insert(id, st);
                }
            }
        }
    }

    pub async fn retention_loop(self: Arc<Self>) {
        let mut ticks = tokio::time::interval(Duration::from_secs(3600));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            self.forget_old_changes();
            self.apply_retention();
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Каталог данных: здесь сервер хранит и службы доступа (например, устройства).
    /// Keep room and dispatch locks until the installer has taken over. New
    /// HTTP messages, automation and retries cannot enter the queue mid-exit.
    pub fn while_idle_for_update<T>(&self, install: impl FnOnce() -> T) -> Result<T, String> {
        let rooms = self.rooms.try_lock().map_err(|_| "Обновляются чаты")?;
        let turns = self.turns.try_lock().map_err(|_| "Обновляется очередь")?;
        let code = self.code_runs.try_lock().map_err(|_| "Выполняется код")?;
        if !code.is_empty() {
            return Err("Дождитесь завершения выполнения кода".into());
        }
        let busy: Vec<_> = rooms.values().filter(|s| {
            !s.running.is_empty() || !s.room.queued.is_empty() || s.workflow_turn.is_some()
                || s.room.persistent.as_ref().is_some_and(|r| r.active() || r.inflight)
        }).map(|s| s.room.title.chars().take(48).collect::<String>()).take(3).collect();
        if !busy.is_empty() {
            return Err(format!("Дождитесь завершения задач в чатах «{}»", busy.join("», «")));
        }
        if turns.running != 0 || !turns.waiting.is_empty() {
            return Err("Дождитесь завершения задач в очереди".into());
        }
        Ok(install())
    }

    pub fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
    }

    pub fn release_idle_cli(&self, agent: AgentId) -> Result<(), String> {
        self.while_idle_for_update(|| match agent {
            AgentId::Claude => self.claude_live.release_idle(),
            AgentId::Codex => self.codex_servers.release_idle(),
            _ => (),
        })
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences.lock().unwrap().clone()
    }

    pub fn set_preferences(self: &Arc<Self>, preferences: Preferences) -> anyhow::Result<()> {
        {
            let mut current = self.preferences.lock().unwrap();
            preferences.save(&self.data_dir)?;
            *current = preferences;
        }
        // Увеличение лимита позволяет сразу взять ожидающие ходы.
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(())
    }

    /// Полная замена настроек, при которой переменные среды остаются прежними (их правят отдельно).
    pub fn replace_preferences_keep_environment(self: &Arc<Self>, mut preferences: Preferences) -> anyhow::Result<Preferences> {
        {
            let mut current = self.preferences.lock().unwrap();
            preferences.environment = current.environment.clone();
            if preferences.language.is_empty() { preferences.language = current.language.clone(); }
            preferences.acp_profiles = current.acp_profiles.clone();
            preferences.project_agent_permissions = current.project_agent_permissions.clone();
            preferences.save(&self.data_dir)?;
            *current = preferences.clone();
        }
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(preferences)
    }

    /// Меняет только переданные поля настроек под одной блокировкой, чтобы параллельные
    /// сохранения соседних полей не затирали друг друга.
    pub fn patch_preferences(self: &Arc<Self>, patch: serde_json::Value) -> anyhow::Result<Preferences> {
        let (next, profiles_changed) = {
            let mut current = self.preferences.lock().unwrap();
            let mut value = serde_json::to_value(&*current)?;
            merge_json(&mut value, patch);
            let next: Preferences = serde_json::from_value(value).context("некорректные настройки")?;
            anyhow::ensure!(next.acp_profiles.removed_names == current.acp_profiles.removed_names
                && !next.acp_profiles.entries.keys().any(|id| current.acp_profiles.removed_names.contains_key(id)),
                "Подключение уже удалено. Обновите список подключений.");
            for (id, profile) in current.acp_profiles.iter() {
                let updated = next.acp_profiles.get(id).context("архивируйте профиль ACP, чтобы сохранить его имя в истории")?;
                // У встроенного FreeHand args — список моделей, не параметры внешней программы.
                let same_runtime = updated.launch == profile.launch || (profile.launch.bin == agents::freehand::PROFILE
                    && updated.launch.bin == agents::freehand::PROFILE);
                anyhow::ensure!(same_runtime
                    && updated.freehand_source == profile.freehand_source
                    && updated.chat_api.as_ref().map(|api| &api.base_url) == profile.chat_api.as_ref().map(|api| &api.base_url)
                    && updated.claude_api.as_ref().map(|api| &api.base_url) == profile.claude_api.as_ref().map(|api| &api.base_url),
                    "для другой программы или URL создайте новый профиль");
            }
            next.save(&self.data_dir)?;
            let profiles_changed = next.acp_profiles != current.acp_profiles || next.disabled_agents != current.disabled_agents
                || next.acp_agent != current.acp_agent;
            *current = next.clone();
            (next, profiles_changed)
        };
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        self.dispatch_turns(&mut rooms, &mut turns);
        if profiles_changed {
            self.emit(Event::AcpProfilesChanged);
        }
        Ok(next)
    }

    /// Настройка моделей подключения меняется целиком: слияние оставило бы то, что человек убрал.
    pub fn tune_connection(&self, id: AgentId, tuning: agents::tuning::Tunings) -> anyhow::Result<()> {
        let mut current = self.preferences.lock().unwrap();
        let mut next = current.clone();
        let profile = next.acp_profiles.entries.get_mut(&id).context("Подключение не найдено")?;
        if let Some(api) = &mut profile.chat_api { api.generation = None; }
        profile.tuning = tuning;
        next.acp_profiles.validate()?;
        next.save(&self.data_dir)?;
        *current = next;
        drop(current);
        self.emit(Event::AcpProfilesChanged);
        Ok(())
    }

    /// Удаление доступно только для API-подключений. Старые чаты сохраняют ID
    /// получателя до явного выбора другого, чтобы не переслать туда историю случайно.
    pub fn delete_connection(&self, id: AgentId) -> anyhow::Result<()> {
        let removed = {
            let rooms = self.rooms.lock().unwrap();
            let turns = self.turns.lock().unwrap();
            let mut current = self.preferences.lock().unwrap();
            let mut next = current.clone();
            let profile = next.acp_profiles.entries.remove(&id).context("Подключение не найдено")?;
            anyhow::ensure!(profile.chat_api.is_some() || profile.claude_api.is_some(),
                "Этот агент не является подключением модели");
            // Старые версии создавали скрытый профиль инструментов для этого подключения.
            let linked = next.acp_profiles.iter().find_map(|(other, p)| (p.freehand_source == Some(id)).then_some(other));
            let matches = |agent: AgentId| agent == id || Some(agent) == linked;
            anyhow::ensure!(!rooms.values().any(|st| st.running.keys().any(|&a| matches(a))
                    || st.room.queued.iter().any(|&a| matches(a)) || st.room.in_flight.iter().any(|&a| matches(a)))
                && !turns.waiting.iter().any(|&(_, a)| matches(a)),
                "Подключение занято. Остановите ответ или дождитесь его завершения.");
            next.acp_profiles.removed_names.insert(id, profile.name.clone());
            if let Some(other) = linked {
                let tools = next.acp_profiles.entries.remove(&other);
                if let Some(tools) = tools {
                    next.acp_profiles.removed_names.insert(other, tools.name);
                }
            }
            next.disabled_agents.retain(|&a| !matches(a));
            next.project_agent_permissions.retain(|_, rules| {
                rules.retain(|&a, _| !matches(a));
                !rules.is_empty()
            });
            if next.default_target.agent().is_some_and(matches) {
                next.default_target = if next.disabled_agents.contains(&AgentId::Claude) { Target::Codex } else { Target::Claude };
            }
            next.save(&self.data_dir)?;
            *current = next;
            profile
        };
        // Сначала зафиксировать настройки: при ошибке записи ключ должен остаться рабочим.
        if let Some(api) = removed.chat_api { api.forget_key(id); }
        if let Some(api) = removed.claude_api { api.discard_new_key(id); }
        let mut limits = self.limits.lock().unwrap();
        if limits.profiles.remove(&id.name()).is_some() { self.save_limits(&limits); }
        drop(limits);
        self.emit(Event::AcpProfilesChanged);
        Ok(())
    }

    /// Обновляет API-профиль целиком: имя, упоминание, адрес, модель и видимость.
    /// Обычный PATCH настроек намеренно не меняет `base_url`: ключ привязан к адресу,
    /// поэтому сюда приходят только после проверки и сохранения ключа нового адреса.
    /// При смене адреса внешние сессии Claude Code сбрасываются: продолжать их на другом
    /// провайдере нельзя. ID профиля и история MeCode сохраняются.
    pub fn update_api_profile(
        self: &Arc<Self>,
        id: AgentId,
        name: String,
        alias: String,
        api: agents::claude_api::ClaudeApi,
    ) -> anyhow::Result<Preferences> {
        api.validate()?;
        let (next, endpoint_changed) = {
            let mut current = self.preferences.lock().unwrap();
            let endpoint_changed = {
                let profile = current.acp_profiles.get(id).context("профиль Claude Code не найден")?;
                let old = profile.claude_api.as_ref().context("профиль не использует Claude API")?;
                old.gateway_base().ok() != api.gateway_base().ok()
            };
            let mut next = current.clone();
            let profile = next.acp_profiles.entries.get_mut(&id).context("профиль Claude Code не найден")?;
            profile.name = if name.trim().is_empty() { api.provider_name() } else { name };
            profile.alias = alias;
            profile.claude_api = Some(api);
            // Проверка до записи: при конфликте псевдонима или модели файл не меняется.
            next.validate()?;
            next.save(&self.data_dir)?;
            *current = next.clone();
            (next, endpoint_changed)
        };
        if endpoint_changed {
            let mut rooms = self.rooms.lock().unwrap();
            for state in rooms.values_mut() {
                if state.room.sessions.remove(&id).is_some() {
                    let _ = self.store.save_room(&state.room);
                }
            }
        }
        {
            let mut rooms = self.rooms.lock().unwrap();
            let mut turns = self.turns.lock().unwrap();
            self.dispatch_turns(&mut rooms, &mut turns);
        }
        self.emit(Event::AcpProfilesChanged);
        Ok(next)
    }

    /// Задаёт или удаляет (`value == None`) одну переменную среды: общую или проектную.
    pub fn set_env_var(&self, project: Option<&str>, name: &str, value: Option<String>) -> anyhow::Result<()> {
        let mut current = self.preferences.lock().unwrap();
        let mut next = current.clone();
        {
            let vars = match project {
                Some(path) => next.environment.projects.entry(path.to_string()).or_default(),
                None => &mut next.environment.global,
            };
            match value {
                Some(value) => {
                    vars.insert(name.to_string(), value);
                }
                None => {
                    vars.remove(name);
                }
            }
        }
        next.environment.projects.retain(|_, vars| !vars.is_empty());
        next.save(&self.data_dir)?;
        *current = next;
        Ok(())
    }

    pub fn concurrency(&self) -> ConcurrencyStatus {
        let turns = self.turns.lock().unwrap();
        ConcurrencyStatus { running: turns.running, queued: turns.waiting.len() }
    }

    pub fn set_project_permission(&self, workspace: &Path, agent: AgentId, maximum: Option<Permission>) -> anyhow::Result<()> {
        {
            let mut current = self.preferences.lock().unwrap();
            if let Some(maximum) = maximum {
                let caps = Self::provider_capabilities(agent, &current);
                anyhow::ensure!(caps.supports_permission(maximum), "режим не поддерживается адаптером");
            }
            let mut next = current.clone();
            next.set_project_permission(workspace, agent, maximum)?;
            next.save(&self.data_dir)?;
            *current = next;
        }
        self.emit(Event::ProjectPermissionsChanged);
        Ok(())
    }

    /// Что мешает агентам ответить: нет программы или нет входа в выбранный аккаунт.
    pub async fn agents_ready(&self) -> HashMap<AgentId, agents::info::Readiness> {
        let check = async |agent| (agent, agents::info::readiness(agent, self.cli_snapshot(agent).0.agent(agent)).await);
        let (claude, codex) = tokio::join!(check(AgentId::Claude), check(AgentId::Codex));
        [claude, codex].into()
    }

    /// Программа появилась или сменился вход: прежний список моделей больше не годится.
    pub async fn forget_models(&self) {
        for cache in &self.models {
            *cache.lock().await = None;
        }
    }

    /// Cache each provider independently. Never reuse capabilities across CLI profiles.
    pub async fn models(&self) -> Models {
        let (claude,codex) = tokio::join!(self.cli_catalog(AgentId::Claude),self.cli_catalog(AgentId::Codex));
        Models { claude, codex }
    }

    async fn cli_catalog(&self, agent:AgentId) -> Vec<ModelInfo> {
        let mut cache = self.models[usize::from(agent == AgentId::Codex)].lock().await;
        let (cfg, revision, _profile) = self.cli_snapshot(agent);
        if self.accounts.lock().unwrap().signing_in(agent) { return Vec::new(); }
        if let Some((at, owner, m)) = cache.as_ref()
            && *owner == revision && at.elapsed() < MODELS_TTL {
                return m.clone();
            }
        match Adapter::from(agent).models(&cfg).await {
            Ok(list) => {
                if self.accounts.lock().unwrap().revision(agent)==revision {
                    *cache=Some((Instant::now(),revision,list.clone()));
                }
                list
            }
            Err(e) => {
                tracing::warn!("список моделей {}: {e:#}", agent.name());
                if agent == AgentId::Claude {agents::info::claude_models()} else {Vec::new()}
            }
        }
    }

    fn provider_capabilities(id: AgentId, preferences: &Preferences) -> Capabilities {
        let mut caps = Adapter::from(id).capabilities();
        if let Some(profile) = preferences.acp_profiles.get(id) {
            let freehand = profile.launch.bin == agents::freehand::PROFILE;
            caps.models = freehand || profile.claude_api.is_some() || profile.chat_api.is_some();
            if profile.chat_api.is_some() || profile.claude_api.is_some() {
                caps.permissions = vec![Permission::Read, Permission::Edits, Permission::Auto, Permission::Full];
            }
            if freehand {
                caps.permissions = vec![Permission::Read, Permission::Full];
            }
        }
        caps
    }

    pub fn providers(&self) -> Vec<ProviderInfo> {
        let preferences = self.preferences();
        AgentId::ALL.into_iter().chain(preferences.acp_profiles.iter().map(|(id, _)| id)).map(|id| {
            let profile = preferences.acp_profiles.get(id);
            let adapter = Adapter::from(id);
            let freehand = profile.is_some_and(|entry| entry.launch.bin == agents::freehand::PROFILE);
            let chat = profile.and_then(|p| p.chat_api.as_ref());
            let visible_models = profile.and_then(|entry| {
                if let Some(api) = chat { return Some(api.model_ids()); }
                if freehand { Some(entry.launch.args.clone()) }
                else { entry.claude_api.as_ref().map(|api| api.visible_models()) }
            });
            let capabilities = Self::provider_capabilities(id, &preferences);
            ProviderInfo {
                local: chat.map(|api| &api.base_url)
                    .or_else(|| profile.and_then(|p| p.claude_api.as_ref()).map(|api| &api.base_url))
                    .and_then(|base| url::Url::parse(base).ok())
                    .is_some_and(|url| agents::claude_api::ClaudeApi::loopback(&url)),
                id,
                name: profile.map_or_else(|| id.display().into(), |entry| {
                    entry.claude_api.as_ref().map_or_else(|| entry.name.clone(), |api| api.display_name(&entry.name))
                }),
                alias: profile.map_or_else(|| id.name(), |entry| entry.alias.clone()),
                enabled: self.agent_enabled(&preferences, id),
                adapter,
                freehand,
                chat_api: chat.is_some(),
                claude_api: profile.is_some_and(|entry| entry.claude_api.is_some()),
                model_names: chat.map(|api| api.model_names()).unwrap_or_default(),
                model_efforts: chat.zip(profile).map(|(api, p)| api.slider_levels(&p.tuning)).unwrap_or_default(),
                limit: preferences.acp_profiles.limit(id).filter(|limit| limit.requests > 0 || limit.tokens > 0),
                capabilities,
                visible_models,
            }
        }).collect()
    }

    /// Отключённые в настройках агенты и ACP-агент, у которого не задана программа.
    pub fn disabled_agents(&self, preferences: &Preferences) -> Vec<AgentId> {
        let mut disabled = preferences.disabled_agents.clone();
        for agent in std::iter::once(AgentId::Acp).chain(preferences.acp_profiles.iter().map(|(id, _)| id)) {
            if !self.agent_enabled(preferences, agent) && !disabled.contains(&agent) {
                disabled.push(agent);
            }
        }
        disabled
    }

    pub(crate) fn agent_enabled(&self, preferences: &Preferences, agent: AgentId) -> bool {
        !preferences.disabled_agents.contains(&agent) && match agent {
            AgentId::Acp => !preferences.acp_agent.bin.trim().is_empty() || !self.cfg.acp.bin.trim().is_empty(),
            AgentId::AcpProfile(_) => preferences.acp_profiles.get(agent)
                .is_some_and(|profile| !profile.archived && profile.freehand_source.is_none()),
            _ => true,
        }
    }

    pub(crate) fn check_profile(&self, agent: AgentId) -> anyhow::Result<()> {
        if matches!(agent, AgentId::AcpProfile(_)) {
            anyhow::ensure!(self.preferences.lock().unwrap().acp_profiles.get(agent).is_some(), "профиль ACP не найден");
        }
        Ok(())
    }

    pub(crate) fn effective_config_for(&self, preferences: &Preferences, agent: AgentId) -> Config {
        if matches!(agent, AgentId::Codex | AgentId::Claude) { return self.cli_snapshot(agent).0; }
        let mut cfg = self.cfg.clone();
        let launch = match agent {
            AgentId::Acp if !preferences.acp_agent.bin.trim().is_empty() => Some(&preferences.acp_agent),
            AgentId::AcpProfile(_) => preferences.acp_profiles.get(agent).map(|profile| &profile.launch),
            _ => None,
        };
        if let Some(launch) = launch {
            cfg.acp.bin = launch.bin.trim().to_string();
            cfg.acp.extra_args = launch.args.clone();
        }
        cfg
    }

    pub fn limits(&self) -> AllLimits {
        let mut all = self.limits.lock().unwrap().clone();
        // Учтённый локально расход по API-профилям всегда пересчитывается из журнала:
        // это наши измерения, а не данные провайдера, и они не устаревают.
        if !all.profiles.is_empty() {
            let path = self.data_dir.join("tokens.jsonl");
            // Ключи принадлежат отдельному снимку, чтобы обновлять карточки на месте.
            let ids: Vec<_> = all.profiles.keys().cloned().collect();
            for (id, usage) in crate::tokens::by_profile(&path, ids.iter().map(String::as_str)) {
                if let Some(limits) = all.profiles.get_mut(id) { limits.accounted = Some(usage); }
            }
        }
        all
    }

    pub fn accounted_usage(&self, profile: &str) -> crate::tokens::AccountedUsage {
        crate::tokens::by_profile(&self.data_dir.join("tokens.jsonl"), std::iter::once(profile))
            .remove(profile).unwrap_or_default()
    }

    fn save_limits(&self, all: &AllLimits) {
        let tmp = self.data_dir.join("limits.json.tmp");
        let save = || -> anyhow::Result<()> {
            std::fs::write(&tmp, serde_json::to_vec_pretty(all)?)?;
            std::fs::rename(&tmp, self.data_dir.join("limits.json"))?;
            Ok(())
        };
        if let Err(error) = save() { tracing::warn!("Не удалось сохранить лимиты: {error}"); }
    }

    fn set_limits(&self, agent: AgentId, l: Limits) {
        let mut all = self.limits.lock().unwrap();
        if let AgentId::AcpProfile(_) = agent {
            let key = agent.name();
            let old = all.profiles.get(&key).cloned();
            if old.as_ref().is_some_and(|old| old.updated_at > l.updated_at) {
                return;
            }
            // Пояснение и учтённый расход не приходят от провайдера — сохраняем известные.
            let plan = l.plan.or_else(|| old.as_ref().and_then(|old| old.plan.clone()));
            let account = l.account.or_else(|| old.as_ref().and_then(|old| old.account.clone()));
            let note = l.note.or_else(|| old.as_ref().and_then(|old| old.note.clone()));
            let accounted = l.accounted.or_else(|| old.as_ref().and_then(|old| old.accounted.clone()));
            let limits = Limits { plan, account, note, accounted, error: None, ..l };
            all.profiles.insert(key, limits.clone());
            self.save_limits(&all);
            self.emit(Event::Limits { agent, limits });
            return;
        }
        let slot = match agent {
            AgentId::Claude => &mut all.claude,
            AgentId::Codex => &mut all.codex,
            // Протокол ACP не сообщает лимиты подписки; профили обработаны выше.
            AgentId::Acp | AgentId::AcpProfile(_) => return,
        };
        if slot.as_ref().is_some_and(|old| old.updated_at > l.updated_at) {
            return;
        }
        // У Claude план приходит не в каждом событии — сохраняем известный.
        let plan = l.plan.or_else(|| slot.as_ref().and_then(|old| old.plan.clone()));
        let account = l.account.or_else(|| slot.as_ref().and_then(|old| old.account.clone()));
        let note = l.note.or_else(|| slot.as_ref().and_then(|old| old.note.clone()));
        let limits = Limits { plan, account, note, error: None, ..l };
        *slot = Some(limits.clone());
        self.save_limits(&all);
        self.emit(Event::Limits { agent, limits });
    }

    /// Сохраняет причину неудачного обновления, не трогая прежние данные и время.
    fn mark_limit_error(&self, agent: AgentId, reason: &str) {
        let mut all = self.limits.lock().unwrap();
        if let AgentId::AcpProfile(_) = agent {
            let key = agent.name();
            let Some(old) = all.profiles.get(&key).cloned() else { return };
            let limits = Limits { error: Some(reason.to_owned()), ..old };
            all.profiles.insert(key, limits.clone());
            self.save_limits(&all);
            self.emit(Event::Limits { agent, limits });
            return;
        }
        let slot = match agent {
            AgentId::Claude => &mut all.claude,
            AgentId::Codex => &mut all.codex,
            AgentId::Acp | AgentId::AcpProfile(_) => return,
        };
        let Some(old) = slot.as_ref() else { return };
        let limits = Limits { error: Some(reason.to_owned()), ..old.clone() };
        *slot = Some(limits.clone());
        self.save_limits(&all);
        self.emit(Event::Limits { agent, limits });
    }

    /// Обновляет лимиты. Codex — бесплатно; Claude — только если `claude == true`
    /// (это крошечный запрос к модели).
    pub async fn refresh_limits(&self, claude: bool) -> LimitsRefresh {
        self.refresh_limits_for(claude, true).await
    }

    /// Обновляет выбранных провайдеров: лишние запросы не тратят квоту.
    pub async fn refresh_limits_for(&self, claude: bool, codex: bool) -> LimitsRefresh {
        self.refresh_limits_sel(claude, codex, None).await
    }

    /// Обновляет выбранных провайдеров и, если задан, конкретный API-профиль.
    /// Профиль опрашивается по документированному `GET /v1/models`: это проверка
    /// ключа и связи, квоту провайдер через API не отдаёт.
    pub async fn refresh_limits_sel(&self, claude: bool, codex: bool, profile: Option<AgentId>) -> LimitsRefresh {
        let requested = Instant::now();
        let profile_error = async {
            match profile {
                Some(agent) if matches!(agent, AgentId::AcpProfile(_)) => self.refresh_profile_limits(agent).await,
                _ => None,
            }
        };
        let ((codex_error, claude_error), profile_error) = tokio::join!(
            async {
                tokio::join!(
                    async {
                        if codex {
                            self.refresh_provider(AgentId::Codex, requested).await
                        } else {
                            None
                        }
                    },
                    async {
                        if claude {
                            self.refresh_provider(AgentId::Claude, requested).await
                        } else {
                            None
                        }
                    }
                )
            },
            profile_error
        );
        let mut failed: Vec<AgentId> = [
            (AgentId::Claude, claude && claude_error.is_some()),
            (AgentId::Codex, codex && codex_error.is_some()),
        ]
        .into_iter()
        .filter_map(|(agent, failed)| failed.then_some(agent))
        .collect();
        if let (Some(agent), Some(_)) = (profile, profile_error.as_ref()) {
            failed.push(agent);
        }
        LimitsRefresh { limits: self.limits(), failed }
    }

    /// Проверяет ключ и обновляет карточку лимитов профиля по документированному
    /// API провайдера. Возвращает причину ошибки, не раскрывая ключ.
    async fn refresh_profile_limits(&self, agent: AgentId) -> Option<String> {
        let (api, provider) = {
            let preferences = self.preferences.lock().unwrap();
            let profile = preferences.acp_profiles.get(agent)?;
            let api = profile.claude_api.clone()?;
            let provider = api.display_name(&profile.name);
            (api, provider)
        };
        let accounted = self.accounted_usage(&agent.name());
        let key = match api.load_key(agent) {
            Ok(key) => key,
            Err(failure) => {
                let reason = format!("{failure:#}");
                self.mark_limit_error(agent, &reason);
                return Some(reason);
            }
        };
        let base = |note: String, provider_limit: Option<ProviderLimit>| Limits {
            plan: None,
            error: None,
            note: Some(note),
            accounted: Some(accounted.clone()),
            provider: provider_limit,
            account: None,
            windows: Vec::new(),
            updated_at: Utc::now(),
        };
        let result = match api.limits_kind() {
            crate::agents::claude_api::LimitsKind::OpenRouter => match api.openrouter_key(&key).await {
                Ok(info) => Ok(base(
                    "Денежный лимит ключа OpenRouter (не токены).".into(),
                    Some(ProviderLimit {
                        kind: "key".into(),
                        currency: Some("USD".into()),
                        limit: info.limit,
                        remaining: info.remaining,
                        used: info.used,
                        reset_label: info.reset,
                        resets_at: info.resets_at.and_then(|seconds| chrono::DateTime::<Utc>::from_timestamp(seconds, 0)),
                    }),
                )),
                Err(reason) => Err(reason),
            },
            crate::agents::claude_api::LimitsKind::DeepSeek => match api.deepseek_balance(&key).await {
                Ok(balance) => Ok(base(
                    format!(
                        "Баланс аккаунта DeepSeek, не квота. Пополнено {:.2}, бонусы {:.2}.{}",
                        balance.topped_up,
                        balance.granted,
                        if balance.available { "" } else { " Недостаточно средств для запросов." }
                    ),
                    Some(ProviderLimit {
                        kind: "balance".into(),
                        currency: Some(balance.currency),
                        limit: None,
                        remaining: Some(balance.total),
                        used: None,
                        reset_label: None,
                        resets_at: None,
                    }),
                )),
                Err(reason) => Err(reason),
            },
            _ => match api.probe(&key).await {
                Ok(()) => Ok(base(
                    format!("{provider} не сообщает квоту, баланс и период сброса через API; ниже — расход, учтённый Mecode."),
                    None,
                )),
                Err(reason) => Err(reason),
            },
        };
        match result {
            Ok(limits) => {
                self.set_limits(agent, limits);
                None
            }
            Err(reason) => {
                // Ошибка не стирает прежние данные и время успешной проверки.
                self.mark_limit_error(agent, &reason);
                Some(reason)
            }
        }
    }

    pub async fn poll_limits(self: Arc<Self>) {
        let first = tokio::time::Instant::now() + LIMITS_REFRESH_INTERVAL;
        let mut ticks = tokio::time::interval_at(first, LIMITS_REFRESH_INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            self.refresh_limits(true).await;
            // Запасные — по одному и только бесплатно: без них неизвестно, куда перейти, когда активный кончится.
            for agent in [AgentId::Codex, AgentId::Claude] { self.refresh_spares(agent, 1, true).await; }
        }
    }

    async fn refresh_provider(&self, agent: AgentId, requested: Instant) -> Option<String> {
        let state = match agent {
            AgentId::Claude => &self.claude_refresh,
            AgentId::Codex => &self.codex_refresh,
            AgentId::Acp | AgentId::AcpProfile(_) => return None,
        };
        let mut last = state.lock().await;
        // Запросы, начавшиеся до завершения текущей проверки, получают её результат.
        if let Some((completed, cached)) = last.as_ref()
            && *completed >= requested {
                return cached.clone();
            }
        let probe_dir = self.data_dir.join("probe");
        if agent == AgentId::Claude {
            let _ = std::fs::create_dir_all(&probe_dir);
        }
        let (cfg, revision, _profile) = self.cli_snapshot(agent);
        if self.accounts.lock().unwrap().signing_in(agent) { return Some("Дождитесь завершения входа.".into()); }
        let result = match known_limits(&self.data_dir, &self.active_account(agent)) {
            Some(reply) => reply,
            None => Adapter::from(agent).limits(&cfg, &probe_dir, false).await,
        };
        let accounts = self.accounts.lock().unwrap();
        if accounts.revision(agent) != revision { return None; }
        let error = match result {
            Ok(limits) => {
                self.set_limits(agent, limits);
                None
            }
            Err(failure) => {
                let message = format!("{failure:#}");
                tracing::warn!("лимиты {}: {message}", agent.name());
                self.mark_limit_error(agent, &message);
                Some(message)
            }
        };
        *last = Some((Instant::now(), error.clone()));
        error
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    pub(crate) fn emit(&self, ev: Event) {
        let change = self.note_shtab_event(&ev);
        let _ = self.tx.send(ev);
        if let Some(revision) = change {
            let _ = self.tx.send(Event::ShtabChanged { revision });
        }
    }
}

mod accounts;
mod after_limit;
mod auto_pick;
mod canvas;
mod changes;
mod shtab;
mod shtab_drive;
mod desk_turns;
mod shared;
mod shtab_mcp;
pub mod talk;
mod handoff;
mod handover;
mod recall;
mod login_link;
mod claude_prompt;
mod codex_prompt;
mod commands;
mod compaction;
mod cycle;
mod computer;
mod code_tools;
mod context;
mod context_report;
mod pair;
mod persistent;
pub mod console;
mod prompts;
mod replay;
mod reports;
mod rooms;
mod cache;
pub mod history;
mod recovery;
mod turn_changes;
mod turns;

/// Тесты подставляют остаток сами: настоящие CLI они не запускают.
#[cfg(not(test))]
fn known_limits(_: &Path, _: &str) -> Option<anyhow::Result<Limits>> { None }

#[cfg(test)]
mod tests;
#[cfg(test)]
use accounts::tests::measured as known_limits;

pub use canvas::{BoardDraft, CanvasView, LastWord, LinkedWire};
pub use cycle::GoalChecker;
pub use computer::{Answer as ComputerAnswer, ComputerAsk, ComputerHolder, ComputerView};
pub(crate) use computer::CodexQuestions;
pub use handover::{TeamStarter, TeamState};
pub use replay::Replay;
pub use prompts::SendOptions;

pub(crate) use prompts::*;
