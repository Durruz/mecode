//! Результаты чата: Markdown и CSV с версиями и экспортом в папку проекта.
//!
//! Тексты версий живут в папке данных приложения, а экспорт кладёт выбранную
//! версию в `<рабочая папка>/results/`. Так результат можно открыть из проекта
//! даже после закрытия чата, а история версий не зависит от рабочего дерева.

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
    artifact.versions.sort_by_key(|version| version.version);
    Ok(artifact)
}

fn write_meta(dir: &Path, artifact: &Artifact) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let text = serde_json::to_string_pretty(artifact)?;
    std::fs::write(dir.join("meta.json"), text)?;
    Ok(())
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
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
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
        let room = self.room(room_id)?;
        if !valid_id(artifact_id) {
            bail!("неверный идентификатор результата");
        }
        let dir = artifact_dir(self, room_id, artifact_id);
        let mut artifact = read_meta(&dir)?;
        let version = version.unwrap_or_else(|| artifact.latest_version());
        let text = self.artifact_version_text(room_id, artifact_id, version)?;
        let workspace = PathBuf::from(&room.room.workspace);
        if !workspace.is_dir() {
            bail!("рабочая папка проекта недоступна");
        }
        let results = workspace.join("results");
        std::fs::create_dir_all(&results)?;
        let name = export_name(&artifact.title, artifact.kind);
        let target = results.join(&name);
        std::fs::write(&target, text)?;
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

fn write_version(dir: &Path, version: u32, kind: ArtifactKind, text: &str) -> anyhow::Result<ArtifactVersion> {
    std::fs::create_dir_all(dir)?;
    let file = format!("v{version}.{}", kind.extension());
    std::fs::write(dir.join(&file), text)?;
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
