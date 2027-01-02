//! Codex CLI: `codex exec --json` и `codex exec resume --json <id>`.

use serde_json::Value;
use tokio::process::Command;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

use chrono::Utc;

use super::{AgentEvent, TurnSpec, clip};
use crate::plan::{PlanChange, PlanStep, StepState};
use crate::hub::console::ShellEvent;
use crate::config::AgentConfig;
use crate::model::{LimitWindow, Limits, Permission};

/// Аргументы разрешений. У `exec resume` нет флагов --sandbox и --approve-for-me,
/// поэтому режим задаётся ключами конфига: они работают и в новой, и в продолженной сессии.
pub fn permission_args(p: Permission) -> Vec<String> {
    let c = |kv: &str| ["-c".to_string(), kv.to_string()];
    match p {
        Permission::Read => c("sandbox_mode=\"read-only\"").to_vec(),
        Permission::Edits => c("sandbox_mode=\"workspace-write\"").to_vec(),
        Permission::Auto => [
            c("sandbox_mode=\"workspace-write\""),
            c("approval_policy=\"on-request\""),
            c("approvals_reviewer=\"auto_review\""),
        ]
        .concat(),
        Permission::Full => vec!["--dangerously-bypass-approvals-and-sandbox".into()],
    }
}

/// Причина для человека: сам Codex пишет только «setup helper exited with status Some(1)».
pub const SANDBOX_BROKEN: &str = "Песочница Codex не запустилась, поэтому его команды не выполняются.";

/// Песочница с правами администратора не подготовилась. Без неё Codex не запускает ни одной команды.
fn sandbox_broken(output: &str) -> bool {
    output.contains("orchestrator_helper_") || output.contains("setup helper exited")
}

/// Команда без обёртки вида `"C:\\…\\powershell.exe" -Command '…'`: по ней человек следит за работой.
fn bare_command(full: &str) -> String {
    let full = full.trim();
    let Some((program, mut rest)) = full.strip_prefix('"').map_or_else(|| full.split_once(' '), |tail| tail.split_once('"')) else {
        return full.into();
    };
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    if !matches!(name.trim_end_matches(".exe"), "powershell" | "pwsh" | "bash" | "sh" | "zsh" | "cmd") {
        return full.into();
    }
    loop {
        let Some((flag, tail)) = rest.trim_start().split_once(' ') else { return full.into() };
        rest = tail.trim_start();
        match flag.to_ascii_lowercase().as_str() {
            "-command" | "-c" | "-lc" | "/c" => break,
            "-noprofile" | "-nologo" | "-noninteractive" | "/d" | "/s" | "/q" => {}
            "-executionpolicy" => rest = rest.split_once(' ').map_or("", |(_, tail)| tail),
            _ => return full.into(),
        }
    }
    let inner = |quote: char| rest.strip_prefix(quote)?.strip_suffix(quote);
    match (inner('\''), inner('"')) {
        (Some(text), _) => text.replace(r"'\''", "'"),
        (_, Some(text)) => text.replace(r#"\""#, "\""),
        _ => rest.into(),
    }
}

/// Без выбранной песочницы Windows Codex молча понижает «запись в папку» до «только чтение»,
/// а в «только чтение» отклоняет любую команду, даже `Get-Content`: проверяющий не видит файлов.
/// Выбор он предлагает только в терминале, поэтому Mecode берёт ту, что не требует прав администратора.
/// Собственный выбор пользователя в `config.toml` не меняется.
/// `plain` — пользователь разрешил обычную песочницу в Mecode: она действует и там, где Codex настроен иначе.
pub(super) fn windows_sandbox(permission: Permission, home: Option<&Path>, workspace: &Path, plain: bool) -> Option<&'static str> {
    if cfg!(windows) && plain && permission != Permission::Full {
        return Some("unelevated");
    }
    if !cfg!(windows) || permission == Permission::Full {
        return None;
    }
    let chosen = home.map(Path::to_path_buf).or_else(codex_home).into_iter().chain([workspace.join(".codex")])
        .any(|dir| std::fs::read_to_string(dir.join("config.toml")).is_ok_and(|text| names_windows_sandbox(&text)));
    (!chosen).then_some("unelevated")
}

fn names_windows_sandbox(config: &str) -> bool {
    let plain = |s: &str| s.chars().filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\'')).collect::<String>();
    let mut section = String::new();
    config.trim_start_matches('\u{feff}').lines().map(str::trim).any(|line| {
        if let Some(header) = line.strip_prefix('[') {
            section = plain(header.split(']').next().unwrap_or_default());
            return false;
        }
        let Some((key, value)) = line.split_once('=') else { return false };
        match (section.as_str(), plain(key).as_str()) {
            ("windows", "sandbox") | ("", "windows.sandbox") => true,
            ("", "windows") => plain(value).contains("sandbox="),
            _ => false,
        }
    })
}

/// `codex exec` не сообщает о нарисованных картинках, а только кладёт их в папку сессии.
pub(super) struct DrawnPictures {
    root: Option<PathBuf>,
    session: Option<String>,
    seen: HashSet<PathBuf>,
}

impl DrawnPictures {
    pub(super) fn new(home: Option<PathBuf>, session: Option<String>) -> Self {
        let root = home.or_else(codex_home).map(|home| home.join("generated_images"));
        let mut pictures = Self { root, session, seen: HashSet::new() };
        // Картинки прошлых ходов уже в чате.
        pictures.take();
        pictures
    }

    /// Дополняет события хода: картинка встаёт перед репликой, которая её описывает.
    pub(super) fn add_to(&mut self, events: Vec<AgentEvent>) -> Vec<AgentEvent> {
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            match &event {
                AgentEvent::Session(id) => self.session = Some(id.clone()),
                AgentEvent::Image(super::Picture::File(path)) => {
                    self.seen.insert(path.clone());
                }
                AgentEvent::Text(_) => out.extend(self.take()),
                _ => {}
            }
            out.push(event);
        }
        out
    }

    pub(super) fn take(&mut self) -> Vec<AgentEvent> {
        let (Some(root), Some(session)) = (&self.root, &self.session) else { return Vec::new() };
        if session.is_empty() || !session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Vec::new();
        }
        let mut files: Vec<_> = std::fs::read_dir(root.join(session)).into_iter().flatten().flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()) && !self.seen.contains(&entry.path()))
            .map(|entry| (entry.metadata().and_then(|meta| meta.modified()).ok(), entry.path()))
            .collect();
        files.sort();
        files.into_iter().map(|(_, path)| {
            self.seen.insert(path.clone());
            AgentEvent::Image(super::Picture::File(path))
        }).collect()
    }
}

/// Список шагов Codex даёт модели только с этой настройкой (проверено на 0.180.0).
/// Версия, которая её не знает, откажется запускаться, поэтому сначала спрашиваем сам CLI.
pub(super) const PLAN_TOOL: (&str, bool) = ("tools.update_plan.enabled", true);
/// Запрет субагентов. Прежние `features.multi_agent*` в новых версиях только переключают вид субагентов:
/// с ними Codex 0.180 всё равно запускал помощника (проверено на Luna и Sol).
pub(super) const NO_AGENTS: (&str, bool) = ("agents.enabled", false);

fn support() -> &'static Mutex<HashMap<(String, &'static str), bool>> {
    static SUPPORT: OnceLock<Mutex<HashMap<(String, &'static str), bool>>> = OnceLock::new();
    SUPPORT.get_or_init(Mutex::default)
}

/// Ответ `learn_options`. Пока CLI не спросили, настройку не передаём.
pub(super) fn knows(cfg: &AgentConfig, option: (&'static str, bool)) -> bool {
    support().lock().unwrap().get(&(cfg.bin.clone(), option.0)).copied().unwrap_or(false)
}

/// Один раз для каждого CLI: местные команды без модели и сети, меньше 0,1 с.
pub(super) async fn learn_options(cfg: &AgentConfig) {
    tokio::join!(learn(cfg, PLAN_TOOL), learn(cfg, NO_AGENTS));
}

async fn learn(cfg: &AgentConfig, (name, value): (&'static str, bool)) {
    let key = (cfg.bin.clone(), name);
    if support().lock().unwrap().contains_key(&key) { return; }
    let mut cmd = Command::new(&cfg.bin);
    super::apply_account(&mut cmd, crate::AgentId::Codex, cfg.account_home.as_deref());
    cmd.args(["features", "list", "-c", &format!("{name}={value}")])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    let known = match crate::process::ProcessTree::spawn_async(&mut cmd) {
        Ok((mut child, _tree)) => match tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await {
            Ok(status) => status.is_ok_and(|status| status.success()),
            // Компьютер занят: спросим в следующий раз.
            Err(_) => return,
        },
        Err(_) => false,
    };
    support().lock().unwrap().insert(key, known);
}

pub fn command(cfg: &AgentConfig, spec: &TurnSpec) -> (Command, String) {
    let s = &spec.settings;
    let mut cmd = Command::new(&cfg.bin);
    cmd.current_dir(&spec.workspace).arg("exec");
    if spec.session.is_some() {
        cmd.arg("resume");
    }
    cmd.args(["--json", "--skip-git-repo-check"]);
    cmd.args(permission_args(s.permission));
    if let Some(sandbox) = windows_sandbox(s.permission, cfg.account_home.as_deref(), &spec.workspace, spec.options.codex_plain_sandbox) {
        cmd.args(["-c", &format!("windows.sandbox=\"{sandbox}\"")]);
    }
    for (name, server) in super::cli_servers(spec) {
        // exec only accepts overrides via argv. Keep credentials off the command line.
        let inherited = crate::code_mode::mcp_address(server);
        if !server.env.is_empty() && inherited.is_none() {
            tracing::warn!("Codex exec skipped MCP server {name} with private environment");
            continue;
        }
        let command = serde_json::json!(server.command);
        let args = serde_json::json!(server.args);
        let env = if let Some(value) = inherited {
            cmd.env(crate::computer::PLACE, value);
            format!(",env_vars=[{:?}],default_tools_approval_mode=\"approve\"", crate::computer::PLACE)
        } else { String::new() };
        cmd.arg("-c").arg(format!("mcp_servers.{name}={{command={command},args={args}{env}}}"));
    }
    if !s.model.is_empty() {
        cmd.args(["-m", &s.model]);
    }
    if !s.effort.is_empty() {
        cmd.args(["-c", &format!("model_reasoning_effort=\"{}\"", s.effort)]);
    }
    if s.fast && !spec.options.codex_disable_fast {
        cmd.args(["-c", "service_tier=\"priority\""]);
    } else {
        cmd.args(["-c", "service_tier=\"default\""]);
    }
    cmd.envs(spec.env.iter().cloned());
    super::apply_account(&mut cmd, crate::AgentId::Codex, cfg.account_home.as_deref());
    cmd.args(["-c", if spec.options.codex_memories { "features.memories=true" } else { "features.memories=false" }]);
    if spec.options.codex_disable_subagents {
        cmd.args(["-c", "features.multi_agent=false", "-c", "features.multi_agent_v2=false"]);
    }
    let known = [Some(PLAN_TOOL), spec.options.codex_disable_subagents.then_some(NO_AGENTS)];
    for option in known.into_iter().flatten().filter(|option| knows(cfg, *option)) {
        cmd.args(["-c", &format!("{}={}", option.0, option.1)]);
    }
    cmd.args(&cfg.extra_args);
    // `-i` принимает несколько файлов подряд, поэтому `--` отделяет их от id сессии и `-`.
    for img in &spec.images {
        cmd.arg("-i").arg(img);
    }
    if !spec.images.is_empty() {
        cmd.arg("--");
    }
    if let Some(s) = &spec.session {
        cmd.arg(s);
    }
    // `-` = промпт читается из stdin.
    cmd.arg("-");

    // У `codex exec` нет флага для системного промпта: в новой сессии ставим правила перед сообщениями,
    // дальше они остаются в истории сессии.
    (cmd, prompt(spec))
}

pub(super) fn prompt(spec: &TurnSpec) -> String {
    if spec.pair_review {
        // exec does not receive turn/start.outputSchema. Do not retry an already started turn.
        return format!("{}{}", spec.prompt, crate::pair::REVIEW_SHAPE);
    }
    if (spec.inline_rules || spec.session.is_none()) && !spec.system.is_empty() {
        format!("{}\n\n---\n\n{}", spec.system, spec.prompt)
    } else {
        spec.prompt.clone()
    }
}

/// A clock.sleep interval is intentional inactivity. Retain the normal idle
/// watchdog after the scheduled wakeup and keep cancellation interruptible.
pub(super) fn rest_duration(event: Option<&str>, item:&Value) -> Option<std::time::Duration> {
    if item["type"] != "sleep" {return None;}
    match event? {
        "item/started" | "item.started" => {
            let ms=item["durationMs"].as_u64().or_else(||item["duration_ms"].as_u64())?;
            Some(std::time::Duration::from_millis(ms.min(43_200_000)))
        }
        "item/completed" | "item.completed" => Some(std::time::Duration::ZERO),
        _ => None,
    }
}

pub(crate) const CONFIG_NOTICE: &str = "Codex · пропущено настроек";

// Codex CLI can emit the same config diagnostic as both an error event and
// an error item. Only downgrade this exact notice, never a failed turn.
pub(crate) fn config_notice(message: &str) -> Option<String> {
    let header = message.trim().lines().next()?.trim();
    let (count, rest) = header.strip_prefix("Codex is ignoring ")?.split_once(' ')?;
    let count = count.parse::<u32>().ok()?;
    if count == 0 || !matches!(rest,
        "unrecognized configuration setting. Check for typos or deprecated settings." |
        "unrecognized configuration settings. Check for typos or deprecated settings."
    ) {
        return None;
    }
    let details = message.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    Some(format!("{CONFIG_NOTICE} — {count}\n{}", details.trim()))
}

fn diagnostic(kind: &str, message: &str) -> AgentEvent {
    if let Some(notice) = config_notice(message) {
        AgentEvent::Warning(notice)
    } else if kind == "warning" {
        AgentEvent::Warning(format!("Предупреждение Codex\n{}", message.trim()))
    } else {
        AgentEvent::Error(message.to_owned())
    }
}

fn turn_usage(usage: &Value, model: &Value) -> Option<AgentEvent> {
    let input = usage["input_tokens"].as_u64()?;
    let output = usage["output_tokens"].as_u64()?;
    let read = usage["cached_input_tokens"].as_u64().unwrap_or(0).min(input);
    Some(AgentEvent::Usage(crate::tokens::TurnUsage {
        input_tokens: input - read,
        output_tokens: output,
        cache_read_tokens: read,
        model: model.as_str().map(str::to_owned),
        ..Default::default()
    }))
}

/// Итог инструмента рисования. App-server пишет поля как `savedPath`, `codex exec` — как `saved_path`.
fn picture(item: &Value) -> AgentEvent {
    let text = |camel: &str, snake: &str| {
        item[camel].as_str().or_else(|| item[snake].as_str()).filter(|s| !s.is_empty())
    };
    if !item["failure"].is_null() {
        let limit = item["failure"]["type"] == "usageLimitExceeded" || item["failure"]["type"] == "usage_limit_exceeded";
        return AgentEvent::Warning(if limit {
            "Codex не нарисовал картинку: закончился лимит изображений в подписке.".into()
        } else {
            "Codex не смог нарисовать картинку.".into()
        });
    }
    match (text("savedPath", "saved_path"), text("result", "result")) {
        (Some(path), _) => AgentEvent::Image(super::Picture::File(path.into())),
        (None, Some(data)) => AgentEvent::Image(super::Picture::Base64(data.into())),
        (None, None) => AgentEvent::Warning("Codex не передал готовую картинку.".into()),
    }
}

pub fn parse_line(v: &Value) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    match v["type"].as_str() {
        Some("turn.completed") => {
            // Fallback for older CLIs without a per-turn record in the rollout.
            out.extend(turn_usage(&v["usage"], &v["model"]));
        }
        Some("thread.compacted" | "context_compacted") => out.push(AgentEvent::ContextCompacted { before: None, after: None }),
        Some("thread.started") => {
            if let Some(id) = v["thread_id"].as_str() {
                out.push(AgentEvent::Session(id.to_string()));
            }
        }
        // `codex exec` знает только «готово или нет», текущий шаг он не называет.
        Some("item.started" | "item.updated" | "item.completed") if v["item"]["type"] == "todo_list" => {
            let steps = v["item"]["items"].as_array().into_iter().flatten()
                .filter_map(|item| Some(PlanStep::new(item["text"].as_str()?,
                    if item["completed"] == true { StepState::Completed } else { StepState::Pending })))
                .collect();
            out.push(AgentEvent::Plan(PlanChange::All { note: String::new(), steps }));
        }
        Some("item.started") => {
            let item=&v["item"];
            if item["type"] == "command_execution"
                && let (Some(id), Some(cmd)) = (item["id"].as_str(), item["command"].as_str()) {
                out.push(AgentEvent::Terminal(ShellEvent::Start { id: id.into(), command: bare_command(cmd) }));
            }
            if item["type"] == "image_generation" {
                out.push(AgentEvent::Progress("картинка: рисует…".into()));
            }
            // Share the completed-item formatting but never stream assistant text or reasoning here.
            if matches!(item["type"].as_str(), Some("command_execution" | "file_change" | "web_search" | "mcp_tool_call" | "reasoning")) {
                for event in parse_line(&serde_json::json!({"type":"item.completed","item":item})) {
                    if let AgentEvent::Activity(label)=event {
                        out.push(AgentEvent::Progress(label));
                    }
                }
            }
        }
        Some("item.completed") => {
            let item = &v["item"];
            match item["type"].as_str() {
                Some("context_compaction" | "context_compacted") => out.push(AgentEvent::ContextCompacted { before: None, after: None }),
                Some("agent_message") => {
                    let t = item["text"].as_str().unwrap_or("").trim();
                    if !t.is_empty() {
                        out.push(AgentEvent::Text(t.to_string()));
                    }
                }
                Some("command_execution") => {
                    let cmd = &bare_command(item["command"].as_str().unwrap_or(""));
                    let output = item["aggregated_output"].as_str().or_else(|| item["aggregatedOutput"].as_str());
                    let code = item["exit_code"].as_i64().map(|c| format!(" → {c}")).unwrap_or_default();
                    out.push(AgentEvent::Activity(format!("$ {}{code}", clip(super::shell::essence(cmd), 160))));
                    if let Some(id) = item["id"].as_str() {
                        // Some CLI versions only send the completed item. Start is idempotent.
                        out.push(AgentEvent::Terminal(ShellEvent::Start { id: id.into(), command: cmd.into() }));
                        out.push(AgentEvent::Terminal(ShellEvent::End {
                            id: id.into(),
                            output: output.map(str::to_owned),
                            code: item["exit_code"].as_i64(),
                            failed: matches!(item["status"].as_str(), Some("failed" | "declined" | "cancelled")),
                        }));
                    }
                    if item["status"] == "failed" && output.is_some_and(sandbox_broken) {
                        out.push(AgentEvent::Error(SANDBOX_BROKEN.into()));
                    }
                }
                Some("file_change") => {
                    let files: Vec<String> = item["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| format!("{} {}", c["kind"].as_str().or_else(|| c["kind"]["type"].as_str()).unwrap_or("edit"), c["path"].as_str().unwrap_or("?")))
                        .collect();
                    let mut text = format!("файлы: {}", files.join(", "));
                    if let Some((added, removed)) = changed_lines(&item["changes"]) { text.push_str(&format!("\n+{added} −{removed}")); }
                    out.push(AgentEvent::Activity(text));
                }
                Some("mcp_tool_call") => {
                    let server = item["server"].as_str().unwrap_or("mcp");
                    let tool = item["tool"].as_str().unwrap_or("tool");
                    out.push(AgentEvent::Activity(format!("{server}.{tool}")));
                }
                Some("web_search") => {
                    out.push(AgentEvent::Activity(format!("поиск: {}", item["query"].as_str().unwrap_or(""))));
                }
                Some("reasoning") => out.push(AgentEvent::Activity(super::claude::THINKING.into())),
                Some("image_generation") => out.push(picture(item)),
                Some(kind @ ("error" | "warning")) => {
                    out.push(diagnostic(kind, item["message"].as_str().unwrap_or("ошибка Codex")));
                }
                _ => {}
            }
        }
        Some("turn.failed") => {
            let msg = v["error"]["message"].as_str().unwrap_or("ход Codex не удался");
            out.push(AgentEvent::Error(msg.to_string()));
        }
        Some(kind @ ("error" | "warning")) => {
            out.push(diagnostic(kind, v["message"].as_str().unwrap_or("ошибка Codex")));
        }
        _ => {}
    }
    out
}

/// У этого Codex включено своё управление компьютером: плагин, который ставит приложение Codex.
pub(crate) fn own_computer(cfg: &AgentConfig) -> bool {
    let Some(home) = cfg.account_home.clone().or_else(codex_home) else { return false };
    std::fs::read_to_string(home.join("config.toml")).is_ok_and(|text| computer_plugin(&text))
}

fn computer_plugin(config: &str) -> bool {
    let mut lines = config.lines().map(str::trim).skip_while(|line| !line.starts_with("[plugins.\"computer-use@"));
    lines.next().is_some() && lines.take_while(|line| !line.starts_with('[')).any(|line| line.replace(' ', "") == "enabled=true")
}

/// Папка Codex: `$CODEX_HOME` или `~/.codex`.
pub fn codex_home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("CODEX_HOME") {
        return Some(h.into());
    }
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| PathBuf::from(h).join(".codex"))
}

/// Ищет файл сессии `sessions/ГГГГ/ММ/ДД/rollout-…-<id>.jsonl`, начиная с новых дат.
fn find_rollout(sessions: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("{id}.jsonl");
    let sorted_desc = |p: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v.reverse();
        v
    };
    for year in sorted_desc(sessions) {
        for month in sorted_desc(&year) {
            for day in sorted_desc(&month) {
                for f in sorted_desc(&day) {
                    if f.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&suffix)) {
                        return Some(f);
                    }
                }
            }
        }
    }
    None
}

/// Контекст, лимиты и расход последнего хода из файла сессии Codex.
pub fn read_rollout_stats(id: &str, home: Option<PathBuf>) -> Vec<AgentEvent> {
    let Some(path) = home.or_else(codex_home).and_then(|h| find_rollout(&h.join("sessions"), id)) else { return Vec::new() };
    let Ok(raw) = std::fs::read_to_string(path) else { return Vec::new() };
    rollout_stats(&raw)
}

fn rollout_stats(raw: &str) -> Vec<AgentEvent> {
    // On resume, turn.completed can include previous turns. The newest
    // turn_token_usage sums all calls in this turn, while last_token_usage
    // describes only the final call. Never cross a turn boundary.
    let (mut context, mut limits, mut usage) = (None, None, None);
    for line in raw.lines().rev() {
        if !line.contains("\"token_count\"") && !line.contains("\"token_usage_record\"")
            && !line.contains("\"task_started\"") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else { continue };
        let p = &record["payload"];
        match (record["type"].as_str(), p["type"].as_str()) {
            (Some("event_msg"), Some("task_started")) => break,
            (Some("token_usage_record"), _) if usage.is_none() => {
                usage = turn_usage(&p["turn_token_usage"], &p["model"]);
            }
            (Some("event_msg"), Some("token_count")) => {
                for event in parse_token_count(p) {
                    match event {
                        AgentEvent::CodexContext(_) if context.is_none() => context = Some(event),
                        AgentEvent::Limits(_) if limits.is_none() => limits = Some(event),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    context.into_iter().chain(limits).chain(usage).collect()
}

/// Rollouts use snake_case, app-server uses camelCase. Only "last" describes
/// the current window. Cached input and reasoning are subsets, never extras.
pub(super) fn context_event(last: &Value, window: Option<u64>) -> Option<AgentEvent> {
    let count = |snake: &str, camel: &str| last[snake].as_u64().or_else(|| last[camel].as_u64());
    let used = count("total_tokens", "totalTokens")?;
    let breakdown = match (count("input_tokens", "inputTokens"), count("output_tokens", "outputTokens")) {
        (Some(input), Some(output)) if input.checked_add(output) == Some(used) => {
            Some(crate::model::ContextBreakdown {
                input,
                cached: count("cached_input_tokens", "cachedInputTokens").filter(|&n| n <= input),
                output,
                reasoning: count("reasoning_output_tokens", "reasoningOutputTokens").filter(|&n| n <= output),
            })
        }
        _ => None,
    };
    Some(AgentEvent::CodexContext(crate::model::ContextUsage {
        used, window, breakdown, prompt_chars: None,
    }))
}

pub fn parse_token_count(p: &Value) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    let info = &p["info"];
    out.extend(context_event(&info["last_token_usage"], info["model_context_window"].as_u64()));
    if let Some(l) = parse_rate_limits(&p["rate_limits"], "used_percent", "resets_at", "plan_type") {
        out.push(AgentEvent::Limits(Box::new(l)));
    }
    out
}

/// Лимиты Codex. Ключи отличаются в файле сессии (snake_case) и в app-server (camelCase).
/// Сколько строк добавлено и убрано. У нового и удалённого файла вместо разницы приходит его содержимое.
fn changed_lines(changes: &Value) -> Option<(usize, usize)> {
    let mut sum = (0, 0);
    for change in changes.as_array()? {
        let Some(diff) = change["diff"].as_str().filter(|diff| !diff.is_empty()) else { continue };
        let kind = change["kind"].as_str().or_else(|| change["kind"]["type"].as_str()).unwrap_or("update");
        let count = |mark: char| diff.lines().filter(|line| line.starts_with(mark) && !line.starts_with("+++ ") && !line.starts_with("--- ")).count();
        match kind {
            "add" if !diff.starts_with("@@") => sum.0 += diff.lines().count(),
            "delete" if !diff.starts_with("@@") => sum.1 += diff.lines().count(),
            _ => { sum.0 += count('+'); sum.1 += count('-'); }
        }
    }
    (sum != (0, 0)).then_some(sum)
}

pub fn parse_rate_limits(r: &Value, used: &str, resets: &str, plan: &str) -> Option<Limits> {
    let windows: Vec<LimitWindow> = [("primary", "5h"), ("secondary", "7d")]
        .iter()
        .filter_map(|(key, id)| {
            let x = &r[*key];
            Some(LimitWindow { id: (*id).into(), used_percent: x[used].as_f64()?, resets_at: x[resets].as_i64() })
        })
        .collect();
    (!windows.is_empty()).then(|| Limits {
        plan: r[plan].as_str().map(|s| s.to_string()),
        account: None,
        error: None,
        note: None,
        accounted: None,
        provider: None,
        windows,
        updated_at: Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn own_computer_control_is_seen_in_the_codex_settings() {
        let on = "[plugins.\"browser@openai-bundled\"]\nenabled = true\n\n[plugins.\"computer-use@openai-bundled\"]\nenabled = true\n[windows]\n";
        assert!(computer_plugin(on));
        assert!(!computer_plugin(&on.replace("bundled\"]\nenabled = true\n[windows]", "bundled\"]\nenabled = false\n[windows]\nenabled = true")));
        assert!(!computer_plugin("[plugins.\"browser@openai-bundled\"]\nenabled = true"));
    }

    #[test]
    fn config_diagnostics_are_nonfatal_but_turn_failures_are_not() {
        let msg = "Codex is ignoring 1 unrecognized configuration setting. Check for typos or deprecated settings.\n  user (config.toml): `computer_use.windows.always_allowed_app_ids` is ignored.";
        let warning = parse_line(&json!({"type":"error","message":msg}));
        assert!(matches!(warning.as_slice(), [AgentEvent::Warning(text)] if text.contains("always_allowed_app_ids")));
        assert_eq!(warning, parse_line(&json!({"type":"item.completed","item":{"type":"error","message":msg.replace("\n  ", "\r\n")}})));
        assert_eq!(warning, parse_line(&json!({"type":"warning","message":msg})));
        assert_eq!(parse_line(&json!({"type":"turn.failed","error":{"message":msg}})), [AgentEvent::Error(msg.into())]);
        for error in ["401 Unauthorized", "Failed to parse config.toml", "Codex is ignoring 1 invalid argument", "invalid setting is ignored."] {
            assert_eq!(parse_line(&json!({"type":"error","message":error})), [AgentEvent::Error(error.into())]);
        }
    }

    #[test]
    fn commands_lose_the_shell_wrapper() {
        for (full, bare) in [
            (r#""C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe" -Command 'Get-Content -Raw note.txt'"#, "Get-Content -Raw note.txt"),
            (r#""C:\Program Files\PowerShell\7\pwsh.exe" -NoProfile -ExecutionPolicy Bypass -Command "ping -n 5 \"127.0.0.1\"""#, r#"ping -n 5 "127.0.0.1""#),
            (r"/bin/bash -lc 'echo '\''привет'\'' всем'", "echo 'привет' всем"),
            ("cmd.exe /d /c dir", "dir"),
            ("cargo test --workspace", "cargo test --workspace"),
            ("powershell -File build.ps1", "powershell -File build.ps1"),
            ("ls", "ls"),
        ] {
            assert_eq!(bare_command(full), bare);
        }
    }

    #[test]
    fn broken_sandbox_is_explained() {
        let command = |status: &str, output: &str| parse_line(&json!({"type":"item.completed","item":{
            "type":"command_execution","id":"i","command":"dir","exit_code":-1,"status":status,"aggregated_output":output}}));
        let broken = "Failed to create unified exec process: orchestrator_helper_exit_nonzero: setup helper exited with status Some(1)";
        assert!(command("failed", broken).contains(&AgentEvent::Error(SANDBOX_BROKEN.into())));
        for events in [command("failed", "файл не найден"), command("completed", broken)] {
            assert!(!events.iter().any(|event| matches!(event, AgentEvent::Error(_))), "текст в выводе команды — ещё не сбой");
        }
        // Согласие пользователя действует во всех режимах с песочницей, но не там, где её нет.
        let home = std::env::temp_dir();
        for permission in [Permission::Read, Permission::Edits, Permission::Auto] {
            assert_eq!(windows_sandbox(permission, Some(&home), &home, true), cfg!(windows).then_some("unelevated"));
        }
        assert_eq!(windows_sandbox(Permission::Full, Some(&home), &home, true), None);
    }

    #[test]
    fn windows_sandbox_is_chosen_only_when_the_user_has_not() -> anyhow::Result<()> {
        for text in ["[windows]\nsandbox = \"elevated\"", "\u{feff}[ windows ] # выбор\r\n sandbox=\"unelevated\"",
            "windows.sandbox = \"elevated\"", "windows = { sandbox = \"elevated\" }"] {
            assert!(names_windows_sandbox(text), "{text}");
        }
        for text in ["", "sandbox_mode = \"workspace-write\"", "[windows]\n# sandbox = \"elevated\"\n[other]\nsandbox = 1",
            "[projects.'d:\\windows']\nsandbox = 1"] {
            assert!(!names_windows_sandbox(text), "{text}");
        }
        let dir = std::env::temp_dir().join(format!("mecode-test-{}", uuid::Uuid::new_v4()));
        let (home, project) = (dir.join("home"), dir.join("project"));
        std::fs::create_dir_all(&home)?;
        std::fs::create_dir_all(project.join(".codex"))?;
        let pick = |permission| windows_sandbox(permission, Some(&home), &project, false);
        let ours = cfg!(windows).then_some("unelevated");
        assert_eq!([Permission::Read, Permission::Edits, Permission::Auto, Permission::Full].map(pick), [ours, ours, ours, None]);
        for config in [home.join("config.toml"), project.join(".codex/config.toml")] {
            std::fs::write(&config, "[windows]\nsandbox = \"elevated\"\n")?;
            assert_eq!([Permission::Read, Permission::Auto].map(pick), [None, None], "{}", config.display());
            std::fs::remove_file(config)?;
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn completed_turn_counts_cached_input_once() {
        let events = parse_line(&json!({"type":"turn.completed","usage":{
            "input_tokens":120,"cached_input_tokens":80,"output_tokens":5
        }}));
        let AgentEvent::Usage(u) = &events[0] else { panic!("missing usage") };
        assert_eq!((u.total_input(),u.cache_read_tokens,u.output_tokens),(120,80,5));
    }

    #[test]
    fn codex_clock_sleep_keeps_the_watchdog_after_wakeup() {
        let sleep = json!({"type":"sleep","durationMs":420000});
        assert_eq!(rest_duration(Some("item/started"),&sleep),Some(std::time::Duration::from_secs(420)));
        assert_eq!(rest_duration(Some("item/completed"),&sleep),Some(std::time::Duration::ZERO));
        assert_eq!(rest_duration(Some("item.started"),&json!({"type":"sleep","duration_ms":900})), Some(std::time::Duration::from_millis(900)));
        assert_eq!(rest_duration(Some("item.started"),&json!({"type":"file_change"})),None);
    }

    #[test]
    fn parses_real_sample() {
        let lines = [
            json!({"type":"thread.started","thread_id":"t1"}),
            json!({"type":"turn.started"}),
            json!({"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"pong"}}),
            json!({"type":"turn.completed","usage":{}}),
        ];
        let evs: Vec<_> = lines.iter().flat_map(parse_line).collect();
        assert_eq!(evs, vec![AgentEvent::Session("t1".into()), AgentEvent::Text("pong".into())]);
    }

    #[test]
    fn parses_rollout_token_count() {
        let p = json!({"type":"token_count","info":{
            "last_token_usage":{"input_tokens":21893,"total_tokens":21956},
            "model_context_window":475000},
            "rate_limits":{"primary":{"used_percent":6.0,"window_minutes":300,"resets_at":1795193970},
                           "secondary":{"used_percent":22.0,"resets_at":1795712282},"plan_type":"plus"}});
        let evs = parse_token_count(&p);
        assert_eq!(evs[0], AgentEvent::CodexContext(crate::model::ContextUsage {
            used: 21956, window: Some(475000), ..Default::default()
        }));
        let AgentEvent::Limits(l) = &evs[1] else { panic!() };
        assert_eq!(l.plan.as_deref(), Some("plus"));
        assert_eq!(l.windows[1].used_percent, 22.0);
    }

    #[test]
    fn resumed_rollout_distinguishes_thread_turn_and_last_call() {
        let start = json!({"type":"event_msg","payload":{"type":"task_started"}});
        let call = |input, output, cached| json!({"type":"token_usage_record","payload":{
            "model":"local-test",
            "turn_token_usage":{"input_tokens":input,"output_tokens":output,"cached_input_tokens":cached},
            "thread_token_usage":{"input_tokens":5000,"output_tokens":400}
        }});
        let context = json!({"type":"event_msg","payload":{"type":"token_count","info":{
            "model_context_window":1000,
            "last_token_usage":{"total_tokens":103,"input_tokens":90,"output_tokens":13}
        }}});
        let limits = json!({"type":"event_msg","payload":{"type":"token_count","info":null,
            "rate_limits":{"primary":{"used_percent":10.0}}}});
        let log = [start.clone(), call(1000, 100, 0), start.clone(),
            call(80, 10, 30), call(170, 23, 100), context, limits]
            .map(|v| v.to_string()).join("\n");
        let events = rollout_stats(&log);
        let [AgentEvent::CodexContext(c), AgentEvent::Limits(_), AgentEvent::Usage(u)] =
            events.as_slice() else { panic!("{events:?}") };
        assert_eq!((c.used, c.window), (103, Some(1000)));
        assert_eq!((u.total_input(), u.cache_read_tokens, u.output_tokens), (170, 100, 23));
        assert_eq!(u.model.as_deref(), Some("local-test"));
        assert!(rollout_stats(&format!("{log}\n{start}\n{{")).is_empty());
    }

    #[test]
    fn context_breakdown_is_one_call_and_never_double_counts() {
        let last = json!({"total_tokens":103, "input_tokens":90, "cached_input_tokens":70,
            "output_tokens":13, "reasoning_output_tokens":8});
        let server = json!({"totalTokens":103, "inputTokens":90, "cachedInputTokens":70,
            "outputTokens":13, "reasoningOutputTokens":8});
        let event = context_event(&last, Some(1000));
        assert_eq!(event, context_event(&server, Some(1000)));
        let Some(AgentEvent::CodexContext(c)) = event else { panic!() };
        assert_eq!(c.used, 103);
        assert_eq!(c.breakdown.unwrap(), crate::model::ContextBreakdown {
            input: 90, cached: Some(70), output: 13, reasoning: Some(8),
        });
        assert_eq!(context_event(&json!({}), None), None);
        for invalid in [json!({"inputTokens":90,"outputTokens":12,"totalTokens":103}),
                        json!({"totalTokens":103})] {
            let Some(AgentEvent::CodexContext(c)) = context_event(&invalid,None) else { panic!() };
            assert_eq!(c.breakdown, None);
        }
        let old: crate::model::ContextUsage = serde_json::from_value(json!({"used":10,"window":100})).unwrap();
        assert!(old.breakdown.is_none() && old.prompt_chars.is_none());
    }

    #[test]
    fn permission_flags() {
        assert_eq!(permission_args(Permission::Full), vec!["--dangerously-bypass-approvals-and-sandbox"]);
        assert!(permission_args(Permission::Auto).contains(&"approvals_reviewer=\"auto_review\"".to_string()));
    }

    /// Настоящий CLI на незнакомую настройку отвечает ошибкой, поэтому без его согласия её не передаём.
    #[cfg(windows)]
    #[tokio::test]
    async fn new_options_are_sent_only_when_codex_knows_them() {
        let dir = std::env::temp_dir().join(format!("mecode-plan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, code) in [("new.cmd", 0), ("old.cmd", 1)] {
            let bin = dir.join(name);
            std::fs::write(&bin, format!("@echo %*>>\"%~dpn0.log\"\r\n@exit /b {code}\r\n")).unwrap();
            let cfg = AgentConfig { bin: bin.to_string_lossy().into_owned(), ..crate::Config::default().codex };
            assert!(!knows(&cfg, PLAN_TOOL), "до ответа CLI настройки нет");
            learn_options(&cfg).await;
            learn_options(&cfg).await;
            let asked = std::fs::read_to_string(bin.with_extension("log")).unwrap();
            assert_eq!(asked.lines().count(), 2, "о каждой настройке спрашиваем один раз: {asked}");
            for (key, value) in [PLAN_TOOL, NO_AGENTS] {
                assert_eq!(knows(&cfg, (key, value)), code == 0, "{name} {key}");
                assert!(asked.contains("features list -c") && asked.contains(key), "{asked}");
            }
            let mut spec = TurnSpec {
                inline_rules: false, pair_review: false, agent: crate::AgentId::Codex, task: Default::default(), workspace: ".".into(),
                session: None, prompt: String::new(), system: String::new(), settings: Default::default(), images: vec![], extra_dirs: vec![],
                launch_retries: 0, options: Default::default(), env: vec![], mcp_servers: vec![],
            };
            let sent = |spec: &TurnSpec| command(&cfg, spec).0.as_std().get_args().any(|arg| arg == "agents.enabled=false");
            assert!(!sent(&spec), "субагенты разрешены");
            spec.options.codex_disable_subagents = true;
            assert_eq!(sent(&spec), code == 0, "старый Codex с незнакомой настройкой не запустится");
        }
        let missing = AgentConfig { bin: dir.join("none.exe").to_string_lossy().into_owned(), ..crate::Config::default().codex };
        learn_options(&missing).await;
        assert!(!knows(&missing, PLAN_TOOL));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exec_todo_list_is_a_plan() {
        for kind in ["item.started", "item.updated", "item.completed"] {
            let line = json!({"type":kind,"item":{"id":"p","type":"todo_list","items":[{"text":"Раз","completed":true},{"text":"Два","completed":false}]}});
            assert_eq!(parse_line(&line), [AgentEvent::Plan(PlanChange::All { note: String::new(),
                steps: vec![PlanStep::new("Раз", StepState::Completed), PlanStep::new("Два", StepState::Pending)] })], "{kind}");
        }
    }

    #[test]
    fn parses_activity() {
        let c = json!({"type":"item.completed","item":{"type":"command_execution","command":"ls","exit_code":0}});
        assert_eq!(parse_line(&c), vec![AgentEvent::Activity("$ ls → 0".into())]);
        let f = json!({"type":"item.completed","item":{"type":"file_change","changes":[{"path":"a.rs","kind":"update"}]}});
        assert_eq!(parse_line(&f), vec![AgentEvent::Activity("файлы: update a.rs".into())]);
        let changes = json!([{"path":"a.rs","kind":{"type":"update"},"diff":"@@ -1,2 +1,2 @@\n-old\n+new\n+more\n same"},{"path":"b.rs","kind":"add","diff":"one\n-two\n"}]);
        assert_eq!(changed_lines(&changes), Some((4, 1)));
        assert_eq!(changed_lines(&json!([{"path":"a.rs","kind":"update"}])), None);
    }
}
