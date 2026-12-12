//! Оркестратор общего чата.
//!
//! Как это работает:
//! - У каждого агента своя сессия CLI. В каждый ход он получает только те сообщения чата,
//!   которых ещё не видел (курсор `room.cursors`), с подписью автора: `[user]`, `[codex]`…
//! - Сообщение пользователя будит агентов по @упоминанию, иначе — по `default_target` комнаты.
//! - Ответ агента с `@другой` будит другого агента. Цепочка без участия пользователя
//!   ограничена `max_agent_hops`, чтобы агенты не переписывались бесконечно.
//! - Если агент занят, новые сообщения для него копятся, и он отвечает сразу после текущего хода.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::agents::info::ModelInfo;
use crate::agents::{self, Adapter, AgentEvent, Capabilities, TurnSpec};
use crate::config::Config;
use crate::model::{
    AgentId, AgentSettings, Attachment, Author, ContextUsage, Event, Limits, Message, MessageKind, Permission, ProviderLimit, Room,
    SavedPrompt, Target,
};
use crate::preferences::Preferences;
use crate::router;
use crate::store::Store;

/// Комната для списка в интерфейсе: данные + кто сейчас работает.
#[derive(Clone, Debug, Serialize)]
pub struct RoomView {
    #[serde(flatten)]
    pub room: Room,
    pub busy: Vec<AgentId>,
    pub queued: Vec<AgentId>,
    pub project_permissions: BTreeMap<AgentId, Permission>,
}

struct RoomState {
    room: Room,
    messages: Vec<Message>,
    running: HashMap<AgentId, CancellationToken>,
    /// Сколько раз подряд агенты разбудили друг друга после последнего сообщения пользователя.
    hops: u32,
    /// Загруженные, но ещё не отправленные вложения.
    uploads: HashMap<String, Attachment>,
    workflow_turn: Option<WorkflowSignals>,
    /// ID выполняющегося запуска по агенту: журнал связывает старт и завершение.
    run_ids: HashMap<AgentId, String>,
    /// Повтор, ожидающий очереди: агент → запуск, который повторяют.
    retry: HashMap<AgentId, String>,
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
}

impl RoomState {
    fn next_seq(&self) -> u64 {
        self.messages.last().map_or(1, |m| m.seq + 1)
    }

    fn view(&self, turns: &TurnQueue, preferences: &Preferences) -> RoomView {
        let mut busy: Vec<AgentId> = self.running.keys().copied().collect();
        busy.sort_by_key(|a| a.name());
        let queued = turns.waiting.iter()
            .filter_map(|(id, agent)| (id == &self.room.id).then_some(*agent))
            .collect();
        let project_permissions = preferences.project_permissions(&self.room.workspace);
        RoomView { room: self.room.clone(), busy, queued, project_permissions }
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
    pub id: AgentId,
    pub name: String,
    pub alias: String,
    pub enabled: bool,
    pub adapter: Adapter,
    pub capabilities: Capabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_models: Option<Vec<String>>,
}

/// Последние известные лимиты подписок и учтённый расход API-профилей.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AllLimits {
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
struct TurnQueue {
    running: usize,
    waiting: VecDeque<(String, AgentId)>,
}

impl TurnQueue {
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
const LIMITS_REFRESH_INTERVAL: Duration = Duration::from_secs(15 * 60);

pub struct Hub {
    cfg: Config,
    preferences: Mutex<Preferences>,
    data_dir: PathBuf,
    store: Store,
    rooms: Mutex<HashMap<String, RoomState>>,
    // Когда нужны оба замка, сперва берём rooms, затем turns.
    turns: Mutex<TurnQueue>,
    limits: Mutex<AllLimits>,
    claude_refresh: tokio::sync::Mutex<Option<(Instant, Option<String>)>>,
    codex_refresh: tokio::sync::Mutex<Option<(Instant, Option<String>)>>,
    codex_servers: agents::codex_server::Pool,
    models: tokio::sync::Mutex<Option<(Instant, Models)>>,
    tx: broadcast::Sender<Event>,
    prompts_lock: Mutex<()>,
    /// Действующие запуски Code Mode: ID → отмена дерева процессов.
    code_runs: Mutex<HashMap<String, CancellationToken>>,
    /// Журнал вызовов Code Mode: сохранённые записи и выполняющиеся сейчас.
    code_records: Mutex<Vec<crate::code_mode::CodeRunRecord>>,
    /// Журнал запусков агентов: последние записи по всем чатам.
    runs: Mutex<Vec<crate::runs::RunRecord>>,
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
        if let Err(error) = data_lock.try_lock() {
            match error {
                std::fs::TryLockError::WouldBlock => {
                    bail!("Mecode уже запущен с этой папкой данных ({}). Закройте другой экземпляр.", data_dir.display())
                }
                std::fs::TryLockError::Error(error) => return Err(error).context("не удалось заблокировать папку данных"),
            }
        }
        let preferences = Preferences::load(data_dir, &cfg)?;
        let mut rooms = HashMap::new();
        for (mut room, messages) in store.load_rooms()? {
            // Чаты из старых версий: дописываем настройки агентов по умолчанию.
            for a in AgentId::ALL {
                room.agents.entry(a).or_insert_with(|| preferences.agent_defaults.get(a).clone());
            }
            rooms.insert(
                room.id.clone(),
                RoomState { room, messages, running: HashMap::new(), hops: 0, uploads: HashMap::new(), workflow_turn: None, run_ids: HashMap::new(), retry: HashMap::new() },
            );
        }
        let mut limits: AllLimits = std::fs::read_to_string(data_dir.join("limits.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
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
        // В памяти держим только свежие записи журнала.
        let extra = code_records.len().saturating_sub(200);
        code_records.drain(..extra);
        Ok(Arc::new(Self {
            cfg,
            preferences: Mutex::new(preferences),
            data_dir: data_dir.to_path_buf(),
            store,
            rooms: Mutex::new(rooms),
            turns: Mutex::new(TurnQueue::default()),
            limits: Mutex::new(limits),
            claude_refresh: tokio::sync::Mutex::new(None),
            codex_refresh: tokio::sync::Mutex::new(None),
            codex_servers: agents::codex_server::Pool::default(),
            models: tokio::sync::Mutex::new(None),
            prompts_lock: Mutex::new(()),
            code_runs: Mutex::new(HashMap::new()),
            code_records: Mutex::new(code_records),
            runs: Mutex::new(runs),
            automations: crate::automations::AutomationStore::new(data_dir.join("automations.json")),
            tx,
            _data_lock: data_lock,
        }))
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
            // Re-queue agents that were persisted as queued (not yet started).
            // Do NOT clear room.queued here — dispatch_turns will remove agents
            // as they start. Keeping them persisted lets a second restart recover
            // anyone still waiting after the first dispatch.
            for &agent in st.room.queued.iter().filter(|&&a| self.agent_enabled(&preferences, a)) {
                self.queue_turn(&mut turns, &st.room.id, agent);
            }
            let _ = self.store.save_room(&st.room);
            if !agents.is_empty() {
                let names = agents.iter().map(|a| a.name()).collect::<Vec<_>>().join(", ");
                if resume {
                    self.push(st, Author::System, MessageKind::Chat, format!("Работа ({names}) была прервана перезапуском Mecode. Продолжи с того места, где остановился."));
                    st.hops = 0;
                    for agent in agents {
                        self.queue_turn(&mut turns, &st.room.id, agent);
                    }
                } else {
                    self.push(st, Author::System, MessageKind::Chat, format!("Ход ({names}) был прерван перезапуском Mecode."));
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
            let last = st.messages.last().map_or(st.room.created, |m| m.ts);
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
                    self.emit(Event::RoomUpdated { room: st.room.clone() });
                }
            }
        }
        for id in remove {
            if let Some(st) = rooms.remove(&id) {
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
            self.apply_retention();
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Каталог данных: здесь сервер хранит и службы доступа (например, устройства).
    pub fn data_dir(&self) -> &std::path::Path {
        &self.data_dir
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
            for (id, profile) in current.acp_profiles.iter() {
                let updated = next.acp_profiles.get(id).context("архивируйте профиль ACP, чтобы сохранить его имя в истории")?;
                anyhow::ensure!(updated.launch == profile.launch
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
        if let Some(maximum) = maximum {
            anyhow::ensure!(Adapter::from(agent).capabilities().supports_permission(maximum), "режим не поддерживается адаптером");
        }
        {
            let mut current = self.preferences.lock().unwrap();
            let mut next = current.clone();
            next.set_project_permission(workspace, agent, maximum)?;
            next.save(&self.data_dir)?;
            *current = next;
        }
        self.emit(Event::ProjectPermissionsChanged);
        Ok(())
    }

    /// Модели Claude (псевдонимы) и Codex (из `codex app-server`, кэш 10 минут).
    pub async fn models(&self) -> Models {
        let mut cache = self.models.lock().await;
        if let Some((at, m)) = cache.as_ref() {
            if at.elapsed() < MODELS_TTL {
                return m.clone();
            }
        }
        let codex = match Adapter::Codex.models(&self.cfg).await {
            Ok(list) => list,
            Err(e) => {
                tracing::warn!("список моделей Codex: {e:#}");
                Vec::new()
            }
        };
        let m = Models { claude: Adapter::Claude.models(&self.cfg).await.unwrap_or_default(), codex };
        if !m.codex.is_empty() {
            *cache = Some((Instant::now(), m.clone()));
        }
        m
    }

    pub fn providers(&self) -> Vec<ProviderInfo> {
        let preferences = self.preferences();
        AgentId::ALL.into_iter().chain(preferences.acp_profiles.iter().map(|(id, _)| id)).map(|id| {
            let profile = preferences.acp_profiles.get(id);
            let adapter = Adapter::from(id);
            let visible_models = profile.and_then(|entry| entry.claude_api.as_ref()).map(|api| api.visible_models());
            let mut capabilities = adapter.capabilities();
            capabilities.models |= visible_models.is_some();
            ProviderInfo {
                id,
                name: profile.map_or_else(|| id.display().into(), |entry| {
                    entry.claude_api.as_ref().map_or_else(|| entry.name.clone(), |api| api.display_name(&entry.name))
                }),
                alias: profile.map_or_else(|| id.name(), |entry| entry.alias.clone()),
                enabled: self.agent_enabled(&preferences, id),
                adapter,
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

    fn agent_enabled(&self, preferences: &Preferences, agent: AgentId) -> bool {
        !preferences.disabled_agents.contains(&agent) && match agent {
            AgentId::Acp => !preferences.acp_agent.bin.trim().is_empty() || !self.cfg.acp.bin.trim().is_empty(),
            AgentId::AcpProfile(_) => preferences.acp_profiles.get(agent).is_some_and(|profile| !profile.archived),
            _ => true,
        }
    }

    fn check_profile(&self, agent: AgentId) -> anyhow::Result<()> {
        if matches!(agent, AgentId::AcpProfile(_)) {
            anyhow::ensure!(self.preferences.lock().unwrap().acp_profiles.get(agent).is_some(), "профиль ACP не найден");
        }
        Ok(())
    }

    fn effective_config_for(&self, preferences: &Preferences, agent: AgentId) -> Config {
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
            let entries = crate::tokens::read_usage(
                &self.data_dir.join("tokens.jsonl"),
                None,
                usize::MAX,
            );
            for (id, limits) in all.profiles.iter_mut() {
                limits.accounted = Some(self.accounted_from(&entries, id));
            }
        }
        all
    }

    fn accounted_from(&self, entries: &[crate::tokens::TokenUsage], profile: &str) -> crate::tokens::AccountedUsage {
        crate::tokens::AccountedUsage::from_entries(entries.iter().filter(|entry| {
            entry.profile.as_deref() == Some(profile) || entry.agent.name() == profile
        }))
    }

    pub fn accounted_usage(&self, profile: &str) -> crate::tokens::AccountedUsage {
        let entries = crate::tokens::read_usage(&self.data_dir.join("tokens.jsonl"), None, usize::MAX);
        self.accounted_from(&entries, profile)
    }

    fn save_limits(&self, all: &AllLimits) {
        if let Ok(s) = serde_json::to_string_pretty(all) {
            let _ = std::fs::write(self.data_dir.join("limits.json"), s);
        }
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

    pub async fn poll_limits(&self) {
        let first = tokio::time::Instant::now() + LIMITS_REFRESH_INTERVAL;
        let mut ticks = tokio::time::interval_at(first, LIMITS_REFRESH_INTERVAL);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            self.refresh_limits(true).await;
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
        if let Some((completed, cached)) = last.as_ref() {
            if *completed >= requested {
                return cached.clone();
            }
        }
        let probe_dir = self.data_dir.join("probe");
        if agent == AgentId::Claude {
            let _ = std::fs::create_dir_all(&probe_dir);
        }
        let result = Adapter::from(agent).limits(&self.cfg, &probe_dir).await;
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

    /// Меняет модель, рассуждение и разрешения агента в чате. Действует со следующего хода.
    pub fn set_agent(&self, room_id: &str, agent: AgentId, settings: AgentSettings) -> anyhow::Result<Room> {
        self.check_profile(agent)?;
        settings.validate()?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let mut room = st.room.clone();
        room.agents.insert(agent, settings);
        self.store.save_room(&room)?;
        st.room = room.clone();
        self.emit(Event::RoomUpdated { room: room.clone() });
        Ok(room)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }

    fn emit(&self, ev: Event) {
        let _ = self.tx.send(ev);
    }

    pub fn list_rooms(&self) -> Vec<RoomView> {
        let rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        let preferences = self.preferences();
        let mut out: Vec<RoomView> = rooms.values().map(|st| st.view(&turns, &preferences)).collect();
        out.sort_by_key(|r| std::cmp::Reverse(r.room.created));
        out
    }

    pub fn room(&self, room_id: &str) -> anyhow::Result<RoomView> {
        let rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        Ok(rooms.get(room_id).context("комната не найдена")?.view(&turns, &self.preferences()))
    }

    /// Недавние сообщения пользователя из всех чатов: новые первыми, без повторов.
    pub fn recent_user_prompts(&self, limit: usize) -> Vec<RecentPrompt> {
        let rooms = self.rooms.lock().unwrap();
        let mut all: Vec<RecentPrompt> = rooms
            .values()
            .flat_map(|state| {
                state
                    .messages
                    .iter()
                    .filter(|m| m.author == Author::User && m.kind == MessageKind::Chat && !m.text.trim().is_empty())
                    .map(|m| RecentPrompt { text: m.text.trim().chars().take(4000).collect(), room_title: state.room.title.clone(), ts: m.ts })
            })
            .collect();
        all.sort_by(|a, b| b.ts.cmp(&a.ts));
        let mut seen = std::collections::HashSet::new();
        all.retain(|prompt| seen.insert(prompt.text.clone()));
        all.truncate(limit);
        all
    }

    pub fn messages(&self, room_id: &str) -> anyhow::Result<Vec<Message>> {
        let rooms = self.rooms.lock().unwrap();
        Ok(rooms.get(room_id).context("комната не найдена")?.messages.clone())
    }

    pub fn search_messages(&self, query: &str) -> anyhow::Result<Vec<MessageMatch>> {
        let query = query.trim();
        anyhow::ensure!((2..=200).contains(&query.chars().count()), "Введите от 2 до 200 символов");
        let query = query.to_lowercase();
        let rooms = self.rooms.lock().unwrap();
        let mut matches = Vec::new();
        for state in rooms.values() {
            let room_matches = state.messages.iter().rev().filter_map(|message| {
                if message.kind != MessageKind::Chat {
                    return None;
                }
                let (line, around) = message.text.lines().find_map(|line| {
                    let lowercase = line.to_lowercase();
                    let offset = lowercase.find(&query)?;
                    Some((line, lowercase[..offset].chars().count()))
                })?;
                let start = around.saturating_sub(45);
                let mut chars = line.chars().skip(start);
                let fragment: String = chars.by_ref().take(240).collect();
                let excerpt = format!("{}{fragment}{}", if start == 0 { "" } else { "…" }, if chars.next().is_some() { "…" } else { "" });
                Some(MessageMatch {
                    room_id: state.room.id.clone(),
                    room_title: state.room.title.clone(),
                    seq: message.seq,
                    author: message.author,
                    ts: message.ts,
                    excerpt,
                })
            }).take(50);
            matches.extend(room_matches);
        }
        matches.sort_unstable_by(|a, b| b.ts.cmp(&a.ts).then_with(|| b.seq.cmp(&a.seq)).then_with(|| a.room_id.cmp(&b.room_id)));
        matches.truncate(50);
        Ok(matches)
    }

    pub fn create_room(&self, title: &str, workspace: &str) -> anyhow::Result<Room> {
        self.insert_room(self.new_room(title, PathBuf::from(workspace.trim()))?)
    }

    pub fn create_quick_room(&self, workspace: &str, reuse_empty: Option<&str>) -> anyhow::Result<Room> {
        let workspace = if workspace.trim().is_empty() {
            let workspace = self.data_dir.join("workspace");
            std::fs::create_dir_all(&workspace)?;
            workspace
        } else {
            PathBuf::from(workspace.trim())
        };
        let mut room = self.new_room("", workspace)?;
        room.title = "Новый чат".into();
        room.title_from_first_message = true;
        if let Some(id) = reuse_empty {
            let mut rooms = self.rooms.lock().unwrap();
            if let Some(state) = rooms.get_mut(id)
                && state.room.title_from_first_message
                && !state.room.workflow
                && !state.room.archived
                && state.messages.is_empty()
                && state.running.is_empty()
                && state.room.sessions.is_empty()
                && state.uploads.is_empty()
            {
                let mut updated = state.room.clone();
                updated.workspace = room.workspace;
                self.store.save_room(&updated)?;
                state.room = updated.clone();
                self.emit(Event::RoomUpdated { room: updated.clone() });
                return Ok(updated);
            }
        }
        self.insert_room(room)
    }

    pub fn create_workspace_fork(&self, source_id: &str, workspace: PathBuf) -> anyhow::Result<Room> {
        let source = self.room(source_id)?.room;
        let mut room = self.new_room("", workspace)?;
        room.title = "Новый чат".into();
        room.title_from_first_message = true;
        room.parent_id = Some(source.id);
        room.agents = source.agents;
        room.default_target = source.default_target;
        self.insert_room(room)
    }

    pub fn room_storage_path(&self, room_id: &str) -> anyhow::Result<PathBuf> {
        anyhow::ensure!(!room_id.is_empty() && room_id.bytes().all(|byte| byte.is_ascii_alphanumeric()), "некорректный id чата");
        self.room(room_id)?;
        Ok(self.data_dir.join("rooms").join(room_id))
    }

    pub fn set_room_parent(&self, room_id: &str, parent_id: Option<String>) -> anyhow::Result<Room> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut visited = std::collections::HashSet::new();
        let mut next = parent_id.as_deref();
        while let Some(id) = next {
            anyhow::ensure!(id != room_id && visited.insert(id), "эта связь создаст цикл между чатами");
            let Some(parent) = rooms.get(id) else {
                anyhow::ensure!(Some(id) != parent_id.as_deref(), "родительский чат не найден");
                break;
            };
            next = parent.room.parent_id.as_deref();
        }
        let state = rooms.get_mut(room_id).context("чат не найден")?;
        let mut room = state.room.clone();
        room.parent_id = parent_id;
        self.store.save_room(&room)?;
        state.room = room.clone();
        self.emit(Event::RoomUpdated { room: room.clone() });
        Ok(room)
    }

    #[cfg(test)]
    fn set_agent_session_for_test(&self, room_id: &str, agent: AgentId, session: &str) {
        let mut rooms = self.rooms.lock().unwrap();
        if let Some(state) = rooms.get_mut(room_id) {
            state.room.sessions.insert(agent, session.to_string());
        }
    }

    /// Переносит чат в другую папку (проект). Работающий ход или очередь мешают переносу.
    pub fn set_room_workspace(&self, room_id: &str, workspace: PathBuf) -> anyhow::Result<Room> {
        anyhow::ensure!(workspace.is_dir(), "папка проекта не найдена");
        let workspace = workspace.canonicalize().context("не удалось открыть папку проекта")?;
        let mut rooms = self.rooms.lock().unwrap();
        let turns = self.turns.lock().unwrap();
        let state = rooms.get_mut(room_id).context("чат не найден")?;
        anyhow::ensure!(!state.room.workflow, "чат сценария перенести нельзя");
        anyhow::ensure!(
            state.running.is_empty() && !turns.waiting.iter().any(|(id, _)| id == room_id),
            "остановите агентов перед переносом чата"
        );
        let mut room = state.room.clone();
        if room.workspace == workspace {
            return Ok(room);
        }
        room.workspace = workspace;
        // Сессии Claude Code хранятся по папке: в новом проекте он получит историю чата заново.
        let keep = |agent: &AgentId| *agent == AgentId::Codex;
        room.sessions.retain(|agent, _| keep(agent));
        room.cursors.retain(|agent, _| keep(agent));
        self.store.save_room(&room)?;
        state.room = room.clone();
        self.emit(Event::RoomUpdated { room: room.clone() });
        Ok(room)
    }

    pub fn create_workflow_room(&self, title: &str, source_id: &str, agent: AgentId) -> anyhow::Result<Room> {
        self.check_profile(agent)?;
        let source = self.room(source_id)?.room;
        let mut room = self.new_room(title, source.workspace)?;
        room.parent_id = Some(source.id);
        room.workflow = true;
        room.agents = source.agents;
        room.default_target = agent.into();
        self.insert_room(room)
    }

    fn new_room(&self, title: &str, workspace: PathBuf) -> anyhow::Result<Room> {
        if !workspace.is_dir() {
            bail!("папка не найдена: {}", workspace.display());
        }
        let auto_title = title.trim().is_empty();
        let title = match title.trim() {
            "" => workspace.file_name().map_or("Новый чат".into(), |n| n.to_string_lossy().into_owned()),
            t => t.to_string(),
        };
        let preferences = self.preferences();
        Ok(Room {
            id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(),
            title,
            parent_id: None,
            auto_title,
            title_from_first_message: false,
            archived: false,
            archived_at: None,
            in_flight: Vec::new(),
            queued: Vec::new(),
            workflow: false,
            workspace,
            created: Utc::now(),
            default_target: preferences.default_target,
            sessions: HashMap::new(),
            cursors: HashMap::new(),
            agents: AgentId::ALL.into_iter().chain(preferences.acp_profiles.iter().map(|(id, _)| id))
                .map(|a| (a, preferences.agent_defaults.get(a).clone())).collect(),
            context: HashMap::new(),
            compact: None,
            branch: None,
        })
    }

    fn insert_room(&self, room: Room) -> anyhow::Result<Room> {
        self.store.save_room(&room)?;
        let state = RoomState {
            room: room.clone(),
            messages: Vec::new(),
            running: HashMap::new(),
            hops: 0,
            uploads: HashMap::new(),
            workflow_turn: None,
            run_ids: HashMap::new(),
            retry: HashMap::new(),
        };
        self.rooms.lock().unwrap().insert(room.id.clone(), state);
        self.emit(Event::RoomUpdated { room: room.clone() });
        Ok(room)
    }

    pub fn set_target(&self, room_id: &str, target: Target) -> anyhow::Result<()> {
        if let Some(agent) = target.agent() {
            self.check_profile(agent)?;
        }
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        st.room.default_target = target;
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: st.room.clone() });
        Ok(())
    }

    pub fn rename(&self, room_id: &str, title: &str) -> anyhow::Result<Room> {
        let title = title.trim();
        if title.is_empty() {
            bail!("пустое название");
        }
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        st.room.title = title.to_string();
        st.room.auto_title = false;
        st.room.title_from_first_message = false;
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: st.room.clone() });
        Ok(st.room.clone())
    }

    /// Очищает контекст агентов: новые сессии CLI, прежняя история остаётся только для чтения.
    pub fn clear_context(self: &Arc<Self>, room_id: &str) -> anyhow::Result<Room> {
        let mut rooms = self.rooms.lock().unwrap();
        let waiting = self.turns.lock().unwrap().waiting.iter().any(|(id, _)| id == room_id);
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария контекст очищать нельзя");
        anyhow::ensure!(st.running.is_empty() && !waiting, "остановите агентов перед очисткой контекста");
        let marker = self.push(st, Author::System, MessageKind::Clear, "Контекст очищен".into());
        st.room.sessions.clear();
        st.room.context.clear();
        // Действующая сводка тоже отменяется: иначе ход после очистки продолжался бы
        // со сводки сжатия прежнего разговора.
        st.room.compact = None;
        st.room.cursors.values_mut().for_each(|cursor| *cursor = marker.seq);
        st.room.cursors.extend(AgentId::ALL.map(|agent| (agent, marker.seq)));
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: st.room.clone() });
        Ok(st.room.clone())
    }

    /// Черновик сводки для сжатия: разбор пройденной части разговора без изменения сессии.
    /// Возвращает и границу сообщений: её нужно передать при подтверждении.
    pub fn preview_summary(&self, room_id: &str) -> anyhow::Result<String> {
        Ok(self.preview_summary_at(room_id)?.0)
    }

    /// Сводка и граница сообщений, по которым она построена.
    pub fn preview_summary_at(&self, room_id: &str) -> anyhow::Result<(String, u64)> {
        let rooms = self.rooms.lock().unwrap();
        let st = rooms.get(room_id).context("комната не найдена")?;
        let covered = covered_end(st);
        let messages: Vec<&Message> = st
            .messages
            .iter()
            .filter(|m| m.seq > covered && m.kind == MessageKind::Chat)
            .collect();
        anyhow::ensure!(!messages.is_empty(), "в чате ещё нет сообщений для сводки");
        let up_to = messages.iter().map(|message| message.seq).max().unwrap_or(covered);
        Ok((build_summary(&messages), up_to))
    }

    /// Сжимает контекст: сохраняет сводку до границы, пересоздаёт сессии CLI,
    /// следующие ходы агенты начинают со сводки и сообщений после границы.
    /// Отменённый вызов (занятые агенты, пустая сводка) сессию не меняет.
    pub fn compact(&self, room_id: &str, summary: &str) -> anyhow::Result<Room> {
        let up_to = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            st.messages.last().map_or(0, |message| message.seq)
        };
        self.compact_at(room_id, summary, up_to)
    }

    /// Сжатие до границы из предпросмотра: сообщения, пришедшие после неё,
    /// остаются в чате непрочитанными и попадут в следующий ход.
    pub fn compact_at(&self, room_id: &str, summary: &str, up_to: u64) -> anyhow::Result<Room> {
        let summary = summary.trim();
        anyhow::ensure!(!summary.is_empty(), "пустая сводка");
        anyhow::ensure!(summary.len() <= 20_000, "сводка больше 20 000 символов");
        let mut rooms = self.rooms.lock().unwrap();
        let waiting = self.turns.lock().unwrap().waiting.iter().any(|(id, _)| id == room_id);
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария контекст сжимать нельзя");
        anyhow::ensure!(st.running.is_empty() && !waiting, "остановите агентов перед сжатием контекста");
        let last = st.messages.last().map_or(0, |message| message.seq);
        anyhow::ensure!(up_to > 0 && up_to <= last, "граница сжатия устарела — обновите предпросмотр");
        anyhow::ensure!(up_to > covered_end(st), "граница сжатия уже покрыта прошлой сводкой");
        self.apply_compaction(st, summary, false, &[], up_to);
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: st.room.clone() });
        Ok(st.room.clone())
    }

    /// Записывает границу сжатия и пересоздаёт сессии агентов.
    /// Замеры токенов до и после остаются в сводке: ими сравнивают одинаковые задачи до и после сжатия.
    /// Повторное сжатие не теряет прежнюю сводку: она остаётся в новой как более ранний контекст.
    fn apply_compaction(&self, st: &mut RoomState, summary: &str, auto: bool, preserve: &[AgentId], up_to: u64) {
        let covered = covered_end(st);
        let end = up_to.clamp(covered, st.messages.last().map_or(covered, |message| message.seq));
        // Ожидающие агенты должны получить полные непрочитанные сообщения даже
        // после перезапуска, в том числе когда курсор ещё не был создан.
        let preserved: Vec<_> = preserve.iter().map(|agent| {
            (*agent, st.room.cursors.get(agent).copied().unwrap_or(covered))
        }).collect();
        let before: String = st
            .messages
            .iter()
            .filter(|m| m.seq > covered && m.kind == MessageKind::Chat)
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let tokens_before = crate::tokens::estimate_tokens(&before);
        let summary = merge_summaries(st.room.compact.as_ref().map_or("", |c| c.summary.as_str()), summary);
        let tokens_after = crate::tokens::estimate_tokens(&summary);
        // Консервативная оценка помечается явно, пока провайдер не сообщил окно контекста.
        let conservative = st.room.context.values().all(|usage| usage.window.is_none());
        let _marker = self.push(
            st,
            Author::System,
            MessageKind::Compact,
            format!(
                "Контекст сжат{}: сводка до сообщения {}. Замер токенов {} → {}{}",
                if auto { " автоматически по бюджету" } else { "" },
                end,
                tokens_before,
                tokens_after,
                if conservative { ", окно не измерено — оценка консервативная" } else { "" },
            ),
        );
        st.room.compact = Some(crate::model::Compaction {
            seq_end: end,
            summary: summary.to_string(),
            ts: Utc::now(),
            auto,
            tokens_before: Some(tokens_before),
            tokens_after: Some(tokens_after),
            conservative,
        });
        // Пересоздание сессий: следующий ход получит сводку вместо полной истории CLI.
        st.room.sessions.clear();
        st.room.context.clear();
        st.room.cursors.values_mut().for_each(|cursor| *cursor = end);
        st.room.cursors.extend(AgentId::ALL.map(|agent| (agent, end)));
        st.room.cursors.extend(preserved);
    }

    /// Автоматическое сжатие по бюджету: измерение провайдера или консервативная оценка окна.
    /// Отключается настройкой `context_compaction.auto_percent`; в чатах сценариев не работает.
    /// Для включения пользователь должен установить `context_compaction.safety_gate = true`.
    fn maybe_auto_compact(&self, st: &mut RoomState, agent: AgentId, preferences: &Preferences, pending: &[AgentId]) {
        let policy = &preferences.context_compaction;
        if !policy.safety_gate { return; }
        let Some(percent) = policy.auto_percent else { return; };
        if st.room.workflow || !st.running.is_empty() {
            return;
        }
        let covered = covered_end(st);
        let visible: Vec<&Message> = st
            .messages
            .iter()
            .filter(|m| m.seq > covered && m.kind == MessageKind::Chat)
            .collect();
        if visible.is_empty() {
            return;
        }
        let usage = st.room.context.get(&agent).copied().unwrap_or_default();
        let Some(window) = usage.window.or(policy.assume_window) else { return };
        // Заполненность контекста: точное измерение провайдера или оценка по тексту разговора.
        let used = if usage.used > 0 {
            usage.used
        } else {
            let text = visible.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
            crate::tokens::estimate_tokens(&text)
        };
        if used < window.saturating_mul(percent as u64) / 100 {
            return;
        }
        let mut preserve = pending.to_vec();
        if !preserve.contains(&agent) { preserve.push(agent); }
        let boundary = preserve.iter().map(|id| st.room.cursors.get(id).copied().unwrap_or(covered)).min().unwrap_or(covered);
        let processed: Vec<_> = visible.into_iter().filter(|message| message.seq <= boundary).collect();
        if processed.is_empty() { return; }
        let summary = build_summary(&processed);
        if summary.trim().is_empty() {
            return;
        }
        self.apply_compaction(st, &summary, true, &preserve, st.messages.last().map_or(0, |message| message.seq));
    }

    /// Убирает чат в архив или возвращает его в список. Работающий ход продолжается.
    pub fn set_archived(&self, room_id: &str, archived: bool) -> anyhow::Result<Room> {
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        st.room.archived = archived;
        st.room.archived_at = archived.then(Utc::now);
        self.store.save_room(&st.room)?;
        self.emit(Event::RoomUpdated { room: st.room.clone() });
        Ok(st.room.clone())
    }

    /// Удаляет комнату и её историю. Работающие агенты останавливаются.
    pub fn delete(&self, room_id: &str) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let mut st = rooms.remove(room_id).context("комната не найдена")?;
        self.cancel_waiting(room_id);
        if let Some(signals) = st.workflow_turn.take() {
            let _ = signals.outcome.send(WorkflowOutcome::Canceled);
        }
        for token in st.running.values() {
            token.cancel();
        }
        drop(rooms);
        self.store.delete_room(&st.room.id)?;
        crate::artifacts::remove(self, &st.room.id);
        crate::checkpoints::remove(self, &st.room.id);
        self.emit(Event::RoomDeleted { room_id: st.room.id });
        Ok(())
    }

    /// Сохраняет приложенный файл. Он уйдёт агентам с ближайшим сообщением, где указан его `id`.
    pub fn add_attachment(&self, room_id: &str, name: &str, bytes: &[u8]) -> anyhow::Result<Attachment> {
        const MAX: usize = 25 * 1024 * 1024;
        anyhow::ensure!(!bytes.is_empty(), "пустой файл");
        anyhow::ensure!(bytes.len() <= MAX, "файл больше 25 МБ");
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "вложения в чате запуска недоступны");
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        let att = self.store.save_attachment(room_id, &id, name, bytes)?;
        st.uploads.insert(id, att.clone());
        Ok(att)
    }

    /// Сообщение пользователя в чат.
    pub fn send(self: &Arc<Self>, room_id: &str, text: &str, opts: SendOptions) -> anyhow::Result<Message> {
        let text = text.trim();
        if text.is_empty() && opts.attachments.is_empty() {
            bail!("пустое сообщение");
        }
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        anyhow::ensure!(!st.room.workflow, "в чате сценария сообщения отправляет сам запуск");
        let mut attachments = Vec::new();
        for id in &opts.attachments {
            attachments.push(st.uploads.remove(id).with_context(|| format!("вложение {id} не найдено"))?);
        }
        let msg = Message {
            seq: st.next_seq(),
            author: Author::User,
            kind: MessageKind::Chat,
            text: text.to_string(),
            ts: Utc::now(),
            attachments,
            plan: opts.plan,
        };
        self.maybe_title_room(st, &msg);
        self.push_message(st, msg.clone());
        st.hops = 0;
        let mut turns = self.turns.lock().unwrap();
        let preferences = self.preferences();
        let mut targets = router::user_targets(text, st.room.default_target, &preferences.acp_profiles);
        targets.retain(|&agent| self.agent_enabled(&preferences, agent));
        if targets.is_empty() {
            // Сообщение уже в истории; ход никто не получит, пока агента не включат.
            self.push(st, Author::System, MessageKind::Chat, "Адресованный агент отключён в настройках. Включите его или выберите другого.".into());
        }
        if opts.steer {
            for agent in &targets {
                if let Some(token) = st.running.get(agent) {
                    token.cancel();
                }
                let before = turns.waiting.len();
                turns.waiting.retain(|(id, waiting)| !(id == room_id && waiting == agent));
                if turns.waiting.len() != before {
                    self.emit(Event::AgentQueued { room_id: room_id.to_string(), agent: *agent, queued: false });
                }
            }
        }
        for agent in targets {
            self.queue_turn(&mut turns, room_id, agent);
            if !st.room.queued.contains(&agent) {
                st.room.queued.push(agent);
            }
        }
        let _ = self.store.save_room(&st.room);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(msg)
    }

    /// Отправляет один сохранённый шаг без маршрутизации по упоминаниям.
    pub fn send_workflow_step(
        self: &Arc<Self>,
        room_id: &str,
        text: &str,
        agent: AgentId,
    ) -> anyhow::Result<WorkflowTurn> {
        let text = text.trim();
        anyhow::ensure!(!text.is_empty(), "пустой шаг сценария");
        anyhow::ensure!(self.agent_enabled(&self.preferences(), agent), "агент отключён или не настроен");
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("чат сценария не найден")?;
        anyhow::ensure!(st.room.workflow, "этот чат не принадлежит сценарию");
        anyhow::ensure!(st.workflow_turn.is_none() && st.running.is_empty(), "шаг уже выполняется");
        let message = Message {
            seq: st.next_seq(),
            author: Author::User,
            kind: MessageKind::Chat,
            text: text.to_owned(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        self.store.append_message(&st.room.id, &message)?;
        self.record_message(st, message);
        let (start_tx, started) = oneshot::channel();
        let (outcome_tx, outcome) = oneshot::channel();
        st.workflow_turn = Some(WorkflowSignals {
            started: Some(start_tx),
            outcome: outcome_tx,
            failure: None,
        });
        let mut turns = self.turns.lock().unwrap();
        self.queue_turn(&mut turns, room_id, agent);
        if !st.room.queued.contains(&agent) {
            st.room.queued.push(agent);
        }
        let _ = self.store.save_room(&st.room);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(WorkflowTurn { started, outcome })
    }

    /// Останавливает всех агентов в комнате.
    pub fn stop(&self, room_id: &str) -> anyhow::Result<()> {
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let cancelled = self.cancel_waiting(room_id);
        if cancelled > 0 {
            st.room.queued.clear();
            let _ = self.store.save_room(&st.room);
        }
        if cancelled == 0 && st.running.is_empty() {
            return Ok(());
        }
        for token in st.running.values() {
            token.cancel();
        }
        if st.running.is_empty() {
            if let Some(signals) = st.workflow_turn.take() {
                let _ = signals.outcome.send(WorkflowOutcome::Canceled);
            }
        }
        self.push(st, Author::System, MessageKind::Chat, "Остановлено пользователем.".into());
        Ok(())
    }

    pub fn stop_agent(&self, room_id: &str, agent: AgentId) -> anyhow::Result<()> {
        self.check_profile(agent)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        let mut turns = self.turns.lock().unwrap();
        let before = turns.waiting.len();
        turns.waiting.retain(|(id, queued)| !(id == room_id && *queued == agent));
        if before != turns.waiting.len() {
            self.emit(Event::AgentQueued { room_id: room_id.into(), agent, queued: false });
            st.room.queued.retain(|a| *a != agent);
            let _ = self.store.save_room(&st.room);
            if st.running.is_empty() {
                if let Some(signals) = st.workflow_turn.take() {
                    let _ = signals.outcome.send(WorkflowOutcome::Canceled);
                }
            }
        }
        if let Some(token) = st.running.get(&agent) {
            token.cancel();
        }
        Ok(())
    }

    fn maybe_title_room(&self, st: &mut RoomState, message: &Message) {
        if !st.room.auto_title
            || (!st.room.title_from_first_message && !self.preferences.lock().unwrap().auto_title_rooms)
            || st.messages.iter().any(|previous| previous.author == Author::User)
        {
            return;
        }
        let Some(title) = title_from_message(message) else { return };
        let mut room = st.room.clone();
        room.title = title;
        room.auto_title = false;
        room.title_from_first_message = false;
        if let Err(error) = self.store.save_room(&room) {
            tracing::warn!("не удалось сохранить автоматический заголовок: {error}");
            return;
        }
        st.room = room.clone();
        self.emit(Event::RoomUpdated { room });
    }

    fn push(&self, st: &mut RoomState, author: Author, kind: MessageKind, text: String) -> Message {
        let msg = Message {
            seq: st.next_seq(),
            author,
            kind,
            text,
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        self.push_message(st, msg.clone());
        msg
    }

    fn push_message(&self, st: &mut RoomState, msg: Message) {
        if let Err(e) = self.store.append_message(&st.room.id, &msg) {
            tracing::error!("не удалось сохранить сообщение: {e}");
        }
        self.record_message(st, msg);
    }

    fn record_message(&self, st: &mut RoomState, msg: Message) {
        st.messages.push(msg.clone());
        self.emit(Event::Message { room_id: st.room.id.clone(), message: msg });
    }

    /// Новый чат в той же папке, куда переносится история текущего (как «Hand off to new thread»).
    /// Агенты начинают новые сессии и получают историю первым сообщением.
    pub fn handoff(&self, room_id: &str, title: &str, model: Option<HandoffModel>) -> anyhow::Result<Room> {
        let (workspace, old_title, mut agents, transcript) = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            (st.room.workspace.clone(), st.room.title.clone(), st.room.agents.clone(), handoff_transcript(&st.messages))
        };
        let title = if title.trim().is_empty() { format!("{old_title} (продолжение)") } else { title.to_string() };
        let mut room = self.new_room(&title, workspace)?;
        room.parent_id = Some(room_id.to_owned());
        if let Some(selection) = model {
            self.check_profile(selection.agent)?;
            let settings = agents.entry(selection.agent).or_insert_with(|| self.preferences().agent_defaults.get(selection.agent).clone());
            settings.model = selection.model;
            settings.effort = selection.effort;
            settings.fast = selection.fast;
            settings.validate()?;
            room.default_target = selection.agent.into();
        }
        room.agents = agents;
        let room = self.insert_room(room)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).context("комната не найдена")?;
        if !transcript.is_empty() {
            self.push(
                st,
                Author::System,
                MessageKind::Chat,
                format!("Продолжение чата «{old_title}». Краткая история:\n\n{transcript}"),
            );
        }
        Ok(st.room.clone())
    }

    pub fn prompts(&self) -> Vec<SavedPrompt> {
        self.load_prompts()
    }

    fn load_prompts(&self) -> Vec<SavedPrompt> {
        std::fs::read_to_string(self.data_dir.join("prompts.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Создаёт (пустой `id`) или обновляет сохранённый промпт.
    pub fn save_prompt(&self, mut p: SavedPrompt) -> anyhow::Result<SavedPrompt> {
        anyhow::ensure!(!p.text.trim().is_empty(), "пустой промпт");
        let _guard = self.prompts_lock.lock().unwrap();
        let mut all = self.load_prompts();
        if p.title.trim().is_empty() {
            p.title = p.text.trim().chars().take(40).collect();
        }
        match all.iter_mut().find(|x| !p.id.is_empty() && x.id == p.id) {
            Some(x) => *x = p.clone(),
            None => {
                p.id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
                all.push(p.clone());
            }
        }
        std::fs::write(self.data_dir.join("prompts.json"), serde_json::to_string_pretty(&all)?)?;
        Ok(p)
    }

    pub fn delete_prompt(&self, id: &str) -> anyhow::Result<()> {
        let _guard = self.prompts_lock.lock().unwrap();
        let mut all = self.load_prompts();
        let before = all.len();
        all.retain(|p| p.id != id);
        anyhow::ensure!(all.len() < before, "промпт не найден");
        std::fs::write(self.data_dir.join("prompts.json"), serde_json::to_string_pretty(&all)?)?;
        Ok(())
    }

    fn queue_turn(&self, turns: &mut TurnQueue, room_id: &str, agent: AgentId) {
        if !turns.waiting.iter().any(|(id, waiting_agent)| id == room_id && *waiting_agent == agent) {
            turns.waiting.push_back((room_id.to_string(), agent));
            self.emit(Event::AgentQueued { room_id: room_id.to_string(), agent, queued: true });
        }
    }

    fn cancel_waiting(&self, room_id: &str) -> usize {
        let cancelled = self.turns.lock().unwrap().cancel_waiting(room_id);
        for &agent in &cancelled {
            self.emit(Event::AgentQueued { room_id: room_id.to_string(), agent, queued: false });
        }
        cancelled.len()
    }

    fn dispatch_turns(self: &Arc<Self>, rooms: &mut HashMap<String, RoomState>, turns: &mut TurnQueue) {
        let preferences = self.preferences();
        let limit = preferences.max_concurrent_agents.map_or(usize::MAX, |limit| limit as usize);
        turns.waiting.retain(|(room_id, agent)| {
            let enabled = self.agent_enabled(&preferences, *agent);
            if !enabled {
                self.emit(Event::AgentQueued { room_id: room_id.clone(), agent: *agent, queued: false });
            }
            enabled
        });
        while turns.running < limit {
            let ready = turns.waiting.iter().position(|(id, agent)| {
                rooms.get(id).is_some_and(|st| !st.running.contains_key(agent))
            });
            let Some(ready) = ready else { break };
            let (room_id, agent) = turns.waiting.remove(ready).expect("очередь ходов заблокирована");
            self.emit(Event::AgentQueued { room_id: room_id.clone(), agent, queued: false });
            let st = rooms.get_mut(&room_id).expect("комнаты заблокированы");
            st.room.queued.retain(|a| *a != agent);
            let pending: Vec<_> = turns.waiting.iter().filter_map(|(id, agent)| (id == &room_id).then_some(*agent)).collect();
            if self.start_turn(st, agent, &preferences, &pending) {
                turns.running += 1;
            } else if let Some(signals) = st.workflow_turn.take() {
                let _ = signals.outcome.send(WorkflowOutcome::Failed("шаг не удалось запустить".into()));
            }
        }
    }

    /// Запуск Code Mode: короткая изолированная программа по папке комнаты.
    /// Белый список операций и лимиты проверяются до запуска; запись и событие появляются по завершении.
    pub async fn run_code(
        self: &Arc<Self>,
        room_id: &str,
        run: crate::code_mode::CodeRun,
        limits: crate::code_mode::CodeLimits,
    ) -> anyhow::Result<crate::code_mode::CodeRunRecord> {
        // Папка комнаты — единственный корень: выход за неё обёртка пресекает сама.
        let workspace = {
            let rooms = self.rooms.lock().unwrap();
            let Some(st) = rooms.get(room_id) else { anyhow::bail!("комната не найдена") };
            st.room.workspace.clone()
        };
        let program = run.program.clone();
        let run = crate::code_mode::CodeRun { workspace, ..run };
        let cancel = CancellationToken::new();
        self.code_runs.lock().unwrap().insert(room_id.to_string(), cancel.clone());
        let out = crate::code_mode::run_code(run, limits, cancel).await;
        self.code_runs.lock().unwrap().remove(room_id);
        let record = crate::code_mode::CodeRunRecord::new(room_id.to_string(), &program, out);
        {
            let mut records = self.code_records.lock().unwrap();
            records.push(record.clone());
            let extra = records.len().saturating_sub(200);
            records.drain(..extra);
        }
        crate::code_mode::append_record(&self.data_dir.join("code-runs.jsonl"), &record);
        self.emit(Event::CodeRun { room_id: room_id.to_string(), run: record.clone() });
        Ok(record)
    }

    /// Отмена запущенного Code Mode комнаты: дерево процессов вызова завершается.
    pub fn cancel_code_run(&self, room_id: &str) -> bool {
        let Some(cancel) = self.code_runs.lock().unwrap().get(room_id).cloned() else { return false };
        cancel.cancel();
        true
    }

    /// Журнал вызовов Code Mode комнаты (или всех комнат), новые первыми.
    pub fn code_runs(&self, room_id: Option<&str>, limit: usize) -> Vec<crate::code_mode::CodeRunRecord> {
        let records = self.code_records.lock().unwrap();
        records
            .iter()
            .rev()
            .filter(|record| room_id.is_none_or(|id| record.room_id == id))
            .take(limit.max(1))
            .cloned()
            .collect()
    }

    /// Журнал расхода токенов: записи ходов, новые первыми. По нему сравнивают
    /// одинаковые задачи до и после сжатия контекста.
    pub fn token_usage(&self, room_id: Option<&str>, limit: usize) -> Vec<crate::tokens::TokenUsage> {
        crate::tokens::read_usage(&self.data_dir.join("tokens.jsonl"), room_id, limit)
    }

    /// Сравнение одинаковых задач до и после сжатия по журналу комнаты.
    /// Считается по всему журналу комнаты, а не по последним `limit` записям.
    pub fn token_comparison(&self, room_id: Option<&str>) -> crate::tokens::TokenComparison {
        crate::tokens::compare_compaction(&self.token_usage(room_id, usize::MAX))
    }

    /// Поиск в интернете для чата: до `limit` источников с заголовком и выдержкой.
    pub async fn web_search(&self, query: &str, limit: usize) -> anyhow::Result<Vec<crate::research::Source>> {
        let sources = crate::research::search(query, limit).await?;
        let path = self.data_dir.join("research.jsonl");
        for source in &sources {
            crate::research::append_source(&path, source);
        }
        Ok(sources)
    }

    /// Страница источника с текстом. Ошибки одного адреса не отменяют остальные.
    pub async fn web_fetch(&self, url: &str) -> anyhow::Result<crate::research::SourcePage> {
        let page = crate::research::fetch(url).await?;
        crate::research::append_source(&self.data_dir.join("research.jsonl"), &page.source);
        Ok(page)
    }

    /// Готовое сообщение с источниками: вопрос, выдержки и правила ссылок.
    pub async fn research_message(&self, question: &str, urls: &[String]) -> anyhow::Result<String> {
        anyhow::ensure!(!question.trim().is_empty(), "сформулируйте вопрос");
        anyhow::ensure!(!urls.is_empty(), "выберите хотя бы один источник");
        anyhow::ensure!(urls.len() <= 5, "для одного сообщения — не больше пяти источников");
        let mut pages = Vec::new();
        let mut failed = Vec::new();
        for url in urls {
            match self.web_fetch(url).await {
                Ok(page) => pages.push(page),
                Err(error) => failed.push(format!("{url}: {error:#}")),
            }
        }
        anyhow::ensure!(!pages.is_empty(), "не удалось открыть ни один источник: {}", failed.join("; "));
        let mut text = crate::research::compose_message(question, &pages);
        if !failed.is_empty() {
            text.push_str(&format!("
Не удалось открыть: {}.
", failed.join("; ")));
        }
        Ok(text)
    }

    /// Расписания из общего хранилища ядра.
    pub fn automations(&self) -> anyhow::Result<Vec<crate::automations::Automation>> {
        self.automations.list()
    }

    /// Создаёт или обновляет расписание.
    pub fn save_automation(&self, draft: crate::automations::AutomationDraft) -> anyhow::Result<crate::automations::Automation> {
        self.automations.save(draft)
    }

    pub fn delete_automation(&self, id: &str) -> anyhow::Result<()> {
        self.automations.delete(id)
    }

    /// Запускает расписание немедленно, не дожидаясь срока.
    pub fn run_automation_now(self: &Arc<Self>, id: &str) -> anyhow::Result<crate::automations::Automation> {
        let entry = self.automations.get(id)?.ok_or_else(|| anyhow::anyhow!("автоматизация не найдена"))?;
        self.execute_automation(&entry);
        self.automations.get(id)?.ok_or_else(|| anyhow::anyhow!("автоматизация не найдена"))
    }

    /// Отправляет промпт автоматизации в её чат и возвращает итог для журнала расписаний.
    fn execute_automation(self: &Arc<Self>, entry: &crate::automations::Automation) -> String {
        // Отметка до отправки: перезапуск приложения не повторит тот же ход.
        let _ = self.automations.mark(&entry.id, "Запуск");
        let status = match self.room(&entry.room_id) {
            Err(_) => "Пропущено: чат не найден".to_string(),
            Ok(view) if view.room.archived => "Пропущено: чат в архиве".to_string(),
            Ok(view) if !view.busy.is_empty() => "Пропущено: агент занят".to_string(),
            Ok(_) => match self.send(&entry.room_id, &entry.prompt, SendOptions::default()) {
                Ok(_) => "Промпт отправлен".to_string(),
                Err(error) => format!("Ошибка отправки: {error:#}"),
            },
        };
        let _ = self.automations.mark(&entry.id, &status);
        status
    }

    /// Проверяет расписания и запускает те, чей срок наступил.
    pub fn run_due_automations(self: &Arc<Self>, started: chrono::DateTime<Utc>) -> anyhow::Result<()> {
        let now = Utc::now();
        for entry in self.automations.list()? {
            if !entry.enabled {
                continue;
            }
            match crate::automations::due_state(&entry, started, now) {
                None => {}
                Some(regular) => {
                    // Пропуск из-за простоя: догоняем только при явном согласии пользователя.
                    if !regular && !entry.catch_up {
                        let _ = self.automations.mark(&entry.id, "Пропущено: время прошло, догон выключен");
                        continue;
                    }
                    self.execute_automation(&entry);
                }
            }
        }
        Ok(())
    }

    /// Планировщик: раз в 20 секунд проверяет сроки. Живёт в ядре, поэтому расписания
    /// работают и без открытого окна, пока запущен процесс Mecode.
    pub async fn automation_loop(self: Arc<Self>) {
        let started = Utc::now();
        let period = std::time::Duration::from_secs(20);
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            if let Err(error) = self.run_due_automations(started) {
                tracing::warn!("планировщик расписаний: {error:#}");
            }
        }
    }

    /// Журнал запусков: записи чата (или все), новые первыми.
    pub fn runs(&self, room_id: Option<&str>, limit: usize) -> Vec<crate::runs::RunRecord> {
        let runs = self.runs.lock().unwrap();
        runs.iter()
            .rev()
            .filter(|run| room_id.is_none_or(|id| run.room_id == id))
            .take(limit.max(1))
            .cloned()
            .collect()
    }

    /// Открывает запись запуска: она сразу попадает в журнал со статусом `running`,
    /// поэтому оборванный ход виден после перезапуска.
    fn begin_run(&self, st: &mut RoomState, agent: AgentId, prompt_seq: u64, retry_of: Option<String>) -> String {
        let record = crate::runs::RunRecord {
            id: uuid::Uuid::new_v4().to_string(),
            room_id: st.room.id.clone(),
            agent,
            created: Utc::now(),
            finished: None,
            status: crate::runs::RunStatus::Running,
            prompt_seq,
            last_seq: st.messages.last().map_or(0, |m| m.seq),
            retry_of,
            branch: st.room.branch.clone(),
            error: None,
            duration_ms: None,
            first_text_ms: None,
            activities: Vec::new(),
            response_seq: None,
        };
        st.run_ids.insert(agent, record.id.clone());
        crate::runs::append(&self.data_dir.join("runs.jsonl"), &record);
        {
            let mut runs = self.runs.lock().unwrap();
            runs.push(record.clone());
            let extra = runs.len().saturating_sub(500);
            runs.drain(..extra);
        }
        self.emit(Event::RunUpdated { run: record.clone() });
        record.id
    }

    /// Статус хода для журнала: отмена важнее сбоя, сбой — важнее успеха.
    /// Ошибка провайдера без ответа (`error_only`) тоже считается сбоем,
    /// чтобы такой ход можно было повторить из журнала.
    fn turn_status(cancelled: bool, failure: &Option<String>, error_only: &Option<String>) -> crate::runs::RunStatus {
        if cancelled {
            crate::runs::RunStatus::Canceled
        } else if failure.is_some() || error_only.is_some() {
            crate::runs::RunStatus::Failed
        } else {
            crate::runs::RunStatus::Ok
        }
    }

    /// Запоминает команду или инструмент в записи текущего хода.
    fn note_activity(&self, st: &RoomState, agent: AgentId, text: &str) {
        let Some(id) = st.run_ids.get(&agent) else { return };
        let mut runs = self.runs.lock().unwrap();
        let Some(run) = runs.iter_mut().find(|run| run.id == *id) else { return };
        const MAX_ACTIVITIES: usize = 5;
        if run.activities.len() >= MAX_ACTIVITIES {
            run.activities.remove(0);
        }
        let line: String = text.lines().next().unwrap_or_default().chars().take(160).collect();
        if !line.trim().is_empty() {
            run.activities.push(line.trim().to_string());
        }
    }

    /// Закрывает запись запуска: статус, длительность, причина сбоя и сообщение с ответом.
    fn end_run(&self, st: &mut RoomState, agent: AgentId, status: crate::runs::RunStatus, error: Option<String>, first_text_ms: Option<u64>) {
        let Some(id) = st.run_ids.remove(&agent) else { return };
        let finished = Utc::now();
        let snapshot = {
            let mut runs = self.runs.lock().unwrap();
            let Some(run) = runs.iter_mut().find(|run| run.id == id) else { return };
            run.status = status;
            run.finished = Some(finished);
            run.duration_ms = Some((finished - run.created).num_milliseconds().max(0) as u64);
            run.first_text_ms = first_text_ms;
            run.error = error;
            run.response_seq = st
                .messages
                .iter()
                .rev()
                .find(|message| {
                    message.kind == MessageKind::Chat && message.author == Author::from(agent) && message.seq > run.last_seq
                })
                .map(|message| message.seq);
            run.clone()
        };
        crate::runs::append(&self.data_dir.join("runs.jsonl"), &snapshot);
        self.emit(Event::RunUpdated { run: snapshot });
    }

    /// Ветка от сообщения: новый чат с копией истории до `seq` и без сессий агентов.
    /// Агенты получают скопированную историю в первом же ходе.
    pub fn branch(&self, room_id: &str, seq: u64, title: Option<String>) -> anyhow::Result<Room> {
        let (workspace, origin_title, agents, messages) = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            let last = st.messages.last().map_or(0, |message| message.seq);
            anyhow::ensure!(seq > 0 && seq <= last, "сообщение для ветки не найдено");
            let messages: Vec<Message> = st.messages.iter().filter(|message| message.seq <= seq).cloned().collect();
            (st.room.workspace.clone(), st.room.title.clone(), st.room.agents.clone(), messages)
        };
        let title = title.filter(|value| !value.trim().is_empty()).unwrap_or_else(|| format!("{origin_title} (ветка)"));
        let mut room = self.new_room(&title, workspace)?;
        room.parent_id = Some(room_id.to_string());
        room.branch = Some(crate::model::BranchOrigin { room: room_id.to_string(), seq });
        room.agents = agents;
        room.auto_title = false;
        room.title_from_first_message = false;
        let room = self.insert_room(room)?;
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).context("комната не найдена")?;
        for message in messages {
            self.push_message(st, message);
        }
        st.room.cursors.clear();
        let _ = self.store.save_room(&st.room);
        Ok(st.room.clone())
    }

    /// Повтор сбойного запуска: агент заново обрабатывает те же сообщения.
    pub fn retry_run(self: &Arc<Self>, run_id: &str) -> anyhow::Result<Room> {
        let run = self
            .runs
            .lock()
            .unwrap()
            .iter()
            .find(|run| run.id == run_id)
            .cloned()
            .context("запуск не найден")?;
        anyhow::ensure!(run.status.is_terminal(), "запуск ещё выполняется");
        anyhow::ensure!(
            !matches!(run.status, crate::runs::RunStatus::Ok),
            "повторяют только сбойные запуски и отменённые ходы"
        );
        let preferences = self.preferences();
        anyhow::ensure!(self.agent_enabled(&preferences, run.agent), "агент отключён в настройках");
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        let room = {
            let st = rooms.get_mut(&run.room_id).context("комната не найдена")?;
            anyhow::ensure!(!st.running.contains_key(&run.agent), "агент уже выполняет ход");
            // Курсор возвращается к сообщению, на котором ход сорвался: агент получит те же входные данные.
            st.room.cursors.insert(run.agent, run.prompt_seq.saturating_sub(1));
            st.retry.insert(run.agent, run.id.clone());
            if !st.room.queued.contains(&run.agent) {
                st.room.queued.push(run.agent);
            }
            let _ = self.store.save_room(&st.room);
            st.room.clone()
        };
        self.queue_turn(&mut turns, &room.id, run.agent);
        self.dispatch_turns(&mut rooms, &mut turns);
        Ok(room)
    }

    /// Завершённый ход попадает в журнал токенов: оценка запроса и ответа плюс
    /// измерение провайдера. Журнал сравнивает одинаковые задачи до и после сжатия.
    fn record_tokens(
        &self,
        room_id: &str,
        agent: AgentId,
        prompt_tokens: u64,
        said: &str,
        usage: Option<&crate::tokens::TurnUsage>,
        profile: Option<&str>,
        provider: Option<&str>,
    ) {
        let context = {
            let rooms = self.rooms.lock().unwrap();
            match rooms.get(room_id) {
                Some(st) => st.room.context.get(&agent).copied().unwrap_or_default(),
                None => return,
            }
        };
        // Оценки по тексту остаются для сравнения до/после сжатия и для провайдеров
        // без usage. Точные числа берутся из финального usage один раз за ход.
        let entry = crate::tokens::TokenUsage {
            ts: Utc::now(),
            room_id: room_id.to_string(),
            agent,
            prompt_tokens,
            response_tokens: crate::tokens::estimate_tokens(said),
            context_used: context.used.ne(&0).then_some(context.used),
            window: context.window,
            after_compaction: self.rooms.lock().unwrap().get(room_id).is_some_and(|st| st.room.compact.is_some()),
            profile: profile.map(str::to_owned),
            provider: provider.map(str::to_owned),
            model: usage.and_then(|u| u.model.clone()),
            input_tokens: usage.map(|u| u.input_tokens),
            output_tokens: usage.map(|u| u.output_tokens),
            cache_read_tokens: usage.map(|u| u.cache_read_tokens),
            cache_write_tokens: usage.map(|u| u.cache_write_tokens),
            exact: usage.is_some(),
            models: usage.map(|u| u.models.clone()).unwrap_or_default(),
        };
        crate::tokens::append_usage(&self.data_dir.join("tokens.jsonl"), &entry);
    }

    fn start_turn(self: &Arc<Self>, st: &mut RoomState, agent: AgentId, preferences: &Preferences, pending: &[AgentId]) -> bool {
        let cursor = st.room.cursors.get(&agent).copied().unwrap_or_else(|| {
            st.messages
                .iter()
                .rev()
                .find(|m| m.kind == MessageKind::Clear || m.kind == MessageKind::Compact)
                .map_or(0, |m| m.seq)
        });
        // Свежие сообщения снимаются до авто-сжатия: сжатие двигает курсоры за границу
        // сводки, и без снимка неотвеченное сообщение пользователя потеряло бы ход.
        let fresh: Vec<Message> = st
            .messages
            .iter()
            .filter(|m| m.seq > cursor && m.kind == MessageKind::Chat && m.author != Author::from(agent))
            .cloned()
            .collect();
        if fresh.is_empty() {
            return false;
        }
        self.maybe_auto_compact(st, agent, preferences, pending);
        let last = st.messages.last().map_or(0, |m| m.seq);
        let fresh: Vec<&Message> = fresh.iter().collect();
        let plan = fresh.iter().any(|m| m.plan);
        let session = st.room.sessions.get(&agent).cloned();
        // Сводка подставляется только в новую сессию: продолжающая сессия CLI уже содержит разговор.
        let summary = session.is_none().then(|| st.room.compact.as_ref()).flatten();
        let mut prompt =
            format_turn_prompt(agent, &fresh, &preferences.custom_instructions, session.is_some(), summary.map(|c| c.summary.as_str()));
        if plan {
            prompt.push_str(
                "\n\nРежим плана: ничего не меняй и не запускай изменяющих команд. Изучи проект и предложи пошаговый план.",
            );
        }
        let attachments: Vec<&Attachment> = fresh.iter().flat_map(|m| &m.attachments).collect();
        let images = attachments.iter().filter(|a| a.is_image).map(|a| a.path.clone()).collect();
        let extra_dirs = attachments
            .iter()
            .filter_map(|a| a.path.parent().map(|p| p.to_path_buf()))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        // Курсор встаёт за последнее сообщение (включая границу сжатия): ход только что
        // получил всё свежее, в том числе неотвеченное сообщение из снимка.
        st.room.cursors.insert(agent, last);
        if !st.room.in_flight.contains(&agent) {
            st.room.in_flight.push(agent);
        }
        let _ = self.store.save_room(&st.room);
        // Запись запуска открывается до старта процесса: оборванный ход виден в журнале.
        let retry_of = st.retry.remove(&agent);
        self.begin_run(st, agent, cursor, retry_of);

        let mut settings = st.room.agents.get(&agent).cloned().unwrap_or_else(|| preferences.agent_defaults.get(agent).clone());
        if let Some(maximum) = preferences.project_permission(&st.room.workspace, agent) {
            if maximum.strictness() < settings.permission.strictness() {
                settings.permission = maximum;
            }
        }
        if plan {
            settings.permission = Permission::Read;
        }
        let mut system = system_prompt(agent);
        if let Some(profile) = preferences.acp_profiles.get(agent) {
            system.push_str(&format!("\nYour agent profile is {} (@{}, author ID {}).", profile.name, profile.alias, agent.name()));
        }
        for (id, profile) in preferences.acp_profiles.iter().filter(|(id, _)| *id != agent && self.agent_enabled(preferences, *id)) {
            system.push_str(&format!("\n{} can be addressed as @{} (author ID {}).", profile.name, profile.alias, id.name()));
        }
        let project = crate::model::ProjectContext::merged_for(&preferences.project_context, &st.room.workspace);
        // Заметки памяти подбираются под запрос и бюджет; использованные видны в событии MemoryUsed.
        let query = fresh.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
        let budget = if preferences.memory_budget_chars == 0 { 2000 } else { preferences.memory_budget_chars };
        let notes = crate::model::select_notes(&project.memory, &query, budget);
        system.push_str(&project.prompt_with(&notes));
        let note_ids: Vec<String> = notes.iter().map(|note| note.id.clone()).collect();
        if !note_ids.is_empty() {
            let notes_text: Vec<String> = notes.iter().map(|note| note.text.chars().take(160).collect()).collect();
            let folders = project.folders.len();
            let instructions = !project.instructions.trim().is_empty();
            self.emit(Event::MemoryUsed { room_id: st.room.id.clone(), agent, note_ids, notes: notes_text, folders, instructions });
        }
        let mut extra_dirs: Vec<PathBuf> = extra_dirs;
        for folder in &project.folders {
            let path = PathBuf::from(folder);
            if path.is_dir() && !extra_dirs.contains(&path) {
                extra_dirs.push(path);
            }
        }
        if st.room.workflow {
            system.push_str("\nВ этом чате сценария выполняй только шаг, который прислал пользователь.");
        }
        let claude_api = preferences.acp_profiles.get(agent).and_then(|profile| profile.claude_api.clone());
        // Профиль и имя провайдера фиксируем на момент хода: переименование в настройках
        // не должно переписывать историю расхода.
        let profile_id = matches!(agent, AgentId::AcpProfile(_)).then(|| agent.name());
        let provider_name = preferences
            .acp_profiles
            .get(agent)
            .map(|profile| {
                profile
                    .claude_api
                    .as_ref()
                    .map_or_else(|| profile.name.clone(), |api| api.display_name(&profile.name))
            })
            .or_else(|| Some(agent.display().to_string()));
        if let Some(api) = &claude_api {
            settings.model = api.selected_model(&settings.model);
        }
        let spec = TurnSpec {
            agent,
            workspace: st.room.workspace.clone(),
            session,
            prompt,
            system,
            settings,
            images,
            extra_dirs,
            launch_retries: preferences.provider_start_retries,
            options: preferences.provider_options.clone(),
            env: preferences.environment.for_workspace(&st.room.workspace),
            mcp_servers: preferences.mcp_servers.enabled_servers().into_iter().map(|s| s.into()).collect(),
        };
        let token = CancellationToken::new();
        st.running.insert(agent, token.clone());
        self.emit(Event::AgentStatus { room_id: st.room.id.clone(), agent, busy: true });
        if let Some(started) = st.workflow_turn.as_mut().and_then(|signals| signals.started.take()) {
            let _ = started.send(());
        }

        let hub = Arc::clone(self);
        let room_id = st.room.id.clone();
        let cursors = (cursor, st.room.cursors.get(&agent).copied().unwrap_or(0));
        let cfg = self.effective_config_for(preferences, agent);
        tokio::spawn(async move { hub.run(room_id, spec, token, cursors, cfg, claude_api, profile_id, provider_name).await });
        true
    }

    async fn run(
        self: Arc<Self>,
        room_id: String,
        spec: TurnSpec,
        token: CancellationToken,
        cursors: (u64, u64),
        cfg: Config,
        claude_api: Option<agents::claude_api::ClaudeApi>,
        profile_id: Option<String>,
        provider_name: Option<String>,
    ) {
        let agent = spec.agent;
        // Оценка токенов запроса по промпту целиком: она попадёт в журнал расхода.
        let prompt_tokens = crate::tokens::estimate_tokens(&spec.prompt);
        // Значения переменных среды не должны попадать в историю, даже если CLI их напечатает.
        let credential = claude_api.as_ref().map(|api| api.load_key(agent)).transpose();
        let mut secrets: Vec<String> = spec.env.iter().map(|(_, value)| value.clone()).filter(|value| value.len() >= 4).collect();
        if let Ok(Some(key)) = &credential {
            secrets.push(key.clone());
        }
        let redact = |text: String| secrets.iter().fold(text, |acc, secret| acc.replace(secret.as_str(), "•••"));
        let (etx, mut erx) = mpsc::unbounded_channel();
        let tok = token.clone();
        let hub = Arc::clone(&self);
        let task = tokio::spawn(async move {
            if let Some(api) = claude_api {
                let key = credential?.context("API-ключ не найден")?;
                return agents::run_claude_api_turn(&cfg, spec, &api, &key, etx, tok).await;
            }
            if cfg!(windows) && spec.agent == AgentId::Codex
                && let Some(result) = hub.codex_servers.run(&cfg.codex, &spec, &etx, &tok).await
            {
                return result;
            }
            agents::run_turn(&cfg, spec, etx, tok).await
        });

        let mut said = String::new();
        let mut typing = String::new();
        let mut context_changed = false;
        // Последняя ошибка провайдера: если текста нет, ход считается сбойным.
        let mut provider_error: Option<String> = None;
        // Точный usage финального события; промежуточные usage не суммируются.
        let mut exact_usage: Option<crate::tokens::TurnUsage> = None;
        // Агент принял промпт: процесс стартовал и что-то ответил.
        let mut accepted = false;
        // Время до первого видимого текста: метрика P0 для App Server и CLI.
        let started = std::time::Instant::now();
        let mut first_text_ms: Option<u64> = None;
        while let Some(ev) = erx.recv().await {
            match ev {
                AgentEvent::Delta(chunk) => {
                    first_text_ms.get_or_insert_with(|| started.elapsed().as_millis() as u64);
                    typing.push_str(&redact(chunk));
                    self.emit(Event::Delta { room_id: room_id.clone(), agent, text: typing.clone() });
                    continue;
                }
                AgentEvent::Limits(l) => {
                    self.set_limits(agent, l);
                    continue;
                }
                AgentEvent::Usage(usage) => {
                    // Финальный result приходит последним: сохраняем только его.
                    exact_usage = Some(usage);
                    continue;
                }
                _ => {}
            }
            let mut rooms = self.rooms.lock().unwrap();
            let Some(st) = rooms.get_mut(&room_id) else { break };
            match ev {
                AgentEvent::Session(id) => {
                    accepted = true;
                    st.room.sessions.insert(agent, id);
                    let _ = self.store.save_room(&st.room);
                }
                AgentEvent::Delta(_) | AgentEvent::Limits(_) | AgentEvent::Usage(_) => {}
                AgentEvent::Context { used, window } => {
                    let c = st.room.context.entry(agent).or_insert(ContextUsage::default());
                    if let Some(u) = used {
                        c.used = u;
                    }
                    if window.is_some() {
                        c.window = window;
                    }
                    context_changed = true;
                }
                AgentEvent::Text(t) => {
                    let t = redact(t);
                    first_text_ms.get_or_insert_with(|| started.elapsed().as_millis() as u64);
                    accepted = true;
                    typing.clear();
                    said.push_str(&t);
                    said.push('\n');
                    if let Some(signals) = st.workflow_turn.as_mut()
                        && signals.failure.is_none()
                        && has_workflow_question(&t)
                    {
                        signals.failure = Some("Агент попросил уточнение. Откройте чат запуска, чтобы прочитать вопрос.".into());
                    }
                    self.push(st, agent.into(), MessageKind::Chat, t);
                }
                AgentEvent::Activity(a) => {
                    let a = redact(a);
                    self.note_activity(st, agent, &a);
                    self.push(st, agent.into(), MessageKind::Activity, a);
                }
                AgentEvent::Error(e) => {
                    let e = redact(e);
                    provider_error = Some(e.clone());
                    if let Some(signals) = st.workflow_turn.as_mut() {
                        signals.failure = Some(e.clone());
                    }
                    self.push(st, agent.into(), MessageKind::Error, e);
                }
            }
        }

        let failure = match task.await {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(redact(format!("{e:#}"))),
            Err(e) => Some(format!("сбой задачи: {e}")),
        };
        // CLI не запустился или упал до ответа: возвращаем курсор, чтобы сообщение вошло в повторный ход.
        if failure.is_some() && !accepted && !token.is_cancelled() {
            if let Some(st) = self.rooms.lock().unwrap().get_mut(&room_id) {
                if st.room.cursors.get(&agent).copied() == Some(cursors.1) {
                    st.room.cursors.insert(agent, cursors.0);
                }
            }
        }
        self.record_tokens(
            &room_id,
            agent,
            prompt_tokens,
            &said,
            exact_usage.as_ref(),
            profile_id.as_deref(),
            provider_name.as_deref(),
        );
        self.finish(&room_id, agent, &said, failure, provider_error, first_text_ms, token.is_cancelled(), context_changed);
    }

    fn finish(self: &Arc<Self>, room_id: &str, agent: AgentId, said: &str, failure: Option<String>, provider_error: Option<String>, first_text_ms: Option<u64>, cancelled: bool, context_changed: bool) {
        let mut rooms = self.rooms.lock().unwrap();
        let mut turns = self.turns.lock().unwrap();
        turns.running -= 1;
        if let Some(st) = rooms.get_mut(room_id) {
            self.finish_room_turn(st, &mut turns, agent, said, failure, provider_error, first_text_ms, cancelled, context_changed);
        }
        // Удалённый чат тоже освобождает слот, когда его процесс остановился.
        self.dispatch_turns(&mut rooms, &mut turns);
    }

    fn finish_room_turn(
        &self,
        st: &mut RoomState,
        turns: &mut TurnQueue,
        agent: AgentId,
        said: &str,
        failure: Option<String>,
        provider_error: Option<String>,
        first_text_ms: Option<u64>,
        cancelled: bool,
        context_changed: bool,
    ) {
        st.running.remove(&agent);
        st.room.in_flight.retain(|a| *a != agent);
        // Ход без текста, закончившийся ошибкой провайдера (401, лимит), — сбойный:
        // иначе журнал запусков показывает «ok», и повтор из журнала недоступен.
        let error_only = provider_error.filter(|_| said.trim().is_empty());
        let status = Self::turn_status(cancelled, &failure, &error_only);
        self.end_run(st, agent, status, failure.clone().or(error_only), first_text_ms);
        if context_changed {
            self.emit(Event::RoomUpdated { room: st.room.clone() });
        }
        if let Some(f) = &failure {
            self.push(st, agent.into(), MessageKind::Error, f.clone());
        }
        self.emit(Event::AgentStatus { room_id: st.room.id.clone(), agent, busy: false });
        if let Some(signals) = st.workflow_turn.take() {
            let outcome = match (cancelled, signals.failure.or(failure)) {
                (true, _) => WorkflowOutcome::Canceled,
                (false, Some(error)) => WorkflowOutcome::Failed(error),
                (false, None) => WorkflowOutcome::Completed,
            };
            let _ = signals.outcome.send(outcome);
        }
        if cancelled || st.room.workflow {
            if let Err(e) = self.store.save_room(&st.room) {
                tracing::error!("не удалось сохранить комнату: {e}");
            }
            return;
        }

        let preferences = self.preferences();
        let max_agent_hops = preferences.max_agent_hops;
        for other in router::agent_targets(agent, said, &preferences.acp_profiles).into_iter().filter(|&other| self.agent_enabled(&preferences, other)) {
            if st.hops >= max_agent_hops {
                self.push(
                    st,
                    Author::System,
                    MessageKind::Chat,
                    format!(
                        "Агенты обменялись {} сообщениями подряд. Пауза до вашего ответа.",
                        max_agent_hops
                    ),
                );
                break;
            }
            st.hops += 1;
            self.queue_turn(turns, &st.room.id, other);
            if !st.room.queued.contains(&other) {
                st.room.queued.push(other);
            }
        }
        if let Err(e) = self.store.save_room(&st.room) {
            tracing::error!("не удалось сохранить комнату: {e}");
        }
    }
}

fn merge_json(target: &mut serde_json::Value, patch: serde_json::Value) {
    match (target, patch) {
        (serde_json::Value::Object(target), serde_json::Value::Object(patch)) => {
            for (key, value) in patch {
                merge_json(target.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (target, patch) => *target = patch,
    }
}

fn has_workflow_question(text: &str) -> bool {
    let text = text.trim_end();
    let body = text.strip_prefix("```mecode-question")
        .or_else(|| text.rsplit_once("\n```mecode-question").map(|(_, body)| body));
    let Some(json) = body.and_then(|body| body.strip_suffix("\n```")) else { return false; };
    let Some((opening, json)) = json.split_once('\n') else { return false; };
    if !opening.trim().is_empty() || json.encode_utf16().count() > 2500 {
        return false;
    }
    #[derive(Deserialize)]
    struct Question {
        question: String,
        options: Vec<String>,
    }
    serde_json::from_str::<Question>(json).is_ok_and(|question| {
        !question.question.trim().is_empty()
            && question.question.encode_utf16().count() <= 600
            && (2..=4).contains(&question.options.len())
            && question.options.iter().all(|option| !option.trim().is_empty() && option.encode_utf16().count() <= 240)
    })
}

fn format_prompt(agent: AgentId, fresh: &[&Message]) -> String {
    let mut s = String::from("Новые сообщения в общем чате Mecode:\n\n");
    for m in fresh {
        s.push_str(&format!("[{}]: {}\n", m.author.name(), m.text));
        if !m.attachments.is_empty() {
            s.push_str("Вложения (прочитай с диска):\n");
            for a in &m.attachments {
                s.push_str(&format!("- {}: {}\n", a.name, a.path.display()));
            }
        }
        s.push('\n');
    }
    s.push_str(&format!("Ответь как {}.", agent.display()));
    s
}

/// Граница «пройденного» контекста: сводка сжатия, если она действует, иначе последняя
/// очистка. Старая история после `clear_context` не должна возвращаться в сводку и ходы.
fn covered_end(st: &RoomState) -> u64 {
    let compacted = st.room.compact.as_ref().map_or(0, |c| c.seq_end);
    let cleared = st.messages.iter().rev().find(|m| m.kind == MessageKind::Clear).map_or(0, |m| m.seq);
    compacted.max(cleared)
}

/// Новая сводка сжатия поверх прежней: повторное сжатие не должно терять решения и файлы
/// из более ранней сводки. При переполнении обрезается начало прежней (самое давнее),
/// новая часть сохраняется целиком: её правил пользователь.
fn merge_summaries(previous: &str, new_part: &str) -> String {
    const MAX_CHARS: usize = 20_000;
    let previous = previous.trim();
    let new_part = new_part.trim();
    if previous.is_empty() {
        return new_part.to_string();
    }
    let header = "Сводка предыдущего сжатия (более ранний контекст):\n";
    let merged = format!("{header}{previous}\n\n{new_part}");
    if merged.chars().count() <= MAX_CHARS {
        return merged;
    }
    let new_chars = new_part.chars().count();
    let header_chars = header.chars().count() + 2 + 1; // заголовок + "\n\n" + многоточие
    let keep = MAX_CHARS.saturating_sub(header_chars + new_chars);
    let old: Vec<char> = previous.chars().collect();
    let cut = old.len().saturating_sub(keep);
    format!("{header}\u{2026}{}\n\n{new_part}", old[cut..].iter().collect::<String>())
}

/// Сводка сжатия: детерминированная выжимка пройденной части разговора.
/// Блоки: задачи пользователя, ход работы (ответы агентов), важные файлы, незавершённое.
fn build_summary(messages: &[&Message]) -> String {
    let clip = |text: &str, limit: usize| {
        let flat: String = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let mut out: String = flat.chars().take(limit).collect();
        if flat.chars().count() > limit {
            out.push('…');
        }
        out.trim().to_string()
    };

    let mut tasks: Vec<String> = Vec::new();
    let mut work: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for m in messages {
        let line = clip(&m.text, 240);
        if line.is_empty() {
            continue;
        }
        match m.author {
            Author::User => tasks.push(line),
            Author::System => {}
            _ => work.push(format!("[{}]: {}", m.author.name(), line)),
        }
        for file in extract_files(&m.text) {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }

    let mut out = String::new();
    let push_block = |out: &mut String, title: &str, items: &[String], max: usize| {
        if items.is_empty() {
            return;
        }
        out.push_str(title);
        out.push_str(":\n");
        for item in items.iter().rev().take(max).collect::<Vec<_>>().into_iter().rev() {
            out.push_str(&format!("- {item}\n"));
        }
        out.push('\n');
    };
    push_block(&mut out, "Задачи пользователя", &tasks, 3);
    push_block(&mut out, "Ход работы: ответы агентов", &work, 3);
    push_block(&mut out, "Важные файлы", &files, 8);
    if let Some(last) = messages.iter().rev().find(|m| m.author == Author::User) {
        out.push_str("Незавершённое:\n");
        out.push_str(&format!(
            "- Последний запрос пользователя ещё не закрыт: {}\n",
            clip(&last.text, 240)
        ));
    }
    out.trim().to_string()
}

/// Имена файлов и относительные пути с расширением, встречающиеся в тексте.
fn extract_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split(|c: char| c.is_whitespace() || c == '`' || c == '"' || c == '\'' || c == '«' || c == '»') {
        let token = raw.trim_end_matches(['.', ',', ':', ';', ')', '(', ']', '[', '{', '}']);
        if token.len() < 3 || token.len() > 200 {
            continue;
        }
        let name = token.rsplit(['/', '\\']).next().unwrap_or(token);
        // Файл: имя с точкой и непустым расширением, без вложенных сетевых адресов.
        let Some((stem, ext)) = name.rsplit_once('.') else { continue };
        if stem.is_empty()
            || ext.is_empty()
            || ext.len() > 10
            || !ext.chars().all(|c| c.is_ascii_alphanumeric())
            || !stem.chars().all(|c| c.is_alphanumeric() || "._- ()[]".contains(c))
        {
            continue;
        }
        if !out.iter().any(|existing: &String| existing == token) {
            out.push(token.to_string());
        }
        if out.len() >= 16 {
            break;
        }
    }
    out
}

fn title_from_message(message: &Message) -> Option<String> {
    let title = message.text.lines().find_map(|line| {
        let words = line.split_whitespace().skip_while(|word| {
            matches!(
                word.trim_end_matches([',', ':', ';']).to_lowercase().as_str(),
                "@claude" | "@клод" | "@codex" | "@кодекс" | "@all" | "@все" | "@both" | "@оба"
            )
        });
        let title = words.collect::<Vec<_>>().join(" ");
        (!title.is_empty()).then(|| agents::clip(&title, 72))
    });
    title.or_else(|| message.attachments.first().map(|file| agents::clip(&file.name, 72)))
}

fn format_turn_prompt(
    agent: AgentId,
    fresh: &[&Message],
    instructions: &str,
    resumed: bool,
    summary: Option<&str>,
) -> String {
    let mut messages = match summary {
        // Контекст сжат: новая сессия начинается со сводки пройденной части разговора.
        Some(summary) => format!(
            "Сводка предыдущего обсуждения (контекст был сжат, детали можно перечитать в истории чата):\n\n{summary}\n\n{}",
            format_prompt(agent, fresh)
        ),
        None => format_prompt(agent, fresh),
    };
    if resumed && agent == AgentId::Codex {
        // Codex resume uses the original session system prompt rather than spec.system.
        messages = format!("{QUESTION_PROTOCOL}\n\n{messages}");
    }
    let instructions = instructions.trim();
    if instructions.is_empty() {
        if resumed {
            format!("Глобальные инструкции пользователя не заданы. Прежние глобальные инструкции больше не действуют.\n\n{messages}")
        } else {
            messages
        }
    } else {
        format!(
            "Текущие глобальные инструкции пользователя заменяют ранее заданные глобальные инструкции:\n\n{instructions}\n\n---\n\n{messages}"
        )
    }
}

/// Параметры сообщения пользователя.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SendOptions {
    /// `id` вложений, загруженных через `add_attachment`.
    pub attachments: Vec<String>,
    pub plan: bool,
    /// Перенаправить: остановить текущие ходы адресованных агентов и сразу начать с этого сообщения.
    /// Другие агенты и их очередь не затрагиваются.
    #[serde(default)]
    pub steer: bool,
}

/// История для нового чата: последние реплики, обрезанные по длине.
fn handoff_transcript(messages: &[Message]) -> String {
    const MAX_MSG: usize = 1500;
    const MAX_TOTAL: usize = 30_000;
    let mut parts: Vec<String> = Vec::new();
    let mut total = 0;
    for m in messages.iter().rev().filter(|m| m.kind == MessageKind::Chat) {
        let line = format!("[{}]: {}", m.author.name(), agents_clip(&m.text, MAX_MSG));
        total += line.len();
        if total > MAX_TOTAL {
            break;
        }
        parts.push(line);
    }
    parts.reverse();
    parts.join("\n\n")
}

fn agents_clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>()) }
}

const QUESTION_PROTOCOL: &str =
    "When you genuinely need a user decision, end the response with a separate fenced code block tagged mecode-question. \
Use valid JSON with a question string and an options array of 2 to 4 distinct option strings. \
Wait for the user's response before carrying out any option.";

fn system_prompt(agent: AgentId) -> String {
    let me = agent.display();
    let other = agent.other().display();
    let other_tag = agent.other().name();
    format!(
        "You are {me}, a coding agent inside Mecode — a shared group chat with a human user and another AI coding agent, {other}. \
Both of you work in the same project folder.\n\
- You receive every chat message, prefixed with its author: [user], [{other_tag}], [system].\n\
- Whatever text you write is posted to the chat for everyone to read. Do not prefix your reply with your own name.\n\
- To ask {other} something, hand over work or request a review, mention @{other_tag} in your reply. That wakes {other} up. \
Do not mention @{other_tag} when you need nothing from {other}, otherwise you two loop forever.\n\
- Coordinate before editing: say which files you are going to change, and do not edit files {other} said it is working on.\n\
- The user may address only one of you. If the message was not for you and you have nothing useful to add, reply briefly.\n\
- Reply in the language the user writes in.\n\
- {QUESTION_PROTOCOL}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_assignment_persists_and_rejects_cycles() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-parent-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let parent = hub.create_quick_room("", None)?;
        let child = hub.create_workspace_fork(&parent.id, parent.workspace.clone())?;
        assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
        assert!(hub.set_room_parent(&parent.id, Some(child.id.clone())).is_err());
        let next = hub.create_quick_room("", None)?;
        hub.set_room_parent(&child.id, Some(next.id.clone()))?;
        assert!(hub.room_storage_path("..").is_err());
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.room(&child.id)?.room.parent_id, Some(next.id));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn quick_chat_uses_default_workspace_and_the_first_message_for_its_title() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-quick-{}", uuid::Uuid::new_v4()));
        let chosen = dir.join("chosen");
        std::fs::create_dir_all(&chosen)?;
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(!hub.preferences().auto_title_rooms);
        let room = hub.create_quick_room("", None)?;
        assert_eq!(room.workspace, dir.join("workspace"));
        assert!(room.workspace.is_dir());
        assert_eq!(room.title, "Новый чат");
        let reused = hub.create_quick_room(&chosen.to_string_lossy(), Some(&room.id))?;
        assert_eq!(reused.id, room.id);
        assert_eq!(reused.workspace, chosen);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&room.id).unwrap();
            let first = msg(1, Author::User, "@codex\nИсправь сборку\nПодробности");
            hub.maybe_title_room(state, &first);
            hub.push_message(state, first);
            hub.maybe_title_room(state, &msg(2, Author::User, "Другая задача"));
        }
        let another = hub.create_quick_room(&dir.to_string_lossy(), Some(&room.id))?;
        assert_ne!(another.id, room.id);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let original = hub.room(&room.id)?.room;
        assert_eq!(original.title, "Исправь сборку");
        assert_eq!(original.workspace, chosen);
        assert_eq!(hub.messages(&room.id)?.len(), 1);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn handoff_applies_the_selected_model_to_the_new_room() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-handoff-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let source = hub.create_room("Source", &dir.to_string_lossy())?;
        let initial = AgentSettings { permission: crate::model::Permission::Read, ..Default::default() };
        hub.set_agent(&source.id, AgentId::Codex, initial.clone())?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&source.id).unwrap();
            hub.push(state, Author::User, MessageKind::Chat, "Original context".into());
        }
        let invalid = HandoffModel { agent: AgentId::Codex, model: "example model".into(), effort: "high".into(), fast: true };
        assert!(hub.handoff(&source.id, "", Some(invalid)).is_err());
        assert_eq!(hub.list_rooms().len(), 1);

        let model = HandoffModel { agent: AgentId::Codex, model: "example-model".into(), effort: "high".into(), fast: true };
        let next = hub.handoff(&source.id, "", Some(model))?;
        assert_eq!(next.default_target, Target::Codex);
        assert_eq!(next.agents[&AgentId::Codex], AgentSettings { model: "example-model".into(), effort: "high".into(), fast: true, ..initial.clone() });
        assert_eq!(hub.room(&source.id)?.room.agents[&AgentId::Codex], initial);
        assert!(hub.messages(&next.id)?[0].text.contains("Original context"));
        assert_eq!(hub.handoff(&source.id, "", None)?.agents[&AgentId::Codex], initial);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test(start_paused = true)]
    async fn limits_poll_every_fifteen_minutes_and_keep_the_cache_on_failure() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-limits-{}", uuid::Uuid::new_v4()));
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        let mut config = Config::default();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let cached_at = Utc::now();
        hub.set_limits(AgentId::Claude, Limits { plan: Some("pro".into()), account: None, error: None, note: None, accounted: None, provider: None, windows: vec![], updated_at: cached_at });

        let polling = hub.clone();
        let task = tokio::spawn(async move { polling.poll_limits().await });
        tokio::task::yield_now().await;
        let second = Duration::from_secs(1);
        tokio::time::sleep(LIMITS_REFRESH_INTERVAL - second).await;
        assert!(hub.claude_refresh.lock().await.is_none());
        assert!(hub.codex_refresh.lock().await.is_none());

        tokio::time::sleep(second * 2).await;
        let (first, has_error) = {
            let cache = hub.claude_refresh.lock().await;
            let (first, error) = cache.as_ref().unwrap();
            (*first, error.is_some())
        };
        assert!(has_error, "причина сбоя сохранена");
        assert!(hub.codex_refresh.lock().await.is_some());
        assert!(hub.refresh_provider(AgentId::Claude, first).await.is_some(), "повторный запрос получает ту же ошибку");
        assert!(hub.limits().claude.and_then(|limits| limits.error).is_some(), "ошибка видна в данных лимитов");
        assert_eq!(hub.claude_refresh.lock().await.as_ref().unwrap().0, first);

        tokio::time::sleep(LIMITS_REFRESH_INTERVAL).await;
        assert!(hub.claude_refresh.lock().await.as_ref().unwrap().0 > first);
        assert_eq!(hub.limits().claude.unwrap().updated_at, cached_at);
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn msg(seq: u64, author: Author, text: &str) -> Message {
        Message { seq, author, kind: MessageKind::Chat, text: text.into(), ts: Utc::now(), attachments: Vec::new(), plan: false }
    }

    #[test]
    fn prompt_lists_authors() {
        let a = msg(1, Author::User, "сделай тесты");
        let b = msg(2, Author::Codex, "@claude я беру api.rs");
        let p = format_prompt(AgentId::Claude, &[&a, &b]);
        assert!(p.contains("[user]: сделай тесты"));
        assert!(p.contains("[codex]: @claude я беру api.rs"));
        assert!(p.ends_with("Ответь как Claude."));
    }

    #[test]
    fn custom_instructions_are_included_on_new_and_resumed_turns() {
        let message = msg(1, Author::User, "Run tests");
        for agent in AgentId::ALL {
            for resumed in [false, true] {
                let prompt = format_turn_prompt(agent, &[&message], "Use concise answers.", resumed, None);
                assert!(prompt.contains("Use concise answers."));
                assert!(prompt.contains("[user]: Run tests"));
            }
            let prompt = format_turn_prompt(agent, &[&message], "", true, None);
            assert!(prompt.starts_with("Глобальные инструкции пользователя не заданы."));
            assert!(system_prompt(agent).contains("mecode-question"));
            if agent == AgentId::Codex {
                assert!(prompt.contains("mecode-question"));
            }
        }
    }

    #[test]
    fn patch_merges_nested_fields_and_old_files_load() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.patch_preferences(serde_json::json!({ "provider_options": { "claude_chrome": true } }))?;
        let after = hub.patch_preferences(serde_json::json!({ "provider_options": { "codex_disable_fast": true } }))?;
        assert!(after.provider_options.claude_chrome, "соседнее поле не должно сброситься");
        assert!(after.provider_options.codex_disable_fast);
        assert!(hub.patch_preferences(serde_json::json!({ "max_concurrent_agents": 0 })).is_err());
        assert_eq!(hub.preferences(), after);
        drop(hub);
        // Файл от старой версии без provider_options читается со значениями по умолчанию.
        let path = dir.join("preferences.json");
        let mut value: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        value.as_object_mut().unwrap().remove("provider_options");
        std::fs::write(&path, serde_json::to_vec(&value)?)?;
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.preferences().provider_options, crate::model::ProviderOptions::default());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn archive_round_trips_and_survives_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Архивный", &workspace)?;
        assert!(!room.archived);
        assert!(hub.set_archived(&room.id, true)?.archived);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(hub.room(&room.id)?.room.archived);
        assert!(!hub.set_archived(&room.id, false)?.archived);
        assert!(hub.set_archived("нет-такого", true).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn global_preferences_migrate_and_persist_defaults_for_new_rooms() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config { max_agent_hops: 7, ..Config::default() };
        config.codex.model = "legacy-model".into();
        let hub = Hub::new(config.clone(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let original = hub.create_room("Original", &workspace)?;
        assert_eq!(hub.preferences().max_agent_hops, 7);
        assert_eq!(original.agents[&AgentId::Codex].model, "legacy-model");
        let mut prefs = hub.preferences();
        prefs.default_target = Target::Claude;
        prefs.custom_instructions = "Соблюдай стиль проекта.".into();
        prefs.agent_defaults.codex.model = "new-model".into();
        hub.set_preferences(prefs.clone())?;
        prefs.max_concurrent_agents = Some(2);
        hub.set_preferences(prefs.clone())?;
        let invalid = Preferences { max_concurrent_agents: Some(0), ..prefs.clone() };
        assert!(hub.set_preferences(invalid).is_err());
        assert_eq!(hub.preferences(), prefs);
        drop(hub);
        let hub = Hub::new(config, &dir)?;
        let next = hub.create_room("New", &workspace)?;
        assert_eq!(hub.preferences(), prefs);
        assert_eq!(next.default_target, Target::Claude);
        assert_eq!(next.agents[&AgentId::Codex].model, "new-model");
        assert_eq!(hub.room(&original.id)?.room.agents[&AgentId::Codex].model, "legacy-model");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn environment_variables_apply_by_project_and_validate() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        hub.set_env_var(None, "SHARED", Some("global".into()))?;
        hub.set_env_var(Some("D:/Work/App"), "SHARED", Some("project".into()))?;
        hub.set_env_var(Some("D:/Work/App"), "ONLY_APP", Some("1".into()))?;
        let env = hub.preferences().environment;
        let app = env.for_workspace(std::path::Path::new("d:/work/app/sub"));
        assert!(app.contains(&("SHARED".into(), "project".into())));
        assert!(app.contains(&("ONLY_APP".into(), "1".into())));
        let other = env.for_workspace(std::path::Path::new("D:/Work/Other"));
        assert_eq!(other, vec![("SHARED".to_string(), "global".to_string())]);
        assert!(hub.set_env_var(None, "bad name", Some("x".into())).is_err());
        assert!(!hub.preferences().environment.global.contains_key("bad name"));
        hub.set_env_var(Some("D:/Work/App"), "ONLY_APP", None)?;
        hub.set_env_var(Some("D:/Work/App"), "SHARED", None)?;
        assert!(hub.preferences().environment.projects.is_empty());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn interrupted_turn_is_reported_or_resumed_after_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config.clone(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Прерван", &workspace)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            st.room.in_flight = vec![AgentId::Claude];
            hub.store.save_room(&st.room)?;
        }
        drop(hub);
        // Без включённого возобновления: только сообщение о прерывании, очередь пуста.
        let hub = Hub::new(config.clone(), &dir)?;
        hub.recover_interrupted();
        let state = hub.room(&room.id)?;
        assert!(state.room.in_flight.is_empty());
        assert!(state.queued.is_empty() && state.busy.is_empty());
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("прерван")));
        // С включённым возобновлением агент снова ставится в очередь.
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&room.id).unwrap().room.in_flight = vec![AgentId::Claude];
        }
        let mut prefs = hub.preferences();
        prefs.resume_interrupted = true;
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        hub.recover_interrupted();
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("Продолжи")));
        assert!(hub.room(&room.id)?.busy.contains(&AgentId::Claude));
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn retention_archives_idle_and_deletes_old_archived_rooms() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let idle = hub.create_room("Старый", &workspace)?;
        let fresh = hub.create_room("Свежий", &workspace)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&idle.id).unwrap().room.created = Utc::now() - chrono::Duration::days(100);
        }
        // Правила выключены: ничего не происходит.
        hub.apply_retention();
        assert!(!hub.room(&idle.id)?.room.archived);
        hub.patch_preferences(serde_json::json!({ "retention": { "archive_after_days": 30, "delete_archived_after_days": 10 } }))?;
        hub.apply_retention();
        assert!(hub.room(&idle.id)?.room.archived, "давно неактивный чат архивируется");
        assert!(!hub.room(&fresh.id)?.room.archived);
        assert!(hub.room(&idle.id)?.room.archived_at.is_some());
        // Через 11 дней после архивации чат удаляется.
        {
            let mut rooms = hub.rooms.lock().unwrap();
            rooms.get_mut(&idle.id).unwrap().room.archived_at = Some(Utc::now() - chrono::Duration::days(11));
        }
        hub.apply_retention();
        assert!(hub.room(&idle.id).is_err(), "давно архивный чат удалён");
        assert!(hub.room(&fresh.id).is_ok());
        assert!(hub.patch_preferences(serde_json::json!({ "retention": { "archive_after_days": 0 } })).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn disabled_agent_gets_no_turns_and_cannot_disable_everyone() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        hub.patch_preferences(serde_json::json!({ "disabled_agents": ["codex"] }))?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Отключён", &workspace)?;
        hub.send(&room.id, "привет обоим", SendOptions::default())?;
        let state = hub.room(&room.id)?;
        assert!(state.busy.contains(&AgentId::Claude));
        assert!(state.queued.is_empty(), "Codex отключён и не встаёт в очередь");
        // Упоминание только отключённого агента: ходов нет, пользователь получает пояснение.
        hub.send(&room.id, "@codex ты тут?", SendOptions::default())?;
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("отключён")));
        assert!(hub.patch_preferences(serde_json::json!({ "disabled_agents": ["claude", "codex"] })).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn acp_agent_answers_in_chat_only_when_configured() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let script = dir.join("acp_mock.py");
        std::fs::write(
            &script,
            r#"
import json, sys
def send(o): sys.stdout.write(json.dumps(o) + chr(10)); sys.stdout.flush()
for raw in sys.stdin:
    m = json.loads(raw); i = m.get("id"); meth = m.get("method")
    if meth == "initialize":
        send({"jsonrpc":"2.0","id":i,"result":{"protocolVersion":1}})
    elif meth == "session/new":
        send({"jsonrpc":"2.0","id":i,"result":{"sessionId":"s-test"}})
    elif meth == "session/prompt":
        send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-test","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"ACP на связи"}}}})
        send({"jsonrpc":"2.0","id":i,"result":{"stopReason":"end_turn"}})
"#,
        )?;
        let workspace = dir.to_string_lossy().into_owned();

        // Без настроенной программы ACP-агент не получает ходов.
        let hub = Hub::new(Config::default(), &dir.join("unconfigured"))?;
        let room = hub.create_room("ACP", &workspace)?;
        hub.send(&room.id, "@acp привет", SendOptions::default())?;
        assert!(hub.messages(&room.id)?.iter().any(|m| m.text.contains("отключён")));
        assert!(hub.room(&room.id)?.busy.is_empty());
        // Настройки из интерфейса включают агента без config.json.
        let python = if cfg!(windows) { "python" } else { "python3" };
        hub.patch_preferences(serde_json::json!({ "acp_agent": { "bin": python, "args": ["-X", "utf8", "-I", script.to_string_lossy()] } }))?;
        assert!(!hub.disabled_agents(&hub.preferences()).contains(&AgentId::Acp));
        assert!(hub.patch_preferences(serde_json::json!({ "acp_agent": { "bin": "bad
name" } })).is_err());
        drop(hub);

        let mut config = Config::default();
        config.acp.bin = python.into();
        config.acp.extra_args = vec!["-X".into(), "utf8".into(), "-I".into(), script.to_string_lossy().into_owned()];
        let hub = Hub::new(config, &dir.join("configured"))?;
        let room = hub.create_room("ACP", &workspace)?;
        hub.send(&room.id, "@acp привет", SendOptions::default())?;
        let mut answered = false;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let messages = hub.messages(&room.id)?;
            if messages.iter().any(|m| m.author == Author::Acp && m.text == "ACP на связи") {
                answered = true;
                break;
            }
            if messages.iter().any(|m| m.kind == MessageKind::Error && m.text.contains("не удалось запустить")) {
                // Python не установлен: проверка невозможна на этой машине.
                answered = true;
                break;
            }
        }
        assert!(answered, "ACP-агент не ответил в чат: {:?}", hub.messages(&room.id)?.iter().map(|m| (m.author, m.kind, m.text.clone())).collect::<Vec<_>>());
        assert_eq!(hub.room(&room.id)?.room.sessions.get(&AgentId::Acp).map(String::as_str), Some("s-test"));
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn named_acp_profiles_keep_independent_turns_and_sessions() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-profiles-{}", uuid::Uuid::new_v4()));
        let python = if cfg!(windows) { "python" } else { "python3" };
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("ACP", &dir.to_string_lossy())?;
        let script = dir.join("profile.py");
        std::fs::write(&script, r#"
import json, sys, time
from pathlib import Path
name = sys.argv[1]
session = "session-" + name
resumed = False
def send(**msg):
    print(json.dumps({"jsonrpc": "2.0", **msg}), flush=True)
for raw in sys.stdin:
    m = json.loads(raw)
    method = m["method"]
    if method == "session/cancel":
        continue
    i = m["id"]
    if method == "initialize":
        send(id=i, result={"protocolVersion": 1, "agentCapabilities": {"sessionCapabilities": {"resume": {}}}})
    elif method == "session/new":
        send(id=i, result={"sessionId": session})
    elif method == "session/resume":
        assert m["params"]["sessionId"] == session
        resumed = True
        send(id=i, result={})
    elif method == "session/prompt":
        if not resumed:
            Path(name + ".ready").touch()
            if name == "left":
                assert json.loads(sys.stdin.readline())["method"] == "session/cancel"
                send(id=i, result={"stopReason": "cancelled"})
                continue
            while not Path("release").exists():
                time.sleep(0.01)
        text = name + (" resumed" if resumed else " answered")
        send(method="session/update", params={"sessionId": session, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}})
        send(id=i, result={"stopReason": "end_turn"})
"#)?;
        // Сохраняем профиль приложения в виде, который понимала версия с одним ACP.
        let mut legacy = serde_json::to_value(hub.preferences())?;
        legacy.as_object_mut().unwrap().remove("acp_profiles");
        drop(hub);
        std::fs::write(dir.join("preferences.json"), serde_json::to_vec(&legacy)?)?;
        let hub = Hub::new(Config::default(), &dir)?;
        assert!(hub.preferences().acp_profiles.entries.is_empty());
        assert!(hub.room(&room.id)?.room.agents.contains_key(&AgentId::Acp));
        let left = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let right = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let launch = |name| serde_json::json!({
            "name": name, "alias": name,
            "launch": { "bin": python, "args": ["-X", "utf8", "-I", script.to_string_lossy(), name] }
        });
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": {
            left.name(): launch("left"), right.name(): launch("right"),
        } } }))?;
        assert!(hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": {
            left.name(): { "alias": "right" }
        } } })).is_err());
        assert!(hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": {
            left.name(): { "launch": { "bin": "other" } }
        } } })).is_err());
        hub.send(&room.id, "@left @right work", SendOptions::default())?;
        tokio::time::timeout(Duration::from_secs(8), async {
            while !dir.join("left.ready").is_file() || !dir.join("right.ready").is_file() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.context("оба агента должны получить промпт")?;
        hub.stop_agent(&room.id, left)?;
        let wait_for = |hub: Arc<Hub>, busy: Vec<AgentId>| {
            let id = room.id.clone();
            async move {
                tokio::time::timeout(Duration::from_secs(8), async {
                    while hub.room(&id)?.busy != busy {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    Ok::<_, anyhow::Error>(())
                }).await?
            }
        };
        wait_for(hub.clone(), vec![right]).await?;
        std::fs::write(dir.join("release"), "")?;
        wait_for(hub.clone(), vec![]).await?;
        assert!(hub.messages(&room.id)?.iter().any(|m| m.author == right.into() && m.text == "right answered"));
        drop(hub);

        let hub = Hub::new(Config::default(), &dir)?;
        hub.send(&room.id, "@left @right continue", SendOptions::default())?;
        wait_for(hub.clone(), vec![]).await?;
        let saved = hub.room(&room.id)?.room;
        assert_eq!(saved.sessions[&left], "session-left");
        assert_eq!(saved.sessions[&right], "session-right");
        let messages = hub.messages(&room.id)?;
        assert!(messages.iter().any(|m| m.author == left.into() && m.text == "left resumed"));
        assert!(messages.iter().any(|m| m.author == right.into() && m.text == "right resumed"));
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": { left.name(): { "archived": true } } } }))?;
        hub.send(&room.id, "@left ignored", SendOptions::default())?;
        assert!(hub.room(&room.id)?.busy.is_empty());
        assert!(!hub.messages(&room.id)?.iter().any(|m| m.kind == MessageKind::Error));
        assert_eq!(hub.preferences().acp_profiles.get(left).unwrap().name, "left");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn project_context_merges_by_folder_and_builds_prompt() {
        use crate::model::{MemoryNote, ProjectContext};
        let mut map = std::collections::BTreeMap::new();
        map.insert(
            "D:\\Work".to_string(),
            ProjectContext {
                instructions: "Пиши тесты".into(),
                folders: vec!["D:\\Shared".into()],
                memory: vec![MemoryNote { id: "a".into(), text: "Сборка: cargo build".into(), author: String::new(), source_seq: None, updated: None }],
                github_read: false,
                setup: String::new(),
            },
        );
        map.insert(
            "d:/work/app".to_string(),
            ProjectContext { instructions: "Только Rust".into(), folders: vec!["D:\\Shared".into()], memory: vec![], github_read: true, setup: String::new() },
        );
        let inside = ProjectContext::merged_for(&map, std::path::Path::new("D:\\Work\\app\\src"));
        assert_eq!(inside.instructions, "Пиши тесты\n\nТолько Rust");
        assert_eq!(inside.folders, ["D:\\Shared"], "папки не дублируются");
        assert!(inside.github_read, "разрешение GitHub наследуется вложенной папкой");
        assert_eq!(inside.memory.len(), 1);
        let outside = ProjectContext::merged_for(&map, std::path::Path::new("D:\\Workshop"));
        assert_eq!(outside, ProjectContext::default(), "соседняя папка с похожим именем не подходит");
        let prompt = inside.prompt();
        assert!(prompt.contains("Project instructions") && prompt.contains("- Сборка: cargo build") && prompt.contains("D:\\Shared"));
        assert!(ProjectContext::default().prompt().is_empty());
    }

    #[test]
    fn project_context_is_validated_and_persisted() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let patch = serde_json::json!({ "project_context": { "D:/p": {
            "instructions": "Правила", "folders": ["D:/docs"], "memory": [{ "id": "1", "text": "Факт" }] } } });
        let hub = std::sync::Arc::new(hub);
        hub.patch_preferences(patch)?;
        assert_eq!(hub.preferences().project_context["D:/p"].memory[0].text, "Факт");
        assert!(hub.patch_preferences(serde_json::json!({ "project_context": { "D:/p": { "memory": [{ "id": "", "text": "x" }] } } })).is_err());
        assert!(hub.patch_preferences(serde_json::json!({ "project_context": { "D:/p": { "folders": ["a\nb"] } } })).is_err());
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        assert_eq!(hub.preferences().project_context["D:/p"].instructions, "Правила");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn room_moves_to_another_project_folder() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (one, two) = (dir.join("one"), dir.join("two"));
        std::fs::create_dir_all(&one)?;
        std::fs::create_dir_all(&two)?;
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir.join("data"))?;
        let room = hub.create_room("Перенос", &one.to_string_lossy())?;
        hub.set_agent_session_for_test(&room.id, AgentId::Claude, "old");
        let moved = hub.set_room_workspace(&room.id, two.clone())?;
        assert_eq!(moved.workspace, two.canonicalize()?);
        assert!(!moved.sessions.contains_key(&AgentId::Claude), "сессия Claude привязана к папке");
        assert_eq!(hub.room(&room.id)?.room.workspace, moved.workspace);
        assert!(hub.set_room_workspace(&room.id, dir.join("нет-такой")).is_err());
        // Во время хода переносить нельзя.
        hub.send(&room.id, "привет", SendOptions::default())?;
        assert!(hub.set_room_workspace(&room.id, one.clone()).is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn recent_prompts_are_newest_first_unique_and_user_only() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir.join("data"))?;
        let work = dir.to_string_lossy().into_owned();
        let one = hub.create_room("Первый", &work)?;
        let two = hub.create_room("Второй", &work)?;
        hub.send(&one.id, "сделай тесты", SendOptions::default())?;
        hub.send(&two.id, "объясни ошибку", SendOptions::default())?;
        hub.send(&one.id, "сделай тесты", SendOptions::default())?;
        let recent = hub.recent_user_prompts(10);
        let texts: Vec<_> = recent.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["сделай тесты", "объясни ошибку"], "повтор схлопнут, новые первыми");
        assert_eq!(hub.recent_user_prompts(1).len(), 1);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn disabling_agent_drops_its_waiting_turns() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Очередь", &workspace)?;
        hub.send(&room.id, "обоим", SendOptions::default())?;
        assert_eq!(hub.room(&room.id)?.queued, [AgentId::Codex]);
        hub.patch_preferences(serde_json::json!({ "disabled_agents": ["codex"] }))?;
        assert!(hub.room(&room.id)?.queued.is_empty(), "ход отключённого агента убран из очереди");
        assert_eq!(hub.concurrency().queued, 0);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn second_hub_on_same_data_dir_is_refused() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let first = Hub::new(Config::default(), &dir)?;
        let second = Hub::new(Config::default(), &dir);
        assert!(second.is_err(), "второй экземпляр не должен получить те же чаты");
        assert!(format!("{:#}", second.err().unwrap()).contains("уже запущен"));
        drop(first);
        // После закрытия первого экземпляра папку можно открыть снова.
        let again = Hub::new(Config::default(), &dir)?;
        drop(again);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn environment_paths_ignore_windows_verbatim_prefix_and_slashes() {
        let mut env = crate::model::EnvironmentVars::default();
        env.projects.insert("D:\\Work\\App\\".into(), [("KEY".to_string(), "v".to_string())].into());
        let found = env.for_workspace(std::path::Path::new("\\\\?\\D:\\work\\app\\sub"));
        assert_eq!(found, vec![("KEY".to_string(), "v".to_string())]);
        assert!(env.for_workspace(std::path::Path::new("D:/Work/Application")).is_empty(), "соседняя папка не совпадает");
    }

    #[tokio::test]
    async fn clear_context_resets_sessions_and_hides_history_from_agents() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Очистка", &workspace)?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            st.room.sessions.insert(AgentId::Claude, "old-session".into());
            st.room.context.insert(AgentId::Claude, ContextUsage { used: 500, window: Some(1000) });
        }
        let cleared = hub.clear_context(&room.id)?;
        assert!(cleared.sessions.is_empty() && cleared.context.is_empty());
        let marker = hub.messages(&room.id)?.into_iter().find(|m| m.kind == MessageKind::Clear).expect("есть граница");
        assert_eq!(cleared.cursors[&AgentId::Claude], marker.seq);
        assert_eq!(cleared.cursors[&AgentId::Codex], marker.seq);
        // Граница не считается репликой, на которую отвечают агенты.
        hub.send(&room.id, "@claude новая задача", SendOptions::default())?;
        assert!(hub.room(&room.id)?.busy.contains(&AgentId::Claude));
        assert!(hub.clear_context(&room.id).is_err(), "во время хода очищать контекст нельзя");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn compact_saves_summary_and_survives_reload() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Сжатие", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "Сделай звуковой движок в crates/mecode-core/src/hub.rs"));
            hub.push_message(st, message(2, Author::Claude, "Готово, редактировал crates/mecode-core/src/hub.rs и crates/mecode-core/src/model.rs"));
            hub.push_message(st, message(3, Author::User, "Проверь ещё desktop/ui/app.js"));
            st.room.sessions.insert(AgentId::Claude, "old-session".into());
            st.room.cursors.insert(AgentId::Claude, 3);
        }
        let preview = hub.preview_summary(&room.id)?;
        assert!(preview.contains("Задачи пользователя"), "нет задач: {preview}");
        assert!(preview.contains("hub.rs"), "файлы не найдены: {preview}");
        assert!(preview.contains("Незавершённое"), "последний запрос не отмечен: {preview}");
        let compacted = hub.compact(&room.id, &preview)?;
        let marker = hub.messages(&room.id)?.into_iter().find(|m| m.kind == MessageKind::Compact).expect("есть граница сжатия");
        assert_eq!(compacted.compact.as_ref().expect("сводка сохранена").seq_end, 3);
        assert!(compacted.sessions.is_empty(), "сессии должны пересоздаваться");
        assert_eq!(compacted.cursors[&AgentId::Claude], 3);
        assert_eq!(compacted.cursors[&AgentId::Codex], 3);
        assert_eq!(hub.messages(&room.id)?.into_iter().filter(|m| m.kind == MessageKind::Chat).count(), 3, "история сохранена для чтения");
        // Граница переживает перезапуск: следующий ход начнётся со сводки.
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let reloaded = hub.room(&room.id)?.room;
        assert_eq!(reloaded.compact.map(|c| c.seq_end), Some(3), "граница сводки сохранена");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn long_dialogue_compaction_measures_tokens_and_keeps_files() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Длинный диалог", &workspace)?;
        let filler = "Подробности хода: проверял поведение, менял код, запускал тесты и записывал вывод. ".repeat(6);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            for index in 0..30u64 {
                let user = format!(
                    "Шаг {index}: доработай crates/mecode-core/src/hub.rs, решение — хранить версии в папке данных"
                );
                hub.push_message(st, Message { seq: index * 2 + 1, author: Author::User, kind: MessageKind::Chat, text: user, ts: Utc::now(), attachments: Vec::new(), plan: false });
                hub.push_message(st, Message { seq: index * 2 + 2, author: Author::Claude, kind: MessageKind::Chat, text: filler.clone(), ts: Utc::now(), attachments: Vec::new(), plan: false });
            }
            hub.push_message(st, Message { seq: 61, author: Author::User, kind: MessageKind::Chat, text: "Незавершённая задача: проверь desktop/ui/app.js перед релизом".into(), ts: Utc::now(), attachments: Vec::new(), plan: false });
            st.room.sessions.insert(AgentId::Claude, "old-session".into());
            st.room.cursors.insert(AgentId::Claude, 61);
        }
        let (before, messages): (u64, usize) = {
            let rooms = hub.rooms.lock().unwrap();
            let st = rooms.get(&room.id).unwrap();
            let count = st.messages.iter().filter(|m| m.kind == MessageKind::Chat).count();
            (st.messages.iter().filter(|m| m.kind == MessageKind::Chat).map(|m| crate::tokens::estimate_tokens(&m.text)).sum(), count)
        };
        let preview = hub.preview_summary(&room.id)?;
        let after = crate::tokens::estimate_tokens(&preview);
        assert!(preview.contains("hub.rs"), "файлы потеряны: {preview}");
        assert!(preview.contains("app.js"), "последняя задача потеряна: {preview}");
        assert!(after * 5 < before, "сводка должна быть заметно короче: {before} → {after}");
        eprintln!("длинный диалог: {messages} сообщений, {before} → {after} токенов ({}%)", after * 100 / before.max(1));
        let compacted = hub.compact(&room.id, &preview)?;
        assert!(compacted.compact.is_some());
        assert!(compacted.sessions.is_empty(), "сессии пересоздаются");
        assert_eq!(compacted.cursors[&AgentId::Claude], 61, "курсор на последнем сообщении до служебного");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn compact_keeps_messages_after_preview_boundary() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Сжатие", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "Первый вопрос про hub.rs"));
            hub.push_message(st, message(2, Author::Claude, "Ответ: правим hub.rs"));
        }
        let (preview, up_to) = hub.preview_summary_at(&room.id)?;
        assert_eq!(up_to, 2);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(3, Author::User, "Сообщение пришло после предпросмотра"));
        }
        let compacted = hub.compact_at(&room.id, &preview, up_to)?;
        assert_eq!(compacted.compact.as_ref().expect("сводка").seq_end, up_to, "граница остаётся на предпросмотре");
        assert_eq!(compacted.cursors[&AgentId::Claude], 2, "позднее сообщение остаётся непрочитанным");
        assert_eq!(hub.messages(&room.id)?.iter().filter(|m| m.kind == MessageKind::Chat).count(), 3);
        let (next, next_up_to) = hub.preview_summary_at(&room.id)?;
        assert_eq!(next_up_to, 3);
        assert!(next.contains("после предпросмотра"), "второй предпросмотр видит позднее сообщение: {next}");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[tokio::test]
    async fn compact_rejects_empty_summary_and_working_agents() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Отмена", &workspace)?;
        assert!(hub.compact(&room.id, "  ").is_err(), "пустая сводка");
        assert!(hub.room(&room.id)?.room.compact.is_none(), "отклонённое сжатие не меняет сессию");
        hub.send(&room.id, "@claude задача", SendOptions::default())?;
        assert!(hub.room(&room.id)?.busy.contains(&AgentId::Claude));
        assert!(hub.compact(&room.id, "сводка").is_err(), "во время хода сжимать контекст нельзя");
        assert!(hub.room(&room.id)?.room.compact.is_none(), "отклонённое сжатие не меняет сессию");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_compaction_keeps_the_triggering_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Авто-сжатие", &workspace)?;
        // Низкий бюджет: авто-сжатие срабатывает прямо перед первым ходом.
        hub.patch_preferences(serde_json::json!({
            "context_compaction": { "safety_gate": true, "auto_percent": 10, "assume_window": 1000 }
        }))?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        let filler = "история разговора про сборку и деплой ".repeat(30);
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "первый запрос"));
            hub.push_message(st, message(2, Author::Claude, &filler));
            hub.push_message(st, message(3, Author::User, "неотвеченное сообщение про задачу"));
            st.room.cursors.insert(AgentId::Claude, 2);
        }
        let preferences = hub.preferences();
        let mut rooms = hub.rooms.lock().unwrap();
        let st = rooms.get_mut(&room.id).unwrap();
        let started = hub.start_turn(st, AgentId::Claude, &preferences, &[]);
        drop(rooms);
        // Авто-сжатие не должно съедать неотвеченное сообщение: ход обязан начаться.
        assert!(started, "ход не начался: авто-сжатие увело курсор за сообщение пользователя");
        let view = hub.room(&room.id)?;
        assert!(view.room.compact.is_some(), "авто-сжатие должно сработать по бюджету");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn automatic_compaction_preserves_queued_agent_unread_messages() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Очередь", &dir.to_string_lossy())?;
        hub.patch_preferences(serde_json::json!({"context_compaction": {"safety_gate": true, "auto_percent": 10, "assume_window": 1000}}))?;
        let message = |seq, author, text: String| Message {
            seq, author, kind: MessageKind::Chat, text, ts: Utc::now(), attachments: Vec::new(), plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "обсуждение проекта ".repeat(100)));
            hub.push_message(st, message(2, Author::Claude, "Решение принято".into()));
            hub.push_message(st, message(3, Author::User, "@all выполните новую задачу целиком".into()));
            st.room.cursors.insert(AgentId::Claude, 2);
            st.room.cursors.insert(AgentId::Codex, 2);
            hub.maybe_auto_compact(st, AgentId::Claude, &hub.preferences(), &[AgentId::Codex]);
            assert!(st.room.compact.is_some(), "сжатие должно сработать");
            assert_eq!(st.room.cursors[&AgentId::Claude], 2);
            assert_eq!(st.room.cursors[&AgentId::Codex], 2);
            let summary = &st.room.compact.as_ref().unwrap().summary;
            assert!(!summary.contains("выполните новую задачу"), "непрочитанная задача не должна заменяться сводкой");
            for agent in [AgentId::Claude, AgentId::Codex] {
                assert!(st.messages.iter().any(|m| m.seq > st.room.cursors[&agent] && m.text.contains("выполните новую задачу целиком")));
            }
            hub.store.save_room(&st.room)?;
        }
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let view = hub.room(&room.id)?;
        assert_eq!(view.room.cursors[&AgentId::Codex], 2, "ожидающий курсор сохраняется после перезапуска");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_compaction_disabled_without_safety_gate() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Безопасность", &dir.to_string_lossy())?;
        // auto_percent задан, но safety_gate выключен — авто-сжатие не должно сработать.
        hub.patch_preferences(serde_json::json!({"context_compaction": {"auto_percent": 10, "assume_window": 1000}}))?;
        let message = |seq, author, text: String| Message {
            seq, author, kind: MessageKind::Chat, text, ts: Utc::now(), attachments: Vec::new(), plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "обсуждение проекта ".repeat(100)));
            hub.push_message(st, message(2, Author::Claude, "решение".into()));
            st.room.cursors.insert(AgentId::Claude, 1);
            hub.maybe_auto_compact(st, AgentId::Claude, &hub.preferences(), &[]);
            assert!(st.room.compact.is_none(), "авто-сжатие должно быть отключено без safety_gate");
        }
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn token_comparison_splits_journal_of_room_by_compaction() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Замеры", &dir.to_string_lossy())?;
        let other = hub.create_room("Другой", &dir.to_string_lossy())?;
        let entry = |room_id: &str, prompt: u64, after: bool| crate::tokens::TokenUsage {
            ts: Utc::now(),
            room_id: room_id.into(),
            agent: AgentId::Claude,
            prompt_tokens: prompt,
            response_tokens: 10,
            context_used: None,
            window: None,
            after_compaction: after,
            profile: None,
            provider: None,
            model: None,
            input_tokens: None,
            output_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            exact: false,
            models: Vec::new(),
        };
        let path = dir.join("tokens.jsonl");
        for usage in [entry(&room.id, 900, false), entry(&room.id, 100, true), entry(&other.id, 5000, false)] {
            crate::tokens::append_usage(&path, &usage);
        }
        let comparison = hub.token_comparison(Some(&room.id));
        assert_eq!(comparison.before.turns, 1, "чужая комната не попадает в сравнение");
        assert_eq!(comparison.before.average_prompt_tokens(), 900);
        assert_eq!(comparison.after.average_prompt_tokens(), 100);
        assert_eq!(hub.token_usage(Some(&room.id), 10).len(), 2);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn queued_agent_survives_restart_after_compaction_and_gets_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config.clone(), &dir)?;
        let room = hub.create_room("Перезапуск", &dir.to_string_lossy())?;
        hub.patch_preferences(serde_json::json!({
            "context_compaction": {"safety_gate": true, "auto_percent": 10, "assume_window": 1000},
            "resume_interrupted": true,
            "max_concurrent_agents": 1
        }))?;
        let message = |seq, author, text: String| Message {
            seq, author, kind: MessageKind::Chat, text, ts: Utc::now(), attachments: Vec::new(), plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            // Создаём историю, при которой сработает авто-сжатие.
            hub.push_message(st, message(1, Author::User, "обсуждение проекта ".repeat(100)));
            hub.push_message(st, message(2, Author::Claude, "Решение принято".into()));
            hub.push_message(st, message(3, Author::User, "@all продолжайте работу".into()));
            st.room.cursors.insert(AgentId::Claude, 2);
            st.room.cursors.insert(AgentId::Codex, 2);
            // Сжимаем контекст для Claude, Codex в ожидании — его курсор должен сохраниться.
            hub.maybe_auto_compact(st, AgentId::Claude, &hub.preferences(), &[AgentId::Codex]);
            assert!(st.room.compact.is_some(), "сжатие должно сработать");
            // Эмулируем прерванную сессию: Claude был in_flight, Codex ждала очереди.
            st.room.in_flight = vec![AgentId::Claude];
            st.room.queued = vec![AgentId::Codex];
            hub.store.save_room(&st.room)?;
        }
        drop(hub);
        // Перезапуск: оба агента должны получить ход.
        let hub = Hub::new(config, &dir)?;
        hub.recover_interrupted();
        // Даём время на запуск упавших процессов (бинарь отсутствует).
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let view = hub.room(&room.id).unwrap();
                if view.busy.is_empty() && view.queued.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await?;
        let msgs = hub.messages(&room.id)?;
        assert!(msgs.iter().any(|m| m.author == Author::Claude && m.kind == MessageKind::Error), "Claude должен был попытаться выполнить ход");
        assert!(msgs.iter().any(|m| m.author == Author::Codex && m.kind == MessageKind::Error), "Codex должна была получить ход после восстановления очереди");
        // Курсоры обоих агентов должны остаться после сжатия.
        let view = hub.room(&room.id)?;
        assert_eq!(view.room.cursors[&AgentId::Claude], 2, "курсор Claude сохраняется");
        assert_eq!(view.room.cursors[&AgentId::Codex], 2, "курсор Codex сохраняется после сжатия и перезапуска");
        assert!(view.room.compact.is_some(), "сжатие сохраняется");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn repeated_compaction_keeps_earlier_summary() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Повторное сжатие", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "настрой деплой через scripts/deploy.sh"));
        }
        hub.compact(&room.id, "Решение: деплой настроен через scripts/deploy.sh")?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            // seq 2 занят границей первого сжатия.
            hub.push_message(st, message(3, Author::User, "добавь тесты в tests/smoke.rs"));
        }
        let compacted = hub.compact(&room.id, "Дальше: тесты в tests/smoke.rs")?;
        let summary = &compacted.compact.as_ref().expect("сводка действует").summary;
        assert!(summary.contains("deploy.sh"), "прежняя сводка потеряна: {summary}");
        assert!(summary.contains("smoke.rs"), "новая часть потеряна: {summary}");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn clear_context_drops_saved_summary() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Очистка", &workspace)?;
        let message = |seq: u64, author: Author, text: &str| Message {
            seq,
            author,
            kind: MessageKind::Chat,
            text: text.into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        };
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            hub.push_message(st, message(1, Author::User, "пароль лежит в secret.toml"));
        }
        hub.compact(&room.id, "Сводка: секреты в secret.toml")?;
        hub.clear_context(&room.id)?;
        assert!(hub.room(&room.id)?.room.compact.is_none(), "очистка должна отменять действующую сводку");
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            // seq 2 и 3 заняты границей сжатия и очистки.
            hub.push_message(st, message(4, Author::User, "новая задача про README.md"));
        }
        let preview = hub.preview_summary(&room.id)?;
        assert!(preview.contains("README.md"), "новое сообщение не попало в сводку: {preview}");
        assert!(!preview.contains("secret.toml"), "история до очистки вернулась в сводку: {preview}");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn summary_merge_keeps_both_parts_and_caps_the_length() {
        let merged = merge_summaries("решение по config.toml", "новая работа по build.sh");
        assert!(merged.contains("config.toml") && merged.contains("build.sh"), "{merged}");
        assert!(merge_summaries("", "единственная сводка") == "единственная сводка");
        // Переполнение обрезает начало прежней сводки, новая часть сохраняется целиком.
        let long = "старое ".repeat(6_000);
        let merged = merge_summaries(&long, "новое решение по build.sh");
        assert!(merged.chars().count() <= 20_000, "слишком длинная сводка: {}", merged.chars().count());
        assert!(merged.contains("build.sh"), "новая часть должна сохраняться: {merged}");
        assert!(merged.starts_with("Сводка предыдущего сжатия"), "{merged}");
    }

    #[test]
    fn turn_after_compact_starts_from_summary() -> anyhow::Result<()> {
        let fresh = [Message {
            seq: 2,
            author: Author::User,
            kind: MessageKind::Chat,
            text: "новая задача".into(),
            ts: Utc::now(),
            attachments: Vec::new(),
            plan: false,
        }];
        let prompt = format_turn_prompt(
            AgentId::Claude,
            &[&fresh[0]],
            "",
            false,
            Some("Решение: использовать crates/mecode-core/src/store.rs"),
        );
        assert!(prompt.contains("Решение: использовать crates/mecode-core/src/store.rs"), "нет сводки: {prompt}");
        assert!(prompt.contains("новая задача"), "нет свежих сообщений: {prompt}");
        // Продолжающая сессия CLI не дублирует сводку.
        let prompt = format_turn_prompt(AgentId::Claude, &[&fresh[0]], "", true, None);
        assert!(!prompt.contains("Сводка предыдущего обсуждения"), "лишняя сводка: {prompt}");
        Ok(())
    }

    #[test]
    fn summary_keeps_tasks_files_and_open_work() {
        let messages = vec![
            Message {
                seq: 1,
                author: Author::User,
                kind: MessageKind::Chat,
                text: "Перенеси логику в src/lib.rs".into(),
                ts: Utc::now(),
                attachments: Vec::new(),
                plan: false,
            },
            Message {
                seq: 2,
                author: Author::Claude,
                kind: MessageKind::Chat,
                text: "Готово: изменил src/lib.rs и tests/smoke.rs".into(),
                ts: Utc::now(),
                attachments: Vec::new(),
                plan: false,
            },
            Message {
                seq: 3,
                author: Author::User,
                kind: MessageKind::Chat,
                text: "А что с README.md?".into(),
                ts: Utc::now(),
                attachments: Vec::new(),
                plan: false,
            },
        ];
        let refs: Vec<&Message> = messages.iter().collect();
        let summary = build_summary(&refs);
        assert!(summary.contains("Задачи пользователя"), "{summary}");
        assert!(summary.contains("src/lib.rs"), "{summary}");
        assert!(summary.contains("tests/smoke.rs"), "{summary}");
        assert!(summary.contains("README.md"), "{summary}");
        assert!(summary.contains("Незавершённое"), "{summary}");
    }

    #[tokio::test]
    async fn steer_replaces_only_targeted_agents_waiting_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Steer", &workspace)?;
        hub.send(&room.id, "первое", SendOptions::default())?;
        assert_eq!(hub.room(&room.id)?.queued, [AgentId::Codex]);
        hub.send(&room.id, "@codex поменяй задачу", SendOptions { steer: true, ..SendOptions::default() })?;
        let state = hub.room(&room.id)?;
        assert_eq!(state.queued, [AgentId::Codex], "ход Codex заменён, а не продублирован");
        assert_eq!(hub.concurrency().queued, 1);
        assert!(state.busy.contains(&AgentId::Claude), "Claude не должен быть остановлен");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn failed_cli_launch_keeps_message_for_next_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let room = hub.create_room("Сбой", &workspace)?;
        hub.send(&room.id, "@claude сделай задачу", SendOptions::default())?;
        for _ in 0..100 {
            if hub.room(&room.id)?.busy.is_empty() && hub.room(&room.id)?.queued.is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let state = hub.room(&room.id)?;
        assert!(state.busy.is_empty());
        let cursor = state.room.cursors.get(&AgentId::Claude).copied().unwrap_or(0);
        assert_eq!(cursor, 0, "курсор не должен уйти за сообщение, которое агент не получил");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn global_limit_queues_turns_across_rooms_and_stop_removes_waiters() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        // Несуществующий путь исключает реальные запросы даже при установленном провайдере.
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        let hub = Hub::new(config, &dir)?;
        let mut prefs = hub.preferences();
        prefs.max_concurrent_agents = Some(1);
        hub.set_preferences(prefs)?;
        let workspace = dir.to_string_lossy().into_owned();
        let first = hub.create_room("First", &workspace)?;
        let second = hub.create_room("Second", &workspace)?;
        let mut events = hub.subscribe();
        hub.send(&first.id, "first", SendOptions::default())?;
        hub.send(&second.id, "second", SendOptions::default())?;
        hub.send(&second.id, "second again", SendOptions::default())?;
        assert_eq!(hub.concurrency().running, 1);
        assert_eq!(hub.concurrency().queued, 3);
        assert_eq!(hub.room(&first.id)?.queued, [AgentId::Codex]);
        assert_eq!(hub.room(&second.id)?.queued, [AgentId::Claude, AgentId::Codex]);
        hub.stop(&second.id)?;
        assert_eq!(hub.concurrency().queued, 1);
        assert!(hub.room(&second.id)?.queued.is_empty());

        let mut statuses = Vec::new();
        let mut cancelled = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            while statuses.len() < 4 {
                match events.recv().await? {
                    Event::AgentStatus { room_id, agent, busy } => {
                        assert_eq!(room_id, first.id);
                        statuses.push((agent, busy));
                    }
                    Event::AgentQueued { room_id, agent, queued: false } if room_id == second.id => {
                        cancelled.push(agent);
                    }
                    _ => {}
                }
            }
            Ok::<_, anyhow::Error>(())
        }).await??;
        assert_eq!(statuses, [(AgentId::Claude, true), (AgentId::Claude, false), (AgentId::Codex, true), (AgentId::Codex, false)]);
        assert_eq!(cancelled, [AgentId::Claude, AgentId::Codex]);
        assert_eq!(hub.concurrency().running, 0);
        assert_eq!(hub.concurrency().queued, 0);
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn auto_title_uses_first_message_without_changing_manual_titles() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let mut config = Config::default();
        config.claude.bin = dir.join("not-an-agent").to_string_lossy().into_owned();
        let hub = Hub::new(config, &dir)?;
        let workspace = dir.to_string_lossy().into_owned();
        let generated = hub.create_room("", &workspace)?;
        let manual = hub.create_room("", &workspace)?;
        hub.rename(&manual.id, "Вручную")?;
        let mut prefs = hub.preferences();
        prefs.auto_title_rooms = true;
        hub.set_preferences(prefs)?;
        hub.send(&generated.id, "@CLAUDE, Исправь   сборку\nПодробности", SendOptions::default())?;
        hub.send(&generated.id, "@claude Другая задача", SendOptions::default())?;
        hub.send(&manual.id, "@claude Исправь сборку", SendOptions::default())?;
        assert_eq!(hub.room(&generated.id)?.room.title, "Исправь сборку");
        assert_eq!(hub.room(&manual.id)?.room.title, "Вручную");
        tokio::time::timeout(Duration::from_secs(5), async {
            while hub.concurrency().running != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await?;
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn creates_room_and_persists() {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let room = hub.create_room("", dir.to_str().unwrap()).unwrap();
        hub.set_target(&room.id, Target::Codex).unwrap();
        hub.rename(&room.id, "Мой чат").unwrap();
        drop(hub);
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let rooms = hub.list_rooms();
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].room.default_target, Target::Codex);
        assert_eq!(rooms[0].room.title, "Мой чат");

        let att = hub.add_attachment(&room.id, "..\\..\\x/../ev il?.PNG", b"img").unwrap();
        assert_eq!(att.name, "ev il_.PNG");
        assert!(att.is_image);
        assert!(att.path.starts_with(std::path::absolute(dir.join("rooms").join(&room.id)).unwrap()));
        assert!(hub.add_attachment(&room.id, "a.txt", b"").is_err());

        let p = hub.save_prompt(SavedPrompt { id: String::new(), title: String::new(), text: "Проверь тесты".into() }).unwrap();
        assert_eq!(p.title, "Проверь тесты");
        hub.save_prompt(SavedPrompt { title: "T".into(), ..p.clone() }).unwrap();
        assert_eq!(hub.prompts().len(), 1);
        assert_eq!(hub.prompts()[0].title, "T");
        hub.delete_prompt(&p.id).unwrap();
        assert!(hub.prompts().is_empty());

        hub.delete(&room.id).unwrap();
        assert!(hub.list_rooms().is_empty());
        assert!(!dir.join("rooms").join(&room.id).exists());
        assert!(hub.delete("../x").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn missing_agents(dir: &std::path::Path) -> Config {
        let mut config = Config::default();
        let missing = dir.join("not-an-agent").to_string_lossy().into_owned();
        config.claude.bin = missing.clone();
        config.codex.bin = missing;
        config
    }

    /// Ждёт, пока все ходы комнаты закончатся (или истечёт срок).
    async fn settle(hub: &Arc<Hub>, room_id: &str) {
        let deadline = std::time::Instant::now();
        while deadline.elapsed() < std::time::Duration::from_secs(10) {
            let view = hub.room(room_id).unwrap();
            if view.busy.is_empty() && view.queued.is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("ходы комнаты не завершились");
    }

    #[test]
    fn provider_error_without_text_marks_run_failed() {
        use crate::runs::RunStatus;
        assert_eq!(Hub::turn_status(false, &None, &None), RunStatus::Ok, "обычный ход");
        assert_eq!(
            Hub::turn_status(false, &None, &Some("401 Unauthorized".into())),
            RunStatus::Failed,
            "ошибка провайдера без ответа — сбойный ход"
        );
        assert_eq!(Hub::turn_status(false, &Some("упал".into()), &None), RunStatus::Failed);
        assert_eq!(
            Hub::turn_status(true, &Some("упал".into()), &Some("401".into())),
            RunStatus::Canceled,
            "отмена важнее сбоя"
        );
    }

    #[tokio::test]
    async fn failed_run_is_journalled_and_retry_links_to_it() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(missing_agents(&dir), &dir)?;
        let room = hub.create_room("Журнал", &dir.to_string_lossy())?;
        hub.send(&room.id, "Сделай шаг", SendOptions::default())?;
        settle(&hub, &room.id).await;

        // Сообщение без упоминаний уходит всем включённым агентам: запись на каждый ход.
        let runs = hub.runs(Some(&room.id), 10);
        assert_eq!(runs.len(), 2, "оба хода попали в журнал: {runs:?}");
        let failed = runs.iter().find(|run| run.agent == AgentId::Claude).expect("запуск Claude");
        assert_eq!(failed.status, crate::runs::RunStatus::Failed);
        assert!(failed.error.is_some(), "у сбойного запуска есть причина");
        assert_eq!(failed.last_seq, 1);
        assert!(failed.duration_ms.is_some());
        assert!(failed.response_seq.is_none(), "ответа не было");

        hub.retry_run(&failed.id)?;
        settle(&hub, &room.id).await;
        let runs = hub.runs(Some(&room.id), 10);
        assert_eq!(runs.len(), 3, "повтор добавил новый запуск");
        let retried = runs.iter().find(|run| run.retry_of.as_deref() == Some(failed.id.as_str()));
        assert!(retried.is_some(), "новый запуск ссылается на исходный: {runs:?}");

        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn branch_copies_history_to_the_message_and_starts_fresh_sessions() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Ветка", &dir.to_string_lossy())?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let st = rooms.get_mut(&room.id).unwrap();
            let message = |seq, author, text: &str| Message {
                seq, author, kind: MessageKind::Chat, text: text.into(), ts: Utc::now(), attachments: Vec::new(), plan: false,
            };
            hub.push_message(st, message(1, Author::User, "первый шаг"));
            hub.push_message(st, message(2, Author::Claude, "ответ"));
            hub.push_message(st, message(3, Author::User, "позже"));
            // У исходного чата есть продолжение сессии: ветка его не наследует.
            st.room.sessions.insert(AgentId::Claude, "session-1".into());
            st.room.cursors.insert(AgentId::Claude, 3);
            hub.store.save_room(&st.room)?;
        }
        let branch = hub.branch(&room.id, 2, None)?;
        assert_eq!(branch.parent_id.as_deref(), Some(room.id.as_str()));
        assert_eq!(branch.branch.as_ref().map(|origin| (origin.room.as_str(), origin.seq)), Some((room.id.as_str(), 2)));
        assert!(branch.title.ends_with("(ветка)"), "название ветки: {}", branch.title);
        assert!(branch.sessions.is_empty(), "ветка начинает новые сессии");
        assert!(branch.cursors.is_empty(), "агенты получают скопированную историю в первом ходе");

        let messages = hub.messages(&branch.id)?;
        assert_eq!(messages.len(), 2, "копия истории до выбранного сообщения");
        assert_eq!(messages[1].text, "ответ");
        drop(hub);

        // История ветки независима: новое сообщение продолжает её, исходный чат не меняется.
        let hub = Hub::new(Config::default(), &dir)?;
        let view = hub.room(&room.id)?;
        assert_eq!(view.room.branch, None);
        let mut rooms = hub.rooms.lock().unwrap();
        let st = rooms.get_mut(&branch.id).unwrap();
        hub.push(st, Author::User, MessageKind::Chat, "дальше".into());
        assert_eq!(st.messages.last().unwrap().seq, 3);
        drop(rooms);
        assert_eq!(hub.messages(&room.id)?.len(), 3, "исходный чат не изменился");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn abandoned_run_marked_interrupted_after_restart() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let record = crate::runs::RunRecord {
            id: "run-1".into(),
            room_id: "room".into(),
            agent: AgentId::Claude,
            created: Utc::now(),
            finished: None,
            status: crate::runs::RunStatus::Running,
            prompt_seq: 1,
            last_seq: 2,
            retry_of: None,
            branch: None,
            error: None,
            duration_ms: None,
            first_text_ms: None,
            activities: Vec::new(),
            response_seq: None,
        };
        crate::runs::append(&dir.join("runs.jsonl"), &record);
        let hub = Hub::new(Config::default(), &dir)?;
        let runs = hub.runs(None, 10);
        assert_eq!(runs[0].status, crate::runs::RunStatus::Interrupted, "оборванный запуск помечен");
        assert!(runs[0].finished.is_some());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn due_automation_sends_prompt_and_skips_missed_without_catch_up() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(missing_agents(&dir), &dir)?;
        let room = hub.create_room("Расписание", &dir.to_string_lossy())?;
        let draft = |catch_up: bool| crate::automations::AutomationDraft {
            id: None,
            title: "Сводка".into(),
            room_id: room.id.clone(),
            prompt: "Сделай сводку".into(),
            schedule: crate::automations::Schedule::Interval { minutes: 60 },
            enabled: true,
            weekdays: vec![],
            utc_offset_minutes: Some(180),
            catch_up,
        };
        let regular = hub.save_automation(draft(false))?;
        let missed = hub.save_automation(draft(false))?;
        // Первое: срок наступил только что. Второе: простой на три часа при интервале в час.
        let started = Utc::now();
        {
            let mut store = hub.automations.list()?;
            let now = Utc::now();
            for entry in store.iter_mut() {
                entry.schedule_since = Some(if entry.id == regular.id { now - chrono::TimeDelta::minutes(61) } else { now - chrono::TimeDelta::hours(3) });
            }
            // Хранилище пишется целиком: сохраняем отметки через публичный API.
            std::fs::write(dir.join("automations.json"), serde_json::to_vec(&store)?)?;
        }
        hub.run_due_automations(started)?;
        let after = hub.automations()?;
        let regular = after.iter().find(|entry| entry.id == regular.id).unwrap();
        assert_eq!(regular.last_status.as_deref(), Some("Промпт отправлен"));
        let missed = after.iter().find(|entry| entry.id == missed.id).unwrap();
        assert!(
            missed.last_status.as_deref().is_some_and(|status| status.contains("Пропущено")),
            "пропуск без догона отмечается: {:?}",
            missed.last_status
        );

        settle(&hub, &room.id).await;
        // С догоном тот же пропуск выполняется.
        let catch_up = hub.save_automation(crate::automations::AutomationDraft {
            id: Some(missed.id.clone()),
            title: "Сводка".into(),
            room_id: room.id.clone(),
            prompt: "Сделай сводку".into(),
            schedule: crate::automations::Schedule::Interval { minutes: 60 },
            enabled: true,
            weekdays: vec![],
            utc_offset_minutes: Some(180),
            catch_up: true,
        })?;
        {
            let mut store = hub.automations.list()?;
            for entry in store.iter_mut().filter(|entry| entry.id == catch_up.id) {
                entry.schedule_since = Some(Utc::now() - chrono::TimeDelta::hours(3));
                entry.last_run = None;
            }
            std::fs::write(dir.join("automations.json"), serde_json::to_vec(&store)?)?;
        }
        hub.run_due_automations(started)?;
        let retried = hub.automations()?.into_iter().find(|entry| entry.id == catch_up.id).unwrap();
        assert_eq!(retried.last_status.as_deref(), Some("Промпт отправлен"));

        settle(&hub, &room.id).await;
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn api_profile_url_change_keeps_history_but_starts_a_new_external_session() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-api-profile-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_quick_room("", None)?;
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        hub.patch_preferences(serde_json::json!({ "acp_profiles": { "entries": { id.name(): {
            "name": "Old", "alias": "old", "launch": { "bin": "", "args": [] },
            "claude_api": { "base_url": "https://old.example.test", "model": "m1" }
        } } } }))?;
        {
            let mut rooms = hub.rooms.lock().unwrap();
            let state = rooms.get_mut(&room.id).unwrap();
            state.room.sessions.insert(id, "claude-session".into());
            state.messages.push(msg(1, Author::User, "history"));
        }
        let new_api = agents::claude_api::ClaudeApi {
            base_url: "https://new.example.test".into(),
            model: "m1".into(),
            ..Default::default()
        };
        hub.update_api_profile(id, "New".into(), "new".into(), new_api.clone())?;
        let after = hub.room(&room.id)?;
        assert!(!after.room.sessions.contains_key(&id), "сессия прежнего API не продолжается");
        assert_eq!(hub.messages(&room.id)?.len(), 1, "история MeCode сохраняется");
        let profile = hub.preferences().acp_profiles.get(id).cloned().unwrap();
        assert_eq!(profile.name, "New");
        assert_eq!(profile.alias, "new");
        assert_eq!(profile.claude_api.as_ref().unwrap().base_url, new_api.base_url);
        // Конфликт псевдонима: файл настроек и профиль не меняются частично.
        assert!(hub.update_api_profile(id, "Broken".into(), "claude".into(), new_api).is_err());
        assert_eq!(hub.preferences().acp_profiles.get(id).unwrap().name, "New");
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let restored = hub.preferences().acp_profiles.get(id).cloned().unwrap();
        assert_eq!((restored.name.as_str(), restored.alias.as_str()), ("New", "new"));
        assert_eq!(restored.claude_api.unwrap().base_url, "https://new.example.test");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
