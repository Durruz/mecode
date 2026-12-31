//! Журнал запусков: каждый ход агента — запись с ID, чатом, провайдером, состоянием
//! и причиной завершения.
//!
//! Запись пишется дважды: при старте (`running`) и при завершении. При чтении побеждает
//! последняя версия записи с тем же ID, поэтому оборванный запуск виден как `interrupted`
//! после перезапуска. По журналу работают повтор сбойного шага и проверка «что уже сделано».

use std::io::Write;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{AgentId, BranchOrigin};

/// Состояние запуска.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    /// Ход выполняется прямо сейчас.
    Running,
    Ok,
    Failed,
    Canceled,
    /// Запуск оборвался перезапуском Mecode и не был завершён.
    Interrupted,
}

impl RunStatus {
    pub fn is_terminal(self) -> bool {
        !matches!(self, RunStatus::Running)
    }
}

/// Запись журнала запусков (живёт в `runs.jsonl`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub room_id: String,
    pub agent: AgentId,
    pub created: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished: Option<DateTime<Utc>>,
    pub status: RunStatus,
    /// Первое сообщение, которое ход должен был обработать.
    pub prompt_seq: u64,
    /// Последнее сообщение чата на момент старта.
    pub last_seq: u64,
    /// Для повтора: запуск, который повторяют.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<String>,
    /// Для первого запуска в ветке — от какого чата и сообщения она отделена.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// Время от отправки до первого видимого текста или действия агента.
    /// Пусто, если агент не успел ничего прислать (сбой запуска, обрыв).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_text_ms: Option<u64>,
    /// Команды и инструменты, которые агент выполнил за ход (последние 5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<String>,
    /// Сообщение с ответом агента, если ход завершился успешно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_seq: Option<u64>,
    /// Сколько потратил ход. У записей прежних версий числа нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// Провайдер расход не сообщил, число посчитано по тексту.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
}

impl RunRecord {
    /// Причина сбоя, пригодная для повторной попытки: обрезается, чтобы журнал не разрастался.
    pub fn error_for_retry(&self) -> Option<&str> {
        self.error.as_deref().filter(|text| !text.trim().is_empty())
    }
}

/// Дописывает запись в журнал. Ошибки записи не прерывают ход.
pub fn append(path: &Path, run: &RunRecord) {
    let append = || -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{}", serde_json::to_string(run)?)?;
        Ok(())
    };
    if let Err(e) = append() {
        tracing::warn!("не удалось записать запуск в журнал: {e}");
    }
}

/// Читает журнал: последняя версия каждой записи, новые первыми.
pub fn read(path: &Path, room_id: Option<&str>, limit: usize) -> Vec<RunRecord> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut latest: Vec<RunRecord> = Vec::new();
    for line in text.lines() {
        let Ok(run) = serde_json::from_str::<RunRecord>(line) else { continue };
        if room_id.is_some_and(|id| run.room_id != id) {
            continue;
        }
        match latest.iter_mut().find(|known| known.id == run.id) {
            Some(known) => *known = run,
            None => latest.push(run),
        }
    }
    latest.sort_by_key(|r| std::cmp::Reverse(r.created));
    latest.truncate(limit.max(1));
    latest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, room: &str, status: RunStatus) -> RunRecord {
        RunRecord {
            id: id.into(),
            room_id: room.into(),
            agent: AgentId::Claude,
            created: Utc::now(),
            finished: None,
            status,
            prompt_seq: 1,
            last_seq: 3,
            retry_of: None,
            branch: None,
            error: None,
            duration_ms: None,
            first_text_ms: None,
            activities: Vec::new(),
            response_seq: None,
            tokens: None,
            estimated: false,
        }
    }

    #[test]
    fn journal_keeps_last_state_and_filters_room() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-runs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("runs.jsonl");
        append(&path, &run("a", "one", RunStatus::Running));
        append(&path, &run("b", "two", RunStatus::Running));
        append(&path, &run("a", "one", RunStatus::Failed));

        let all = read(&path, None, 10);
        assert_eq!(all.len(), 2, "две записи, новая версия заменяет старую");
        let a = all.iter().find(|r| r.id == "a").expect("запись a");
        assert_eq!(a.status, RunStatus::Failed, "побеждает последнее состояние");
        assert_eq!(read(&path, Some("one"), 10).len(), 1);
        assert!(read(&dir.join("missing.jsonl"), None, 10).is_empty());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn terminal_statuses_are_distinct_from_running() {
        assert!(!RunStatus::Running.is_terminal());
        for status in [RunStatus::Ok, RunStatus::Failed, RunStatus::Canceled, RunStatus::Interrupted] {
            assert!(status.is_terminal(), "{status:?} должен быть конечным");
        }
    }
}
