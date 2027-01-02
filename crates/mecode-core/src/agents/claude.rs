//! Claude Code: `claude -p --output-format stream-json --verbose`.

use serde_json::Value;
use tokio::process::Command;

use chrono::Utc;

use super::{AgentEvent, TurnSpec, clip};
use crate::plan::{PlanChange, PlanStep, StepState};
use crate::hub::console::ShellEvent;
use crate::config::AgentConfig;
use crate::model::{LimitWindow, Limits, Permission};

pub fn permission_mode(p: Permission) -> &'static str {
    match p {
        // Не `plan`: в нём Claude Code подменяет выбранную модель на Sonnet.
        // `dontAsk` разрешает чтение и молча отклоняет всё, что требует разрешения.
        Permission::Read => "dontAsk",
        Permission::Edits => "acceptEdits",
        Permission::Auto => "auto",
        Permission::Full => "bypassPermissions",
    }
}

pub fn command(cfg: &AgentConfig, spec: &TurnSpec) -> (Command, String) {
    let mut cmd = launch(cfg, spec, serde_json::json!({}));
    if spec.pair_review {
        cmd.arg("--json-schema").arg(crate::pair::review_schema().to_string());
    }
    // В копии сессии список инструментов входит в начало кэшируемого запроса.
    // Убирать его можно только когда у вопроса нет истории для повторного использования.
    if spec.task == super::Task::Aside && spec.session.is_none() {
        cmd.args(["--tools", "", "--strict-mcp-config"]);
        return (cmd, spec.prompt.clone());
    }
    let mut servers = serde_json::Map::new();
    for (name, server) in super::cli_servers(spec) {
        let mut env = serde_json::Map::new();
        for (i, (key, value)) in server.env.iter().enumerate() {
            let var = format!("MECODE_MCP_{name}_{i}");
            cmd.env(&var, value);
            env.insert(key.clone(), Value::String(format!("${{{var}}}")));
        }
        let mut args = server.args.clone();
        // Context Mode uses the host name to select its session journal.
        if server.name.starts_with("Context Mode ") && args.len() == 3
            && args[0].ends_with("server.mjs") && args[1] == "--agent" && args[2] == "codex"
        {
            args[2] = "claude-code".into();
        }
        servers.insert(name, serde_json::json!({
            "command":server.command, "args":args, "env":env
        }));
    }
    if !servers.is_empty() {
        cmd.arg("--mcp-config").arg(serde_json::json!({"mcpServers":servers}).to_string());
    }
    // Claude Code ждёт все свои подключения перед каждым ответом: с десятком серверов это секунды.
    if spec.options.claude_mecode_servers_only {
        cmd.arg("--strict-mcp-config").env("ENABLE_CLAUDEAI_MCP_SERVERS", "false");
    }
    (cmd, prompt(spec))
}

pub(super) fn prompt(spec: &TurnSpec) -> String {
    match spec.task {
        super::Task::Compact => format!("/compact {}", spec.prompt).trim_end().to_owned(),
        _ => spec.prompt.clone(),
    }
}

/// Запуск CLI с параметрами хода; `settings` дополняет его `--settings`.
pub(super) fn launch(cfg: &AgentConfig, spec: &TurnSpec, mut settings: Value) -> Command {
    let s = &spec.settings;
    let mut cmd = Command::new(&cfg.bin);
    cmd.current_dir(&spec.workspace)
        .args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"])
        .args(["--append-system-prompt", &spec.system])
        .args(["--permission-mode", permission_mode(s.permission)]);
    // `dontAsk` пропускает правки, разрешённые в настройках пользователя или проекта, а запрет сильнее разрешения.
    // Копию сессии он лишил бы кэша: список инструментов стоит в начале запроса.
    if s.permission == Permission::Read && (spec.task != super::Task::Aside || spec.session.is_none()) {
        cmd.args(["--disallowedTools", "Edit,Write,NotebookEdit"]);
    }
    if !s.model.is_empty() {
        cmd.args(["--model", &s.model]);
    }
    if !s.effort.is_empty() {
        cmd.args(["--effort", &s.effort]);
    }
    for d in &spec.extra_dirs {
        cmd.arg("--add-dir").arg(d);
    }
    if let Some(s) = &spec.session {
        cmd.args(["--resume", s]);
        if spec.task == super::Task::Aside {
            cmd.arg("--fork-session");
        }
    }
    if matches!(spec.task, super::Task::Aside | super::Task::Probe) {
        cmd.arg("--no-session-persistence");
    }
    cmd.envs(spec.env.iter().cloned());
    super::apply_account(&mut cmd, crate::AgentId::Claude, cfg.account_home.as_deref());
    let o = &spec.options;
    // Вопросу в стороне список инструментов нужен тот же, что у чата: он стоит в начале запроса, и по нему работает кэш.
    let crew = s.ultracode && spec.agent == crate::AgentId::Claude && !spec.pair_review && spec.task != super::Task::Probe;
    let ultracode = crew && spec.task != super::Task::Aside;
    let mut denied = Vec::new();
    // Без помощников ультракод не работает: выбор в самом чате важнее общей настройки.
    if o.claude_disable_subagents && !crew {
        denied.extend(["Task", "Agent"]);
    }
    if o.claude_disable_workflow && !crew {
        denied.push("Workflow");
    }
    if !denied.is_empty() {
        cmd.args(["--disallowedTools", &denied.join(",")]);
    }
    // Без явного разрешения Claude Code в этом режиме не даёт модели список задач (проверено на 2.1.356).
    if spec.task != super::Task::Aside || spec.session.is_some() {
        // О каждой программе на компьютере человека спрашивает сам Mecode, второй вопрос не нужен.
        let computer = spec.mcp_servers.iter().any(|server| server.name == crate::computer::SERVER).then_some("mcp__mecode_Computer");
        let code = spec.mcp_servers.iter().any(|server| crate::code_mode::mcp_address(server).is_some()).then_some("mcp__mecode_CodeMode__run");
        // Помощники работают с теми же правами, что и чат, а спросить о самом запуске здесь некого.
        let flow = ultracode.then_some("Workflow");
        cmd.args(["--allowedTools", &PLAN_TOOLS.iter().copied().chain(computer).chain(code).chain(flow).collect::<Vec<_>>().join(",")]);
    }
    let empty_aside = spec.task == super::Task::Aside && spec.session.is_none();
    cmd.arg(if o.claude_chrome && !empty_aside { "--chrome" } else { "--no-chrome" });
    if spec.agent == crate::AgentId::Claude && s.fast {
        settings["fastMode"] = serde_json::json!(true);
    }
    if crew {
        // На плане Pro сценарии для помощников по умолчанию выключены, и один ключ `ultracode` ничего не меняет (проверено на 2.1.356).
        settings["enableWorkflows"] = serde_json::json!(true);
    }
    if ultracode {
        settings["ultracode"] = serde_json::json!(true);
        // Иначе Claude Code оборвёт помощников через десять минут после своего ответа.
        cmd.env("CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS", "0");
    }
    // В обычном Windows песочницы у Claude Code нет: параметр там ничего не меняет.
    if o.claude_sandbox && !cfg!(windows) && matches!(s.permission, Permission::Edits | Permission::Auto) {
        settings["sandbox"] = serde_json::json!({"enabled":true,"autoAllowBashIfSandboxed":true});
    }
    // Больше окна модели Claude Code не возьмёт, поэтому моделям на 200 тыс. порог не мешает.
    if spec.agent == crate::AgentId::Claude && let Some(window) = o.claude_compact_window() {
        settings["autoCompactWindow"] = serde_json::json!(window);
    }
    if o.claude_short_skills {
        settings["skillListingBudgetFraction"] = serde_json::json!(SHORT_SKILLS);
    }
    if settings.as_object().is_some_and(|s|!s.is_empty()) {
        cmd.arg("--settings").arg(settings.to_string());
    }
    if o.claude_disable_1m {
        cmd.env("CLAUDE_CODE_DISABLE_1M_CONTEXT", "1");
    }
    // Чужие провайдеры моделей Claude по этим именам не знают.
    if spec.agent == crate::AgentId::Claude && !o.claude_subagent_model.is_empty() {
        cmd.env("CLAUDE_CODE_SUBAGENT_MODEL", &o.claude_subagent_model);
    }
    if o.claude_disable_memory {
        cmd.env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1");
    }
    cmd.args(&cfg.extra_args);
    cmd
}

/// Доля окна под описания навыков вместо обычного 1%. Названия навыков остаются все, поэтому Claude их по-прежнему находит:
/// в шести пробах он выбрал нужный навык одинаково, а запрос стал короче на 4900 токенов из 28 900.
const SHORT_SKILLS: f64 = 0.002;

/// Список задач Claude Code: новые инструменты и один прежний.
const PLAN_TOOLS: [&str; 5] = ["TaskCreate", "TaskUpdate", "TaskList", "TaskGet", "TodoWrite"];

/// Работа со списком задач. В ленте вместо неё виден сам план.
fn is_plan_call(block: &Value) -> bool {
    let name = block["name"].as_str().unwrap_or_default();
    PLAN_TOOLS.contains(&name)
        || name == "ToolSearch" && block["input"]["query"].as_str().and_then(|query| query.strip_prefix("select:"))
            .is_some_and(|list| list.split(',').all(|tool| PLAN_TOOLS.contains(&tool.trim())))
}

/// Изменение плана из вызова инструмента. Номер нового шага известен только из ответа, см. `plan_added`.
fn plan_change(block: &Value) -> Option<PlanChange> {
    let input = &block["input"];
    match block["name"].as_str()? {
        "TodoWrite" => Some(PlanChange::All {
            note: String::new(),
            steps: input["todos"].as_array()?.iter().filter_map(|todo| {
                Some(PlanStep::new(todo["content"].as_str()?, StepState::parse(todo["status"].as_str()?)?))
            }).collect(),
        }),
        "TaskUpdate" => {
            let id = input["taskId"].as_str()?.to_owned();
            if input["status"] == "deleted" { return Some(PlanChange::Remove { id }); }
            Some(PlanChange::Set {
                id,
                text: input["subject"].as_str().map(str::to_owned),
                state: input["status"].as_str().and_then(StepState::parse),
            })
        }
        _ => None,
    }
}

fn plan_added(v: &Value) -> Option<PlanChange> {
    let task = &v["tool_use_result"]["task"];
    let text = v["message"]["content"][0]["content"].as_str()?;
    if !text.starts_with("Task #") { return None; }
    Some(PlanChange::Add { id: task["id"].as_str()?.into(), text: task["subject"].as_str()?.into() })
}

pub(super) fn parse_line(v: &Value) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    // Работа помощника идёт в его собственном контексте. Чату нужны только его действия.
    let helper = v["parent_tool_use_id"].is_string();
    match v["type"].as_str() {
        Some("system") if v["subtype"] == "init" => {
            if let Some(id) = v["session_id"].as_str() {
                out.push(AgentEvent::Session(id.to_string()));
            }
        }
        Some("system") if v["subtype"] == "compact_boundary" => {
            // `post_tokens` — это только переписка без правил и инструментов: 7 370 при настоящих 28 193
            // (проверено на 2.1.356). Полный размер сообщит следующий запрос или отдельный подсчёт.
            out.push(AgentEvent::ContextCompacted { before: v["compact_metadata"]["pre_tokens"].as_u64(), after: None });
        }
        Some("system") if v["subtype"] == "status" && v["status"] == "requesting" => {
            out.push(AgentEvent::Progress("Ждёт ответа модели".into()));
        }
        Some("system") if v["subtype"] == "status" && v["status"] == "compacting" => {
            out.push(AgentEvent::Progress("Сжимает контекст".into()));
        }
        Some("system") if v["subtype"] == "task_started" && v["task_type"] == "local_bash"
            && v["is_backgrounded"] == false => {
            out.push(AgentEvent::Progress("Выполняет команду".into()));
        }
        // Список помощников приходит целиком, но не в каждом событии.
        Some("system") if v["subtype"] == "task_progress" => {
            let crew: Vec<_> = v["workflow_progress"].as_array().into_iter().flatten().filter(|row| row["type"] == "workflow_agent").collect();
            if !crew.is_empty() {
                let done = crew.iter().filter(|row| row["state"] == "done").count();
                out.push(AgentEvent::Progress(format!("Помощники: готово {done} из {}", crew.len())));
            }
        }
        Some("stream_event") if !helper => {
            let ev = &v["event"];
            if ev["type"] == "content_block_start" {
                // Только фаза. В аргументах ещё не готового инструмента могут быть закрытые данные.
                match ev["content_block"]["type"].as_str() {
                    Some("thinking") => out.push(AgentEvent::Progress(THINKING.into())),
                    Some("tool_use") => out.push(AgentEvent::Progress(preparing(ev["content_block"]["name"].as_str()).into())),
                    _ => {}
                }
            }
            if ev["type"] == "content_block_delta" && ev["delta"]["type"] == "text_delta"
                && let Some(t) = ev["delta"]["text"].as_str().filter(|t| !t.is_empty()) {
                    out.push(AgentEvent::Delta(t.to_string()));
                }
        }
        Some("tool_progress") => {
            let phase = match v["tool_name"].as_str() {
                Some("Bash" | "PowerShell") => "Выполняет команду",
                _ => "Выполняет инструмент",
            };
            out.push(AgentEvent::Progress(phase.into()));
        }
        Some("rate_limit_event") => {
            if let Some(l) = parse_limits(&v["rate_limit_info"]) {
                out.push(AgentEvent::Limits(Box::new(l)));
            }
        }
        Some("assistant") => {
            // Размер контекста = всё, что ушло на вход последнего запроса к модели.
            let u = &v["message"]["usage"];
            if u.is_object() && !helper {
                let used = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
                    .iter()
                    .filter_map(|k| u[*k].as_u64())
                    .sum::<u64>();
                if used > 0 {
                    out.push(AgentEvent::Context { used: Some(used), window: None });
                }
            }
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => {
                        let t = block["text"].as_str().unwrap_or("").trim();
                        if !t.is_empty() && !helper {
                            out.push(AgentEvent::Text(t.to_string()));
                        }
                    }
                    // План помощника свой, в чате он только запутает.
                    Some("tool_use") if is_plan_call(block) => {
                        out.extend(plan_change(block).filter(|_| !helper).map(AgentEvent::Plan));
                    }
                    // Итог проверки по схеме придёт отдельно, в `structured_output`: это не шаг работы.
                    Some("tool_use") if block["name"] == "StructuredOutput" => {}
                    Some("tool_use") => {
                        let summary = tool_summary(block);
                        out.push(AgentEvent::Activity(if helper { format!("{HELPER}{summary}") } else { summary }));
                        if matches!(block["name"].as_str(), Some("Bash" | "PowerShell"))
                            && let (Some(id), Some(cmd)) = (block["id"].as_str(), block["input"]["command"].as_str()) {
                            out.push(AgentEvent::Terminal(ShellEvent::Start { id: id.into(), command: cmd.into() }));
                        }
                    }
                    // Содержимое размышления не показываем: только факт и время (по меткам сообщений).
                    Some("thinking") if !helper => out.push(AgentEvent::Activity(THINKING.into())),
                    _ => {}
                }
            }
        }
        Some("user") => {
            out.extend(plan_added(v).filter(|_| !helper).map(AgentEvent::Plan));
            for block in v["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] != "tool_result" { continue; }
                let Some(id) = block["tool_use_id"].as_str() else { continue };
                let content = &block["content"];
                let output = content.as_str().map(str::to_owned).or_else(|| content.as_array().map(|parts| {
                    parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
                }));
                out.push(AgentEvent::Terminal(ShellEvent::End {
                    id: id.into(), output, code: v["tool_use_result"]["exitCode"].as_i64(),
                    failed: block["is_error"] == true || v["tool_use_result"]["interrupted"] == true,
                }));
            }
        }
        Some("result") => {
            if v["is_error"] != true && v["structured_output"].is_object() {
                out.push(AgentEvent::Text(v["structured_output"].to_string()));
            }
            let window = v["modelUsage"]
                .as_object()
                .and_then(|m| m.values().filter_map(|x| x["contextWindow"].as_u64()).max());
            if window.is_some() {
                out.push(AgentEvent::Context { used: None, window });
            }
            // Финальный usage хода. Промежуточные usage из `assistant` не суммируем:
            // CLI повторяет их на каждое сообщение и в `message_start`, итог — только здесь.
            if let Some(usage) = v["usage"].as_object()
                && let Some(input_tokens) = usage["input_tokens"].as_u64()
            {
                let read = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
                // modelUsage в result накапливается по всей сессии (--resume),
                // поэтому для хода берём прирост model_usage_since_last_result.
                let models: Vec<crate::tokens::ModelUsage> = v["model_usage_since_last_result"]
                    .as_object()
                    .filter(|models| !models.is_empty())
                    .or_else(|| v["modelUsage"].as_object())
                    .into_iter()
                    .flatten()
                    .filter(|(id, _)| !id.is_empty())
                    .map(|(id, m)| crate::tokens::ModelUsage {
                        model: id.clone(),
                        input_tokens: m["inputTokens"].as_u64().unwrap_or(0),
                        output_tokens: m["outputTokens"].as_u64().unwrap_or(0),
                        cache_read_tokens: m["cacheReadInputTokens"].as_u64().unwrap_or(0),
                        cache_write_tokens: m["cacheCreationInputTokens"].as_u64().unwrap_or(0),
                    })
                    .filter(|m| m.input_tokens + m.output_tokens + m.cache_read_tokens + m.cache_write_tokens > 0)
                    .collect();
                // Фактическая модель — та, на которую пришлось больше всего токенов хода.
                let model = models
                    .iter()
                    .max_by_key(|m| m.input_tokens + m.output_tokens + m.cache_read_tokens + m.cache_write_tokens)
                    .map(|m| m.model.clone());
                out.push(AgentEvent::Usage(crate::tokens::TurnUsage {
                    input_tokens,
                    output_tokens: read("output_tokens"),
                    cache_read_tokens: read("cache_read_input_tokens"),
                    cache_write_tokens: read("cache_creation_input_tokens"),
                    model,
                    models,
                }));
            }
            if v["is_error"].as_bool() == Some(true) {
                let msg = v["result"].as_str().unwrap_or("ошибка Claude");
                out.push(AgentEvent::Error(msg.to_string()));
            }
        }
        _ => {}
    }
    out
}

/// `rate_limit_info.unifiedWindows` → окна 5h/7d (utilization — доля от 0 до 1).
pub fn parse_limits(info: &Value) -> Option<Limits> {
    let w = info["unifiedWindows"].as_object()?;
    let windows: Vec<LimitWindow> = [("five_hour", "5h"), ("seven_day", "7d")]
        .iter()
        .filter_map(|(key, id)| {
            let x = w.get(*key)?;
            Some(LimitWindow {
                id: (*id).into(),
                used_percent: (x["utilization"].as_f64()? * 1000.0).round() / 10.0,
                resets_at: x["resetsAt"].as_i64(),
            })
        })
        .collect();
    (!windows.is_empty()).then(|| Limits { plan: None, account: None, error: None, note: None, accounted: None, provider: None, windows, updated_at: Utc::now() })
}

/// Ответ на `get_usage`: те же окна, но время сброса — строкой, а расход — в процентах.
pub(super) fn parse_usage(reply: &Value) -> Option<Limits> {
    let limits = &reply["rate_limits"];
    let windows: Vec<LimitWindow> = [("five_hour", "5h"), ("seven_day", "7d")].iter().filter_map(|(key, id)| {
        let window = &limits[*key];
        Some(LimitWindow {
            id: (*id).into(),
            used_percent: window["utilization_precise"].as_f64().or_else(|| window["utilization"].as_f64())?,
            resets_at: window["resets_at"].as_str().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()).map(|at| at.timestamp()),
        })
    }).collect();
    (!windows.is_empty()).then(|| Limits {
        plan: reply["subscription_type"].as_str().map(String::from),
        account: None, error: None, note: None, accounted: None, provider: None, windows, updated_at: Utc::now(),
    })
}

/// Текст действия-размышления; интерфейс узнаёт его по этому значению.
pub const THINKING: &str = "Размышление";

/// Метка действия, которое выполнил помощник; интерфейс показывает его с отступом.
pub const HELPER: &str = "↳ ";

/// Действие уже записано, а потом не удалось. Окно по этой строке отмечает его и считает ошибки.
pub(crate) const FAILED: &str = "Не удалось: ";

/// Строки одного процесса Claude Code. О сбое приходит только номер вызова, поэтому помним, что по нему делалось.
#[derive(Default)]
pub struct Lines(std::collections::HashMap<String, String>);

impl Lines {
    pub fn read(&mut self, line: &Value) -> Vec<AgentEvent> {
        let mut events = parse_line(line);
        let blocks = line["message"]["content"].as_array().into_iter().flatten();
        match line["type"].as_str() {
            Some("assistant") => {
                let helper = if line["parent_tool_use_id"].is_string() { HELPER } else { "" };
                for block in blocks.filter(|block| block["type"] == "tool_use" && block["name"] != "StructuredOutput" && !is_plan_call(block)) {
                    if let Some(id) = block["id"].as_str() {
                        let call = tool_summary(block);
                        self.0.insert(id.into(), format!("{helper}{FAILED}{}", clip(call.lines().next().unwrap_or_default(), 140)));
                    }
                }
            }
            Some("user") => {
                for block in blocks.filter(|block| block["type"] == "tool_result") {
                    let call = block["tool_use_id"].as_str().and_then(|id| self.0.remove(id));
                    // Остановил человек: это не ошибка агента.
                    let failed = block["is_error"] == true && line["tool_use_result"]["interrupted"] != true;
                    events.extend(call.filter(|_| failed).map(AgentEvent::Activity));
                }
            }
            Some("result") => self.0.clear(),
            _ => {}
        }
        events
    }
}

/// Имя инструмента известно раньше его параметров: по нему видно, к чему готовится агент.
fn preparing(tool: Option<&str>) -> &'static str {
    match tool {
        Some("Bash" | "PowerShell") => "Готовит команду",
        Some("Write") => "Пишет файл",
        Some("Edit" | "MultiEdit" | "NotebookEdit") => "Готовит правку файла",
        Some("Read" | "NotebookRead") => "Открывает файл",
        Some("Grep" | "Glob") => "Ищет по проекту",
        Some("WebSearch" | "WebFetch") => "Ищет в интернете",
        Some("Agent" | "Task") => "Готовит задание помощнику",
        Some("Workflow") => "Раздаёт задания помощникам",
        Some("TaskCreate" | "TaskUpdate" | "TodoWrite") => "Обновляет план",
        _ => "Готовит вызов инструмента",
    }
}

/// О чём задание помощников: название или описание из начала сценария. Сам сценарий — код, в ленте он не нужен.
fn crew_title(input: &Value) -> &str {
    let quoted = || {
        let rest = input["script"].as_str()?.split_once("description:")?.1.trim_start();
        let quote = rest.chars().next().filter(|c| "'\"`".contains(*c))?;
        rest[1..].split_once(quote).map(|(text, _)| text)
    };
    input["name"].as_str().or_else(quoted).unwrap_or("задача")
}

fn tool_summary(block: &Value) -> String {
    let name = block["name"].as_str().unwrap_or("tool");
    let input = &block["input"];
    if name == "Workflow" {
        return format!("Workflow: {}", clip(crew_title(input), 160).replace(['\r', '\n'], " "));
    }
    let key = ["command", "file_path", "notebook_path", "path", "pattern", "url", "query", "description", "skill"]
        .iter()
        // У поиска по проекту главное — что ищут, а не где.
        .filter(|key| **key != "path" || !input["pattern"].is_string())
        .find_map(|k| input[*k].as_str());
    let line = |text: &str| clip(text, 160).replace(['\r', '\n'], " ");
    match key {
        // Вторая строка зарезервирована для описания. Полный скрипт остаётся в терминале.
        Some(arg) if matches!(name, "Bash" | "PowerShell") && input["command"].is_string() => {
            let mut summary = format!("{name}: {}", line(super::shell::essence(arg)));
            if let Some(description) = input["description"].as_str().filter(|d| !d.trim().is_empty()) {
                summary.push('\n');
                summary.push_str(&line(description));
            }
            summary
        }
        Some(arg) => {
            // Путь целиком: по нему открывают файл, а длинные пути Windows не помещаются в 160 символов.
            let mut summary = format!("{name}: {}", clip(arg, if input["file_path"].is_string() { 400 } else { 160 }));
            if let Some(note) = tool_note(name, input) {
                summary.push('\n');
                summary.push_str(&note);
            }
            summary
        }
        None => format!("{name} {}", clip(&input.to_string(), 160)),
    }
}

/// Размер правки, прочитанные строки или место поиска.
fn tool_note(name: &str, input: &Value) -> Option<String> {
    let lines = |text: &Value| text.as_str().map_or(0, |text| text.lines().count());
    match name {
        "Edit" | "MultiEdit" => {
            let edits = input["edits"].as_array().map_or_else(|| std::slice::from_ref(input), Vec::as_slice);
            let (added, removed) = edits.iter().fold((0, 0), |(added, removed), edit| {
                let (old, new) = (edit["old_string"].as_str().unwrap_or(""), edit["new_string"].as_str().unwrap_or(""));
                let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
                // Одинаковые строки по краям правки служат только для поиска места.
                let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
                let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
                (added + new.len() - head - tail, removed + old.len() - head - tail)
            });
            (added + removed > 0).then(|| format!("+{added} −{removed}"))
        }
        "Write" => Some(format!("+{}", lines(&input["content"]))),
        "Read" => {
            let start = input["offset"].as_u64()?.max(1);
            Some(match input["limit"].as_u64() {
                Some(limit) if limit > 0 => format!("строки {start}–{}", start + limit - 1),
                _ => format!("со строки {start}"),
            })
        }
        "Grep" | "Glob" => input["path"].as_str().map(|path| clip(path, 160)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn launch_merges_settings_into_one_argument() {
        let spec = TurnSpec {
            inline_rules: false, pair_review: false,
            agent: crate::AgentId::Claude, task: Default::default(), workspace: ".".into(), session: Some("s".into()), prompt: "привет".into(), system: "правила".into(),
            settings: crate::AgentSettings { fast: true, ..Default::default() }, images: vec![], extra_dirs: vec![], launch_retries: 0,
            options: Default::default(), env: vec![], mcp_servers: vec![],
        };
        let settings = |cmd: Command| {
            let args: Vec<_> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            assert_eq!(args.iter().filter(|a| *a == "--settings").count(), 1);
            let at = args.iter().position(|a| a == "--settings").unwrap();
            serde_json::from_str::<Value>(&args[at + 1]).unwrap()
        };
        let cfg = AgentConfig::default();
        let mut spec = spec;
        let mut server = crate::mcp::McpServer {
            name: "test tool".into(), command: "node".into(),
            env: [("TOKEN".into(), "private-value".into())].into(),
            ..Default::default()
        };
        spec.mcp_servers.push((&server).into());
        let (plain, _) = command(&cfg, &spec);
        assert!(!plain.as_std().get_args().any(|a| a == "--mcp-config"));
        server.cli_agents = true;
        spec.mcp_servers.push((&server).into());
        let (turn, prompt) = command(&cfg, &spec);
        let args: Vec<_> = turn.as_std().get_args().collect();
        assert!(!args.iter().any(|a| *a == "--strict-mcp-config"), "серверы из настроек Claude Code по умолчанию остаются");
        assert!(!args.iter().any(|a| *a == "--disallowedTools"));
        assert!(args.windows(2).any(|pair| pair[0] == "--allowedTools" && pair[1].to_str().unwrap().contains("TaskCreate")), "без разрешения у Claude нет списка задач");
        spec.options.claude_mecode_servers_only = true;
        let (only, _) = command(&cfg, &spec);
        for flag in ["--strict-mcp-config", "--mcp-config"] {
            assert!(only.as_std().get_args().any(|a| a == flag), "{flag}");
        }
        spec.options.claude_mecode_servers_only = false;
        let pos = args.iter().position(|a| *a == "--mcp-config").unwrap();
        let mcp: Value = serde_json::from_str(args[pos + 1].to_str().unwrap()).unwrap();
        assert_eq!(mcp["mcpServers"]["mecode_test_tool"]["command"], "node");
        assert!(!mcp.to_string().contains("private-value"));
        assert_eq!(prompt, "привет");
        assert_eq!(settings(turn), json!({"fastMode":true,"autoCompactWindow":633000}), "в обычном ходе хуки пользователя работают");
        let reader = TurnSpec { settings: crate::AgentSettings { permission: Permission::Read, ..spec.settings.clone() }, ..spec.clone() };
        let (reader, _) = command(&cfg, &reader);
        assert!(reader.as_std().get_args().any(|a| a == "Edit,Write,NotebookEdit"), "разрешения из настроек Claude Code не открывают запись");
        assert_eq!(settings(launch(&cfg, &spec, json!({"disableAllHooks":true}))),
            json!({"disableAllHooks":true,"fastMode":true,"autoCompactWindow":633000}));
        spec.task = super::super::Task::Aside;
        spec.settings.permission = Permission::Read;
        spec.options.claude_chrome = true;
        let (aside, _) = command(&cfg, &spec);
        let args: Vec<_> = aside.as_std().get_args().map(|a| a.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|w| w == ["--permission-mode", "dontAsk"]));
        assert!(!args.contains(&"--tools") && !args.contains(&"--strict-mcp-config") && !args.contains(&"--disallowedTools"));
        for flag in ["--resume", "--fork-session", "--no-session-persistence", "--chrome"] {
            assert!(args.contains(&flag), "{flag}");
        }
        let pos = args.iter().position(|a| *a == "--mcp-config").unwrap();
        assert_eq!(serde_json::from_str::<Value>(args[pos + 1]).unwrap(), mcp);
        spec.session = None;
        let (aside, _) = command(&cfg, &spec);
        let args: Vec<_> = aside.as_std().get_args().map(|a| a.to_str().unwrap()).collect();
        assert!(args.windows(2).any(|w| w == ["--tools", ""]));
        for flag in ["--no-session-persistence", "--no-chrome", "--strict-mcp-config"] {
            assert!(args.contains(&flag), "{flag}");
        }
        assert!(!args.contains(&"--mcp-config") && !args.contains(&"--fork-session"));
        spec.task = super::super::Task::Reply;
        spec.options.claude_compact_at = 0;
        assert_eq!(settings(launch(&cfg, &spec, json!({}))), json!({"fastMode":true}), "порог выбирает сам Claude Code");
        spec.options.claude_compact_at = 1000;
        assert_eq!(settings(launch(&cfg, &spec, json!({})))["autoCompactWindow"], 100_000, "меньше Claude Code не принимает");
        let model = |spec: &TurnSpec| launch(&cfg, spec, json!({})).as_std().get_envs().find(|(key, _)| *key == "CLAUDE_CODE_SUBAGENT_MODEL")
            .and_then(|(_, value)| Some(value?.to_string_lossy().into_owned()));
        assert_eq!(model(&spec), None);
        spec.options.claude_subagent_model = "haiku".into();
        spec.options.claude_short_skills = true;
        spec.options.claude_sandbox = true;
        spec.settings.permission = Permission::Edits;
        assert_eq!(model(&spec).as_deref(), Some("haiku"));
        let sent = settings(launch(&cfg, &spec, json!({})));
        assert_eq!(sent["skillListingBudgetFraction"], SHORT_SKILLS);
        assert_eq!(sent.get("sandbox").is_some(), !cfg!(windows), "в Windows песочницы Claude Code нет");
        spec.task = super::super::Task::Probe;
        let (probe, _) = command(&cfg, &spec);
        let args: Vec<_> = probe.as_std().get_args().map(|a| a.to_str().unwrap()).collect();
        assert!(args.contains(&"--no-session-persistence") && !args.contains(&"--tools"), "замер идёт со всеми инструментами и не остаётся в истории");
    }

    #[test]
    fn ultracode_reaches_claude_and_keeps_the_effort() {
        let mut spec = TurnSpec {
            inline_rules: false, pair_review: false, agent: crate::AgentId::Claude, task: Default::default(), workspace: ".".into(), session: Some("s".into()),
            prompt: "привет".into(), system: String::new(),
            settings: crate::AgentSettings { ultracode: true, effort: "low".into(), ..Default::default() }, images: vec![], extra_dirs: vec![], launch_retries: 0,
            options: crate::model::ProviderOptions { claude_disable_subagents: true, claude_disable_workflow: true, ..Default::default() }, env: vec![], mcp_servers: vec![],
        };
        let sent = |spec: &TurnSpec| {
            let (cmd, _) = command(&AgentConfig::default(), spec);
            let args: Vec<_> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
            let after = |flag: &str| args.iter().position(|a| a == flag).map(|at| args[at + 1].clone());
            let settings: Value = after("--settings").map_or(Value::Null, |text| serde_json::from_str(&text).unwrap());
            (settings["ultracode"] == true, settings["enableWorkflows"] == true, after("--allowedTools").unwrap_or_default().contains("Workflow"),
                after("--disallowedTools").unwrap_or_default().contains("Workflow"), after("--effort"))
        };
        assert_eq!(sent(&spec), (true, true, true, false, Some("low".into())), "выбор в чате важнее общего запрета помощников");
        spec.task = super::super::Task::Aside;
        assert_eq!(sent(&spec), (false, true, false, false, Some("low".into())), "вопрос в сторону помощников не зовёт, но инструменты у него те же");
        spec.task = super::super::Task::Reply;
        spec.settings.ultracode = false;
        assert_eq!(sent(&spec), (false, false, false, true, Some("low".into())));
        spec.settings.ultracode = true;
        spec.agent = crate::AgentId::AcpProfile(uuid::Uuid::nil());
        assert!(!sent(&spec).0, "подключение по ключу про ультракод не знает");
    }

    #[test]
    fn helpers_are_shown_by_task_and_count() {
        let call = |input: Value| parse_line(&json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"Workflow","input":input}]}}));
        assert_eq!(call(json!({"script":"export const meta = {\n  name: 'review',\n  description: 'Проверить правки',\n}\nawait agent('a')"})),
            [AgentEvent::Activity("Workflow: Проверить правки".into())]);
        assert_eq!(call(json!({"name":"code-review"})), [AgentEvent::Activity("Workflow: code-review".into())]);
        assert_eq!(call(json!({"script":"agent()"})), [AgentEvent::Activity("Workflow: задача".into())]);
        let progress = json!({"type":"system","subtype":"task_progress","workflow_progress":[{"type":"workflow_phase"},
            {"type":"workflow_agent","state":"done"},{"type":"workflow_agent","state":"start"}]});
        assert_eq!(parse_line(&progress), [AgentEvent::Progress("Помощники: готово 1 из 2".into())]);
        assert_eq!(parse_line(&json!({"type":"system","subtype":"task_progress"})), []);
    }

    #[test]
    fn shell_result_keeps_tool_id_and_text_only() {
        let start = parse_line(&json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","id":"cmd1","name":"Bash","input":{"command":"echo hello"}}]}}));
        assert!(matches!(start.last(), Some(AgentEvent::Terminal(ShellEvent::Start { id, .. })) if id=="cmd1"));
        let end = parse_line(&json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"cmd1","is_error":true,"content":[
                {"type":"text","text":"error output"},{"type":"image","data":"ignored"}]}]}}));
        assert!(matches!(&end[..], [AgentEvent::Terminal(ShellEvent::End { id, output:Some(text),failed:true, .. })]
            if id=="cmd1" && text=="error output"));
    }

    #[test]
    fn bash_activity_keeps_description_on_second_line() {
        let msg = json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","name":"Bash","input":{"command":"cargo test","description":"Запускает тесты"}}
        ]}});
        assert_eq!(parse_line(&msg), vec![AgentEvent::Activity("Bash: cargo test
Запускает тесты".into())]);
    }

    #[test]
    fn multiline_shell_script_is_not_a_description() {
        let script = "python - <<'EOF'\r\ndef edit(path, pairs):\n    pass\nEOF";
        for tool in ["Bash", "PowerShell"] {
            let mut msg = json!({"type":"assistant","message":{"content":[
                {"type":"tool_use","id":"a","name":tool,"input":{"command":script,"description":"Сборка\nпроекта"}}
            ]}});
            let events = parse_line(&msg);
            assert!(matches!(&events[..], [AgentEvent::Activity(summary), AgentEvent::Terminal(ShellEvent::Start { command, .. })]
                if summary.lines().count() == 2 && summary.ends_with("\nСборка проекта") && command == script));
            msg["message"]["content"][0]["input"]["description"] = Value::Null;
            assert!(matches!(&parse_line(&msg)[0], AgentEvent::Activity(summary) if summary.lines().count() == 1));
        }
    }

    #[test]
    fn partial_blocks_only_show_the_phase() {
        for (kind, phase) in [("thinking", THINKING), ("tool_use", "Готовит вызов инструмента")] {
            let msg = json!({"type":"stream_event","event":{"type":"content_block_start",
                "content_block":{"type":kind,"thinking":"private","input":{"command":"private"}}}});
            assert_eq!(parse_line(&msg), [AgentEvent::Progress(phase.into())]);
        }
        let progress = json!({"type":"tool_progress","tool_name":"Bash","output":"private"});
        assert_eq!(parse_line(&progress), [AgentEvent::Progress("Выполняет команду".into())]);
        let start = json!({"type":"system","subtype":"task_started","task_type":"local_bash","is_backgrounded":false});
        assert_eq!(parse_line(&start), parse_line(&progress));
        let next = json!({"type":"system","subtype":"status","status":"requesting"});
        assert_eq!(parse_line(&next), [AgentEvent::Progress("Ждёт ответа модели".into())]);
    }

    #[test]
    fn task_list_becomes_a_plan() {
        let call = |name: &str, input: Value| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":name,"input":input}]}});
        let set = |id: &str, state| AgentEvent::Plan(PlanChange::Set { id: id.into(), text: None, state: Some(state) });
        // Строки сняты с Claude Code 2.1.356. Номер шага приходит только в ответе.
        assert_eq!(parse_line(&call("TaskCreate", json!({"subject":"Прочитать файлы","description":"d","activeForm":"Читаю"}))), []);
        // Сбой приходит без названия действия: его помнит тот, кто читает строки по порядку.
        let mut lines = Lines::default();
        let ask = |id: &str, name: &str, input: Value| json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
        let answer = |id: &str, failed: bool| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":failed}]}});
        let notes = |events: Vec<AgentEvent>| events.into_iter().filter_map(|event| match event { AgentEvent::Activity(text) => Some(text), _ => None }).collect::<Vec<_>>();
        assert_eq!(notes(lines.read(&ask("a", "Bash", json!({"command":"cd /work && cargo test","description":"Тесты"})))), ["Bash: cargo test\nТесты"]);
        assert_eq!(notes(lines.read(&ask("b", "Read", json!({"file_path":"/work/a.rs"})))), ["Read: /work/a.rs"]);
        assert!(notes(lines.read(&answer("b", false))).is_empty());
        assert_eq!(notes(lines.read(&answer("a", true))), ["Не удалось: Bash: cargo test"]);
        assert!(notes(lines.read(&answer("a", true))).is_empty(), "об одном сбое говорим один раз");
        lines.read(&ask("c", "Bash", json!({"command":"sleep 60"})));
        let mut stopped = answer("c", true);
        stopped["tool_use_result"] = json!({"interrupted":true});
        assert!(notes(lines.read(&stopped)).is_empty(), "остановил человек");
        let mut created = json!({"type":"user","message":{"content":[{"tool_use_id":"t","type":"tool_result",
            "content":"Task #1 created successfully: Прочитать файлы"}]},"tool_use_result":{"task":{"id":"1","subject":"Прочитать файлы"}}});
        assert_eq!(parse_line(&created)[0], AgentEvent::Plan(PlanChange::Add { id: "1".into(), text: "Прочитать файлы".into() }));
        assert_eq!(parse_line(&call("TaskUpdate", json!({"taskId":"1","status":"in_progress"}))), [set("1", StepState::InProgress)]);
        assert_eq!(parse_line(&call("TaskUpdate", json!({"taskId":"1","status":"deleted"}))), [AgentEvent::Plan(PlanChange::Remove { id: "1".into() })]);
        assert_eq!(parse_line(&call("TodoWrite", json!({"todos":[{"content":"Раз","status":"completed","activeForm":"a"},{"content":"Два","status":"pending"}]}))),
            [AgentEvent::Plan(PlanChange::All { note: String::new(), steps: vec![PlanStep::new("Раз", StepState::Completed), PlanStep::new("Два", StepState::Pending)] })]);
        // Поиск самих инструментов плана не действие. Обычный поиск и поручение помощнику остаются в ленте.
        assert_eq!(parse_line(&call("ToolSearch", json!({"query":"select:TaskCreate,TaskUpdate"}))), []);
        assert_eq!(parse_line(&call("ToolSearch", json!({"query":"select:TaskCreate,CronList"}))).len(), 1);
        assert_eq!(parse_line(&call("Task", json!({"description":"Проверить"}))), [AgentEvent::Activity("Task: Проверить".into())]);
        // План помощника в чат не попадает.
        created["parent_tool_use_id"] = json!("p");
        assert!(!parse_line(&created).iter().any(|event| matches!(event, AgentEvent::Plan(_))));
        let mut helper = call("TaskUpdate", json!({"taskId":"1","status":"completed"}));
        helper["parent_tool_use_id"] = json!("p");
        assert_eq!(parse_line(&helper), []);
    }

    #[test]
    fn structured_review_result_is_received_once() {
        let result = serde_json::json!({"summary":"OK","opened":true,"findings":[]});
        let events = parse_line(&serde_json::json!({"type":"result","structured_output":result}));
        assert_eq!(events, vec![AgentEvent::Text(result.to_string())]);
        let step = serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"1","name":"StructuredOutput","input":result}]}});
        assert_eq!(parse_line(&step), [], "сырой JSON не показывается шагом работы");
    }

    #[test]
    fn parses_init_text_and_tools() {
        let init = json!({"type":"system","subtype":"init","session_id":"abc"});
        assert_eq!(parse_line(&init), vec![AgentEvent::Session("abc".into())]);

        let msg = json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"pong"},
            {"type":"tool_use","name":"Bash","input":{"command":"cargo test"}}
        ]}});
        assert_eq!(
            parse_line(&msg),
            vec![AgentEvent::Text("pong".into()), AgentEvent::Activity("Bash: cargo test".into())]
        );

        let hook = json!({"type":"system","subtype":"hook_started","session_id":"abc"});
        assert!(parse_line(&hook).is_empty());
    }

    #[test]
    fn thinking_block_becomes_activity_without_its_text() {
        let msg = json!({"type":"assistant","message":{"content":[
            {"type":"thinking","thinking":"секретные мысли","signature":"x"},
            {"type":"text","text":"ответ"}
        ]}});
        assert_eq!(parse_line(&msg), vec![AgentEvent::Activity("Размышление".into()), AgentEvent::Text("ответ".into())]);
    }

    #[test]
    fn parses_text_delta_only() {
        let d = json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"од"}}});
        assert_eq!(parse_line(&d), vec![AgentEvent::Delta("од".into())]);
        let th = json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}});
        assert!(parse_line(&th).is_empty());
    }

    #[test]
    fn parses_context_and_limits() {
        let a = json!({"type":"assistant","message":{"usage":{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":900},"content":[]}});
        assert_eq!(parse_line(&a), vec![AgentEvent::Context { used: Some(1002), window: None }]);
        let r = json!({"type":"result","modelUsage":{"claude-haiku-5-5":{"contextWindow":1000000}}});
        assert_eq!(parse_line(&r), vec![AgentEvent::Context { used: None, window: Some(1_000_000) }]);
        let l = json!({"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{
            "five_hour":{"utilization":0.33,"resetsAt":1795193400},"seven_day":{"utilization":0.375,"resetsAt":1795582800}}}});
        let evs = parse_line(&l);
        let [AgentEvent::Limits(lim)] = evs.as_slice() else { panic!("{evs:?}") };
        assert_eq!(lim.windows[0].id, "5h");
        assert_eq!(lim.windows[0].used_percent, 33.0);
        assert_eq!(lim.windows[1].used_percent, 37.5);
        assert_eq!(lim.windows[1].resets_at, Some(1795582800));
    }

    #[test]
    fn usage_reply_becomes_limits() {
        // Ответ Claude Code 2.1.356 на `get_usage`, лишние поля убраны.
        let reply = json!({"subscription_type":"pro","rate_limits_available":true,"rate_limits":{
            "five_hour":{"utilization":9,"utilization_precise":8.1,"resets_at":"2026-12-31T20:10:00+00:00"},
            "seven_day":{"utilization":47,"resets_at":null},"seven_day_opus":null}});
        let limits = parse_usage(&reply).unwrap();
        assert_eq!(limits.plan.as_deref(), Some("pro"));
        let rows: Vec<_> = limits.windows.iter().map(|w| (w.id.as_str(), w.used_percent, w.resets_at)).collect();
        assert_eq!(rows, [("5h", 8.1, Some(1_798_747_800)), ("7d", 47.0, None)]);
        assert!(parse_usage(&json!({"rate_limits_available":false,"rate_limits":null})).is_none(), "у входа по ключу лимитов нет");
    }

    #[test]
    fn reports_error_result() {
        let r = json!({"type":"result","is_error":true,"result":"limit"});
        assert_eq!(parse_line(&r), vec![AgentEvent::Error("limit".into())]);
    }

    #[test]
    fn final_usage_wins_over_intermediate_message_usage() {
        // CLI повторяет usage в assistant/message_start: пишем только финальный result.
        let a = json!({"type":"assistant","message":{"model":"m-a","usage":{"input_tokens":1200,"cache_creation_input_tokens":300,"cache_read_input_tokens":500,"output_tokens":1},"content":[]}});
        assert_eq!(parse_line(&a), vec![AgentEvent::Context { used: Some(2000), window: None }]);
        let r = json!({
            "type":"result","usage":{"input_tokens":1200,"cache_creation_input_tokens":300,"cache_read_input_tokens":500,"output_tokens":42},
            "modelUsage":{"m-a":{"inputTokens":1200,"outputTokens":42,"cacheReadInputTokens":500,"cacheCreationInputTokens":300,"contextWindow":1000000}}
        });
        let events = parse_line(&r);
        let usage = events.iter().find_map(|e| match e { AgentEvent::Usage(u) => Some(u), _ => None }).expect("usage");
        assert_eq!(usage.input_tokens, 1200);
        assert_eq!(usage.output_tokens, 42, "не сумма промежуточного и финального");
        assert_eq!(usage.cache_read_tokens, 500);
        assert_eq!(usage.cache_write_tokens, 300);
        assert_eq!(usage.total_input(), 2000);
        assert_eq!(usage.model.as_deref(), Some("m-a"));
        assert_eq!(usage.models.len(), 1);
    }

    #[test]
    fn usage_picks_dominant_model_from_model_usage() {
        let r = json!({
            "type":"result","usage":{"input_tokens":100,"output_tokens":60,"cache_creation_input_tokens":0,"cache_read_input_tokens":0},
            "modelUsage":{
                "main-model":{"inputTokens":80,"outputTokens":50,"cacheReadInputTokens":0,"cacheCreationInputTokens":0},
                "helper-model":{"inputTokens":20,"outputTokens":10,"cacheReadInputTokens":0,"cacheCreationInputTokens":0}
            }
        });
        let events = parse_line(&r);
        let usage = events.iter().find_map(|e| match e { AgentEvent::Usage(u) => Some(u), _ => None }).expect("usage");
        assert_eq!(usage.model.as_deref(), Some("main-model"));
        assert_eq!(usage.models.len(), 2);
        assert_eq!(usage.models.iter().map(|m| m.output_tokens).sum::<u64>(), 60);
    }

    #[test]
    fn per_turn_delta_wins_over_cumulative_model_usage() {
        // --resume: modelUsage накапливает прошлые ходы, прирост — только текущий.
        let r = json!({
            "type":"result",
            "usage":{"input_tokens":700,"output_tokens":17,"cache_creation_input_tokens":0,"cache_read_input_tokens":900},
            "modelUsage":{
                "old-model":{"inputTokens":1200,"outputTokens":42,"cacheReadInputTokens":500,"cacheCreationInputTokens":300},
                "new-model":{"inputTokens":700,"outputTokens":17,"cacheReadInputTokens":900,"cacheCreationInputTokens":0}
            },
            "model_usage_since_last_result":{
                "new-model":{"inputTokens":700,"outputTokens":17,"cacheReadInputTokens":900,"cacheCreationInputTokens":0}
            }
        });
        let events = parse_line(&r);
        let usage = events.iter().find_map(|e| match e { AgentEvent::Usage(u) => Some(u), _ => None }).expect("usage");
        assert_eq!(usage.models.len(), 1, "только модель этого хода");
        assert_eq!(usage.models[0].model, "new-model");
        assert_eq!(usage.model.as_deref(), Some("new-model"));
        assert_eq!(usage.output_tokens, 17);
    }

    #[test]
    fn result_without_usage_keeps_no_exact_numbers() {
        let r = json!({"type":"result","is_error":false,"result":"ok"});
        assert!(parse_line(&r).iter().all(|e| !matches!(e, AgentEvent::Usage(_))));
    }
}
