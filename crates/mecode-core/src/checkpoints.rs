//! Снимки рабочей папки и выборочный откат файлов.
//!
//! Снимок хранит копии файлов проекта в папке данных приложения. Откат
//! возвращает выбранные файлы к состоянию снимка, но не трогает файлы,
//! которые пользователь изменил после последнего хода агента: такие файлы
//! пропускаются, а перед перезаписью остальных делается резервная копия.

use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::hub::Hub;

/// Ограничения снимка: не копируем тяжёлые каталоги сборки и крупные файлы.
const MAX_FILES: usize = 400;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;
const SKIP_DIRS: [&str; 8] = [".git", "node_modules", "target", "dist", "build", ".next", "vendor", ".venv"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnapshotFile {
    /// Путь относительно рабочей папки, всегда через `/`.
    pub path: String,
    pub bytes: u64,
    /// Время изменения файла на момент снимка, миллисекунды UNIX.
    pub modified_ms: u64,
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
}

#[derive(Clone, Debug, Serialize)]
pub struct RestoreSkipped {
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RestoreResult {
    pub restored: Vec<String>,
    pub skipped: Vec<RestoreSkipped>,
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

fn collect(root: &Path) -> (Vec<SnapshotFile>, usize) {
    let mut files = Vec::new();
    let mut skipped = 0;
    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![PathBuf::new()];
    while let Some(relative) = stack.pop() {
        let dir = root.join(&relative);
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = relative.join(&name);
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                if !skip_dir(&name) && !name.starts_with('.') {
                    stack.push(child);
                }
                continue;
            }
            if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
                skipped += 1;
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
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    (files, skipped)
}

fn modified_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |value| value.as_millis() as u64)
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

impl Hub {
    /// Делает снимок файлов рабочей папки чата.
    pub fn create_checkpoint(&self, room_id: &str) -> anyhow::Result<Checkpoint> {
        let room = self.room(room_id)?;
        let workspace = PathBuf::from(&room.room.workspace);
        if !workspace.is_dir() {
            bail!("рабочая папка проекта недоступна");
        }
        let (files, skipped) = collect(&workspace);
        if files.is_empty() {
            bail!("в рабочей папке нет файлов для снимка");
        }
        let id = uuid::Uuid::new_v4().to_string();
        let dir = checkpoint_dir(self, room_id, &id);
        let blobs = dir.join("files");
        for file in &files {
            let relative = safe_relative(&file.path).context("путь снимка вне проекта")?;
            let target = blobs.join(&relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(workspace.join(&relative), &target)?;
        }
        let checkpoint = Checkpoint {
            id,
            room_id: room_id.to_string(),
            created: Utc::now(),
            workspace: room.room.workspace.to_string_lossy().into_owned(),
            files,
            skipped,
        };
        write_meta(&dir, &checkpoint)?;
        Ok(checkpoint)
    }

    /// Список снимков чата, новые сверху.
    pub fn checkpoints(&self, room_id: &str) -> anyhow::Result<Vec<Checkpoint>> {
        self.room(room_id)?;
        let root = checkpoints_root(self, room_id);
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&root) else { return Ok(out) };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            match read_meta(&entry.path()) {
                Ok(checkpoint) => out.push(checkpoint),
                Err(error) => tracing::warn!("снимок пропущен: {error}"),
            }
        }
        out.sort_by(|a, b| b.created.cmp(&a.created));
        Ok(out)
    }

    /// Откатывает выбранные файлы к снимку. Файлы, изменённые пользователем
    /// после последнего хода агента, пропускаются; перед перезаписью остальные
    /// текущие версии копируются в резервную папку.
    pub fn restore_checkpoint(&self, room_id: &str, checkpoint_id: &str, paths: &[String]) -> anyhow::Result<RestoreResult> {
        if !valid_id(checkpoint_id) {
            bail!("неверный идентификатор снимка");
        }
        let room = self.room(room_id)?;
        let workspace = PathBuf::from(&room.room.workspace);
        let dir = checkpoint_dir(self, room_id, checkpoint_id);
        let checkpoint = read_meta(&dir)?;
        let last_agent = last_agent_finish(self, room_id);
        let stamp = Utc::now().format("%Y%m%d-%H%M%S").to_string();
        let backup_dir = dir.join("backup").join(&stamp);
        let mut restored = Vec::new();
        let mut skipped = Vec::new();
        let mut backup_used = false;
        for path in paths {
            let Some(relative) = safe_relative(path) else {
                skipped.push(RestoreSkipped { path: path.clone(), reason: "путь вне проекта".into() });
                continue;
            };
            let normalized = relative.to_string_lossy().replace('\\', "/");
            let Some(entry) = checkpoint.files.iter().find(|file| file.path == normalized) else {
                skipped.push(RestoreSkipped { path: normalized, reason: "файла нет в снимке".into() });
                continue;
            };
            let target = workspace.join(&relative);
            if let Ok(meta) = std::fs::metadata(&target) {
                let current = modified_ms(&meta);
                // Правки после последнего хода агента считаем пользовательскими.
                let user_touch = current > entry.modified_ms && last_agent.is_some_and(|finish| current > finish);
                if user_touch {
                    skipped.push(RestoreSkipped { path: normalized, reason: "изменён после хода агента".into() });
                    continue;
                }
                let backup = backup_dir.join(&relative);
                if let Some(parent) = backup.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&target, &backup)?;
                backup_used = true;
            }
            let source = dir.join("files").join(&relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&source, &target)?;
            // Возвращаем время снимка: иначе следующая проверка сочла бы
            // восстановленный файл пользовательской правкой.
            if let Ok(handle) = std::fs::File::options().write(true).open(&target) {
                let stamp = UNIX_EPOCH + std::time::Duration::from_millis(entry.modified_ms);
                let _ = handle.set_times(std::fs::FileTimes::new().set_modified(stamp));
            }
            restored.push(normalized);
        }
        let backup = backup_used.then(|| format!("checkpoints/{room_id}/{checkpoint_id}/backup/{stamp}"));
        Ok(RestoreResult { restored, skipped, backup })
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
}

const PREVIEW_CHARS: usize = 4000;

fn preview_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.chars().take(PREVIEW_CHARS).collect()
}

impl Hub {
    /// Сравнение файла из снимка с текущей версией — просмотр перед откатом.
    pub fn preview_checkpoint(&self, room_id: &str, checkpoint_id: &str, path: &str) -> anyhow::Result<CheckpointPreview> {
        if !valid_id(checkpoint_id) {
            bail!("неверный идентификатор снимка");
        }
        let room = self.room(room_id)?;
        let dir = checkpoint_dir(self, room_id, checkpoint_id);
        let checkpoint = read_meta(&dir)?;
        let relative = safe_relative(path).context("путь вне проекта")?;
        let normalized = relative.to_string_lossy().replace('\\', "/");
        let entry = checkpoint
            .files
            .iter()
            .find(|file| file.path == normalized)
            .context("файла нет в снимке")?;
        let snapshot = std::fs::read(dir.join("files").join(&relative)).unwrap_or_default();
        let current_path = PathBuf::from(&room.room.workspace).join(&relative);
        let current = std::fs::read(&current_path).ok();
        let status = match &current {
            None => "missing",
            Some(bytes) if *bytes == snapshot => "same",
            Some(_) => "changed",
        };
        Ok(CheckpointPreview {
            path: normalized,
            status: status.into(),
            snapshot_bytes: entry.bytes,
            current_bytes: current.as_ref().map_or(0, |bytes| bytes.len() as u64),
            snapshot_text: preview_text(&snapshot),
            current_text: current.as_ref().map_or_else(String::new, |bytes| preview_text(bytes)),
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
    std::fs::write(dir.join("meta.json"), serde_json::to_string_pretty(checkpoint)?)?;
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

    #[test]
    fn snapshot_restores_only_untouched_files_and_keeps_backup() -> anyhow::Result<()> {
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

        std::fs::write(workspace.join("a.txt"), "после снимка")?;
        std::fs::write(workspace.join("src/lib.rs"), "fn new() {}")?;

        let result = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into(), "src/lib.rs".into(), "../evil".into()])?;
        assert_eq!(result.restored.len(), 2);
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
        // Повторный откат того же файла тоже разрешён.
        let again = hub.restore_checkpoint(&room.id, &checkpoint.id, &["a.txt".into()])?;
        assert_eq!(again.restored, ["a.txt"], "восстановленный файл можно вернуть снова");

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
        use crate::model::AgentId;
        use crate::runs::{RunRecord, RunStatus};
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &workspace.to_string_lossy())?;
        std::fs::write(workspace.join("a.txt"), "до агента")?;
        let checkpoint = hub.create_checkpoint(&room.id)?;

        // Ход агента завершился; правка после него считается пользовательской.
        let run = RunRecord {
            id: "run-test".into(),
            room_id: room.id.clone(),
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
        };
        crate::runs::append(&dir.join("runs.jsonl"), &run);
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
    fn deleting_room_removes_checkpoints() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-cp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Снимки", &dir.to_string_lossy())?;
        std::fs::write(dir.join("note.txt"), "текст")?;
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
