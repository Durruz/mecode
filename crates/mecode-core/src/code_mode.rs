//! Code Mode: пакетная обработка файлов и логов короткой программой в отдельном процессе.
//!
//! ВАЖНО про безопасность: обёртка Python — НЕ песочница. Фильтр встроенных и белый список
//! операций в `code_mode_harness.py` — лишь защита от случайного злоупотребления: у
//! враждебной программы есть обходы (например, через `read_file.__globals__`), а процесс
//! работает под тем же пользователем и видит всю файловую систему. Надёжное ограничение
//! даёт только изоляция на уровне ОС (ограниченный токен и Job Object на Windows,
//! namespaces и seccomp на Linux) — пока её нет, программа выполняется только при явном
//! подтверждении `CodeRun::allow_unsandboxed` (эквивалент запуска `python` вручную).
//!
//! Постоянными остаются запись вызова в журнале и ограниченный результат; промежуточные
//! переменные живут до конца вызова. Тайм-аут и отмена завершают дерево процессов вызова.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

/// Доступные программе операции. Первая поставка — только чтение.
pub const CODE_OPS: [&str; 4] = ["list_files", "read_file", "search", "count_lines"];

/// Исход программы и разрешённые операции; рабочая папка задаётся ядром.
#[derive(Clone, Debug)]
pub struct CodeRun {
    pub workspace: PathBuf,
    pub program: String,
    pub ops: Vec<String>,
    /// Явное разрешение запустить программу без изоляции на уровне ОС. До появления такой
    /// изоляции без этого подтверждения программа не выполняется (статус `Disabled`):
    /// обёртка Python — не песочница, и ограничить враждебный код ею нельзя.
    pub allow_unsandboxed: bool,
}

/// Лимиты одного вызова.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeLimits {
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
    pub max_subqueries: u32,
}

impl Default for CodeLimits {
    fn default() -> Self {
        Self { timeout_ms: 30_000, max_output_bytes: 32 * 1024, max_subqueries: 200 }
    }
}

impl CodeLimits {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!((100..=60_000).contains(&self.timeout_ms), "тайм-аут Code Mode — от 100 до 60 000 мс");
        anyhow::ensure!(
            (256..=1_048_576).contains(&self.max_output_bytes),
            "лимит результата Code Mode — от 256 байт до 1 МиБ"
        );
        anyhow::ensure!((1..=2_000).contains(&self.max_subqueries), "лимит подзапросов Code Mode — от 1 до 2000");
        Ok(())
    }
}

/// Исход вызова.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeStatus {
    /// Запуск принят и ещё выполняется.
    Running,
    Ok,
    Error,
    /// Исчерпан лимит подзапросов.
    Limit,
    Timeout,
    Canceled,
    /// Выполнение отключено: изоляции на уровне ОС нет, а запуск без неё не подтверждён.
    Disabled,
}

/// Запись журнала вызовов Code Mode (живёт в `code-runs.jsonl`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodeRunRecord {
    pub id: String,
    pub room_id: String,
    pub created: DateTime<Utc>,
    /// Исходная программа (обрезанная копия для журнала).
    pub program: String,
    /// Разрешённые операции.
    pub ops: Vec<String>,
    pub status: CodeStatus,
    pub output: String,
    pub error: Option<String>,
    pub duration_ms: u64,
    pub subqueries: u32,
    pub truncated: bool,
}

/// Итог выполнения программы.
#[derive(Clone, Debug, Serialize)]
pub struct CodeOutput {
    pub status: CodeStatus,
    pub output: String,
    pub error: Option<String>,
    /// Разрешённые операции вызова.
    pub ops: Vec<String>,
    /// Операции, которыми программа реально воспользовалась.
    pub used_ops: Vec<String>,
    pub subqueries: u32,
    pub truncated: bool,
    pub duration_ms: u64,
}

/// Проверяет, что все запрошенные операции известны.
pub fn check_ops(ops: &[String]) -> anyhow::Result<()> {
    anyhow::ensure!(!ops.is_empty(), "укажите хотя бы одну операцию Code Mode");
    for op in ops {
        anyhow::ensure!(CODE_OPS.contains(&op.as_str()), "неизвестная операция Code Mode: {op}");
    }
    Ok(())
}

/// Валидация программы до запуска.
pub fn check_program(program: &str) -> anyhow::Result<()> {
    let trimmed = program.trim();
    anyhow::ensure!(!trimmed.is_empty(), "пустая программа Code Mode");
    anyhow::ensure!(trimmed.len() <= 20_000, "программа Code Mode больше 20 000 символов");
    Ok(())
}

/// Есть ли у запуска надёжная изоляция на уровне ОС: ограничённый токен и Job Object
/// на Windows, namespaces и seccomp на Linux. Сейчас не реализована нигде — процесс
/// работает под тем же пользователем, что и приложение, поэтому Python-обёртка остаётся
/// удобством, а не границей безопасности. Когда изоляция появится, здесь будет её проверка.
pub fn os_isolation_available() -> bool {
    false
}

/// Запуск интерпретатора Python: сначала `python3`, затем `python`.
fn python_candidates() -> Vec<String> {
    if cfg!(windows) {
        vec!["python".into(), "python3".into()]
    } else {
        vec!["python3".into(), "python".into()]
    }
}

/// Исполняемая обёртка: принимает задание в JSON на stdin, печатает JSON-итог в stdout.
const HARNESS: &str = include_str!("code_mode_harness.py");

/// Выполняет программу в отдельном процессе с лимитами. Тайм-аут и отмена убивают дерево процессов.
pub async fn run_code(run: CodeRun, limits: CodeLimits, cancel: CancellationToken) -> CodeOutput {
    let started = Instant::now();
    let mut output = CodeOutput {
        status: CodeStatus::Error,
        output: String::new(),
        error: None,
        ops: run.ops.clone(),
        used_ops: Vec::new(),
        subqueries: 0,
        truncated: false,
        duration_ms: 0,
    };
    // Шлюз безопасности: без изоляции на уровне ОС программа выполняется только при явном
    // подтверждении запуска без неё. Фильтры обёртки не сдерживают враждебный код.
    if !os_isolation_available() && !run.allow_unsandboxed {
        output.status = CodeStatus::Disabled;
        output.error = Some(
            "Code Mode отключён: изоляции на уровне ОС нет, а выполнение без неё не подтверждено (allow_unsandboxed)".into(),
        );
        output.duration_ms = started.elapsed().as_millis() as u64;
        return output;
    }
    if let Err(e) = check_program(&run.program).and_then(|_| check_ops(&run.ops)).and_then(|_| limits.validate()) {
        output.error = Some(format!("{e:#}"));
        output.duration_ms = started.elapsed().as_millis() as u64;
        return output;
    }

    // Обёртка и задание живут в отдельном временном каталоге вызова.
    let scratch = std::env::temp_dir().join(format!("mecode-code-{}", uuid::Uuid::new_v4()));
    if let Err(e) = std::fs::create_dir_all(&scratch) {
        output.error = Some(format!("не удалось создать каталог вызова: {e}"));
        return output;
    }
    let harness_path = scratch.join("harness.py");
    let _ = std::fs::write(&harness_path, HARNESS);
    let task = serde_json::json!({
        "program": run.program,
        "ops": run.ops,
        "workspace": run.workspace,
        "max_subqueries": limits.max_subqueries,
    });
    let task_json = task.to_string();

    let mut child = None;
    for python in python_candidates() {
        let mut cmd = tokio::process::Command::new(&python);
        cmd.arg(&harness_path)
            .current_dir(&run.workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("SYSTEMROOT", std::env::var_os("SYSTEMROOT").unwrap_or_default())
            .env("PYTHONIOENCODING", "utf-8");
        // Дерево процессов вызова завершается одной командой при отмене и тайм-ауте.
        #[cfg(unix)]
        cmd.process_group(0);
        match cmd.spawn() {
            Ok(started_child) => {
                child = Some(started_child);
                break;
            }
            Err(_) => continue,
        }
    }
    let Some(mut child) = child else {
        output.error = Some("не найден интерпретатор Python для Code Mode".into());
        let _ = std::fs::remove_dir_all(&scratch);
        output.duration_ms = started.elapsed().as_millis() as u64;
        return output;
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(task_json.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let stdout = child.stdout.take();
    let reader = tokio::spawn(read_capped(stdout, limits.max_output_bytes.saturating_mul(2).max(4096)));
    let mut stderr_task = tokio::spawn(read_capped(child.stderr.take(), 16 * 1024));

    enum End {
        Exit,
        TimedOut,
        Cancel,
        SpawnError(String),
    }
    let end = tokio::select! {
        status = child.wait() => match status {
            Ok(_) => End::Exit,
            Err(e) => End::SpawnError(e.to_string()),
        },
        _ = tokio::time::sleep(std::time::Duration::from_millis(limits.timeout_ms)) => End::TimedOut,
        _ = cancel.cancelled() => End::Cancel,
    };

    // На всякий случай добиваем всё дерево процессов вызова.
    kill_tree(&mut child).await;

    let stdout_bytes = reader.await.unwrap_or_default();
    let stderr_bytes = (&mut stderr_task).await.unwrap_or_default();
    stderr_task.abort();
    let _ = std::fs::remove_dir_all(&scratch);
    output.duration_ms = started.elapsed().as_millis() as u64;

    let raw_stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
    let raw_stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    match end {
        End::Exit | End::SpawnError(_) => {}
        End::TimedOut => {
            output.status = CodeStatus::Timeout;
            output.error = Some(format!("Code Mode остановлен по тайм-ауту {} мс вместе с дочерними процессами", limits.timeout_ms));
            return output;
        }
        End::Cancel => {
            output.status = CodeStatus::Canceled;
            output.error = Some("Code Mode отменён, дочерние процессы завершены".into());
            return output;
        }
    }

    // Обёртка печатает один JSON-итог; всё остальное — сбой запуска.
    let parsed: Option<serde_json::Value> = raw_stdout.lines().last().and_then(|line| serde_json::from_str(line).ok());
    let Some(parsed) = parsed else {
        output.status = CodeStatus::Error;
        let reason = raw_stderr.lines().rev().take(3).collect::<Vec<_>>().join(" ");
        output.error = Some(if reason.is_empty() { "процесс Code Mode завершился без результата".into() } else { reason });
        return output;
    };
    let text = parsed.get("output").and_then(|v| v.as_str()).unwrap_or("");
    let (text, truncated) = truncate_utf8(text, limits.max_output_bytes);
    output.output = text;
    output.truncated = truncated;
    output.used_ops = parsed
        .get("used_ops")
        .and_then(|v| v.as_array())
        .map(|items| items.iter().filter_map(|i| i.as_str()).map(str::to_string).collect())
        .unwrap_or_default();
    output.subqueries = parsed.get("subqueries").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let error = parsed.get("error").and_then(|v| v.as_str()).filter(|e| !e.is_empty()).map(str::to_string);
    let status = parsed.get("status").and_then(|v| v.as_str()).unwrap_or("error");
    output.status = match (status, &error) {
        ("ok", _) => CodeStatus::Ok,
        (_, Some(e)) if e.contains("лимит") => CodeStatus::Limit,
        (..) => CodeStatus::Error,
    };
    output.error = error;
    output
}

/// Читает поток, копируя не больше `cap` байт; остальное сливается, чтобы процесс не упёрся в трубу.
async fn read_capped<R: tokio::io::AsyncRead + Unpin>(stream: Option<R>, cap: usize) -> Vec<u8> {
    let Some(mut stream) = stream else { return Vec::new() };
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if out.len() < cap {
                    let room = cap - out.len();
                    out.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
    }
    out
}

/// Завершает дерево процессов вызова: `taskkill /T` на Windows, группа процессов на Unix.
async fn kill_tree(child: &mut tokio::process::Child) {
    if let Some(pid) = child.id() {
        #[cfg(windows)]
        {
            let _ = tokio::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
        #[cfg(unix)]
        {
            let _ = tokio::process::Command::new("kill")
                .args(["-9", &format!("-{pid}")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await;
        }
    }
    let _ = child.start_kill();
    let _ = child.wait().await;
}

/// Обрезает UTF-8 по границе символов.
fn truncate_utf8(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}\u{2026}\n(результат обрезан)", &text[..end]), true)
}

impl CodeRunRecord {
    /// Сводка вызова для журнала и события: программа хранится обрезанной копией.
    pub fn new(room_id: String, program: &str, out: CodeOutput) -> Self {
        let trimmed = program.trim();
        let mut brief = trimmed.chars().take(200).collect::<String>();
        if trimmed.chars().count() > 200 {
            brief.push('\u{2026}');
        }
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            room_id,
            created: Utc::now(),
            program: brief,
            ops: out.ops,
            status: out.status,
            output: out.output,
            error: out.error,
            duration_ms: out.duration_ms,
            subqueries: out.subqueries,
            truncated: out.truncated,
        }
    }
}

/// Дописывает запись в `code-runs.jsonl`. Ошибки записи не прерывают работу.
pub fn append_record(path: &Path, record: &CodeRunRecord) {
    use std::io::Write;
    let append = || -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{}", serde_json::to_string(record)?)?;
        Ok(())
    };
    if let Err(e) = append() {
        tracing::warn!("не удалось записать вызов Code Mode: {e}");
    }
}

/// Читает журнал вызовов: записи по комнате (или все), новые первыми, не больше `limit`.
pub fn read_records(path: &Path, room_id: Option<&str>, limit: usize) -> Vec<CodeRunRecord> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut out: Vec<CodeRunRecord> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<CodeRunRecord>(line).ok())
        .filter(|record| room_id.is_none_or(|id| record.room_id == id))
        .collect();
    out.reverse();
    out.truncate(limit.max(1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Временная папка вызова с рабочим файлом внутри.
    fn workspace_with_file() -> anyhow::Result<std::path::PathBuf> {
        let dir = std::env::temp_dir().join(format!("mecode-code-ws-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("sample.txt"), "образец\n")?;
        Ok(dir)
    }

    fn run(workspace: std::path::PathBuf, program: &str, ops: &[&str]) -> CodeRun {
        // Тесты — доверенный вызывающий: они сознательно запускают без изоляции ОС.
        CodeRun {
            workspace,
            program: program.into(),
            ops: ops.iter().map(|op| op.to_string()).collect(),
            allow_unsandboxed: true,
        }
    }

    #[tokio::test]
    async fn nothing_runs_without_isolation_or_confirmation() -> anyhow::Result<()> {
        let dir = workspace_with_file()?;
        // Без изоляции ОС и без явного подтверждения программа не выполняется вовсе.
        let out = run_code(
            CodeRun { allow_unsandboxed: false, ..run(dir.clone(), "print('не должен выполниться')", &["list_files"]) },
            CodeLimits::default(),
            CancellationToken::new(),
        )
        .await;
        assert_eq!(out.status, CodeStatus::Disabled);
        let error = out.error.unwrap_or_default();
        assert!(error.contains("allow_unsandboxed"), "неожиданная ошибка: {error}");
        assert!(out.output.is_empty(), "программа не должна выполняться: {:?}", out.output);
        assert!(out.used_ops.is_empty());
        std::fs::remove_dir_all(dir)?;
        assert_eq!(os_isolation_available(), false, "пока изоляции ОС нет — тест фиксирует это");
        Ok(())
    }

    #[tokio::test]
    async fn escape_via_function_globals_is_rejected() -> anyhow::Result<()> {
        let dir = workspace_with_file()?;
        // Подтверждённый запуск: обход через __globals__ обёртки пресекается фильтром.
        for program in [
            "print(read_file.__globals__)",
            "print(search.__globals__['__builtins__'])",
            "print(getattr(read_file, '__globals__'))",
        ] {
            let out = run_code(run(dir.clone(), program, &["read_file", "list_files", "search"]), CodeLimits::default(), CancellationToken::new())
                .await;
            assert_eq!(out.status, CodeStatus::Error, "обход не пресечён: {program} → {:?}", out.error);
            let error = out.error.unwrap_or_default();
            assert!(
                error.contains("__globals__") || error.contains("getattr") || error.contains("запрещ"),
                "неожиданная ошибка: {error}"
            );
            assert!(!out.output.contains("__builtins__"), "утечка внутренностей обёртки: {:?}", out.output);
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn program_cannot_read_files_it_was_not_allowed() -> anyhow::Result<()> {
        let dir = workspace_with_file()?;
        let out = run_code(
            run(dir.clone(), "print(read_file('sample.txt'))", &["list_files"]),
            CodeLimits::default(),
            CancellationToken::new(),
        )
        .await;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(out.status, CodeStatus::Error);
        let error = out.error.unwrap_or_default();
        assert!(error.contains("не разрешена"), "неожиданная ошибка: {error}");
        Ok(())
    }

    #[tokio::test]
    async fn program_cannot_leave_the_workspace() -> anyhow::Result<()> {
        let dir = workspace_with_file()?;
        let out = run_code(
            run(dir.clone(), "print(read_file('outside/../../../secret.txt'))", &["read_file"]),
            CodeLimits::default(),
            CancellationToken::new(),
        )
        .await;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(out.status, CodeStatus::Error);
        let error = out.error.unwrap_or_default();
        assert!(error.contains("за пределы папки проекта"), "неожиданная ошибка: {error}");
        Ok(())
    }

    #[tokio::test]
    async fn limit_cap_and_timeout_stop_the_program() -> anyhow::Result<()> {
        let dir = workspace_with_file()?;
        let out = run_code(
            run(
                dir.clone(),
                "calls = 0\nwhile True:\n    read_file('sample.txt')\n    calls += 1\n",
                &["read_file"],
            ),
            CodeLimits { max_subqueries: 2, ..CodeLimits::default() },
            CancellationToken::new(),
        )
        .await;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(out.status, CodeStatus::Limit, "лимит подзапросов должен обрывать цикл: {:?}", out.error);
        let dir = workspace_with_file()?;
        let out = run_code(
            run(dir.clone(), "while True: pass", &["list_files"]),
            CodeLimits { timeout_ms: 800, ..CodeLimits::default() },
            CancellationToken::new(),
        )
        .await;
        std::fs::remove_dir_all(dir)?;
        assert_eq!(out.status, CodeStatus::Timeout);
        Ok(())
    }

    #[tokio::test]
    async fn cancel_kills_the_child_and_journal_round_trips() -> anyhow::Result<()> {
        let dir = workspace_with_file()?;
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let handle = tokio::spawn(async move {
            run_code(
                run(dir, "while True: pass", &["list_files"]),
                CodeLimits { timeout_ms: 30_000, ..CodeLimits::default() },
                token,
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        cancel.cancel();
        let out = tokio::time::timeout(std::time::Duration::from_secs(15), handle).await??;
        assert_eq!(out.status, CodeStatus::Canceled);

        let dir = std::env::temp_dir().join(format!("mecode-code-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("code-runs.jsonl");
        let record = CodeRunRecord::new("room-1".into(), "while True: pass", out);
        append_record(&path, &record);
        assert_eq!(read_records(&path, Some("room-1"), 10).len(), 1);
        assert!(read_records(&path, Some("room-2"), 10).is_empty());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn record_keeps_only_a_brief_program_copy() {
        let long = "x".repeat(500);
        let record = CodeRunRecord::new("room".into(), &long, CodeOutput {
            status: CodeStatus::Ok,
            output: String::new(),
            error: None,
            ops: vec!["list_files".into()],
            used_ops: vec![],
            subqueries: 0,
            truncated: false,
            duration_ms: 5,
        });
        assert!(record.program.chars().count() == 201, "программа в журнале обрезана");
    }
}
