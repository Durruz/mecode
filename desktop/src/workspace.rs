use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use mecode_core::Hub;
use serde::{Deserialize, Serialize};
use tauri::State;

mod repository;
pub(crate) mod patch;
use patch::Patch;
mod launcher;
mod storage;
pub use launcher::*;
pub use repository::*;
pub use storage::*;

const MAX_FILES: usize = 500;
const MAX_GIT_CHANGES: usize = 500;
const MAX_GIT_PATCH: usize = 64 * 1024;
const MAX_TEXT_PREVIEW: u64 = 256 * 1024;
const MAX_COMMAND_OUTPUT: u64 = 8 * 1024 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Serialize)]
pub struct ProjectFolder {
    name: String,
    workspace: String,
    room_ids: Vec<String>,
}

#[tauri::command]
pub fn workspace_projects(hub: State<'_, Arc<Hub>>) -> Vec<ProjectFolder> {
    let mut projects = BTreeMap::new();
    for view in hub.list_rooms() {
        let room = view.room;
        let workspace = room.workspace.to_string_lossy().into_owned();
        let name = room.workspace.file_name().map_or_else(
            || workspace.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let project = projects
            .entry(room.workspace)
            .or_insert_with(|| ProjectFolder {
                name,
                workspace,
                room_ids: Vec::new(),
            });
        project.room_ids.push(room.id);
    }
    projects.into_values().collect()
}

fn room_workspace(hub: &Hub, room_id: &str) -> Result<PathBuf, String> {
    let workspace = hub
        .room(room_id)
        .map_err(|error| error.to_string())?
        .room
        .workspace;
    let root = workspace
        .canonicalize()
        .map_err(|error| format!("Не удалось открыть рабочую папку: {error}"))?;
    if !root.is_dir() {
        return Err("Рабочая папка недоступна".into());
    }
    Ok(root)
}

fn workspace_directory(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("Укажите относительный путь внутри рабочей папки".into());
    }
    let resolved = root
        .join(relative)
        .canonicalize()
        .map_err(|error| format!("Не удалось открыть папку: {error}"))?;
    if !resolved.starts_with(root) || !resolved.is_dir() {
        return Err("Папка недоступна внутри рабочей папки".into());
    }
    Ok(resolved)
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum EntryKind {
    Directory,
    File,
    Link,
}

#[derive(Serialize)]
pub struct FileEntry {
    name: String,
    path: String,
    kind: EntryKind,
    size: Option<u64>,
}

#[derive(Serialize)]
pub struct DirectoryListing {
    directory: String,
    entries: Vec<FileEntry>,
    truncated: bool,
}

fn display_relative(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn list_directory(root: &Path, relative: &Path) -> Result<DirectoryListing, String> {
    let directory = workspace_directory(root, relative)?;
    let directory_entries =
        fs::read_dir(&directory).map_err(|error| format!("Не удалось прочитать папку: {error}"))?;
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in directory_entries {
        let Ok(entry) = entry else { continue };
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let kind = if metadata.file_type().is_symlink() {
            EntryKind::Link
        } else if metadata.is_dir() {
            EntryKind::Directory
        } else if metadata.is_file() {
            EntryKind::File
        } else {
            continue;
        };
        if entries.len() == MAX_FILES {
            truncated = true;
            break;
        }
        let name = entry.file_name();
        entries.push(FileEntry {
            path: display_relative(&relative.join(&name)),
            name: name.to_string_lossy().into_owned(),
            size: matches!(kind, EntryKind::File).then_some(metadata.len()),
            kind,
        });
    }
    entries.sort_by_cached_key(|entry| {
        (
            !matches!(entry.kind, EntryKind::Directory),
            entry.name.to_lowercase(),
        )
    });
    Ok(DirectoryListing {
        directory: display_relative(relative),
        entries,
        truncated,
    })
}

#[tauri::command]
pub async fn workspace_list(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    directory: Option<String>,
) -> Result<DirectoryListing, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        list_directory(&root, Path::new(directory.as_deref().unwrap_or("")))
    })
    .await
    .map_err(|_| "Не удалось загрузить список файлов".to_string())?
}

#[derive(Serialize)]
pub struct TextPreview {
    path: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    diff: Option<String>,
}

pub(super) fn is_sensitive_path(path: &Path) -> bool {
    path.components().any(|component| {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        matches!(
            name.as_str(),
            ".git"
                | ".ssh"
                | ".aws"
                | ".gnupg"
                | ".kube"
                | ".npmrc"
                | ".netrc"
                | ".pypirc"
                | "id_rsa"
                | "id_ed25519"
                | "passwd"
                | "shadow"
        ) || name.starts_with(".env")
            || ["secret", "credential", "password", "token"]
                .iter()
                .any(|part| {
                    name.split(|character: char| !character.is_ascii_alphanumeric())
                        .any(|word| word == *part || word.strip_suffix('s') == Some(*part))
                })
    })
}

fn is_supported_text(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let filename = path
        .file_name()
        .and_then(|filename| filename.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "txt"
            | "md"
            | "rst"
            | "adoc"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "less"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "mjs"
            | "cjs"
            | "vue"
            | "svelte"
            | "rs"
            | "py"
            | "rb"
            | "go"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "hpp"
            | "cs"
            | "java"
            | "kt"
            | "swift"
            | "php"
            | "lua"
            | "zig"
            | "sql"
            | "json"
            | "jsonc"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "ini"
            | "sh"
            | "bash"
            | "zsh"
            | "ps1"
            | "bat"
            | "cmd"
            | "csv"
            | "tsv"
            | "markdown"
            | "jsonl"
            | "log"
            | "cfg"
            | "conf"
            | "diff"
            | "patch"
    ) || matches!(
        filename.as_str(),
        "readme"
            | "license"
            | "copying"
            | "makefile"
            | "dockerfile"
            | ".gitignore"
            | ".gitattributes"
            | ".editorconfig"
            | "cargo.lock"
            | "yarn.lock"
    )
}

pub(super) fn looks_sensitive(text: &str) -> bool {
    const TOKEN_PREFIXES: &[&str] = &[
        "sk-",
        "sk_",
        "github_pat_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "xoxb-",
        "xoxp-",
        "AIza",
        "AKIA",
        "ASIA",
        "Bearer ",
        "eyJ",
    ];
    for line in text.lines() {
        if line.contains("PRIVATE KEY-----")
            || TOKEN_PREFIXES.iter().any(|prefix| {
                line.match_indices(prefix).any(|(start, _)| {
                    line[start + prefix.len()..]
                        .bytes()
                        .take_while(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
                        })
                        .take(14)
                        .count()
                        == 14
                })
            })
        {
            return true;
        }
        for (separator, _) in line.match_indices(['=', ':']) {
            let before = line[..separator]
                .trim_end()
                .trim_end_matches(['"', '\'', '\x60']);
            let key = before
                .rsplit(|character: char| {
                    !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
                })
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .replace(['_', '-'], "");
            let labeled = [
                "password",
                "passwd",
                "apikey",
                "accesskey",
                "secretkey",
                "secret",
                "accesstoken",
                "authtoken",
                "refreshtoken",
                "bearertoken",
                "clientsecret",
                "privatekey",
            ]
            .iter()
            .any(|name| key.ends_with(name))
                || key.ends_with("token");
            if !labeled {
                continue;
            }
            let value = line[separator + 1..]
                .trim()
                .trim_end_matches([',', ';', '}'])
                .trim();
            if !matches!(
                value,
                "" | "\"\"" | "''" | "null" | "None" | "string" | "String" | "str"
            ) && ![
                concat!("$", "{"),
                "std::env::",
                "process.env.",
                "os.environ",
                "getenv(",
            ]
            .iter()
            .any(|placeholder| {
                value
                    .trim_start_matches(['"', '\'', '\x60'])
                    .starts_with(placeholder)
            }) {
                return true;
            }
        }
    }
    false
}

fn read_text_preview(root: &Path, relative: &Path) -> Result<TextPreview, String> {
    let Some(filename) = relative.file_name() else {
        return Err("Выберите файл внутри рабочей папки".into());
    };
    let parent = relative.parent().unwrap_or_else(|| Path::new(""));
    let directory = workspace_directory(root, parent)?;
    let resolved = directory
        .join(filename)
        .canonicalize()
        .map_err(|error| format!("Не удалось открыть файл: {error}"))?;
    let resolved_relative = resolved
        .strip_prefix(root)
        .map_err(|_| "Файл должен находиться внутри рабочей папки".to_string())?;
    if !resolved.is_file() {
        return Err("Выбранный путь не является обычным файлом".into());
    }
    if is_sensitive_path(relative) || is_sensitive_path(resolved_relative) {
        return Err("Предпросмотр скрыт: файл может содержать пароли или ключи".into());
    }
    if !is_supported_text(relative) || !is_supported_text(resolved_relative) {
        return Err("Предпросмотр доступен для текстовых файлов и исходного кода".into());
    }
    let file =
        fs::File::open(resolved).map_err(|error| format!("Не удалось прочитать файл: {error}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_TEXT_PREVIEW + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Не удалось прочитать файл: {error}"))?;
    if bytes.len() as u64 > MAX_TEXT_PREVIEW {
        return Err("Размер файла превышает 256 КиБ".into());
    }
    let utf8 = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let text = std::str::from_utf8(utf8)
        .map_err(|_| "Предпросмотр доступен для текста в UTF-8".to_string())?;
    if text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\r' | '\n' | '\t'))
    {
        return Err("Двоичные файлы нельзя просматривать как текст".into());
    }
    if looks_sensitive(text) {
        return Err("Предпросмотр скрыт: в файле обнаружены признаки пароля или ключа".into());
    }
    Ok(TextPreview {
        path: display_relative(relative),
        text: text.to_owned(),
        diff: None,
    })
}

fn save_editor_text(root: &Path, relative: &Path, expected: &str, text: &str) -> Result<(), String> {
    static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITER.lock().map_err(|_| "Редактор временно недоступен")?;
    if relative.components().any(|c| !matches!(c, Component::Normal(_)))
        || relative.to_string_lossy().contains(':')
        || relative.components().any(|part| part.as_os_str().eq_ignore_ascii_case(".git")) {
        return Err("Недопустимый путь файла".into());
    }
    let path = root.join(relative);
    if path.canonicalize().map_err(|e| e.to_string())? != path
        || fs::symlink_metadata(&path).map_err(|e| e.to_string())?.permissions().readonly() {
        return Err("Файл доступен только для чтения или является ссылкой".into());
    }
    let original = read_text_preview(root, relative)?;
    if original.text != expected {
        return Err("Файл изменился на диске. Сравните версии перед сохранением.".into());
    }
    if text.len() as u64 > MAX_TEXT_PREVIEW || looks_sensitive(text)
        || text.chars().any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')) {
        return Err("Проверьте размер файла, управляющие символы и наличие секретов.".into());
    }
    let old = fs::read(&path).map_err(|e| e.to_string())?;
    let bom = old.starts_with(&[0xef, 0xbb, 0xbf]);
    if old.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&old) != expected.as_bytes() {
        return Err("Файл изменился на диске. Сохранение отменено.".into());
    }
    let mut bytes = if bom { vec![0xef, 0xbb, 0xbf] } else { Vec::new() };
    bytes.extend_from_slice(text.as_bytes());
    if bytes.len() as u64 > MAX_TEXT_PREVIEW { return Err("Лимит файла — 256 КиБ".into()); }
    crate::configs::write_atomic(&path, &bytes).map_err(|_| "Не удалось записать файл".to_string())
}

#[tauri::command]
pub async fn workspace_save_text(
    window: tauri::WebviewWindow,
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: String,
    expected: String,
    text: String,
) -> Result<(), String> {
    if window.label() != "main" { return Err("Только для главного окна".into()); }
    let root = room_workspace(&hub, &room_id)?;
    tauri::async_runtime::spawn_blocking(move || save_editor_text(&root, Path::new(&path), &expected, &text))
        .await.map_err(|_| "Не удалось сохранить файл".to_string())?
}

#[tauri::command]
pub async fn workspace_read_text(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: String,
    compare: Option<String>,
) -> Result<TextPreview, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        let mut preview = read_text_preview(&root, Path::new(&path))?;
        preview.diff = compare.map(|edited| crate::code_preview::editor_diff(&preview.text, &edited));
        Ok(preview)
    })
    .await
    .map_err(|_| "Не удалось загрузить предпросмотр".to_string())?
}

#[derive(Debug)]
enum CommandError {
    Missing,
    Timeout,
    OutputLimit,
    Failed,
}

fn locate_command(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    #[cfg(windows)]
    let binary = format!("{binary}.exe");
    std::env::split_paths(&path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&binary))
        .find(|candidate| crate::setup::executable(candidate))
}

fn run_command(binary: &str, root: &Path, args: &[&str]) -> Result<Vec<u8>, CommandError> {
    run_command_timeout(binary, root, args, COMMAND_TIMEOUT)
}

fn run_command_timeout(
    binary: &str,
    root: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<Vec<u8>, CommandError> {
    let executable = locate_command(binary).ok_or(CommandError::Missing)?;
    let mut command = Command::new(executable);
    command
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GH_REPO");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => CommandError::Missing,
        _ => CommandError::Failed,
    })?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(CommandError::Failed);
    };
    let reader = thread::spawn(move || {
        let mut buffer = Vec::new();
        stdout
            .take(MAX_COMMAND_OUTPUT + 1)
            .read_to_end(&mut buffer)
            .map(|_| buffer)
    });
    let start = Instant::now();
    while start.elapsed() < timeout {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                // A descendant can inherit the pipe. Give the reader the same deadline.
                while !reader.is_finished() && start.elapsed() < timeout {
                    thread::sleep(Duration::from_millis(20));
                }
                if !reader.is_finished() {
                    return Err(CommandError::Timeout);
                }
                let buffer = reader
                    .join()
                    .map_err(|_| CommandError::Failed)?
                    .map_err(|_| CommandError::Failed)?;
                return if buffer.len() as u64 > MAX_COMMAND_OUTPUT {
                    Err(CommandError::OutputLimit)
                } else {
                    Ok(buffer)
                };
            }
            Ok(Some(_)) if reader.is_finished() => {
                if let Ok(Ok(buffer)) = reader.join() {
                    if buffer.len() as u64 > MAX_COMMAND_OUTPUT {
                        return Err(CommandError::OutputLimit);
                    }
                }
                return Err(CommandError::Failed);
            }
            Ok(Some(_)) => return Err(CommandError::Failed),
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CommandError::Failed);
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(CommandError::Timeout)
}

#[derive(Serialize)]
pub struct GitChange {
    path: String,
    status: String,
    #[serde(skip_serializing)]
    index: String,
}

#[derive(Default, Serialize)]
pub struct GitStatus {
    available: bool,
    repository: bool,
    branch: Option<String>,
    ahead: Option<u32>,
    behind: Option<u32>,
    changes: Vec<GitChange>,
    truncated: bool,
    message: Option<&'static str>,
}

impl GitStatus {
    pub(crate) fn review_paths(&self) -> impl Iterator<Item = (&str, &str)> {
        self.changes.iter().filter(|_| self.repository)
            .map(|c| (c.path.as_str(), c.status.as_str()))
    }

    pub(crate) fn branch_name(&self) -> Option<&str> {
        self.branch.as_deref()
    }
}

fn parse_git_status(raw: &[u8]) -> GitStatus {
    let mut result = GitStatus {
        available: true,
        repository: true,
        ..Default::default()
    };
    let mut records = raw.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        let record = String::from_utf8_lossy(record);
        if let Some(branch) = record.strip_prefix("# branch.head ") {
            result.branch = (branch != "(detached)").then(|| branch.to_owned());
        } else if let Some(counts) = record.strip_prefix("# branch.ab ") {
            if let Some((ahead, behind)) = counts.split_once(' ') {
                result.ahead = ahead.strip_prefix('+').and_then(|count| count.parse().ok());
                result.behind = behind
                    .strip_prefix('-')
                    .and_then(|count| count.parse().ok());
            }
        } else {
            let fields = match record.as_bytes().first() {
                Some(b'1') => 9,
                Some(b'2') => {
                    // Rename records are followed by the old path as a separate NUL field.
                    records.next();
                    10
                }
                Some(b'u') => 11,
                Some(b'?') | Some(b'!') => 2,
                _ => continue,
            };
            let parts: Vec<&str> = record.splitn(fields, ' ').collect();
            if parts.len() != fields {
                continue;
            }
            if result.changes.len() == MAX_GIT_CHANGES {
                result.truncated = true;
                break;
            }
            let status = if fields == 2 { parts[0] } else { parts[1] };
            result.changes.push(GitChange {
                path: parts[fields - 1].to_owned(),
                status: status.to_owned(),
                index: parts[..fields - 1].join(" "),
            });
        }
    }
    result
}

pub(crate) fn git_status(root: &Path) -> GitStatus {
    let repository = run_command("git", root, &["rev-parse", "--is-inside-work-tree"]);
    match repository {
        Err(CommandError::Missing) => {
            return GitStatus {
                message: Some("Git не установлен"),
                ..Default::default()
            }
        }
        Err(CommandError::Timeout) => {
            return GitStatus {
                available: true,
                message: Some("Git не ответил вовремя"),
                ..Default::default()
            }
        }
        Ok(raw) if String::from_utf8_lossy(&raw).trim() == "true" => {}
        _ => {
            return GitStatus {
                available: true,
                message: Some("В рабочей папке не найден доступный Git-репозиторий"),
                ..Default::default()
            }
        }
    }

    match run_command(
        "git",
        root,
        &[
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v2",
            "--untracked-files=all",
            "--branch",
            "-z",
            "--",
            ".",
        ],
    ) {
        Ok(raw) => parse_git_status(&raw),
        Err(error) => {
            let message = match error {
                CommandError::Timeout => "Git не ответил вовремя",
                CommandError::OutputLimit => "Слишком много данных в выводе Git",
                _ => "Не удалось получить статус Git",
            };
            GitStatus {
                available: true,
                repository: true,
                message: Some(message),
                ..Default::default()
            }
        }
    }
}

#[tauri::command]
pub async fn workspace_git_status(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
) -> Result<GitStatus, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        room_workspace(&hub, &room_id).map(|root| git_status(&root))
    })
    .await
    .map_err(|_| "Не удалось получить статус Git".to_string())?
}

#[derive(Default, Serialize)]
pub struct FileDiff<T=String> {
    path: String,
    staged: Option<T>,
    unstaged: Option<T>,
    binary: bool,
    truncated: bool,
    untracked: bool,
    message: Option<&'static str>,
}

fn format_patch(raw: Vec<u8>, diff: &mut FileDiff) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let Ok(mut patch) = String::from_utf8(raw) else {
        diff.binary = true;
        return None;
    };
    if patch
        .lines()
        .any(|line| line.starts_with("Binary files ") || line == "GIT binary patch")
    {
        diff.binary = true;
        return None;
    }
    if looks_sensitive(&patch) {
        diff.message = Some("Изменения скрыты: обнаружены признаки пароля или ключа");
        return None;
    }
    if patch.len() > MAX_GIT_PATCH {
        let mut boundary = MAX_GIT_PATCH;
        while !patch.is_char_boundary(boundary) {
            boundary -= 1;
        }
        patch.truncate(boundary);
        diff.truncated = true;
    }
    Some(patch)
}

fn git_diff(
    root: &Path,
    relative: &Path,
    revision: Option<(&str, bool)>,
    include_working: bool,
) -> Result<FileDiff, String> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err("Выберите файл по относительному пути внутри проекта".into());
    }
    let repo = run_command("git", root, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "Не удалось определить корень Git-репозитория".to_string())?;
    let repo =
        std::str::from_utf8(&repo).map_err(|_| "Путь Git-репозитория не в UTF-8".to_string())?;
    let repo = Path::new(repo.trim_end_matches(['\r', '\n']))
        .canonicalize()
        .map_err(|_| "Корень Git-репозитория недоступен".to_string())?;
    let workspace_relative = root
        .strip_prefix(&repo)
        .map_err(|_| "Рабочая папка находится вне Git-репозитория".to_string())?;
    if !relative.starts_with(workspace_relative) || relative == workspace_relative {
        return Err("Запрошенный файл находится вне рабочей папки".into());
    }
    let path = display_relative(relative);
    let mut diff = FileDiff {
        path: path.clone(),
        ..Default::default()
    };
    if is_sensitive_path(relative) {
        diff.message = Some("Изменения скрыты: файл может содержать пароли или ключи");
        return Ok(diff);
    }
    if let Some((revision, commit)) = revision {
        if !repository::valid_commit(revision) {
            return Err("Некорректный идентификатор коммита".into());
        }
        let mut args = vec!["--literal-pathspecs", "-c", "core.fsmonitor=false"];
        if commit {
            args.extend(["show", "--format=", "--first-parent", "--diff-merges=first-parent"]);
        } else {
            args.push("diff");
        }
        args.extend(["--no-ext-diff", "--no-textconv", "--no-color", "--no-renames", "--unified=3", revision]);
        if !commit && !include_working {
            args.push("HEAD");
        }
        args.extend(["--", &path]);
        match run_command("git", &repo, &args) {
            Ok(raw) => diff.staged = format_patch(raw, &mut diff),
            Err(CommandError::OutputLimit) => diff.truncated = true,
            Err(CommandError::Timeout) => return Err("Git не ответил вовремя".into()),
            Err(_) => return Err("Не удалось получить изменения файла".into()),
        }
        return Ok(diff);
    }
    let status = run_command(
        "git",
        &repo,
        &[
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "status",
            "--porcelain=v2",
            "-z",
            "--",
            &path,
        ],
    )
    .map_err(|_| "Не удалось проверить статус выбранного файла".to_string())?;
    let change = parse_git_status(&status)
        .changes
        .into_iter()
        .find(|change| change.path == path);
    match change.as_ref().map(|change| change.status.as_str()) {
        Some("?") => {
            diff.untracked = true;
            if let Ok(preview) = read_text_preview(&repo, relative) {
                let count = preview.text.lines().count();
                if count > 0 {
                    let mut patch = format!("@@ -0,0 +1,{count} @@\n");
                    for line in preview.text.lines() {
                        patch.push('+');
                        patch.push_str(line);
                        patch.push('\n');
                    }
                    diff.unstaged = format_patch(patch.into_bytes(), &mut diff);
                }
            }
            return Ok(diff);
        }
        Some(_) => {}
        None => {
            diff.message = Some("В этом файле больше нет незакоммиченных изменений");
            return Ok(diff);
        }
    }
    for staged in [true, false] {
        let mut args = vec![
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "--unified=3",
        ];
        if staged {
            args.push("--cached");
        }
        args.extend(["--", &path]);
        let patch = match run_command("git", &repo, &args) {
            Ok(raw) => format_patch(raw, &mut diff),
            Err(CommandError::OutputLimit) => {
                diff.truncated = true;
                None
            }
            Err(CommandError::Timeout) => return Err("Git не ответил вовремя".into()),
            Err(_) => return Err("Не удалось получить изменения файла".into()),
        };
        if staged {
            diff.staged = patch;
        } else {
            diff.unstaged = patch;
        }
    }
    Ok(diff)
}

/// Mobile review is limited to already tracked changes in a chat workspace.
/// Never accept a repository path, revision, or arbitrary file request from the browser.
pub fn mobile_review(hub: &Hub, id: &str, selected: Option<String>) -> Result<serde_json::Value, String> {
    let root = room_workspace(hub, id)?;
    let mut status = git_status(&root);
    status.changes.retain(|c| {
        !matches!(c.status.as_str(), "?" | "!") && !c.status.contains('A')
            && !is_sensitive_path(Path::new(&c.path))
    });
    let Some(path) = selected else {
        return serde_json::to_value(status).map_err(|e| e.to_string());
    };
    if !status.changes.iter().any(|change| change.path == path) {
        return Err("Файл не входит в доступные изменения Git".into());
    }
    let diff = git_diff(&root, Path::new(&path), None, false)?;
    if diff.untracked { return Err("Файл больше не отслеживается".into()); }
    serde_json::to_value(diff).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn workspace_git_diff(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    path: String,
    revision: Option<String>,
    commit: Option<bool>,
    include_working: Option<bool>,
    review: Option<bool>,
) -> Result<FileDiff<Patch>, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let root = room_workspace(&hub, &room_id)?;
        let diff = git_diff(&root, Path::new(&path), revision.as_deref().map(|id| (id, commit.unwrap_or(false))), include_working.unwrap_or(false))?;
        let prepare = |text| Patch::new(text, review.unwrap_or(false));
        Ok(FileDiff {
            staged: diff.staged.map(prepare),
            unstaged: diff.unstaged.map(prepare),
            path: diff.path,
            binary: diff.binary,
            truncated: diff.truncated,
            untracked: diff.untracked,
            message: diff.message,
        })
    })
    .await
    .map_err(|_| "Не удалось получить изменения файла".to_string())?
}

#[derive(Serialize)]
pub struct PullRequest {
    number: u64,
    title: String,
    url: String,
    state: String,
    is_draft: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhPullRequest {
    number: u64,
    title: String,
    url: String,
    state: String,
    is_draft: bool,
}

#[derive(Serialize)]
pub struct PullRequestStatus {
    available: bool,
    pull_request: Option<PullRequest>,
    message: Option<&'static str>,
}

fn pull_request_status(root: &Path) -> PullRequestStatus {
    let result = run_command(
        "gh",
        root,
        &["pr", "view", "--json", "number,title,url,state,isDraft"],
    );
    let message = match result {
        Ok(raw) => {
            if let Ok(request) = serde_json::from_slice::<GhPullRequest>(&raw) {
                if request.url.starts_with("https://")
                    && !request.url.chars().any(|character| character.is_control())
                {
                    return PullRequestStatus {
                        available: true,
                        pull_request: Some(PullRequest {
                            number: request.number,
                            title: request.title,
                            url: request.url,
                            state: request.state,
                            is_draft: request.is_draft,
                        }),
                        message: None,
                    };
                }
            }
            "GitHub CLI вернул неожиданный ответ"
        }
        Err(CommandError::Missing) => {
            return PullRequestStatus {
                available: false,
                pull_request: None,
                message: Some("GitHub CLI (gh) не установлен"),
            };
        }
        Err(CommandError::Timeout) => "GitHub CLI не ответил вовремя",
        Err(_) => "PR текущей ветки недоступен. Проверьте ветку и вход в GitHub CLI.",
    };
    PullRequestStatus {
        available: true,
        pull_request: None,
        message: Some(message),
    }
}

#[tauri::command]
pub async fn workspace_pr_status(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
) -> Result<PullRequestStatus, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        room_workspace(&hub, &room_id).map(|root| pull_request_status(&root))
    })
    .await
    .map_err(|_| "Не удалось получить статус PR".to_string())?
}

#[derive(Serialize)]
pub struct MachineInfo {
    name: String,
    os: &'static str,
    arch: &'static str,
    logical_cpus: Option<usize>,
    keep_awake_supported: bool,
    keep_awake: bool,
}

#[tauri::command]
pub fn workspace_machine() -> MachineInfo {
    MachineInfo {
        name: std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "Этот компьютер".into()),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        logical_cpus: thread::available_parallelism().ok().map(usize::from),
        keep_awake_supported: cfg!(windows)
            || (cfg!(target_os = "linux") && Path::new("/run/systemd/seats").is_dir()),
        keep_awake: awake::enabled(),
    }
}

#[tauri::command]
pub async fn workspace_set_keep_awake(enabled: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || awake::set_enabled(enabled))
        .await.map_err(|e| e.to_string())?
}

#[cfg(windows)]
mod awake {
    use std::sync::{mpsc, Mutex};
    use std::thread::{self, JoinHandle};

    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_CONTINUOUS: u32 = 0x8000_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }

    struct Worker {
        stop: mpsc::Sender<()>,
        thread: JoinHandle<()>,
    }

    static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

    pub fn enabled() -> bool {
        WORKER.lock().is_ok_and(|worker| {
            worker
                .as_ref()
                .is_some_and(|worker| !worker.thread.is_finished())
        })
    }

    pub fn set_enabled(on: bool) -> Result<bool, String> {
        let mut worker = WORKER
            .lock()
            .map_err(|_| "Управление режимом сна недоступно".to_string())?;
        if !on {
            if let Some(Worker { stop, thread }) = worker.take() {
                let _ = stop.send(());
                let _ = thread.join();
            }
            return Ok(false);
        }
        if worker
            .as_ref()
            .is_some_and(|worker| !worker.thread.is_finished())
        {
            return Ok(true);
        }

        let (stop, stopped) = mpsc::channel();
        let (report, started) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("mecode-keep-awake".into())
            .spawn(move || {
                // Windows tracks this request per thread, so only this worker sets or clears it.
                let success =
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) } != 0;
                let _ = report.send(success);
                if success {
                    let _ = stopped.recv();
                    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
                }
            })
            .map_err(|_| "Не удалось запустить управление режимом сна".to_string())?;
        if !started.recv().unwrap_or(false) {
            let _ = thread.join();
            return Err("Windows отклонила запрос на удержание системы активной".into());
        }
        *worker = Some(Worker { stop, thread });
        Ok(true)
    }
}

#[cfg(target_os = "linux")]
mod awake {
    use gio::{glib::variant::ToVariant, prelude::*};
    use std::{os::fd::{FromRawFd, OwnedFd}, sync::Mutex};

    // logind releases the inhibitor when the last descriptor closes, including on exit.
    static INHIBITOR: Mutex<Option<OwnedFd>> = Mutex::new(None);
    const FAILED: &str = "Система не разрешила запретить переход в сон.";

    pub fn enabled() -> bool {
        INHIBITOR.lock().is_ok_and(|lock| lock.is_some())
    }

    pub fn set_enabled(on: bool) -> Result<bool, String> {
        let mut lock = INHIBITOR.lock().map_err(|_| FAILED)?;
        if !on {
            *lock = None;
        } else if lock.is_none() {
            let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)
                .map_err(|_| FAILED)?;
            let args = ("sleep:idle", "Mecode", "Keep project sessions running", "block").to_variant();
            let (_, fds) = bus.call_with_unix_fd_list_sync(
                Some("org.freedesktop.login1"), "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager", "Inhibit", Some(&args), None,
                gio::DBusCallFlags::NONE, 3000, gio::UnixFDList::NONE, gio::Cancellable::NONE,
            ).map_err(|_| FAILED)?;
            if fds.length() != 1 { return Err(FAILED.into()); }
            let fd = fds.get(0).map_err(|_| FAILED)?;
            // SAFETY: g_unix_fd_list_get returns a new descriptor owned by the caller.
            *lock = Some(unsafe { OwnedFd::from_raw_fd(fd) });
        }
        Ok(lock.is_some())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod awake {
    pub fn enabled() -> bool {
        false
    }

    pub fn set_enabled(on: bool) -> Result<bool, String> {
        if on {
            Err("Удержание системы активной доступно в Windows".into())
        } else {
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_paths_with_spaces_and_nul_delimited_renames() {
        let raw = concat!(
            "# branch.head main\0# branch.ab +2 -1\0",
            "1 .M N... 100644 100644 100644 a b normal file.txt\0",
            "2 R. N... 100644 100644 100644 a b R100 new name.txt\0old name.txt\0",
            "? file\nwith newline.txt\0",
        );
        let status = parse_git_status(raw.as_bytes());
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!((status.ahead, status.behind), (Some(2), Some(1)));
        assert_eq!(status.changes.len(), 3);
        assert_eq!(status.changes[0].path, "normal file.txt");
        assert_eq!(status.changes[1].path, "new name.txt");
        assert_eq!(status.changes[1].status, "R.");
        assert_eq!(status.changes[2].path, "file\nwith newline.txt");
    }

    #[test]
    fn editor_keeps_bom_and_refuses_stale_or_outside_writes() {
        let dir = std::env::temp_dir().join(format!("mecode-editor-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let path = Path::new("sample.rs");
        fs::write(root.join(path), b"\xef\xbb\xbfhello").unwrap();
        save_editor_text(&root, path, "hello", "world").unwrap();
        assert!(save_editor_text(&root, path, "hello", "lost").is_err());
        assert!(save_editor_text(&root, Path::new("../sample.rs"), "world", "lost").is_err());
        assert_eq!(fs::read(root.join(path)).unwrap(), b"\xef\xbb\xbfworld");
        fs::remove_file(root.join(path)).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn forbids_absolute_paths_and_parent_components() {
        let root = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert!(workspace_directory(&root, &root).is_err());
        assert!(workspace_directory(&root, Path::new("../outside")).is_err());
        assert!(workspace_directory(&root, Path::new("sub/../other")).is_err());
        assert_eq!(workspace_directory(&root, Path::new("")).unwrap(), root);
    }

    #[test]
    fn preview_checks_potential_secrets_without_exposing_values() {
        assert!(is_sensitive_path(Path::new(".env.local")));
        assert!(is_sensitive_path(Path::new("config/credentials.json")));
        assert!(looks_sensitive(
            r#"{"description":"test", "apiKey": "synthetic-value"}"#
        ));
        assert!(looks_sensitive("-----BEGIN PRIVATE KEY-----"));
        assert!(looks_sensitive("DATABASE_PASSWORD=synthetic-value"));
        assert!(!looks_sensitive(
            r#"let api_key = std::env::var("APP_API_KEY");"#
        ));
        assert!(!looks_sensitive(r#"{"apiKey": ""}"#));
    }

    #[test]
    fn diff_hides_secrets_and_preserves_utf8_when_truncated() {
        let mut diff = FileDiff::default();
        assert!(format_patch(b"+PASSWORD=synthetic-value".to_vec(), &mut diff).is_none());
        assert!(diff.message.is_some());
        let mut diff = FileDiff::default();
        assert!(format_patch(b"Binary files a/a and b/a differ\n".to_vec(), &mut diff).is_none());
        assert!(diff.binary);
        let mut diff = FileDiff::default();
        let patch = format_patch("€".repeat(MAX_GIT_PATCH).into_bytes(), &mut diff).unwrap();
        assert!(diff.truncated);
        assert!(patch.len() <= MAX_GIT_PATCH);
        assert_eq!(patch.len() % "€".len(), 0);
    }
}
