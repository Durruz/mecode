use super::{git_status, looks_sensitive, room_workspace, run_command, run_command_timeout, GitChange};
use mecode_core::Hub;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::State;

const MAX_COMMITS: usize = 50;

#[derive(Clone, Default, Serialize)]
pub struct LineCounts {
    added: u64,
    removed: u64,
}

#[derive(Clone, Serialize)]
pub struct ChangedFile {
    path: String,
    status: String,
    lines: Option<LineCounts>,
    version: Option<String>,
}

#[derive(Clone, Default, Serialize)]
pub struct ChangeList {
    files: Vec<ChangedFile>,
    lines: LineCounts,
    count: usize,
    truncated: bool,
}

impl ChangeList {
    fn add(&mut self, file: ChangedFile) {
        self.count += 1;
        if let Some(lines) = &file.lines {
            self.lines.added = self.lines.added.saturating_add(lines.added);
            self.lines.removed = self.lines.removed.saturating_add(lines.removed);
        }
        if self.files.len() < super::MAX_GIT_CHANGES {
            self.files.push(file);
        } else {
            self.truncated = true;
        }
    }
}

#[derive(Serialize)]
struct Branch {
    id: String,
    label: String,
}

#[derive(Serialize)]
struct Commit {
    id: String,
    short: String,
    date: i64,
    subject: String,
}

#[derive(Default, Serialize)]
pub struct RepositoryOverview {
    branch: Option<String>,
    repository: bool,
    worktree: bool,
    base: Option<String>,
    comparison: Option<String>,
    head: Option<String>,
    branches: Vec<Branch>,
    ahead: Option<u32>,
    behind: Option<u32>,
    commits: Vec<Commit>,
    commits_truncated: bool,
    committed: ChangeList,
    working: ChangeList,
    all: ChangeList,
    message: Option<String>,
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut safe_args = vec!["-c", "core.fsmonitor=false"];
    safe_args.extend_from_slice(args);
    run_command("git", root, &safe_args).map_err(|error| match error {
        super::CommandError::Timeout => "Git не ответил вовремя".into(),
        super::CommandError::OutputLimit => "Вывод Git превысил допустимый размер".into(),
        _ => "Не удалось прочитать данные Git".into(),
    })
}

fn git_text(root: &Path, args: &[&str]) -> Option<String> {
    let bytes = git(root, args).ok()?;
    String::from_utf8(bytes)
        .ok()
        .map(|value| value.trim_end().to_string())
}

pub(super) fn valid_commit(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parse_commits(raw: &[u8]) -> Vec<Commit> {
    let fields: Vec<_> = raw.split(|byte| *byte == 0).collect();
    fields
        .chunks_exact(4)
        .filter_map(|parts| {
            let id = std::str::from_utf8(parts[0]).ok()?;
            if !valid_commit(id) {
                return None;
            }
            let subject = String::from_utf8_lossy(parts[3]);
            Some(Commit {
                id: id.into(),
                short: String::from_utf8_lossy(parts[1]).into_owned(),
                date: std::str::from_utf8(parts[2]).ok()?.parse().ok()?,
                subject: if looks_sensitive(&subject) {
                    "Описание скрыто".into()
                } else {
                    subject.into_owned()
                },
            })
        })
        .collect()
}

fn parse_numstat(raw: &[u8]) -> ChangeList {
    let mut result = ChangeList::default();
    let mut entries = raw.split(|byte| *byte == 0);
    let mut statuses = std::collections::BTreeMap::new();
    while let Some(record) = entries.next() {
        let record = String::from_utf8_lossy(record);
        let record = record.trim_start_matches('\n');
        if record.starts_with(':') {
            let status = record.split_whitespace().last().unwrap_or("");
            let Some(old) = entries.next() else { break };
            let path = if status.starts_with(['R', 'C']) {
                entries.next().unwrap_or(old)
            } else {
                old
            };
            statuses.insert(
                String::from_utf8_lossy(path).into_owned(),
                status.to_owned(),
            );
            continue;
        }
        let mut columns = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (columns.next(), columns.next(), columns.next())
        else {
            continue;
        };
        let (path, status) = if path.is_empty() {
            // При переименовании Git пишет отдельно старое и новое имена.
            let (Some(_old), Some(new)) = (entries.next(), entries.next()) else {
                break;
            };
            (String::from_utf8_lossy(new).into_owned(), "R")
        } else {
            (path.to_string(), "±")
        };
        let lines = added
            .parse()
            .ok()
            .zip(removed.parse().ok())
            .map(|(added, removed)| LineCounts { added, removed });
        result.add(ChangedFile {
            status: statuses
                .get(&path)
                .cloned()
                .unwrap_or_else(|| status.into()),
            path,
            lines,
            version: None,
        });
    }
    result
}

pub(super) fn repository_root(root: &Path) -> Result<PathBuf, String> {
    let path =
        git_text(root, &["rev-parse", "--show-toplevel"]).ok_or("Корень репозитория недоступен")?;
    PathBuf::from(path)
        .canonicalize()
        .map_err(|_| "Корень репозитория недоступен".into())
}

fn untracked_lines(repo: &Path, path: &str) -> Option<LineCounts> {
    let relative = Path::new(path);
    if super::is_sensitive_path(relative) {
        return None;
    }
    let file = repo.join(relative);
    if !file.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let file = file.canonicalize().ok()?;
    if !file.starts_with(repo) {
        return None;
    }
    let bytes = super::fs::File::open(file).ok()?;
    let mut text = String::new();
    use std::io::Read;
    bytes
        .take(super::MAX_TEXT_PREVIEW + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > super::MAX_TEXT_PREVIEW || text.contains('\0') {
        return None;
    }
    Some(LineCounts {
        added: text.lines().count() as u64,
        removed: 0,
    })
}

fn available_branches(root: &Path, current: Option<&str>) -> Result<Vec<Branch>, String> {
    let raw = git(
        root,
        &[
            "for-each-ref",
            "--sort=refname",
            "--count=250",
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    Ok(String::from_utf8_lossy(&raw)
        .lines()
        .filter(|reference| Some(*reference) != current && !reference.ends_with("/HEAD"))
        .map(|id| Branch {
            id: id.into(),
            label: id
                .trim_start_matches("refs/heads/")
                .trim_start_matches("refs/remotes/")
                .into(),
        })
        .collect())
}

fn overview(root: &Path, preferred_base: Option<&str>) -> Result<RepositoryOverview, String> {
    let status = git_status(root);
    let mut result = RepositoryOverview {
        branch: status.branch.clone(),
        repository: status.repository,
        message: status.message.map(str::to_string),
        ..Default::default()
    };
    if !result.repository || result.message.is_some() {
        return Ok(result);
    }
    let repo = repository_root(root)?;
    result.worktree = git_text(
        root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ],
    )
    .and_then(|paths| {
        paths
            .split_once('\n')
            .map(|(local, common)| local.trim_end() != common)
    })
    .unwrap_or(false);
    let current = git_text(root, &["symbolic-ref", "-q", "HEAD"]);
    let upstream = git_text(root, &["rev-parse", "--symbolic-full-name", "@{upstream}"]);
    result.branches = available_branches(root, current.as_deref())?;
    let base = preferred_base
        .or(upstream.as_deref())
        .and_then(|id| result.branches.iter().find(|branch| branch.id == id))
        .or_else(|| {
            result.branches.iter().find(|branch| {
                matches!(
                    branch.label.as_str(),
                    "main" | "master" | "origin/main" | "origin/master"
                )
            })
        });
    result.head = git_text(root, &["rev-parse", "--verify", "HEAD"]);
    let has_head = result.head.is_some();
    let mut work_args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--raw",
        "--numstat",
        "-z",
    ];
    work_args.push(if has_head { "HEAD" } else { "--cached" });
    work_args.extend(["--", "."]);
    result.working = parse_numstat(&git(root, &work_args)?);
    include_working_files(&mut result.working, &repo, &status, true);
    result.all = result.working.clone();
    if !has_head {
        return Ok(result);
    }
    let mut range = "HEAD".to_string();
    if let Some(base) = base {
        result.base = Some(base.id.clone());
        if let Some(common) =
            git_text(root, &["merge-base", &base.id, "HEAD"]).filter(|value| valid_commit(value))
        {
            result.committed = parse_numstat(&git(
                root,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--raw",
                    "--numstat",
                    "-z",
                    &common,
                    "HEAD",
                    "--",
                    ".",
                ],
            )?);
            result.all = parse_numstat(&git(
                root,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--raw",
                    "--numstat",
                    "-z",
                    &common,
                    "--",
                    ".",
                ],
            )?);
            include_working_files(&mut result.all, &repo, &status, false);
            range = format!("{}..HEAD", base.id);
            result.comparison = Some(common);
            let counts = git_text(
                root,
                &[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{}...HEAD", base.id),
                ],
            );
            if let Some((behind, ahead)) = counts.as_deref().and_then(|line| line.split_once('\t'))
            {
                result.behind = behind.parse().ok();
                result.ahead = ahead.parse().ok();
            }
        } else {
            result.message = Some("У веток нет общего предка".into());
        }
    }
    let limit = format!("--max-count={}", MAX_COMMITS + 1);
    result.commits = parse_commits(&git(
        root,
        &[
            "log",
            "-z",
            &limit,
            "--format=%H%x00%h%x00%ct%x00%s",
            &range,
        ],
    )?);
    result.commits_truncated = result.commits.len() > MAX_COMMITS;
    result.commits.truncate(MAX_COMMITS);
    Ok(result)
}

fn include_working_files(
    list: &mut ChangeList,
    repo: &Path,
    status: &super::GitStatus,
    include_all: bool,
) {
    let mut changes: std::collections::BTreeMap<_, _> = status
        .changes
        .iter()
        .map(|change| (change.path.as_str(), change))
        .collect();
    let version = |change: &super::GitChange| {
        let file = repo.join(&change.path).symlink_metadata().ok();
        let modified = file.as_ref().and_then(|file| file.modified().ok());
        format!(
            "{}:{modified:?}:{:?}",
            change.index,
            file.map(|file| file.len())
        )
    };
    for file in &mut list.files {
        if let Some(change) = changes.remove(file.path.as_str()) {
            file.status = change.status.clone();
            file.version = Some(version(change));
        }
    }
    if !list.truncated {
        for (path, change) in changes {
            if !include_all && change.status != "?" {
                continue;
            }
            list.add(ChangedFile {
                path: path.into(),
                status: change.status.clone(),
                lines: (change.status == "?")
                    .then(|| untracked_lines(repo, path))
                    .flatten(),
                version: Some(version(change)),
            });
        }
    }
    list.truncated |= status.truncated;
}

fn add_worktree(repo: &Path, target: &Path, branch: &str, base: Option<&str>) -> Result<(), String> {
    let base = match base.map(str::trim).filter(|base| !base.is_empty()) {
        Some(base) => {
            if base.len() > 300 || base.chars().any(char::is_control) {
                return Err("Недопустимая базовая ветка".into());
            }
            git_text(repo, &["rev-parse", "--verify", &format!("{base}^{{commit}}")])
                .filter(|value| valid_commit(value))
                .ok_or_else(|| format!("Базовая ветка «{base}» не найдена"))?
        }
        None => "HEAD".into(),
    };
    let target = target
        .to_str()
        .ok_or("Путь рабочего дерева должен быть в UTF-8")?;
    git(
        repo,
        &[
            "-c",
            "core.hooksPath=",
            "worktree",
            "add",
            "-b",
            branch,
            target,
            &base,
        ],
    )
    .map(|_| ())
    .map_err(|error| format!("Не удалось создать рабочее дерево: {error}"))
}

#[tauri::command]
pub async fn workspace_validate_branch_prefix(prefix: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        worktree_branch(&std::env::temp_dir(), &prefix, "chat-123").map(|_| ())
    })
    .await
    .map_err(|_| "Не удалось проверить префикс ветки".to_owned())?
}

fn worktree_branch(dir: &Path, prefix: &str, label: &str) -> Result<String, String> {
    let branch = format!("{prefix}{label}");
    if branch.starts_with('-') || branch.contains('\0') {
        return Err("Недопустимый префикс для имени ветки Git".into());
    }
    run_command(
        "git",
        dir,
        &["check-ref-format", &format!("refs/heads/{branch}")],
    )
    .map_err(|error| match error {
        super::CommandError::Missing => "Git не найден",
        super::CommandError::Failed => "Недопустимый префикс для имени ветки Git",
        _ => "Не удалось проверить имя ветки Git",
    })?;
    Ok(branch)
}

#[tauri::command]
pub async fn workspace_create_worktree(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    branch_prefix: Option<String>,
    base: Option<String>,
) -> Result<mecode_core::Room, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        create_worktree_chat(
            &hub,
            &room_id,
            branch_prefix.as_deref().unwrap_or("mecode/"),
            base.as_deref(),
        )
    })
    .await
    .map_err(|_| "Не удалось создать рабочее дерево".to_string())?
}

fn create_worktree_chat(
    hub: &Hub,
    room_id: &str,
    prefix: &str,
    base: Option<&str>,
) -> Result<mecode_core::Room, String> {
    let source = room_workspace(hub, room_id)?;
    let repo = repository_root(&source)?;
    let room_path = hub
        .room_storage_path(room_id)
        .map_err(|error| error.to_string())?;
    let storage = room_path
        .parent()
        .and_then(Path::parent)
        .ok_or("Хранилище недоступно")?
        .join("worktrees");
    std::fs::create_dir_all(&storage).map_err(|error| error.to_string())?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?;
    let label = format!("{}-{:x}", room_id, time.as_nanos());
    let target = std::path::absolute(storage.join(&label)).map_err(|error| error.to_string())?;
    let branch = worktree_branch(&repo, prefix, &label)?;
    if git_text(&repo, &["rev-parse", "--verify", "HEAD"]).is_none() {
        return Err("Для отдельной ветки нужен хотя бы один коммит в репозитории".into());
    }
    add_worktree(&repo, &target, &branch, base)?;
    let nested = target.join(
        source
            .strip_prefix(&repo)
            .map_err(|_| "Рабочая папка вне репозитория")?,
    );
    let workspace = if nested.is_dir() {
        nested
    } else {
        target.clone()
    };
    hub.create_workspace_fork(room_id, workspace)
        .map_err(|error| {
            format!(
                "Рабочее дерево создано в {}. Не удалось открыть чат: {error}",
                target.display()
            )
        })
}

#[tauri::command]
pub async fn workspace_git_overview(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    base: Option<String>,
) -> Result<RepositoryOverview, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        overview(&room_workspace(&hub, &room_id)?, base.as_deref())
    })
    .await
    .map_err(|_| "Не удалось получить сведения Git".to_string())?
}

#[tauri::command]
pub async fn workspace_git_commit(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    revision: String,
) -> Result<ChangeList, String> {
    if !valid_commit(&revision) {
        return Err("Некорректный идентификатор коммита".into());
    }
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        git(
            &root,
            &[
                "show",
                "--format=",
                "--first-parent",
                "--diff-merges=first-parent",
                "--no-ext-diff",
                "--no-textconv",
                "--raw",
                "--numstat",
                "-z",
                &revision,
                "--",
                ".",
            ],
        )
        .map(|bytes| parse_numstat(&bytes))
    })
    .await
    .map_err(|_| "Не удалось прочитать коммит".to_string())?
}

/// Проверяет имя ветки Git: без ведущего «-», NUL и по правилам `check-ref-format`.
fn valid_branch_name(root: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 200 || name.starts_with('-') || name.contains(' ') {
        return Err("Недопустимое имя ветки".into());
    }
    run_command("git", root, &["check-ref-format", &format!("refs/heads/{name}")])
        .map(|_| ())
        .map_err(|_| "Недопустимое имя ветки".to_string())
}

fn switch_branch(root: &Path, name: &str, create: bool) -> Result<String, String> {
    let name = name.trim();
    valid_branch_name(root, name)?;
    let status = git_status(root);
    if !status.repository || status.message.is_some() {
        return Err(status
            .message
            .unwrap_or("Рабочая папка не является репозиторием Git")
            .into());
    }
    let args: Vec<&str> = if create { vec!["switch", "-c", name] } else { vec!["switch", name] };
    git(root, &args).map_err(|_| {
        if create {
            "Не удалось создать ветку: возможно, такая уже есть".to_string()
        } else {
            "Не удалось переключиться: сохраните или закоммитьте изменения, мешающие переходу".to_string()
        }
    })?;
    Ok(git_text(root, &["branch", "--show-current"]).unwrap_or_else(|| name.to_string()))
}

#[tauri::command]
pub async fn workspace_git_switch(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    branch: String,
    create: bool,
) -> Result<String, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        switch_branch(&root, &branch, create)
    })
    .await
    .map_err(|_| "Не удалось сменить ветку".to_string())?
}

const MAX_COMMIT_MESSAGE: usize = 4000;

/// Индексирует все изменения рабочей папки и создаёт коммит. Хуки Git не отключаются.
/// Файлы, похожие на секреты, не попадают в коммит автоматически.
fn create_commit(root: &Path, message: &str, paths: &[String]) -> Result<String, String> {
    let message = message.trim();
    if message.is_empty() {
        return Err("Введите сообщение коммита".into());
    }
    if message.chars().count() > MAX_COMMIT_MESSAGE {
        return Err("Сообщение коммита слишком длинное".into());
    }
    let status = git_status(root);
    if !status.repository || status.message.is_some() {
        return Err(status
            .message
            .unwrap_or("Рабочая папка не является репозиторием Git")
            .into());
    }
    if status.changes.is_empty() {
        return Err("Нет изменений для коммита".into());
    }
    if status.truncated {
        return Err("Слишком много изменений, закоммитьте их вручную".into());
    }
    let selected: Vec<&GitChange> = if paths.is_empty() {
        status.changes.iter().collect()
    } else {
        let mut chosen = Vec::new();
        for path in paths {
            let change = status
                .changes
                .iter()
                .find(|change| &change.path == path)
                .ok_or("Выбранный файл больше не изменён, обновите список")?;
            chosen.push(change);
        }
        chosen
    };
    if let Some(change) = selected
        .iter()
        .find(|change| super::is_sensitive_path(Path::new(&change.path)))
    {
        return Err(format!(
            "Файл {} похож на секрет, закоммитьте его вручную при необходимости",
            change.path
        ));
    }
    let mut add = vec!["add", "-A", "--"];
    let mut commit = vec!["commit", "-m", message];
    if paths.is_empty() {
        add.push(".");
    } else {
        commit.push("--");
        for change in &selected {
            add.push(&change.path);
            commit.push(&change.path);
        }
    }
    git(root, &add).map_err(|_| "Не удалось добавить файлы в индекс")?;
    git(root, &commit)
        .map_err(|_| "Git не создал коммит: проверьте user.name, user.email и хуки")?;
    git_text(root, &["rev-parse", "--short", "HEAD"]).ok_or_else(|| "Коммит создан".to_string())
}

/// Отправляет текущую ветку. Без upstream допустим только один настроенный remote.
fn push_branch(root: &Path) -> Result<String, String> {
    let status = git_status(root);
    if !status.repository || status.message.is_some() {
        return Err(status
            .message
            .unwrap_or("Рабочая папка не является репозиторием Git")
            .into());
    }
    let branch = status.branch.ok_or("Нельзя отправить отсоединённый HEAD")?;
    let has_upstream = git_text(root, &["rev-parse", "--abbrev-ref", "@{upstream}"]).is_some();
    let remotes: Vec<String> = git_text(root, &["remote"])
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    let mut args = vec!["push".to_string()];
    if !has_upstream {
        match remotes.as_slice() {
            [remote] => args.extend(["-u".into(), remote.clone(), branch.clone()]),
            [] => return Err("Не настроен удалённый репозиторий".into()),
            _ => return Err("Несколько remote: отправьте ветку вручную с -u".into()),
        }
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut full = vec!["-c", "core.fsmonitor=false"];
    full.extend(args);
    run_command_timeout("git", root, &full, std::time::Duration::from_secs(120))
        .map_err(|_| "Git не отправил ветку: проверьте доступ и вход в GitHub")?;
    Ok(branch)
}

#[tauri::command]
pub async fn workspace_git_push(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
) -> Result<String, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        push_branch(&root)
    })
    .await
    .map_err(|_| "Не удалось отправить ветку".to_string())?
}

#[tauri::command]
pub async fn workspace_git_create_commit(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    message: String,
    paths: Option<Vec<String>>,
) -> Result<String, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        create_commit(&root, &message, &paths.unwrap_or_default())
    })
    .await
    .map_err(|_| "Не удалось создать коммит".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_can_start_from_selected_base_commit() {
        let Some(executable) = super::super::locate_command("git") else {
            return;
        };
        let root = std::env::temp_dir().join(format!("mecode-wt-base-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let command = |dir: &Path, args: &[&str]| {
            let result = std::process::Command::new(&executable)
                .args(args)
                .current_dir(dir)
                .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
                .output()
                .unwrap();
            assert!(result.status.success(), "git {args:?}");
        };
        command(&root, &["init", "-b", "main"]);
        command(&root, &["config", "user.name", "Mecode test"]);
        command(&root, &["config", "user.email", "mecode@example.invalid"]);
        std::fs::write(root.join("a.txt"), "base
").unwrap();
        command(&root, &["add", "a.txt"]);
        command(&root, &["commit", "-m", "base"]);
        let base = git_text(&root, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(root.join("a.txt"), "newer
").unwrap();
        command(&root, &["add", "a.txt"]);
        command(&root, &["commit", "-m", "newer"]);

        let task = root.join("task-base");
        add_worktree(&root, &task, "task-base", Some(&base)).unwrap();
        assert_eq!(
            std::fs::read_to_string(task.join("a.txt")).unwrap().trim(),
            "base"
        );
        assert_eq!(git_text(&task, &["rev-parse", "HEAD"]).unwrap(), base);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn creates_commit_and_refuses_secrets_and_empty_changes() {
        let Some(executable) = super::super::locate_command("git") else {
            return;
        };
        let root = std::env::temp_dir().join(format!("mecode-commit-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let command = |args: &[&str]| {
            let result = std::process::Command::new(&executable)
                .args(args)
                .current_dir(&root)
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .output()
                .unwrap();
            assert!(result.status.success(), "git {args:?}");
        };
        command(&["init", "-b", "main"]);
        command(&["config", "user.name", "Mecode test"]);
        command(&["config", "user.email", "mecode@example.invalid"]);
        assert!(create_commit(&root, "x", &[]).is_err());
        std::fs::write(root.join("a.txt"), "one\n").unwrap();
        assert!(create_commit(&root, "  ", &[]).is_err());
        std::fs::write(root.join(".env"), "KEY=1\n").unwrap();
        assert!(create_commit(&root, "Секрет", &[]).unwrap_err().contains(".env"));
        std::fs::remove_file(root.join(".env")).unwrap();
        let id = create_commit(&root, "Первый коммит", &[]).unwrap();
        assert!(!id.is_empty());
        let subject = git_text(&root, &["log", "-1", "--format=%s"]).unwrap();
        assert_eq!(subject, "Первый коммит");
        assert_eq!(
            create_commit(&root, "Ещё", &[]).unwrap_err(),
            "Нет изменений для коммита"
        );
        std::fs::write(root.join("b.txt"), "b
").unwrap();
        std::fs::write(root.join("c.txt"), "c
").unwrap();
        assert!(create_commit(&root, "Нет", &["zzz.txt".into()]).is_err());
        create_commit(&root, "Только b", &["b.txt".into()]).unwrap();
        assert_eq!(
            git_text(&root, &["show", "--name-only", "--format=", "HEAD"]).unwrap(),
            "b.txt"
        );
        assert_eq!(git_status(&root).changes.len(), 1);
        assert!(push_branch(&root).is_err());
        assert_eq!(switch_branch(&root, "feat/x", true).unwrap(), "feat/x");
        assert!(switch_branch(&root, "feat/x", true).is_err());
        assert!(switch_branch(&root, "-bad", true).is_err());
        assert!(switch_branch(&root, "a..b", true).is_err());
        assert!(switch_branch(&root, "нет-такой", false).is_err());
        assert_eq!(switch_branch(&root, "main", false).unwrap(), "main");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn two_worktrees_from_one_base_commit_independently() {
        let Some(executable) = super::super::locate_command("git") else {
            return;
        };
        let root = std::env::temp_dir().join(format!("mecode-wt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let command = |dir: &Path, args: &[&str]| {
            let result = std::process::Command::new(&executable)
                .args(args)
                .current_dir(dir)
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .output()
                .unwrap();
            assert!(result.status.success(), "git {args:?}");
        };
        command(&root, &["init", "-b", "main"]);
        command(&root, &["config", "user.name", "Mecode test"]);
        command(&root, &["config", "user.email", "mecode@example.invalid"]);
        std::fs::write(root.join("a.txt"), "base\n").unwrap();
        command(&root, &["add", "a.txt"]);
        command(&root, &["commit", "-m", "base"]);
        let base = git_text(&root, &["rev-parse", "HEAD"]).unwrap();

        // Две задачи от одной базы в отдельных рабочих деревьях.
        let task_a = root.join("task-a");
        let task_b = root.join("task-b");
        add_worktree(&root, &task_a, "task-a", None).unwrap();
        add_worktree(&root, &task_b, "task-b", None).unwrap();
        std::fs::write(task_a.join("a.txt"), "A\n").unwrap();
        std::fs::write(task_a.join("b.txt"), "B\n").unwrap();
        std::fs::write(task_b.join("a.txt"), "B-task\n").unwrap();

        // В задаче A коммитим только выбранный файл, b.txt остаётся в работе.
        let first = create_commit(&task_a, "A: только a.txt", &["a.txt".into()]).unwrap();
        assert!(!first.is_empty());
        assert_eq!(git_text(&task_a, &["log", "-1", "--format=%s"]).unwrap(), "A: только a.txt");
        assert_eq!(git_text(&task_a, &["show", "--name-only", "--format=", "HEAD"]).unwrap(), "a.txt");
        assert!(git_status(&task_a).changes.iter().any(|change| change.path == "b.txt"));

        // Основной checkout и второе дерево не тронуты.
        assert_eq!(git_text(&root, &["rev-parse", "HEAD"]).unwrap(), base);
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "base\n");
        assert_eq!(git_text(&task_b, &["rev-parse", "HEAD"]).unwrap(), base);
        assert_eq!(std::fs::read_to_string(task_b.join("a.txt")).unwrap(), "B-task\n");

        // Вторая задача коммитится своим чередом и не связана с первой.
        let second = create_commit(&task_b, "B: a.txt", &["a.txt".into()]).unwrap();
        assert_ne!(first, second);
        assert_eq!(git_text(&root, &["rev-parse", "HEAD"]).unwrap(), base);
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "base\n");

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn overview_separates_commits_from_working_changes_and_opens_patches() {
        let Some(executable) = super::super::locate_command("git") else {
            return;
        };
        let root = std::env::temp_dir().join(format!("mecode-git-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let command = |args: &[&str]| {
            let result = std::process::Command::new(&executable)
                .args(args)
                .current_dir(&root)
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        command(&["init", "-b", "main"]);
        command(&["config", "user.name", "Mecode test"]);
        command(&["config", "user.email", "mecode@example.invalid"]);
        let path = "file with spaces.txt";
        std::fs::write(root.join(path), "base\n").unwrap();
        command(&["add", "--", path]);
        command(&["commit", "-m", "Base"]);
        command(&["checkout", "-b", "feature"]);
        std::fs::write(root.join(path), "base\ncommitted\n").unwrap();
        command(&["commit", "-am", "Feature subject"]);
        std::fs::write(root.join(path), "base\ncommitted\nworking\n").unwrap();
        std::fs::write(root.join("new.txt"), "one\ntwo\n").unwrap();

        let data = overview(&root, None).unwrap();
        assert_eq!(data.base.as_deref(), Some("refs/heads/main"));
        assert_eq!(data.ahead, Some(1));
        assert_eq!(data.behind, Some(0));
        assert_eq!(data.commits.len(), 1);
        assert_eq!(data.commits[0].subject, "Feature subject");
        assert_eq!(data.committed.files[0].path, path);
        assert_eq!(data.committed.lines.added, 1);
        assert_eq!(data.working.count, 2);
        assert_eq!(data.working.lines.added, 3);
        assert_eq!(data.all.count, 2);
        assert_eq!(data.all.lines.added, 4);
        assert_eq!(data.committed.files[0].status, "M");
        let canonical = root.canonicalize().unwrap();
        let patch = super::super::git_diff(
            &canonical,
            Path::new(path),
            data.comparison.as_deref().map(|id| (id, false)),
            false,
        )
        .unwrap();
        assert!(patch.staged.unwrap().contains("+committed"));
        let patch = super::super::git_diff(
            &canonical,
            Path::new(path),
            Some((&data.commits[0].id, true)),
            false,
        )
        .unwrap();
        assert!(patch.staged.unwrap().contains("+committed"));
        let patch = super::super::git_diff(
            &canonical,
            Path::new(path),
            data.comparison.as_deref().map(|id| (id, false)),
            true,
        )
        .unwrap();
        assert!(patch.staged.unwrap().contains("+working"));
        let patch = super::super::git_diff(&canonical, Path::new("new.txt"), None, false).unwrap();
        assert!(patch.untracked);
        assert_eq!(
            patch.unstaged.as_deref(),
            Some("@@ -0,0 +1,2 @@\n+one\n+two\n")
        );
        let worktree = root.join("worktree checkout");
        add_worktree(&root, &worktree, "mecode/test", None).unwrap();
        assert!(overview(&worktree, None).unwrap().worktree);
        let data_dir = root.join("app-data");
        let hub = Hub::new(mecode_core::Config::default(), &data_dir).unwrap();
        let parent = hub.create_room("Source", root.to_str().unwrap()).unwrap();
        assert!(create_worktree_chat(&hub, &parent.id, "../bad/", None).is_err());
        for prefix in ["topic/", "", "fix-"] {
            let child = create_worktree_chat(&hub, &parent.id, prefix, None).unwrap();
            assert_eq!(child.parent_id.as_deref(), Some(parent.id.as_str()));
            let branch = git_text(&child.workspace, &["branch", "--show-current"]).unwrap();
            assert!(branch.starts_with(&format!("{prefix}{}-", parent.id)));
            assert_eq!(
                git_text(&child.workspace, &["rev-parse", "HEAD"]),
                data.head
            );
            assert!(!child.workspace.join("new.txt").exists());
            assert_eq!(
                git_text(&root, &["branch", "--show-current"]).as_deref(),
                Some("feature")
            );
        }
        assert_eq!(
            std::fs::read_to_string(worktree.join(path))
                .unwrap()
                .replace("\r\n", "\n"),
            "base\ncommitted\n"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
