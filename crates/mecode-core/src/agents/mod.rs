//! Запуск агентов через их CLI (`claude -p`, `codex exec`) с потоковым JSONL-выводом.
//! Работают по подпискам пользователя, API-ключи не нужны.

pub mod acp;
pub mod claude;
mod claude_catalog;
pub(crate) mod claude_context;
pub(crate) mod claude_live;
pub(crate) mod door;
pub mod chat_api;
pub mod claude_api;
pub mod codex;
pub(crate) mod codex_server;
pub mod freehand;
pub mod info;
mod running;
#[cfg(target_os = "linux")]
mod secret_service;
mod shell;
pub mod tool_loop;
pub mod tuning;

/// Scope only the child process, never the environment of Mecode or another agent.
pub(crate) fn apply_account(cmd: &mut tokio::process::Command, agent: crate::AgentId, home: Option<&std::path::Path>) {
    cmd.env("MECODE_MANAGED_TURN","1");
    let Some(home) = home else { return };
    match agent {
        crate::AgentId::Codex => {
            cmd.env("CODEX_HOME", home).env_remove("OPENAI_API_KEY").env_remove("CODEX_API_KEY")
                .env_remove("CODEX_ACCESS_TOKEN").env_remove("OPENAI_BASE_URL");
        }
        crate::AgentId::Claude => {
            cmd.env("CLAUDE_CONFIG_DIR", home).env_remove("ANTHROPIC_API_KEY")
                .env_remove("ANTHROPIC_AUTH_TOKEN").env_remove("CLAUDE_CODE_OAUTH_TOKEN")
                .env_remove("ANTHROPIC_BASE_URL");
        }
        _ => {}
    }
}

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::Sender;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::mcp::McpServerConfig;

fn cli_servers(spec: &TurnSpec) -> std::collections::BTreeMap<String, &McpServerConfig> {
    let mut servers = std::collections::BTreeMap::new();
    for server in spec.mcp_servers.iter().filter(|s| s.cli_agents) {
        let slug: String = server.name.chars().take(36).map(|c| {
            if c.is_ascii_alphanumeric() { c } else { '_' }
        }).collect();
        let base = format!("mecode_{slug}");
        let mut name = base.clone();
        let mut i = 1;
        while servers.contains_key(&name) {
            i += 1;
            name = format!("{base}_{i}");
        }
        servers.insert(name, server);
    }
    servers
}
use crate::model::{AgentId, AgentSettings, Limits, Permission};
use crate::process::ProcessTree;
use running::Running;

/// Готовая картинка агента: файл на диске или, если его нет, содержимое в base64.
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    File(std::path::PathBuf),
    Base64(String),
}

/// Что агент сообщает во время хода.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    /// ID сессии CLI, чтобы следующий ход продолжил тот же разговор.
    Session(String),
    /// CLI сжал свой контекст. Размеры до и после он сообщает не всегда.
    ContextCompacted { before: Option<u64>, after: Option<u64> },
    /// Кусок текста, который агент печатает сейчас (до готовой реплики `Text`).
    Delta(String),
    /// Реплика в чат.
    Text(String),
    /// Картинка, которую нарисовал агент. Прикрепляется к его следующей реплике.
    Image(Picture),
    /// Действие: команда, правка файла, инструмент.
    Activity(String),
    /// Live tool status, never appended as a second history entry.
    Progress(String),
    /// Агент завёл или изменил свой список шагов.
    Plan(crate::plan::PlanChange),
    /// Local inspection only. Never include shell output in chat or prompts.
    Terminal(crate::hub::console::ShellEvent),
    /// Non-fatal provider diagnostic, never a failed workflow step.
    Warning(String),
    Error(String),
    /// Заполненность контекста; `None` = это поле не изменилось.
    Context { used: Option<u64>, window: Option<u64> },
    /// Точная разбивка окна от самого CLI.
    ContextReport(Box<crate::model::ContextReport>),
    /// Atomic Codex context snapshot, with optional per-call input/output counters.
    CodexContext(crate::model::ContextUsage),
    /// Точный usage хода из финального события провайдера (пишется в журнал один раз).
    Usage(crate::tokens::TurnUsage),
    Limits(Box<Limits>),
    /// Агент прочитал сообщения чата до этого номера, не прерывая ход.
    Delivered(u64),
}

/// Возможности адаптера. Сериализуются в API, чтобы интерфейс не показывал
/// недоступные действия: `models`/`limits` — есть ли список моделей и лимиты подписки,
/// `permissions` — какие варианты `Permission` адаптер действительно учитывает.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub models: bool,
    pub limits: bool,
    pub permissions: Vec<Permission>,
    /// `true` — режимы разрешений задают изоляцию процесса провайдера.
    /// `false` — режимы только выбирают ответ на запросы разрешения агента (ACP):
    /// сам агент работает без песочницы Mecode, и это не скрывается.
    pub sandbox: bool,
}

impl Capabilities {
    pub fn supports_permission(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }
}

/// Общий тип адаптера провайдера: фиксированные ID `claude`/`codex` и внешний ACP-агент,
/// включая профили `acp-<uuid>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Adapter {
    Claude,
    Codex,
    Acp,
}

impl Adapter {
    /// Имя типа в API и настройках.
    pub fn name(self) -> &'static str {
        match self {
            Adapter::Claude => "claude",
            Adapter::Codex => "codex",
            Adapter::Acp => "acp",
        }
    }

    /// Агент по умолчанию для этого типа; профиль ACP подставляется отдельно.
    pub fn agent(self) -> AgentId {
        match self {
            Adapter::Claude => AgentId::Claude,
            Adapter::Codex => AgentId::Codex,
            Adapter::Acp => AgentId::Acp,
        }
    }

    /// Что адаптер умеет на самом деле.
    /// ACP не сообщает список моделей и не отдаёт лимиты подписки, поэтому `models`/`limits` = false.
    /// Для ACP `Read`/`Edits` задают лишь ответ на `session/request_permission`:
    /// `Read` отклоняет все запросы, `Edits` разрешает их. Песочницы и проверки `Auto`/`Full` нет,
    /// поэтому эти варианты не заявлены.
    pub fn capabilities(self) -> Capabilities {
        match self {
            Adapter::Claude => Capabilities {
                models: true,
                limits: true,
                permissions: vec![Permission::Read, Permission::Edits, Permission::Auto, Permission::Full],
                sandbox: true,
            },
            Adapter::Codex => Capabilities {
                models: true,
                limits: true,
                permissions: vec![Permission::Read, Permission::Edits, Permission::Auto, Permission::Full],
                sandbox: true,
            },
            Adapter::Acp => Capabilities {
                models: false,
                limits: false,
                permissions: vec![Permission::Read, Permission::Edits],
                sandbox: false,
            },
        }
    }

    /// Модели адаптера. Claude отдаёт известные псевдонимы, Codex спрашивает `app-server`,
    /// ACP списка моделей не предоставляет.
    pub async fn models(self, cfg: &Config) -> anyhow::Result<Vec<info::ModelInfo>> {
        match self {
            Adapter::Claude => claude_catalog::models(&cfg.claude).await,
            Adapter::Codex => info::codex_models(&cfg.codex).await,
            Adapter::Acp => bail!("ACP-агент не сообщает список моделей"),
        }
    }

    /// Лимиты подписки. Claude тратит крошечную часть лимита на пробный запрос,
    /// Codex спрашивает `account/rateLimits/read`; `probe_dir` нужен только Claude.
    /// ACP лимитов не отдаёт. `free` запрещает запрос к модели, если старый Claude Code иначе ответить не может.
    pub async fn limits(self, cfg: &Config, probe_dir: &Path, free: bool) -> anyhow::Result<Limits> {
        match self {
            Adapter::Claude => {
                let limits = async {
                    match info::claude_usage(&cfg.claude, probe_dir).await {
                        Err(_) if !free => info::claude_limits_probe(&cfg.claude, probe_dir).await,
                        reply => reply,
                    }
                };
                let (limits, auth) = tokio::join!(limits, info::claude_auth(&cfg.claude));
                let (plan, account) = auth.unwrap_or_default();
                limits.map(|limits| Limits { plan: plan.or(limits.plan), account, ..limits })
            }
            Adapter::Codex => {
                let (limits, account) = tokio::join!(
                    info::codex_limits(&cfg.codex),
                    info::codex_account(&cfg.codex)
                );
                limits.map(|limits| Limits { account, ..limits })
            }
            Adapter::Acp => bail!("ACP-агент не сообщает лимиты подписки"),
        }
    }

    /// Один ход агента: запуск процесса, поток событий и отмена по `cancel`.
    pub async fn run_turn(
        self,
        cfg: &Config,
        spec: TurnSpec,
        tx: Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> anyhow::Result<()> {
        match self {
            Adapter::Acp => {
                let acp = acp::AcpConfig {
                    bin: cfg.acp.bin.clone(),
                    args: cfg.acp.extra_args.clone(),
                    env: spec.env.clone(),
                    mcp_servers: spec.mcp_servers.clone(),
                };
                // Mecode не ограничивает ACP-агента песочницей: Read отклоняет все запросы,
                // Edits разрешает. Остальные режимы для ACP не заявлены.
                let allow_tools = spec.settings.permission != Permission::Read;
                let prompt = if spec.system.is_empty() { spec.prompt.clone() } else { format!("{}\n\n{}", spec.system, spec.prompt) };
                let turn = acp::AcpTurn { workspace: spec.workspace.clone(), session: spec.session.clone(), prompt, allow_tools };
                acp::run_turn(&acp, turn, tx, cancel).await
            }
            Adapter::Claude => {
                let (cmd, stdin) = claude::command(&cfg.claude, &spec);
                let lines = std::sync::Mutex::new(claude::Lines::default());
                run_jsonl(cmd, stdin, |v| lines.lock().unwrap().read(&v), &tx, cancel, spec.launch_retries).await
            }
            Adapter::Codex => {
                codex::learn_options(&cfg.codex).await;
                let (cmd, stdin) = codex::command(&cfg.codex, &spec);
                let rollout = std::sync::Mutex::new((spec.session.clone(), false));
                let pictures = std::sync::Mutex::new(codex::DrawnPictures::new(cfg.codex.account_home.clone(), spec.session.clone()));
                let res = run_jsonl(
                    cmd,
                    stdin,
                    |v| {
                        if v["type"] == "turn.completed" {
                            rollout.lock().unwrap().1 = true;
                        }
                        let evs = pictures.lock().unwrap().add_to(codex::parse_line(&v));
                        for ev in &evs {
                            if let AgentEvent::Session(id) = ev {
                                rollout.lock().unwrap().0 = Some(id.clone());
                            }
                        }
                        evs
                    },
                    &tx,
                    cancel,
                    spec.launch_retries,
                )
                .await;
                // После прерванного запуска журнал может заканчиваться предыдущим
                // ходом. Из него допустимо обновить только лимиты аккаунта.
                for picture in pictures.into_inner().unwrap().take() {
                    let _ = tx.send(picture).await;
                }
                let home = cfg.codex.account_home.clone();
                let (session, completed) = rollout.into_inner().unwrap();
                if let Some(id) = session
                    && let Ok(evs) = tokio::task::spawn_blocking(move || codex::read_rollout_stats(&id, home)).await {
                        for ev in evs {
                            if completed || matches!(ev, AgentEvent::Limits(_)) {
                                let _ = tx.send(ev).await;
                            }
                        }
                    }
                res
            }
        }
    }
}

impl From<AgentId> for Adapter {
    /// Профиль `acp-<uuid>` использует тот же адаптер, что и базовый ACP.
    fn from(agent: AgentId) -> Self {
        match agent {
            AgentId::Claude => Adapter::Claude,
            AgentId::Codex => Adapter::Codex,
            AgentId::Acp | AgentId::AcpProfile(_) => Adapter::Acp,
        }
    }
}

impl From<Adapter> for AgentId {
    fn from(adapter: Adapter) -> Self {
        adapter.agent()
    }
}

/// Чем ход отличается от обычного ответа на сообщения чата.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Task {
    #[default]
    Reply,
    /// CLI сжимает собственный контекст; `prompt` — пожелание, что сохранить.
    Compact,
    /// Вопрос в сторону: ответ даёт временная копия сессии, сама сессия не меняется.
    Aside,
    /// Замер размера запроса: все инструменты обычного хода, в истории CLI ничего не остаётся.
    Probe,
}

/// Один ход агента.
#[derive(Clone, Debug)]
pub struct TurnSpec {
    pub agent: AgentId,
    pub task: Task,
    pub workspace: PathBuf,
    /// Сессия для продолжения; `None` = новая.
    pub session: Option<String>,
    /// Новые сообщения чата, оформленные для агента.
    pub prompt: String,
    /// Правила группового чата.
    pub system: String,
    /// `system` goes to the model with this turn. A running CLI conversation already has it.
    pub inline_rules: bool,
    /// Only the read-only reviewer of a live pair uses a structured verdict.
    pub pair_review: bool,
    /// Модель, рассуждение, разрешения.
    pub settings: AgentSettings,
    /// Картинки из новых сообщений (Codex получает их через `-i`).
    pub images: Vec<PathBuf>,
    /// Папки вложений (Claude получает к ним доступ через `--add-dir`).
    pub extra_dirs: Vec<PathBuf>,
    /// Повторы только временно неудавшегося запуска процесса.
    pub launch_retries: u8,
    /// Параметры запуска провайдеров из настроек.
    pub options: crate::model::ProviderOptions,
    /// Переменные среды из настроек (общие и проектные).
    pub env: Vec<(String, String)>,
    /// MCP-серверы для ACP-сессии.
    pub mcp_servers: Vec<McpServerConfig>,
}

/// Совместимая обёртка: ход выполняет адаптер, соответствующий `spec.agent`.
/// `AcpProfile(..)` идёт через `Adapter::Acp`, конфигурация профиля уже подставлена в `cfg`.
pub async fn run_turn(
    cfg: &Config,
    spec: TurnSpec,
    tx: Sender<AgentEvent>,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    Adapter::from(spec.agent).run_turn(cfg, spec, tx, cancel).await
}

/// Где держать процесс подключения по ключу открытым между сообщениями.
pub(crate) struct ApiSeat<'a> {
    pub(crate) pool: &'a claude_live::Pool,
    pub(crate) room: &'a str,
    pub(crate) inbox: Option<door::Inbox>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_claude_api_turn(
    cfg: &Config,
    spec: TurnSpec,
    api: &claude_api::ClaudeApi,
    key: &str,
    gate: &crate::pace::Gate,
    live: Option<ApiSeat<'_>>,
    tx: Sender<AgentEvent>,
    cancel: CancellationToken,
) -> anyhow::Result<()> {
    let host = api.ccode_host();
    let clients = claude_api::ccode_clients(&host);
    // Профиль CCode без Claude Code CLI идёт нативным tool-loop'ом (agent_turn).
    // Фолбэк только на отсутствие CLI: если CLI установлен, путь не меняется —
    // отказ в середине хода не повторяется нативным циклом, потому что
    // команды уже могли выполниться. CCODE_NATIVE_AGENT=1 принудительно
    // включает нативный цикл для сверки паритета с CLI-путём.
    let force_native = std::env::var("CCODE_NATIVE_AGENT").is_ok_and(|value| value == "1");
    let cli_missing = tool_loop::find_program(&cfg.claude.bin).is_none();
    if clients.is_some() && (force_native || cli_missing) {
        tracing::info!(
            "CCode: CLI не найден или принудительно отключён — ход идёт нативным agent_turn"
        );
        return api.agent_turn(&spec, key, gate, &tx, cancel).await;
    }
    let base = api.gateway_base()?;
    let (pool, room, mut inbox) = live.map_or((None, "", None), |seat| (Some(seat.pool), seat.room, seat.inbox));
    let mut attempt = 0;
    loop {
        // CCode отвечает 403 plan_required Free-ключу из внешнего инструмента без
        // заголовка x-ccode-client; Claude Code передаёт свои заголовки через
        // ANTHROPIC_CUSTOM_HEADERS. Если ход упёрся в отказ тарифа, Mecode
        // перебирает идентификаторы CCode и повторяет ход.
        let client = clients.map(|list| format!("x-ccode-client: {}", list[claude_api::ccode_index(&host)]));
        let adjust = |cmd: &mut Command| {
            for name in [
                "ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_CUSTOM_HEADERS",
                "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY",
            ] {
                cmd.env_remove(name);
            }
            cmd.env("ANTHROPIC_BASE_URL", &base).env("ANTHROPIC_AUTH_TOKEN", key);
            if let Some(client) = &client {
                cmd.env("ANTHROPIC_CUSTOM_HEADERS", client);
            }
        };
        let (watch_tx, mut watch_rx) = tokio::sync::mpsc::channel(256);
        let chat_tx = tx.clone();
        let watcher = tokio::spawn(async move {
            let mut rejected = false;
            while let Some(event) = watch_rx.recv().await {
                if let AgentEvent::Error(text) | AgentEvent::Warning(text) = &event
                    && (text.contains("plan_required") || text.contains("403"))
                {
                    rejected = true;
                }
                let _ = chat_tx.send(event).await;
            }
            rejected
        });
        let seat = claude_live::Seat::with(room, &adjust);
        let live = match pool {
            Some(pool) => pool.run(seat, &cfg.claude, &spec, inbox.take(), &watch_tx, &cancel).await,
            None => None,
        };
        let result = match live {
            Some(result) => result,
            None => {
                let (mut cmd, stdin) = claude::command(&cfg.claude, &spec);
                adjust(&mut cmd);
                run_jsonl(cmd, stdin, |v| claude::parse_line(&v), &watch_tx, cancel.clone(), spec.launch_retries).await
            }
        };
        drop(watch_tx);
        let plan_rejected = watcher.await.unwrap_or(false);
        if result.is_ok() || !plan_rejected || clients.is_none_or(|list| attempt + 1 >= list.len()) {
            return result;
        }
        claude_api::ccode_rotate(&host);
        attempt += 1;
    }
}

/// Завершение без диагностики в stderr. При наличии ошибки API показываем её.
#[derive(Debug)]
pub(crate) struct CliExit {
    program: String,
    code: Option<i32>,
}

impl std::fmt::Display for CliExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.code {
            Some(code) => write!(f, "`{}` завершился с кодом {code}", self.program),
            None => write!(f, "`{}` завершился без кода выхода", self.program),
        }
    }
}

impl std::error::Error for CliExit {}

/// Запускает процесс, пишет промпт в stdin (без лимита длины командной строки Windows),
/// читает JSONL из stdout и переводит строки в события.
async fn run_jsonl(
    cmd: Command,
    stdin_text: String,
    parse: impl Fn(Value) -> Vec<AgentEvent> + Sync,
    tx: &Sender<AgentEvent>,
    cancel: CancellationToken,
    launch_retries: u8,
) -> anyhow::Result<()> {
    run_jsonl_with_idle(cmd, stdin_text, parse, tx, cancel, launch_retries, Duration::from_secs(300)).await
}

async fn run_jsonl_with_idle(
    mut cmd: Command,
    stdin_text: String,
    parse: impl Fn(Value) -> Vec<AgentEvent> + Sync,
    tx: &Sender<AgentEvent>,
    cancel: CancellationToken,
    launch_retries: u8,
    idle_limit: Duration,
) -> anyhow::Result<()> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let program = cmd.as_std().get_program().to_string_lossy().into_owned();
    let child = spawn_with_retry(|| ProcessTree::spawn_async(&mut cmd), &cancel, launch_retries, |attempt| {
        let _ = tx.try_send(AgentEvent::Activity(format!(
            "Временная ошибка запуска. Повтор {attempt} из {launch_retries}."
        )));
    })
    .await
    .with_context(|| format!("не удалось запустить `{program}`: установлен ли он и есть ли в PATH?"))?;
    let Some((mut child, tree)) = child else { return Ok(()) };

    let mut pipe_tasks = JoinSet::new();
    let mut stdin = child.stdin.take().context("нет stdin")?;
    pipe_tasks.spawn(async move {
        let _ = stdin.write_all(stdin_text.as_bytes()).await;
        let _ = stdin.shutdown().await;
        None
    });

    let mut err = child.stderr.take().context("нет stderr")?;
    pipe_tasks.spawn(async move {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match err.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if buf.len() > 65536 {
                        let excess = buf.len() - 65536;
                        buf.drain(0..excess);
                    }
                }
                Err(_) => break,
            }
        }
        Some(String::from_utf8_lossy(&buf).into_owned())
    });

    let mut lines = BufReader::new(child.stdout.take().context("нет stdout у процесса")?).lines();
    let idle = tokio::time::sleep(idle_limit);
    tokio::pin!(idle);
    let mut stdout_open = true;
    let mut resting_until = tokio::time::Instant::now();
    let mut running = Running::default();
    let deliver = |value: Value| {
        let parse = &parse;
        let cancel = &cancel;
        async move {
            for event in parse(value) {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return,
                    res = tx.send(event) => {
                        if res.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    };
    let status = loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                tree.kill();
                let _ = child.kill().await;
                return Ok(());
            }
            _ = &mut idle, if running.is_empty() => {
                tree.kill();
                let _ = child.kill().await;
                anyhow::bail!("тайм-аут: {program} не отвечал {} с", idle_limit.as_secs());
            }
            res = child.wait() => {
                break res?;
            }
            line = lines.next_line(), if stdout_open => {
                match line? {
                    Some(l) => {
                        if let Ok(value) = serde_json::from_str::<Value>(&l) {
                            let rest = codex::rest_duration(value["type"].as_str(), &value["item"]);
                            running.observe(&value);
                            deliver(value).await;
                            let now = tokio::time::Instant::now();
                            if let Some(duration) = rest {resting_until = now + duration;}
                            idle.as_mut().reset(now.max(resting_until) + idle_limit);
                        }
                    }
                    None => {
                        stdout_open = false;
                    }
                }
            }
        }
    };
    // Потомок может удерживать stdout после выхода CLI. Ограничиваем ожидание чтения, не отправку события.
    if stdout_open {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(100);
        loop {
            let next = tokio::time::timeout_at(deadline, lines.next_line()).await;
            match next {
                Ok(Ok(Some(l))) => {
                    if let Ok(value) = serde_json::from_str(&l) {
                        deliver(value).await;
                    }
                }
                Ok(Ok(None)) => break,
                Ok(Err(e)) => return Err(e.into()),
                Err(_) => break,
            }
            if cancel.is_cancelled() {
                break;
            }
        }
    }
    // CLI завершился сам. Процессы, которые он намеренно оставил в фоне, продолжают работать.
    if !cancel.is_cancelled() {
        tree.release();
    }
    if status.success() {
        return Ok(());
    }
    // stderr нужен только для ошибки. Унаследованный дескриптор может остаться открытым.
    let stderr = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(result) = pipe_tasks.join_next().await {
            if let Ok(Some(text)) = result {
                return text;
            }
        }
        String::new()
    }).await.unwrap_or_default();
    let tail: String = stderr.lines().rev().take(15).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
    let exit = CliExit { program, code: status.code() };
    if tail.trim().is_empty() {
        bail!(exit);
    }
    bail!("{exit}\n{tail}");
}

fn transient_spawn_error(error: &io::Error) -> bool {
    if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock) {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION и ERROR_LOCK_VIOLATION.
        matches!(error.raw_os_error(), Some(32 | 33))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Как только spawn вернул процесс, повторы заканчиваются: он уже может изменить проект.
async fn spawn_with_retry<T>(
    mut spawn: impl FnMut() -> io::Result<T>,
    cancel: &CancellationToken,
    max_retries: u8,
    mut on_retry: impl FnMut(u8),
) -> io::Result<Option<T>> {
    const BACKOFF_MS: [u64; 3] = [250, 500, 1_000];
    let mut delays = BACKOFF_MS.into_iter().take(max_retries.into()).enumerate();
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match spawn() {
            Ok(process) => return Ok(Some(process)),
            Err(error) => {
                if !transient_spawn_error(&error) {
                    return Err(error);
                }
                let Some((index, delay)) = delays.next() else { return Err(error) };
                on_retry((index + 1) as u8);
                tokio::select! {
                    _ = cancel.cancelled() => return Ok(None),
                    _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                }
            }
        }
    }
}

/// Обрезает строку по символам, а не по байтам.
pub(crate) fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_event_stays_compact() {
        let bytes = std::mem::size_of::<AgentEvent>();
        println!("AgentEvent: {bytes} bytes");
        assert!(bytes <= 128);
    }

    #[test]
    #[allow(clippy::zombie_processes, reason = "The fixture parent must exit before its stderr holder")]
    fn cli_stderr_fixture() {
        match std::env::var("MECODE_TEST_CLI_STDERR").as_deref() {
            Ok("parent") => {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "agents::tests::cli_stderr_fixture", "--nocapture"])
                    .env("MECODE_TEST_CLI_STDERR", "holder")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::inherit())
                    .spawn()
                    .unwrap();
                println!("\n{}", serde_json::json!({"type": "item.completed", "item": {"type": "agent_message", "text": "pong"}}));
            }
            Ok("burst") => {
                println!();
                for i in 0..2048 {
                    println!("{{\"n\":{}}}", i);
                }
                std::thread::sleep(std::time::Duration::from_secs(4));
            }
            Ok("short_burst") => {
                println!();
                for i in 0..1024 {
                    println!("{{\"n\":{}}}", i);
                }
            }
            Ok("holder") => std::thread::sleep(Duration::from_secs(4)),
            Ok("quiet_command") => {
                println!("{}", serde_json::json!({"type":"item.started","item":{"id":"c","type":"command_execution","command":"build"}}));
                std::thread::sleep(Duration::from_millis(3_500));
                println!("{}", serde_json::json!({"type":"item.completed","item":{"id":"c","type":"command_execution","command":"build","exit_code":0}}));
            }
            Ok("shell") => {
                let file = std::env::var_os("MECODE_TEST_SHELL_TICKER").unwrap();
                crate::process::ticker::command(file.as_ref()).spawn().unwrap();
                std::thread::sleep(Duration::from_secs(20));
            }
            Ok("failure") => {
                eprintln!("fixture diagnostic");
                std::process::exit(9);
            }
            _ => {}
        }
    }

    #[tokio::test]
    async fn successful_cli_does_not_wait_for_inherited_stderr() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "agents::tests::cli_stderr_fixture", "--nocapture"])
            .env("MECODE_TEST_CLI_STDERR", "parent");
        let (tx, mut rx) = tokio::sync::mpsc::channel(256);
        let started = std::time::Instant::now();
        tokio::time::timeout(
            Duration::from_secs(2),
            run_jsonl(cmd, String::new(), |v| codex::parse_line(&v), &tx, CancellationToken::new(), 0),
        )
        .await
        .expect("CLI already exited successfully, inherited stderr must not delay completion")
        .unwrap();
        assert_eq!(rx.try_recv().unwrap(), AgentEvent::Text("pong".into()));
        println!("CLI completion: {} ms", started.elapsed().as_millis());
    }

    #[tokio::test]
    async fn failed_cli_keeps_stderr_diagnostic() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "agents::tests::cli_stderr_fixture", "--nocapture"])
            .env("MECODE_TEST_CLI_STDERR", "failure");
        let (tx, _) = tokio::sync::mpsc::channel(256);
        let error = run_jsonl(cmd, String::new(), |v| codex::parse_line(&v), &tx, CancellationToken::new(), 0)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("fixture diagnostic"));
    }

    fn sleeping_cli() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "agents::tests::cli_stderr_fixture", "--nocapture"])
            .env("MECODE_TEST_CLI_STDERR", "holder");
        cmd
    }

    #[tokio::test]
    async fn cancel_when_output_queue_full() -> anyhow::Result<()> {
        let mut cmd = sleeping_cli();
        cmd.env("MECODE_TEST_CLI_STDERR", "burst");
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let cancel = CancellationToken::new();
        let cancel2 = cancel.clone();
        let run = run_jsonl_with_idle(
            cmd,
            String::new(),
            |_| vec![AgentEvent::Delta("sample".into())],
            &tx,
            cancel.clone(),
            0,
            Duration::from_secs(10),
        );
        let wait = async {
            while rx.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            cancel2.cancel();
        };
        let (res, _) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(run, wait)
        })
        .await?;
        res?;
        Ok(())
    }

    #[tokio::test]
    async fn bounded_stream_delivers_in_order() -> anyhow::Result<()> {
        let mut cmd = sleeping_cli();
        cmd.env("MECODE_TEST_CLI_STDERR", "short_burst");
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let cancel = CancellationToken::new();
        let producer = async move {
            let res = run_jsonl_with_idle(
                cmd,
                String::new(),
                |v| vec![AgentEvent::Delta(v["n"].to_string())],
                &tx,
                cancel,
                0,
                Duration::from_secs(10),
            )
            .await;
            drop(tx);
            res
        };
        let consumer = async move {
            let mut got = Vec::new();
            while let Some(ev) = rx.recv().await {
                if let AgentEvent::Delta(s) = ev {
                    got.push(s);
                }
            }
            got
        };
        let (res, got) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(producer, consumer)
        })
        .await?;
        res?;
        assert_eq!(got.len(), 1024);
        for (i, s) in got.iter().enumerate() {
            assert_eq!(s, &i.to_string());
        }
        Ok(())
    }

    #[tokio::test]
    async fn idle_timeout_returns_err() -> anyhow::Result<()> {
        let cmd = sleeping_cli();
        let (tx, _rx) = tokio::sync::mpsc::channel(10);
        let cancel = CancellationToken::new();
        let res = tokio::time::timeout(
            Duration::from_secs(2),
            run_jsonl_with_idle(cmd, String::new(), |_| vec![], &tx, cancel, 0, Duration::from_millis(200)),
        )
        .await
        .map_err(|_| anyhow::anyhow!("outer timeout"))?;
        assert!(res.is_err());
        let msg = format!("{:?}", res.err());
        assert!(msg.to_lowercase().contains("тайм-аут"));
        Ok(())
    }

    #[tokio::test]
    async fn silent_command_pauses_the_idle_limit() -> anyhow::Result<()> {
        let mut cmd = sleeping_cli();
        cmd.env("MECODE_TEST_CLI_STDERR", "quiet_command");
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        run_jsonl_with_idle(cmd, String::new(), |v| codex::parse_line(&v), &tx, CancellationToken::new(), 0, Duration::from_secs(2)).await?;
        drop(tx);
        let mut finished = false;
        while let Some(event) = rx.recv().await {
            finished |= event == AgentEvent::Activity("$ build → 0".into());
        }
        assert!(finished, "ход дождался конца команды");
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn stop_ends_processes_started_by_the_cli() -> anyhow::Result<()> {
        use crate::process::ticker;
        let file = ticker::file("cli");
        let mut cmd = sleeping_cli();
        cmd.env("MECODE_TEST_CLI_STDERR", "shell").env("MECODE_TEST_SHELL_TICKER", &file);
        let (tx, _rx) = tokio::sync::mpsc::channel(16);
        let cancel = CancellationToken::new();
        let stop = async {
            ticker::started(&file).await;
            cancel.cancel();
        };
        let (result, ()) = tokio::join!(
            run_jsonl_with_idle(cmd, String::new(), |_| vec![], &tx, cancel.clone(), 0, Duration::from_secs(30)),
            stop
        );
        result?;
        assert!(ticker::ended(&file).await, "команда агента пережила «Стоп»");
        std::fs::remove_file(file)?;
        Ok(())
    }

    #[tokio::test]
    async fn cancel_returns_ok() -> anyhow::Result<()> {
        let cmd = sleeping_cli();
        let (tx, _rx) = tokio::sync::mpsc::channel(10);
        let cancel = CancellationToken::new();
        let cl = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            cl.cancel();
        });
        let res = tokio::time::timeout(Duration::from_secs(2), run_jsonl_with_idle(
            cmd,
            String::new(),
            |_| vec![],
            &tx,
            cancel,
            0,
            Duration::from_secs(10)
        ))
        .await?;
        assert!(res.is_ok());
        Ok(())
    }

    #[test]
    fn maps_agent_ids_and_profiles_to_one_adapter() {
        assert_eq!(Adapter::from(AgentId::Claude), Adapter::Claude);
        assert_eq!(Adapter::from(AgentId::Codex), Adapter::Codex);
        assert_eq!(Adapter::from(AgentId::Acp), Adapter::Acp);
        let profile = AgentId::AcpProfile(uuid::Uuid::new_v4());
        assert_eq!(Adapter::from(profile), Adapter::Acp);
        assert_eq!(AgentId::from(Adapter::from(profile)), AgentId::Acp);
        assert_eq!(Adapter::from(profile).name(), "acp");
    }

    #[test]
    fn capabilities_declare_only_real_features() {
        let claude = serde_json::to_value(Adapter::Claude.capabilities()).unwrap();
        assert_eq!(claude["models"], true);
        assert_eq!(claude["limits"], true);
        assert_eq!(claude["sandbox"], true);
        assert_eq!(claude["permissions"], serde_json::json!(["read", "edits", "auto", "full"]));

        let acp = serde_json::to_value(Adapter::Acp.capabilities()).unwrap();
        assert_eq!(acp["models"], false);
        assert_eq!(acp["limits"], false);
        assert_eq!(acp["sandbox"], false);
        assert_eq!(acp["permissions"], serde_json::json!(["read", "edits"]));
        assert!(!Adapter::Acp.capabilities().supports_permission(Permission::Auto));
    }

    #[tokio::test]
    async fn retries_transient_launch_error_then_stops_after_spawn() {
        let mut calls = 0;
        let mut retries = Vec::new();
        let result = spawn_with_retry(
            || {
                calls += 1;
                if calls == 1 { Err(io::ErrorKind::WouldBlock.into()) } else { Ok(123) }
            },
            &CancellationToken::new(),
            2,
            |attempt| retries.push(attempt),
        ).await.unwrap();
        assert_eq!(result, Some(123));
        assert_eq!(calls, 2);
        assert_eq!(retries, [1]);
    }

    #[tokio::test]
    async fn does_not_retry_permanent_failure_and_cancels_backoff() {
        let cancel = CancellationToken::new();
        let error = spawn_with_retry(
            || Err::<(), _>(io::ErrorKind::NotFound.into()),
            &cancel,
            3,
            |_| panic!("permanent failure was retried"),
        ).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let mut calls = 0;
        let result = spawn_with_retry(
            || {
                calls += 1;
                Err::<(), _>(io::ErrorKind::Interrupted.into())
            },
            &cancel,
            3,
            |_| cancel.cancel(),
        ).await.unwrap();
        assert!(result.is_none());
        assert_eq!(calls, 1);
    }
}
