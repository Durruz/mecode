//! Снимки рабочей папки и выборочный откат файлов.
//!
//! Снимок привязан к рабочей папке чата: откат и предпросмотр работают только
//! в той же папке, иначе снимок считается чужим. Пути проверяются на выход за
//! пределы проекта, включая символические ссылки и junction; секреты (`.env`,
//! ключи, `.ssh`) в снимок и предпросмотр не попадают.
//!
//! Файл, изменённый без хода агента после снимка (новый чат или правка
//! пользователя), не перезаписывается. Пока ход агента идёт, откат пропускает
//! файлы целиком. Перед перезаписью делается резервная копия с уникальным
//! идентификатором, запись идёт через временный файл, а результат возвращается
//! по каждому пути: восстановлен, не изменён, пропущен или сбой.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::hub::Hub;

/// Ограничения снимка: не копируем тяжёлые каталоги сборки и крупные файлы.
const MAX_FILES: usize = 400;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;
const SKIP_DIRS: [&str; 8] = [".git", "node_modules", "target", "dist", "build", ".next", "vendor", ".venv"];
/// Сколько байт файла читать для сравнения и предпросмотра.
const MAX_PREVIEW_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotFile {
    /// Путь относительно рабочей папки, всегда через `/`.
    pub path: String,
    pub bytes: u64,
    /// Время изменения файла на момент снимка, миллисекунды UNIX.
    pub modified_ms: u64,
    /// sha256 содержимого снимка. Пусто у старых снимков без хеша.
    #[serde(default)]
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub room_id: String,
    pub created: DateTime<Utc>,
    pub workspace: String,
    pub files: Vec<SnapshotFile>,
    /// Сколько файлов не попало в снимок из-за лимитов.
    #[serde(default)]
    pub skipped: usize,
    /// Сколько файлов и папок исключено как секреты.
    #[serde(default)]
    pub excluded_secrets: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct PathIssue {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RestoreResult {
    pub restored: Vec<String>,
    /// Файлы совпали со снимком — перезапись не нужна.
    pub unchanged: Vec<String>,
    pub skipped: Vec<PathIssue>,
    /// Ошибки записи по отдельным путям: откат продолжается со следующего файла.
    pub failed: Vec<PathIssue>,
    /// Папка с копиями текущих версий перед перезаписью, относительно папки данных.
    pub backup: Option<String>,
}

/// Проверяет относительный путь из клиента: без `..`, абсолютных корней и префиксов Windows.
fn safe_relative(value: &str) -> Option<PathBuf> {
    let path = Path::new(value);
    if path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

fn skip_dir(name: &str) -> bool {
    SKIP_DIRS.iter().any(|dir| dir.eq_ignore_ascii_case(name))
}

/// Секреты не попадают в снимок и не показываются в предпросмотре.
fn secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == ".env"
        || lower.starts_with(".env.")
        || matches!(
            lower.as_str(),
            "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "credentials" | "credentials.json" | ".netrc" | ".npmrc"
        )
        || [".pem", ".key", ".pfx", ".p12"].iter().any(|ext| lower.ends_with(ext))
}

fn secret_dir(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), ".ssh" | ".aws" | ".gnupg" | ".azure")
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

fn within(root: &Path, path: &Path) -> bool {
    path == root || path.starts_with(root)
}

/// Путь внутри проекта: ни одна существующая часть не должна быть ссылкой,
/// итоговый канонический путь обязан остаться внутри рабочей папки.
fn safe_inside(root: &Path, relative: &Path) -> Option<PathBuf> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return None,
            _ => {}
        }
    }
    let target = root.join(relative);
    if target.exists() {
        let resolved = canonical(&target).ok()?;
        if !within(root, &resolved) {
            return None;
        }
    } else if let Some(parent) = target.parent()
        && parent.exists() {
            let resolved = canonical(parent).ok()?;
            if !within(root, &resolved) {
                return None;
            }
        }
    Some(target)
}

fn collect(root: &Path) -> (Vec<SnapshotFile>, usize, usize) {
    let Ok(root_canon) = canonical(root) else {
        return (Vec::new(), 0, 0);
    };
    let mut files = Vec::new();
    let mut skipped = 0;
    let mut secrets = 0;
    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![PathBuf::new()];
    while let Some(relative) = stack.pop() {
        let dir = root.join(&relative);
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = relative.join(&name);
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_symlink() {
                skipped += 1;
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if secret_dir(&name) {
                    secrets += 1;
                    continue;
                }
                if skip_dir(&name) || name.starts_with('.') {
                    continue;
                }
                if let Ok(resolved) = canonical(&entry.path())
                    && !within(&root_canon, &resolved) {
                        skipped += 1;
                        continue;
                    }
                stack.push(child);
                continue;
            }
            if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
                skipped += 1;
                continue;
            }
            if secret_name(&name) {
                secrets += 1;
                continue;
            }
            if files.len() >= MAX_FILES || total + meta.len() > MAX_TOTAL_BYTES {
                skipped += 1;
                continue;
            }
            total += meta.len();
            files.push(SnapshotFile {
                path: child.to_string_lossy().replace('\\', "/"),
                bytes: meta.len(),
                modified_ms: modified_ms(&meta),
                sha256: String::new(),
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    (files, skipped, secrets)
}

fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |value| value.as_millis() as u64)
}

fn hash_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash_file(path: &Path, cap: u64) -> std::io::Result<Option<String>> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > cap {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    std::fs::File::open(path)?.take(cap + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Ok(None);
    }
    Ok(Some(hash_bytes(&bytes)))
}

fn checkpoints_root(hub: &Hub, room_id: &str) -> PathBuf {
    hub.data_dir().join("checkpoints").join(room_id)
}

fn checkpoint_dir(hub: &Hub, room_id: &str, id: &str) -> PathBuf {
    checkpoints_root(hub, room_id).join(id)
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn workspace_key(value: &str) -> String {
    value.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase()
}

/// Снимок принадлежит этой рабочей папке и она ещё доступна.
fn bound_workspace(hub: &Hub, room_id: &str, checkpoint: &Checkpoint) -> anyhow::Result<PathBuf> {
    let room = hub.room(room_id)?;
    if workspace_key(&room.room.workspace.to_string_lossy()) != workspace_key(&checkpoint.workspace) {
        bail!("снимок сделан в другой рабочей папке — откат недоступен");
    }
    let workspace = PathBuf::from(&room.room.workspace);
    if !workspace.is_dir() {
        bail!("рабочая папка проекта недоступна");
    }
    canonical(&workspace).context("не удалось определить рабочую папку проекта")
}

impl Hub {
    /// Делает снимок файлов рабочей папки чата.
    pub fn create_checkpoint(&self, room_id: &str) -> anyhow::Result<Checkpoint> {
        let room = self.room(room_id)?;
        let workspace = PathBuf::from(&room.room.workspace);
        if !workspace.is_dir() {
            bail!("рабочая папка проекта недоступна");
        }
        let (files, mut skipped, excluded_secrets) = collect(&workspace);
        if files.is_empty() {
            bail!("в рабочей папке нет файлов для снимка");
        }
        let id = uuid::Uuid::new_v4().to_string();
        let dir = checkpoint_dir(self, room_id, &id);
        let blobs = dir.join("files");
        let mut saved = Vec::new();
        for mut file in files {
            let relative = safe_relative(&file.path).context("путь снимка вне проекта")?;
            let target = blobs.join(&relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let source = workspace.join(&relative);
            // Занятый другим процессом файл пропускаем: снимок не должен падать целиком.
            let Ok(bytes) = std::fs::read(&source) else {
                skipped += 1;
                continue;
            };
            if let Ok(meta) = std::fs::metadata(&source) {
                file.modified_ms = modified_ms(&meta);
                file.bytes = meta.len();
            }
            file.sha256 = hash_bytes(&bytes);
            std::fs::write(&target, &bytes)?;
            saved.push(file);
        }
        let files = saved;
        let checkpoint = Checkpoint {
            id,
            room_id: room_id.to_string(),
            created: Utc::now(),
            workspace: room.room.workspace.to_string_lossy().into_owned(),
            files,
            skipped,
            excluded_secrets,
        };
        write_meta(&dir, &checkpoint)?;
        Ok(checkpoint)
    }

    /// Список снимков чата, новые сверху. Снимки другой рабочей папки не показываются.
    pub fn checkpoints(&self, room_id: &str) -> anyhow::Result<Vec<Checkpoint>> {
        let room = self.room(room_id)?;
        let current = workspace_key(&room.room.workspace.to_string_lossy());
        let root = checkpoints_root(self, room_id);
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&root) else { return Ok(out) };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            match read_meta(&entry.path()) {
                Ok(checkpoint) if workspace_key(&checkpoint.workspace) == current => out.push(checkpoint),
                Ok(_) => {}
                Err(error) => tracing::warn!("снимок пропущен: {error}"),
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.created));
        Ok(out)
    }

    /// Откатывает выбранные файлы к снимку. Файлы, изменённые без хода агента
    /// после снимка, пропускаются; результат возвращается по каждому пути.
    pub fn restore_checkpoint(&self, room_id: &str, checkpoint_id: &str, paths: &[String]) -> anyhow::Result<RestoreResult> {
        if !valid_id(checkpoint_id) {
            bail!("неверный идентификатор снимка");
        }
        let dir = checkpoint_dir(self, room_id, checkpoint_id);
        let checkpoint = read_meta(&dir)?;
        let root = bound_workspace(self, room_id, &checkpoint)?;
        let busy = !self.room(room_id)?.busy.is_empty();
        let created_ms = checkpoint.created.timestamp_millis().max(0) as u64;
        let last_finish = last_agent_finish(self, room_id);
        let backup_dir = dir.join("backup").join(uuid::Uuid::new_v4().to_string());
        let mut result = RestoreResult {
            restored: Vec::new(),
            unchanged: Vec::new(),
            skipped: Vec::new(),
            failed: Vec::new(),
            backup: None,
        };
        let mut backup_used = false;
        for path in paths {
            let Some(relative) = safe_relative(path) else {
                result.skipped.push(PathIssue { path: path.clone(), reason: "путь вне проекта".into() });
                continue;
            };
            let normalized = relative.to_string_lossy().replace('\\', "/");
            if relative
                .components()
                .any(|part| matches!(part, Component::Normal(name) if secret_name(&name.to_string_lossy())))
            {
                result.skipped.push(PathIssue { path: normalized, reason: "секрет не восстанавливается".into() });
                continue;
            }
            let Some(entry) = checkpoint.files.iter().find(|file| file.path == normalized) else {
                result.skipped.push(PathIssue { path: normalized, reason: "файла нет в снимке".into() });
                continue;
            };
            let Some(target) = safe_inside(&root, &relative) else {
                result
                    .skipped
                    .push(PathIssue { path: normalized, reason: "путь выходит за папку проекта".into() });
                continue;
            };
            let source = dir.join("files").join(&relative);
            if let Ok(meta) = std::fs::metadata(&target) {
                let current_ms = modified_ms(&meta);
                let current_hash = match hash_file(&target, MAX_FILE_BYTES) {
                    Ok(Some(hash)) => hash,
                    Ok(None) => {
                        result
                            .skipped
                            .push(PathIssue { path: normalized, reason: "текущий файл больше лимита снимка".into() });
                        continue;
                    }
                    Err(error) => {
                        result.failed.push(PathIssue {
                            path: normalized,
                            reason: format!("не удалось прочитать файл: {error}"),
                        });
                        continue;
                    }
                };
                if !entry.sha256.is_empty() && current_hash == entry.sha256 {
                    result.unchanged.push(normalized);
                    continue;
                }
                if busy {
                    result.skipped.push(PathIssue { path: normalized, reason: "ход агента ещё идёт".into() });
                    continue;
                }
                if entry.sha256.is_empty() {
                    // Старый снимок без хеша: защищаем по времени после хода агента.
                    let user_touch = current_ms > entry.modified_ms && last_finish.is_some_and(|finish| current_ms > finish);
                    if user_touch {
                        result
                            .skipped
                            .push(PathIssue { path: normalized, reason: "изменён после хода агента".into() });
                        continue;
                    }
                } else {
                    let Some(finish) = last_finish.filter(|finish| *finish >= created_ms) else {
                        result
                            .skipped
                            .push(PathIssue { path: normalized, reason: "изменён после снимка без хода агента".into() });
                        continue;
                    };
                    if current_ms > finish {
                        result
                            .skipped
                            .push(PathIssue { path: normalized, reason: "изменён после хода агента".into() });
                        continue;
                    }
                }
                let backup = backup_dir.join(&relative);
                if let Some(parent) = backup.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&target, &backup)?;
                backup_used = true;
            }
            if !source.is_file() {
                result
                    .failed
                    .push(PathIssue { path: normalized, reason: "в снимке нет копии файла".into() });
                continue;
            }
            match atomic_replace(&source, &target) {
                Ok(()) => {
                    if let Ok(handle) = std::fs::File::options().write(true).open(&target) {
                        let stamp = UNIX_EPOCH + std::time::Duration::from_millis(entry.modified_ms);
                        let _ = handle.set_times(std::fs::FileTimes::new().set_modified(stamp));
                    }
                    result.restored.push(normalized);
                }
                Err(error) => result.failed.push(PathIssue {
                    path: normalized,
                    reason: format!("не удалось записать файл: {error}"),
                }),
            }
        }
        if backup_used {
            let name = backup_dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            result.backup = Some(format!("checkpoints/{room_id}/{checkpoint_id}/backup/{name}"));
        }
        Ok(result)
    }
}

/// Замена через временный файл: при сбое прежняя версия остаётся на месте.
fn atomic_replace(source: &Path, target: &Path) -> std::io::Result<()> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".mecode-{}.tmp", uuid::Uuid::new_v4()));
    std::fs::copy(source, &temp)?;
    if !target.exists() {
        return std::fs::rename(&temp, target);
    }
    let old = parent.join(format!(".mecode-{}.old", uuid::Uuid::new_v4()));
    std::fs::rename(target, &old)?;
    match std::fs::rename(&temp, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(&old);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::rename(&old, target);
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CheckpointPreview {
    pub path: String,
    /// `same`, `changed` или `missing`.
    pub status: String,
    pub snapshot_bytes: u64,
    pub current_bytes: u64,
    pub snapshot_text: String,
    pub current_text: String,
    /// Тексты обрезаны лимитом чтения предпросмотра.
    pub truncated: bool,
}

fn read_preview(path: &Path) -> (String, u64, bool) {
    let Ok(meta) = std::fs::metadata(path) else { return (String::new(), 0, false) };
    let bytes = match std::fs::File::open(path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            let _ = file.take(MAX_PREVIEW_BYTES).read_to_end(&mut bytes);
            bytes
        }
        Err(_) => Vec::new(),
    };
    let mut text: String = String::from_utf8_lossy(&bytes).chars().take(4000).collect();
    let truncated = meta.len() > MAX_PREVIEW_BYTES || text.chars().count() >= 4000;
    if truncated {
        text.push_str("\n… (обрезано)");
    }
    (text, meta.len(), truncated)
}

impl Hub {
    /// Сравнение файла из снимка с текущей версией — просмотр перед откатом.
    pub fn preview_checkpoint(&self, room_id: &str, checkpoint_id: &str, path: &str) -> anyhow::Result<CheckpointPreview> {
        if !valid_id(checkpoint_id) {
            bail!("неверный идентификатор снимка");
        }
        let dir = checkpoint_dir(self, room_id, checkpoint_id);
        let checkpoint = read_meta(&dir)?;
        let root = bound_workspace(self, room_id, &checkpoint)?;
        let relative = safe_relative(path).context("путь вне проекта")?;
        if relative
            .components()
            .any(|part| matches!(part, Component::Normal(name) if secret_name(&name.to_string_lossy())))
        {
            bail!("секреты не показываются в предпросмотре");
        }
        let normalized = relative.to_string_lossy().replace('\\', "/");
        let entry = checkpoint
            .files
            .iter()
            .find(|file| file.path == normalized)
            .context("файла нет в снимке")?;
        let snapshot_path = dir.join("files").join(&relative);
        let (snapshot_text, snapshot_bytes, snapshot_truncated) = read_preview(&snapshot_path);
        let Some(current_path) = safe_inside(&root, &relative) else {
            bail!("путь выходит за папку проекта");
        };
        let current_exists = current_path.is_file();
        let (current_text, current_bytes, current_truncated) = if current_exists {
            read_preview(&current_path)
        } else {
            (String::new(), 0, false)
        };
        let status = if !current_exists {
            "missing"
        } else if current_bytes == entry.bytes {
            "same"
        } else {
            "changed"
        };
        Ok(CheckpointPreview {
            path: normalized,
            status: status.into(),
            snapshot_bytes,
            current_bytes,
            snapshot_text,
            current_text,
            truncated: snapshot_truncated || current_truncated,
        })
    }
}

/// Время завершения последнего хода агента в чате, миллисекунды UNIX.
fn last_agent_finish(hub: &Hub, room_id: &str) -> Option<u64> {
    let runs = crate::runs::read(&hub.data_dir().join("runs.jsonl"), Some(room_id), usize::MAX);
    runs.iter()
        .filter_map(|run| run.finished.as_ref())
        .map(|finish| finish.timestamp_millis().max(0) as u64)
        .max()
}

fn read_meta(dir: &Path) -> anyhow::Result<Checkpoint> {
    let text = std::fs::read_to_string(dir.join("meta.json"))
        .with_context(|| format!("снимок не найден: {}", dir.display()))?;
    Ok(serde_json::from_str(&text)?)
}

fn write_meta(dir: &Path, checkpoint: &Checkpoint) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".meta-{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temp, serde_json::to_string_pretty(checkpoint)?)?;
    std::fs::rename(&temp, dir.join("meta.json"))?;
    Ok(())
}

/// Удаляет снимки комнаты вместе с чатом.
pub fn remove(hub: &Hub, room_id: &str) {
    let _ = std::fs::remove_dir_all(checkpoints_root(hub, room_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::sync::Arc;

    fn hub(dir: &Path) -> anyhow::Result<Arc<Hub>> {
        Hub::new(Config::default(), dir)
    }

    fn finish_run(hub: &Hub, room_id: &str) {
        use crate::model::AgentId;
        use crate::runs::{RunRecord, RunStatus};
        let run = RunRecord {
            id: format!("run-{}", uuid::Uuid::new_v4()),
            room_id: room_id.to_string(),
            agent: AgentId::Claude,
            created: Utc::now(),
            finished: Some(Utc::now()),
            status: RunStatus::Ok,
            prompt_seq: 1,
            last_seq: 1,
            retry_of: None,
            branch: None,
            error: None,
            duration_ms: Some(1),
            first_text_ms: None,
            activities: Vec::new(),
            response_seq: None,
            tokens: None,
            estimated: false,
        };
        crate::runs::append(&hub.data_dir().join("runs.jsonl"), &run);
    }

    #[test]
    fn snapshot_restores_agent_changes_and_keeps_backup() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(workspace.join("src"))?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "первая")?;
        std::fs::write(workspace.join("src/lib.rs"), "fn old() {}")?;
        std::fs::write(workspace.join("skip.bin"), vec![0u8; 2 * 1024 * 1024])?;
        std::fs::create_dir_all(workspace.join("target"))?;
        std::fs::write(workspace.join("target/build.txt"), "не в снимке")?;

        let checkpoint = hub.create_checkpoint(&room.id)?;
        assert!(checkpoint.files.iter().any(|file| file.path == "a.txt"));
        assert!(checkpoint.files.iter().any(|file| file.path == "src/lib.rs"));
        assert!(!checkpoint.files.iter().any(|file| file.path.starts_with("target/")));
        assert!(checkpoint.skipped >= 1, "крупный файл пропущен");

        // Правки агента идут до завершения его хода.
        std::fs::write(workspace.join("a.txt"), "после снимка")?;
        std::fs::write(workspace.join("src/lib.rs"), "fn new() {}")?;
        finish_run(&hub, &room.id);

        let result = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into(), "src/lib.rs".into(), "../evil".into()])?;
        assert_eq!(result.restored.len(), 2);
        assert!(result.failed.is_empty(), "{result:?}");
        assert_eq!(std::fs::read_to_string(workspace.join("a.txt"))?, "первая");
        assert_eq!(std::fs::read_to_string(workspace.join("src/lib.rs"))?, "fn old() {}");
        assert!(result.skipped.iter().any(|item| item.path.contains("evil")));
        assert!(result.backup.is_some(), "текущие версии сохранены в резервной папке");
        let restored_at = modified_ms(&std::fs::metadata(workspace.join("a.txt"))?);
        let snapshot_at = checkpoint
            .files
            .iter()
            .find(|file| file.path == "a.txt")
            .map(|file| file.modified_ms)
            .unwrap();
        assert_eq!(restored_at, snapshot_at, "у восстановленного файла время снимка");
        // Повторный откат того же файла тоже разрешён и не пишет впустую.
        let again = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into()])?;
        assert_eq!(again.unchanged, ["a.txt"], "файл уже совпадает со снимком");

        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn preview_shows_snapshot_and_current() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "старое")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        std::fs::write(workspace.join("a.txt"), "новое")?;
        let changed = hub.preview_checkpoint(&room.id, &checkpoint.id, "a.txt")?;
        assert_eq!(changed.status, "changed");
        assert_eq!(changed.snapshot_text, "старое");
        assert_eq!(changed.current_text, "новое");
        std::fs::remove_file(workspace.join("a.txt"))?;
        assert_eq!(hub.preview_checkpoint(&room.id, &checkpoint.id, "a.txt")?.status, "missing");
        assert!(hub.preview_checkpoint(&room.id, &checkpoint.id, "../evil").is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn skips_files_edited_after_last_agent_turn() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "до агента")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        finish_run(&hub, &room.id);
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(workspace.join("a.txt"), "правка пользователя")?;

        let result = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into()])?;
        assert!(result.restored.is_empty(), "файл не перезаписан: {result:?}");
        assert_eq!(result.skipped.len(), 1);
        assert!(result.skipped[0].reason.contains("после хода агента"));
        assert_eq!(std::fs::read_to_string(workspace.join("a.txt"))?, "правка пользователя");

        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn new_chat_edits_are_protected() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "снимок")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(workspace.join("a.txt"), "правка без хода")?;
        let result = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into()])?;
        assert!(result.restored.is_empty(), "{result:?}");
        assert!(result.skipped[0].reason.contains("без хода агента"));
        assert_eq!(std::fs::read_to_string(workspace.join("a.txt"))?, "правка без хода");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn checkpoint_bound_to_workspace() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let first = dir.join("first");
        let second = dir.join("second");
        std::fs::create_dir_all(&first)?;
        std::fs::create_dir_all(&second)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &first.to_string_lossy())?;
        std::fs::write(first.join("a.txt"), "снимок")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        hub.set_room_workspace(&room.id, second.clone())?;
        std::fs::write(second.join("a.txt"), "другая папка")?;
        assert!(hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into()]).is_err());
        assert!(hub.preview_checkpoint(&room.id, &checkpoint.id, "a.txt").is_err());
        assert!(hub.checkpoints(&room.id)?.is_empty(), "чужой снимок не показывается");
        assert_eq!(std::fs::read_to_string(second.join("a.txt"))?, "другая папка");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn secrets_are_excluded_from_snapshot_and_preview() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(workspace.join(".ssh"))?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "обычный")?;
        std::fs::write(workspace.join(".env"), "TOKEN=secret")?;
        std::fs::write(workspace.join("server.pem"), "key")?;
        std::fs::write(workspace.join(".ssh/id_rsa"), "key")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        assert!(checkpoint.files.iter().any(|file| file.path == "a.txt"));
        assert!(!checkpoint.files.iter().any(|file| file.path == ".env"));
        assert!(!checkpoint.files.iter().any(|file| file.path == "server.pem"));
        assert!(!checkpoint.files.iter().any(|file| file.path.starts_with(".ssh")));
        assert!(checkpoint.excluded_secrets >= 2, "{checkpoint:?}");
        assert!(hub.preview_checkpoint(&room.id, &checkpoint.id, ".env").is_err());
        assert!(hub.restore_checkpoint(&room.id, &checkpoint.id, &[".env".into()])?.skipped[0]
            .reason
            .contains("секрет"));
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn failure_on_one_file_does_not_stop_others() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "первый")?;
        std::fs::write(workspace.join("b.txt"), "второй")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        std::fs::write(workspace.join("a.txt"), "изменён")?;
        std::fs::write(workspace.join("b.txt"), "изменён")?;
        finish_run(&hub, &room.id);
        std::fs::remove_file(
            dir.join("checkpoints").join(&room.id).join(&checkpoint.id).join("files").join("b.txt"),
        )?;
        let result = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into(), "b.txt".into()])?;
        assert_eq!(result.restored, ["a.txt"]);
        assert_eq!(result.failed.len(), 1);
        assert!(result.failed[0].path.contains("b.txt"));
        assert_eq!(std::fs::read_to_string(workspace.join("a.txt"))?, "первый");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn linked_folder_outside_project_is_not_read_or_restored() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&workspace)?;
        std::fs::create_dir_all(&outside)?;
        std::fs::write(outside.join("secret.txt"), "снаружи")?;
        if std::os::windows::fs::symlink_dir(&outside, workspace.join("link")).is_err() {
            std::fs::remove_dir_all(dir)?;
            return Ok(()); // Нет права создавать ссылки — проверка недоступна.
        }
        std::fs::write(workspace.join("a.txt"), "внутри")?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        let checkpoint = hub.create_checkpoint(&room.id)?;
        assert!(!checkpoint.files.iter().any(|file| file.path.starts_with("link")));
        assert!(hub.preview_checkpoint(&room.id, &checkpoint.id, "link/secret.txt").is_err());
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn deleting_room_removes_checkpoints() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let hub = hub(&dir)?;
        let project = dir.join("project");
        std::fs::create_dir_all(&project)?;
        let room = hub.create_room("Снимки", &project.to_string_lossy())?;
        std::fs::write(project.join("note.txt"), "текст")?;
        hub.create_checkpoint(&room.id)?;
        let location = dir.join("checkpoints").join(&room.id);
        assert!(location.exists());
        hub.delete(&room.id)?;
        assert!(!location.exists());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
