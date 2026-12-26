//! Claude Code, который остаётся открытым между сообщениями одного чата.
//!
//! Отдельный процесс на каждое сообщение заново подключает MCP-серверы и закрывается: до первого слова
//! проходило 1,2–4,3 с. Открытый процесс отвечает за 0,7 с (замер на 2.1.356, Haiku, восемь серверов).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, bail};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, mpsc};
use tokio_util::sync::CancellationToken;

use super::running::Running;
use super::{AgentEvent, CliExit, Task, TurnSpec, claude, claude_context, spawn_with_retry};
use crate::config::AgentConfig;
use crate::model::ContextReport;
use crate::process::ProcessTree;

/// Сколько чатов держат свой процесс одновременно.
const CAPACITY: usize = 4;
/// Простаивающий процесс занимает память и рабочую папку, поэтому живёт недолго.
const MAX_AGE: Duration = Duration::from_secs(300);
const TURN_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
const MEASURE_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// Непрочитанное сообщение Claude Code берёт в работу сразу после ответа.
const FOLLOWUP_TIMEOUT: Duration = Duration::from_secs(3);

type Shared = Arc<AsyncMutex<Process>>;
type Held = OwnedMutexGuard<Process>;

/// Сообщения чата, которые пришли, пока Claude работает.
struct Note {
    seq: u64,
    text: String,
}

/// Вход в идущий ход: остаётся у чата, пока агент занят.
pub(crate) struct Door {
    notes: mpsc::UnboundedSender<Note>,
    answered: Arc<AtomicBool>,
}

/// Другая сторона `Door`, живёт вместе с ходом.
pub(crate) struct Inbox {
    notes: mpsc::UnboundedReceiver<Note>,
    answered: Arc<AtomicBool>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Passed {
    /// Claude прочитает сообщение в этом же ходе.
    Taken,
    /// Ход уже закончен: сообщению нужен следующий.
    Answered,
    /// Этот ход сообщений не принимает.
    Closed,
}

pub(crate) fn door() -> (Door, Inbox) {
    let (tx, rx) = mpsc::unbounded_channel();
    let answered = Arc::new(AtomicBool::new(false));
    (Door { notes: tx, answered: answered.clone() }, Inbox { notes: rx, answered })
}

impl Door {
    pub(crate) fn pass(&self, seq: u64, text: String) -> Passed {
        match self.notes.send(Note { seq, text }) {
            Ok(()) => Passed::Taken,
            Err(_) if self.answered.load(Ordering::SeqCst) => Passed::Answered,
            Err(_) => Passed::Closed,
        }
    }
}

impl Inbox {
    /// Последнее сообщение перед концом хода. После `None` вход закрыт.
    fn last_call(&mut self, answered: bool) -> Option<Note> {
        if let Ok(note) = self.notes.try_recv() { return Some(note); }
        self.answered.store(answered, Ordering::SeqCst);
        self.notes.close();
        // Сообщение могло прийти между проверкой и закрытием.
        self.notes.try_recv().ok()
    }
}

#[derive(Default)]
pub(crate) struct Pool {
    idle: Arc<Mutex<Vec<Idle>>>,
}

struct Idle {
    room: String,
    session: Option<String>,
    launch: Launch,
    process: Shared,
    since: Instant,
    /// Ход важнее подсчёта контекста: он прерывает ожидание ответа.
    taken: CancellationToken,
}

/// Всё, с чем запущен процесс. Другая модель, доступ или правила проекта требуют нового.
#[derive(PartialEq, Eq)]
struct Launch {
    home: Option<PathBuf>,
    workspace: PathBuf,
    args: Vec<OsString>,
    env: Vec<(OsString, Option<OsString>)>,
    folders: BTreeSet<PathBuf>,
    /// Правила и настройки Claude Code читает при запуске. После их правки нужен новый процесс.
    rules: Vec<Option<SystemTime>>,
}

impl Launch {
    fn new(cfg: &AgentConfig, spec: &TurnSpec) -> Self {
        // Сжатие идёт в том же процессе, а сессия и папки сравниваются отдельно.
        let plain = TurnSpec { task: Task::Reply, session: None, prompt: String::new(), extra_dirs: Vec::new(), ..spec.clone() };
        let (cmd, _) = claude::command(cfg, &plain);
        let cmd = cmd.as_std();
        Self {
            home: cfg.account_home.clone(),
            workspace: spec.workspace.clone(),
            args: std::iter::once(cmd.get_program()).chain(cmd.get_args()).map(OsString::from).collect(),
            env: cmd.get_envs().map(|(key, value)| (key.into(), value.map(OsString::from))).collect(),
            folders: spec.extra_dirs.iter().cloned().collect(),
            rules: rules(&spec.workspace, cfg.account_home.as_deref()),
        }
    }

    /// Лишняя открытая папка не мешает: вложение прошлого сообщения остаётся доступным.
    fn serves(&self, turn: &Self) -> bool {
        self.home == turn.home && self.workspace == turn.workspace && self.args == turn.args && self.env == turn.env
            && self.rules == turn.rules
            && self.folders.is_superset(&turn.folders)
    }
}

fn rules(workspace: &Path, home: Option<&Path>) -> Vec<Option<SystemTime>> {
    let home = home.map(Path::to_owned)
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
        .or_else(|| std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|home| PathBuf::from(home).join(".claude")));
    let project = ["CLAUDE.md", "CLAUDE.local.md", ".mcp.json", ".claude/CLAUDE.md", ".claude/settings.json", ".claude/settings.local.json"]
        .map(|name| workspace.join(name));
    let own = home.into_iter().flat_map(|home| ["CLAUDE.md", "settings.json"].map(|name| home.join(name)));
    project.into_iter().chain(own).map(|path| path.metadata().and_then(|meta| meta.modified()).ok()).collect()
}

impl Pool {
    /// `None` — ход нужно выполнить отдельным процессом.
    pub(crate) async fn run(
        &self,
        room: &str,
        cfg: &AgentConfig,
        spec: &TurnSpec,
        inbox: Option<Inbox>,
        tx: &mpsc::Sender<AgentEvent>,
        cancel: &CancellationToken,
    ) -> Option<anyhow::Result<()>> {
        // Временная копия сессии живёт один вопрос. Свои аргументы пользователя могут менять формат обмена.
        if spec.task == Task::Aside || !cfg.extra_args.is_empty() {
            return None;
        }
        let mut launch = Launch::new(cfg, spec);
        let mut ready = None;
        if let Some(idle) = self.take(room) {
            let fits = idle.session == spec.session && idle.launch.serves(&launch);
            let mut process = idle.process.clone().lock_owned().await;
            if fits && process.is_ready() {
                launch = idle.launch;
                ready = Some(process);
            } else {
                close(idle.process);
            }
        }
        let mut process = match ready {
            Some(process) => process,
            None => {
                let started = spawn_with_retry(|| Process::spawn(cfg, spec), cancel, spec.launch_retries, |attempt| {
                    let _ = tx.try_send(AgentEvent::Activity(format!(
                        "Временная ошибка запуска. Повтор {attempt} из {}.", spec.launch_retries
                    )));
                })
                .await
                .with_context(|| format!("не удалось запустить `{}`: установлен ли он и есть ли в PATH?", cfg.bin));
                match started {
                    Ok(Some(process)) => Arc::new(AsyncMutex::new(process)).lock_owned().await,
                    Ok(None) => return Some(Ok(())),
                    Err(error) => return Some(Err(error)),
                }
            }
        };
        process.tree.hold();
        Some(match process.turn(spec, inbox, tx, cancel).await {
            Ok(End::Answered(session)) => {
                process.tree.release();
                self.park(room, session.or_else(|| spec.session.clone()), launch, process);
                Ok(())
            }
            Ok(End::Closing) => {
                process.tree.release();
                close(OwnedMutexGuard::mutex(&process).clone());
                Ok(())
            }
            Ok(End::Closed) => {
                process.tree.release();
                Ok(())
            }
            Ok(End::Cancelled) => {
                process.kill().await;
                Ok(())
            }
            Err(error) => {
                process.kill().await;
                Err(error)
            }
        })
    }

    /// Чем занято окно, со слов открытого процесса. `None` — процесса нет или его забрал новый ход.
    pub(crate) async fn measure(&self, room: &str, session: &str) -> Option<ContextReport> {
        let (process, taken) = self.idle.lock().unwrap().iter()
            .find(|idle| idle.room == room && idle.session.as_deref() == Some(session))
            .map(|idle| (idle.process.clone(), idle.taken.clone()))?;
        tokio::select! {
            biased;
            _ = taken.cancelled() => None,
            report = async { process.lock().await.measure().await } => report.ok(),
        }
    }

    /// Чат удалён, перенесён или забыл разговор: процесс больше не нужен.
    pub(crate) fn forget_room(&self, room: &str) {
        self.remove(|idle| idle.room == room);
    }

    /// Файлы аккаунта нельзя удалить, пока их держит процесс, поэтому здесь он завершается сразу.
    pub(crate) fn forget_home(&self, home: Option<&Path>) {
        self.idle.lock().unwrap().retain(|idle| idle.launch.home.as_deref() != home);
    }

    fn take(&self, room: &str) -> Option<Idle> {
        let mut idle = self.idle.lock().unwrap();
        let index = idle.iter().position(|entry| entry.room == room)?;
        let entry = idle.remove(index);
        entry.taken.cancel();
        Some(entry)
    }

    fn remove(&self, stale: impl Fn(&Idle) -> bool) {
        for idle in drain(&mut self.idle.lock().unwrap(), stale) {
            close(idle.process);
        }
    }

    fn park(&self, room: &str, session: Option<String>, launch: Launch, process: Held) {
        let process = OwnedMutexGuard::mutex(&process).clone();
        let taken = CancellationToken::new();
        self.remove(|idle| idle.room == room);
        let excess = {
            let mut idle = self.idle.lock().unwrap();
            idle.push(Idle { room: room.into(), session, launch, process, since: Instant::now(), taken: taken.clone() });
            (idle.len() > CAPACITY).then(|| idle.remove(0))
        };
        if let Some(oldest) = excess {
            oldest.taken.cancel();
            close(oldest.process);
        }
        // Слабая ссылка: ожидание не должно удерживать процессы после закрытия Mecode.
        let list: Weak<_> = Arc::downgrade(&self.idle);
        tokio::spawn(async move {
            tokio::select! {
                _ = taken.cancelled() => {}
                _ = tokio::time::sleep(MAX_AGE) => if let Some(list) = list.upgrade() {
                    for idle in drain(&mut list.lock().unwrap(), |idle| idle.since.elapsed() >= MAX_AGE) {
                        close(idle.process);
                    }
                }
            }
        });
    }
}

fn drain(list: &mut Vec<Idle>, stale: impl Fn(&Idle) -> bool) -> Vec<Idle> {
    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(list).into_iter().partition(|idle| stale(idle));
    *list = kept;
    for idle in &gone {
        idle.taken.cancel();
    }
    gone
}

/// Закрытый ввод — обычный конец работы для Claude Code: он сам останавливает свои MCP-серверы.
fn close(process: Shared) {
    // Без среды выполнения процесс завершит `kill_on_drop`.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    runtime.spawn(async move {
        let mut process = process.lock_owned().await;
        process.stdin = None;
        if tokio::time::timeout(CLOSE_TIMEOUT, process.child.wait()).await.is_err() {
            process.kill().await;
        }
    });
}

enum End {
    /// Ход закончен, процесс ждёт следующего сообщения.
    Answered(Option<String>),
    /// Ответ получен, но этот процесс оставлять нельзя.
    Closing,
    /// Процесс закончил работу сам.
    Closed,
    Cancelled,
}

struct Process {
    child: Child,
    tree: ProcessTree,
    /// `None` — новых сообщений не будет, процесс завершится после текущей работы.
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    stderr: Arc<Mutex<Vec<u8>>>,
    program: String,
    requests: u64,
    /// Claude Code начал работать без нашего сообщения: продолжать такой разговор вслепую нельзя.
    spontaneous: bool,
}

impl Process {
    fn spawn(cfg: &AgentConfig, spec: &TurnSpec) -> std::io::Result<Self> {
        let (mut cmd, _) = claude::command(cfg, spec);
        cmd.args(["--input-format", "stream-json"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let program = cmd.as_std().get_program().to_string_lossy().into_owned();
        let (mut child, tree) = ProcessTree::spawn_async(&mut cmd)?;
        let missing = || std::io::Error::other("нет каналов обмена с Claude Code");
        let stdin = child.stdin.take().ok_or_else(missing)?;
        let mut output = BufReader::new(child.stdout.take().ok_or_else(missing)?).lines();
        let mut errors = child.stderr.take().ok_or_else(missing)?;
        let (tx, lines) = mpsc::channel(256);
        tokio::spawn(async move {
            while let Ok(Some(line)) = output.next_line().await {
                let Ok(value) = serde_json::from_str::<Value>(&line) else { continue };
                // Читаем до конца, даже если слушать уже некому: иначе процесс не сможет закрыться.
                let _ = tx.send(value).await;
            }
        });
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let tail = stderr.clone();
        tokio::spawn(async move {
            let mut chunk = [0u8; 8192];
            while let Ok(read) = errors.read(&mut chunk).await {
                if read == 0 { break; }
                let mut tail = tail.lock().unwrap();
                tail.extend_from_slice(&chunk[..read]);
                let excess = tail.len().saturating_sub(65536);
                tail.drain(..excess);
            }
        });
        Ok(Self { child, tree, stdin: Some(stdin), lines, stderr, program, requests: 0, spontaneous: false })
    }

    /// Процесс жив и с прошлого ответа ничего не делал сам.
    fn is_ready(&mut self) -> bool {
        while let Ok(value) = self.lines.try_recv() {
            self.notice(&value);
        }
        !self.spontaneous && self.stdin.is_some() && matches!(self.child.try_wait(), Ok(None))
    }

    fn notice(&mut self, value: &Value) {
        self.spontaneous |= matches!(value["type"].as_str(), Some("assistant" | "user" | "result" | "stream_event"));
    }

    async fn write(&mut self, message: &Value) -> anyhow::Result<()> {
        let stdin = self.stdin.as_mut().context("Claude Code уже закрывается")?;
        stdin.write_all(format!("{message}\n").as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }

    /// Возвращает метку, по которой Claude Code сообщит о прочтении.
    async fn say(&mut self, text: &str) -> anyhow::Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.write(&json!({
            "type":"user", "message":{"role":"user", "content":text}, "parent_tool_use_id":null, "uuid":id
        })).await?;
        Ok(id)
    }

    async fn turn(
        &mut self,
        spec: &TurnSpec,
        mut inbox: Option<Inbox>,
        tx: &mpsc::Sender<AgentEvent>,
        cancel: &CancellationToken,
    ) -> anyhow::Result<End> {
        // Ошибку записи объяснит выход процесса: причина в его stderr.
        let written = self.say(&claude::prompt(spec)).await;
        // Записаны в процесс, но моделью ещё не прочитаны.
        let mut unread: Vec<(String, u64)> = Vec::new();
        // Старые версии CLI о прочтении не сообщают.
        let mut confirms = false;
        let mut background = false;
        let mut followup: Option<tokio::time::Instant> = None;
        let mut spent: Option<crate::tokens::TurnUsage> = None;
        let mut session = None;
        let mut compacted = None;
        let mut running = Running::default();
        let mut exit = None;
        let idle = tokio::time::sleep(TURN_IDLE_TIMEOUT);
        tokio::pin!(idle);
        loop {
            // Потомок может удерживать stdout после выхода CLI, поэтому конец вывода ждём недолго.
            let open = exit.is_none();
            let next = async {
                if open { return self.lines.recv().await; }
                tokio::time::timeout(Duration::from_millis(200), self.lines.recv()).await.ok().flatten()
            };
            let note = async {
                match &mut inbox {
                    Some(inbox) => inbox.notes.recv().await,
                    None => std::future::pending().await,
                }
            };
            let value = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(End::Cancelled),
                note = note, if open => {
                    match note {
                        // Незаписанное сообщение чат отправит следующим ходом.
                        Some(note) => if let Ok(id) = self.say(&note.text).await { unread.push((id, note.seq)); },
                        None => inbox = None,
                    }
                    continue;
                }
                value = next => value,
                status = self.child.wait(), if open => { exit = Some(status?); continue }
                _ = tokio::time::sleep_until(followup.unwrap_or_else(tokio::time::Instant::now)), if followup.is_some() && open => {
                    // Продолжения нет: сообщения вошли в законченный ответ, а старый CLI этого не подтвердил.
                    if !confirms && let Some((_, seq)) = unread.pop() {
                        let _ = tx.send(AgentEvent::Delivered(seq)).await;
                    }
                    return Ok(End::Closing);
                }
                _ = &mut idle, if running.is_empty() && open =>
                    bail!("тайм-аут: {} не отвечал {} с", self.program, TURN_IDLE_TIMEOUT.as_secs()),
            };
            let Some(value) = value else {
                let status = match exit {
                    Some(status) => status,
                    None => tokio::time::timeout(CLOSE_TIMEOUT, self.child.wait()).await.context("Claude Code закрыл вывод")??,
                };
                if status.success() {
                    written?;
                    return Ok(End::Closed);
                }
                return Err(self.failure(status.code()));
            };
            running.observe(&value);
            idle.as_mut().reset(tokio::time::Instant::now() + TURN_IDLE_TIMEOUT);
            background |= starts_background(&value);
            if value["type"] == "command_lifecycle" {
                confirms = true;
                if matches!(value["state"].as_str(), Some("started" | "completed"))
                    && let Some(index) = unread.iter().position(|(id, _)| value["command_uuid"] == id.as_str())
                {
                    // Сообщения читаются по порядку: вместе с этим прочитаны и прежние.
                    let (_, seq) = unread.drain(..=index).next_back().expect("сообщение найдено");
                    followup = None;
                    let _ = tx.send(AgentEvent::Delivered(seq)).await;
                }
                continue;
            }
            if matches!(value["type"].as_str(), Some("assistant" | "stream_event")) {
                followup = None;
            }
            for event in claude::parse_line(&value) {
                match event {
                    AgentEvent::ContextCompacted { before, .. } if spec.task == Task::Compact => compacted = Some(before),
                    event => {
                        let event = match event {
                            AgentEvent::Usage(usage) => {
                                let total = spent.get_or_insert_default();
                                total.add(usage);
                                AgentEvent::Usage(total.clone())
                            }
                            event => event,
                        };
                        if let AgentEvent::Session(id) = &event { session = Some(id.clone()); }
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Ok(End::Cancelled),
                            sent = tx.send(event) => if sent.is_err() { return Ok(End::Cancelled) },
                        }
                    }
                }
            }
            if value["type"] != "result" {
                continue;
            }
            if let Some(before) = compacted.take() {
                // Сам CLI называет только размер переписки. Полный размер окна спрашиваем отдельно.
                let report = self.measure().await.ok();
                let after = report.as_ref().map(|report| report.used);
                let _ = tx.send(AgentEvent::ContextCompacted { before, after }).await;
                if let Some(report) = report {
                    let _ = tx.send(AgentEvent::ContextReport(Box::new(report))).await;
                }
            }
            if self.stdin.is_none() {
                continue;
            }
            // Успевшее до конца ответа Claude прочитает следом, в этом же ходе.
            if unread.is_empty() && let Some(inbox) = &mut inbox {
                while let Some(note) = inbox.last_call(!background) {
                    if let Ok(id) = self.say(&note.text).await { unread.push((id, note.seq)); }
                }
            }
            if background {
                // Фоновая работа продолжит разговор сама. Закрытый ввод сохраняет поведение отдельного запуска:
                // Claude Code доделывает её по своим правилам и выходит.
                self.stdin = None;
                inbox = None;
            } else if !unread.is_empty() {
                followup = Some(tokio::time::Instant::now() + FOLLOWUP_TIMEOUT);
            } else {
                // После ошибки входа или лимита новый процесс прочитает настройки заново.
                let keep = value["is_error"] != true
                    && !self.child.id().is_some_and(|id| self.tree.has_detached(id));
                return Ok(if keep { End::Answered(session) } else { End::Closing });
            }
        }
    }

    async fn measure(&mut self) -> anyhow::Result<ContextReport> {
        self.requests += 1;
        let id = format!("mecode-context-{}", self.requests);
        self.write(&json!({"type":"control_request", "request_id":id, "request":{"subtype":"get_context_usage"}})).await?;
        let reply = tokio::time::timeout(MEASURE_TIMEOUT, async {
            loop {
                let value = self.lines.recv().await.context("Claude Code закрылся без ответа")?;
                if value["type"] == "control_response" && value["response"]["request_id"] == id.as_str() {
                    return anyhow::Ok(value["response"]["response"].clone());
                }
                self.notice(&value);
            }
        })
        .await
        .context("Claude Code не ответил вовремя")??;
        claude_context::parse(&reply).context("Эта версия Claude Code не сообщает, чем занято окно.")
    }

    async fn kill(&mut self) {
        self.tree.kill();
        let _ = self.child.kill().await;
    }

    fn failure(&self, code: Option<i32>) -> anyhow::Error {
        let exit = CliExit { program: self.program.clone(), code };
        let stderr = self.stderr.lock().unwrap();
        let text = String::from_utf8_lossy(&stderr);
        let lines: Vec<_> = text.lines().collect();
        let tail = lines[lines.len().saturating_sub(15)..].join("\n");
        if tail.trim().is_empty() { anyhow::Error::new(exit) } else { anyhow::anyhow!("{exit}\n{tail}") }
    }
}

/// Команда, помощник или таймер, которые продолжат работу после ответа.
fn starts_background(value: &Value) -> bool {
    match value["type"].as_str() {
        Some("system") => value["subtype"] == "task_started" && value["is_backgrounded"] == true,
        Some("assistant") => value["message"]["content"].as_array().into_iter().flatten().any(|block| {
            block["type"] == "tool_use"
                && (block["input"]["run_in_background"] == true
                    || matches!(block["name"].as_str(), Some("Monitor" | "CronCreate" | "ScheduleWakeup")))
        }),
        _ => false,
    }
}
