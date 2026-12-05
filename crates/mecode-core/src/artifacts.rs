//! Результаты чата: Markdown и CSV с версиями и экспортом в папку проекта.
//!
//! Тексты версий живут в папке данных приложения, а экспорт кладёт выбранную
//! версию в `<рабочая папка>/results/`. Так результат можно открыть из проекта
//! даже после закрытия чата, а история версий не зависит от рабочего дерева.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::hub::Hub;

/// Максимальный размер одной версии результата.
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_TITLE_CHARS: usize = 120;

/// Формат результата. Пока поддерживаются только текстовые Markdown и CSV.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactKind {
    Md,
    Csv,
}

impl ArtifactKind {
    pub fn extension(self) -> &'static str {
        match self {
            ArtifactKind::Md => "md",
            ArtifactKind::Csv => "csv",
        }
    }

    fn parse(value: &str) -> anyhow::Result<Self> {
        match value {
            "md" | "markdown" => Ok(ArtifactKind::Md),
            "csv" => Ok(ArtifactKind::Csv),
            other => bail!("неизвестный формат результата: {other}"),
        }
    }
}

/// Версия результата: номер, время и сохранённый текст.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArtifactVersion {
    pub version: u32,
    pub created: DateTime<Utc>,
    /// Имя файла внутри папки версий артефакта.
    pub file: String,
    pub bytes: u64,
}

/// Результат чата с историей версий.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Artifact {
    pub id: String,
    pub room_id: String,
    pub title: String,
    pub kind: ArtifactKind,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub versions: Vec<ArtifactVersion>,
    /// Куда последний раз экспортировали результат, если экспортировали.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_to: Option<String>,
}

impl Artifact {
    pub fn latest_version(&self) -> u32 {
        self.versions.last().map_or(0, |version| version.version)
    }
}

fn artifacts_root(hub: &Hub, room_id: &str) -> PathBuf {
    hub.data_dir().join("artifacts").join(room_id)
}

/// Удаляет все результаты комнаты: вызывается вместе с удалением чата.
pub fn remove(hub: &Hub, room_id: &str) {
    let _ = std::fs::remove_dir_all(artifacts_root(hub, room_id));
}

fn artifact_dir(hub: &Hub, room_id: &str, artifact_id: &str) -> PathBuf {
    artifacts_root(hub, room_id).join(artifact_id)
}

/// Проверяет, что id состоит только из безопасных символов.
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Читает метаданные результата из его папки.
fn read_meta(dir: &Path) -> anyhow::Result<Artifact> {
    let text = std::fs::read_to_string(dir.join("meta.json"))
        .with_context(|| format!("результат не найден: {}", dir.display()))?;
    let mut artifact: Artifact = serde_json::from_str(&text)?;
    repair_versions(dir, &mut artifact);
    artifact.versions.sort_by_key(|version| version.version);
    Ok(artifact)
}

/// Прерванная запись оставляет файл версии без записи в meta.json: такой файл
/// добавляется в историю по времени изменения, чтобы она оставалась читаемой.
fn repair_versions(dir: &Path, artifact: &mut Artifact) {
    let extension = artifact.kind.extension();
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = name
            .strip_prefix('v')
            .and_then(|rest| rest.strip_suffix(&format!(".{extension}")))
            .and_then(|digits| digits.parse::<u32>().ok())
        else {
            continue;
        };
        if artifact.versions.iter().any(|version| version.version == number) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let created = meta
            .modified()
            .map(DateTime::<Utc>::from)
            .unwrap_or_else(|_| Utc::now());
        artifact.versions.push(ArtifactVersion {
            version: number,
            created,
            file: name,
            bytes: meta.len(),
        });
        tracing::warn!("версия {} восстановлена из файла без записи в meta.json", number);
    }
}

/// Замена файла через временный: при сбое прежняя версия остаётся на месте.
fn replace_file(temp: &Path, target: &Path) -> std::io::Result<()> {
    if !target.exists() {
        return std::fs::rename(temp, target);
    }
    let old = target.with_file_name(format!(".{}.old", uuid::Uuid::new_v4()));
    std::fs::rename(target, &old)?;
    match std::fs::rename(temp, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(&old);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::rename(&old, target);
            Err(error)
        }
    }
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
    std::fs::write(&temp, bytes)?;
    replace_file(&temp, &dir.join(name))?;
    Ok(())
}

fn write_meta(dir: &Path, artifact: &Artifact) -> anyhow::Result<()> {
    let text = serde_json::to_string_pretty(artifact)?;
    write_atomic(dir, "meta.json", text.as_bytes())
}

/// Один результат изменяется подряд: файл блокировки сериализует версии и экспорт.
fn lock_artifact(dir: &Path) -> anyhow::Result<File> {
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(dir.join(".lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// Имя файла для экспорта: заголовок без опасных символов.
fn export_name(title: &str, kind: ArtifactKind) -> String {
    let mut slug: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '-'
            }
        })
        .collect();
    slug = slug.trim().trim_matches(['.', '-']).trim().to_string();
    let slug = slug.chars().take(64).collect::<String>();
    let slug = if slug.is_empty() { "результат".to_string() } else { slug };
    format!("{slug}.{}", kind.extension())
}

impl Hub {
    /// Список результатов чата, новые сверху.
    pub fn artifacts(&self, room_id: &str) -> anyhow::Result<Vec<Artifact>> {
        self.room(room_id)?;
        let root = artifacts_root(self, room_id);
        let mut out = Vec::new();
        let Ok(entries) = std::fs::read_dir(&root) else { return Ok(out) };
        for entry in entries.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            match read_meta(&entry.path()) {
                Ok(artifact) => out.push(artifact),
                Err(error) => tracing::warn!("результат пропущен: {error}"),
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.updated));
        Ok(out)
    }

    /// Создаёт результат с первой версией.
    pub fn create_artifact(&self, room_id: &str, title: &str, kind: &str, text: &str) -> anyhow::Result<Artifact> {
        self.room(room_id)?;
        let kind = ArtifactKind::parse(kind)?;
        validate_text(text)?;
        let title = title.trim();
        let title = if title.is_empty() {
            bail!("укажите название результата")
        } else {
            title.chars().take(MAX_TITLE_CHARS).collect::<String>()
        };
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now();
        let dir = artifact_dir(self, room_id, &id);
        let version = write_version(&dir, 1, kind, text)?;
        let artifact = Artifact {
            id,
            room_id: room_id.to_string(),
            title,
            kind,
            created: now,
            updated: now,
            versions: vec![version],
            exported_to: None,
        };
        write_meta(&dir, &artifact)?;
        Ok(artifact)
    }

    /// Добавляет версию к существующему результату.
    pub fn add_artifact_version(&self, room_id: &str, artifact_id: &str, text: &str) -> anyhow::Result<Artifact> {
        self.room(room_id)?;
        if !valid_id(artifact_id) {
            bail!("неверный идентификатор результата");
        }
        let dir = artifact_dir(self, room_id, artifact_id);
        let _lock = lock_artifact(&dir)?;
        let mut artifact = read_meta(&dir)?;
        validate_text(text)?;
        let next = artifact.latest_version() + 1;
        let version = write_version(&dir, next, artifact.kind, text)?;
        artifact.versions.push(version);
        artifact.updated = Utc::now();
        write_meta(&dir, &artifact)?;
        Ok(artifact)
    }

    /// Текст выбранной версии.
    pub fn artifact_version_text(&self, room_id: &str, artifact_id: &str, version: u32) -> anyhow::Result<String> {
        self.room(room_id)?;
        if !valid_id(artifact_id) {
            bail!("неверный идентификатор результата");
        }
        let dir = artifact_dir(self, room_id, artifact_id);
        let artifact = read_meta(&dir)?;
        let entry = artifact
            .versions
            .iter()
            .find(|entry| entry.version == version)
            .with_context(|| format!("версия {version} не найдена"))?;
        let text = std::fs::read_to_string(dir.join(&entry.file))?;
        Ok(text)
    }

    /// Экспортирует выбранную версию (по умолчанию последнюю) в `results/` проекта.
    /// Возвращает относительный путь от рабочей папки.
    pub fn export_artifact(&self, room_id: &str, artifact_id: &str, version: Option<u32>) -> anyhow::Result<String> {
        self.export_artifact_with(room_id, artifact_id, version, false)
    }

    /// Экспорт с выбором: `replace = false` подбирает свободное имя, `true`
    /// заменяет существующий файл только по явному запросу.
    pub fn export_artifact_with(
        &self,
        room_id: &str,
        artifact_id: &str,
        version: Option<u32>,
        replace: bool,
    ) -> anyhow::Result<String> {
        let room = self.room(room_id)?;
        if !valid_id(artifact_id) {
            bail!("неверный идентификатор результата");
        }
        let dir = artifact_dir(self, room_id, artifact_id);
        let _lock = lock_artifact(&dir)?;
        let mut artifact = read_meta(&dir)?;
        let version = version.unwrap_or_else(|| artifact.latest_version());
        let text = self.artifact_version_text(room_id, artifact_id, version)?;
        let workspace = PathBuf::from(&room.room.workspace);
        if !workspace.is_dir() {
            bail!("рабочая папка проекта недоступна");
        }
        let results = workspace.join("results");
        std::fs::create_dir_all(&results)?;
        let base = export_name(&artifact.title, artifact.kind);
        let name = if replace {
            write_atomic(&results, &base, text.as_bytes())?;
            base
        } else {
            free_name(&results, &base, text.as_bytes())?
        };
        artifact.exported_to = Some(format!("results/{name}"));
        write_meta(&dir, &artifact)?;
        Ok(format!("results/{name}"))
    }
}

fn validate_text(text: &str) -> anyhow::Result<()> {
    if text.trim().is_empty() {
        bail!("результат пуст");
    }
    if text.len() > MAX_TEXT_BYTES {
        bail!("результат больше {} КиБ", MAX_TEXT_BYTES / 1024);
    }
    Ok(())
}

fn free_name(dir: &Path, base: &str, bytes: &[u8]) -> anyhow::Result<String> {
    let stem = Path::new(base).file_stem().map(|value| value.to_string_lossy().into_owned()).unwrap_or_else(|| "результат".into());
    let extension = Path::new(base).extension().map(|value| value.to_string_lossy().into_owned()).unwrap_or_default();
    for attempt in 0..1000 {
        let name = if attempt == 0 {
            base.to_owned()
        } else {
            format!("{stem} ({attempt}).{extension}")
        };
        let target = dir.join(&name);
        match OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                return Ok(name);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    bail!("не удалось подобрать свободное имя для экспорта")
}

fn write_version(dir: &Path, version: u32, kind: ArtifactKind, text: &str) -> anyhow::Result<ArtifactVersion> {
    let file = format!("v{version}.{}", kind.extension());
    write_atomic(dir, &file, text.as_bytes())?;
    Ok(ArtifactVersion {
        version,
        created: Utc::now(),
        file,
        bytes: text.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn hub(dir: &Path) -> anyhow::Result<std::sync::Arc<Hub>> {
        Hub::new(Config::default(), dir)
    }

    #[test]
    fn versions_are_kept_and_exported_to_project() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-artifacts-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Результаты", &workspace.to_string_lossy())?;

        let artifact = hub.create_artifact(&room.id, "Отчёт: рынок / 2026", "md", "# Отчёт\n\nПервый вариант")?;
        assert_eq!(artifact.latest_version(), 1);
        let updated = hub.add_artifact_version(&room.id, &artifact.id, "# Отчёт\n\nВторой вариант")?;
        assert_eq!(updated.latest_version(), 2);
        assert_eq!(updated.versions.len(), 2);

        assert_eq!(hub.artifact_version_text(&room.id, &artifact.id, 1)?, "# Отчёт\n\nПервый вариант");
        assert_eq!(hub.artifact_version_text(&room.id, &artifact.id, 2)?, "# Отчёт\n\nВторой вариант");

        let path = hub.export_artifact(&room.id, &artifact.id, Some(2))?;
        assert_eq!(path, "results/Отчёт- рынок - 2026.md");
        let exported = std::fs::read_to_string(workspace.join(&path))?;
        assert!(exported.contains("Второй вариант"), "экспортируется выбранная версия: {exported}");

        let listed = hub.artifacts(&room.id)?;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].exported_to.as_deref(), Some(path.as_str()));

        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn export_does_not_overwrite_existing_file() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-artifacts-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Результаты", &workspace.to_string_lossy())?;
        let artifact = hub.create_artifact(&room.id, "Отчёт", "md", "первый вариант")?;
        let first = hub.export_artifact(&room.id, &artifact.id, None)?;
        std::fs::write(workspace.join("results/Отчёт.md"), "мой файл")?;
        let second = hub.export_artifact(&room.id, &artifact.id, None)?;
        assert_ne!(first, second, "второй экспорт получает свободное имя");
        assert_eq!(std::fs::read_to_string(workspace.join("results/Отчёт.md"))?, "мой файл", "одноимённый файл не затёрт");
        assert!(workspace.join(&second).exists());
        // Замена выполняется только по явному запросу.
        let replaced = hub.export_artifact_with(&room.id, &artifact.id, None, true)?;
        assert_eq!(replaced, "results/Отчёт.md");
        assert_eq!(std::fs::read_to_string(workspace.join(replaced))?, "первый вариант");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn concurrent_saves_create_distinct_versions() -> anyhow::Result<()> {
        use std::sync::Arc as Shared;
        let dir = std::env::temp_dir().join(format!("mecode-artifacts-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Результаты", &workspace.to_string_lossy())?;
        let artifact = hub.create_artifact(&room.id, "Таблица", "csv", "a,b\n1,2")?;
        let shared = Shared::new(hub);
        let mut workers = Vec::new();
        for index in 0..4 {
            let hub = shared.clone();
            let room_id = room.id.clone();
            let artifact_id = artifact.id.clone();
            workers.push(std::thread::spawn(move || {
                hub.add_artifact_version(&room_id, &artifact_id, &format!("a,b\n{index},{index}"))
            }));
        }
        for worker in workers {
            worker.join().unwrap()?;
        }
        let listed = shared.artifacts(&room.id)?;
        assert_eq!(listed[0].versions.len(), 5, "первая версия и четыре сохранения: {listed:?}");
        assert_eq!(listed[0].latest_version(), 5);
        let numbers: Vec<u32> = listed[0].versions.iter().map(|version| version.version).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5], "номера версий не повторяются");
        drop(shared);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn interrupted_meta_write_keeps_versions_readable() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-artifacts-{}", uuid::Uuid::new_v4()));
        let workspace = dir.join("project");
        std::fs::create_dir_all(&workspace)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Результаты", &workspace.to_string_lossy())?;
        let artifact = hub.create_artifact(&room.id, "Отчёт", "md", "первый")?;
        let artifact_dir = dir.join("artifacts").join(&room.id).join(&artifact.id);
        std::fs::write(artifact_dir.join("v2.md"), "второй без meta")?;
        let listed = hub.artifacts(&room.id)?;
        assert_eq!(listed[0].versions.len(), 2, "файл версии восстановлен в истории: {listed:?}");
        assert_eq!(hub.artifact_version_text(&room.id, &artifact.id, 2)?, "второй без meta");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn deleting_room_removes_its_artifacts() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-artifacts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Результаты", &dir.to_string_lossy())?;
        hub.create_artifact(&room.id, "Отчёт", "md", "текст")?;
        let location = dir.join("artifacts").join(&room.id);
        assert!(location.exists(), "результат лежит в папке данных");
        hub.delete(&room.id)?;
        assert!(!location.exists(), "удаление чата убирает его результаты");
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn rejects_unknown_version_and_foreign_room() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-artifacts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let hub = hub(&dir)?;
        let room = hub.create_room("Результаты", &dir.to_string_lossy())?;
        let artifact = hub.create_artifact(&room.id, "Таблица", "csv", "a,b\n1,2")?;
        assert!(hub.artifact_version_text(&room.id, &artifact.id, 9).is_err());
        assert!(hub.artifact_version_text("чужой-чат", &artifact.id, 1).is_err());
        assert!(hub.create_artifact(&room.id, "пустой", "md", "   ").is_err());
        assert!(hub.create_artifact(&room.id, "", "md", "текст").is_err());
        drop(hub);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
