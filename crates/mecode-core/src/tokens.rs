//! Замеры токенов: консервативная оценка расхода контекста и журнал по ходам.
//!
//! Журнал позволяет сравнивать одинаковые задачи до и после сжатия контекста:
//! каждая запись хранит оценку запроса и ответа, измерение провайдера и пометку «ход после сжатия».

use std::io::Write;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::AgentId;

/// Консервативная оценка числа токенов по длине текста: около трёх символов на токен
/// для смешанного русского и английского текста.
pub fn estimate_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    chars.div_ceil(3)
}

/// Запись журнала расхода токенов на один ход агента.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenUsage {
    pub ts: DateTime<Utc>,
    pub room_id: String,
    pub agent: AgentId,
    /// Оценка по тексту: системный промпт вместе с проектными заметками и новые сообщения.
    pub prompt_tokens: u64,
    /// Оценка по тексту ответа агента.
    pub response_tokens: u64,
    /// Точное измерение заполненности контекста провайдером, если он его сообщил.
    pub context_used: Option<u64>,
    pub window: Option<u64>,
    /// Ход выполнялся после сжатия контекста.
    pub after_compaction: bool,
}

/// Дописывает запись в `tokens.jsonl`. Ошибки записи не прерывают ход.
pub fn append_usage(path: &Path, usage: &TokenUsage) {
    let append = || -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{}", serde_json::to_string(usage)?)?;
        Ok(())
    };
    if let Err(e) = append() {
        tracing::warn!("не удалось записать замер токенов: {e}");
    }
}

/// Читает журнал: записи по чату (или все), новые первыми, не больше `limit`.
pub fn read_usage(path: &Path, room_id: Option<&str>, limit: usize) -> Vec<TokenUsage> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut out: Vec<TokenUsage> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<TokenUsage>(line).ok())
        .filter(|usage| room_id.is_none_or(|id| usage.room_id == id))
        .collect();
    out.reverse();
    out.truncate(limit.max(1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_conservative_for_short_and_long_text() {
        assert!(estimate_tokens("") == 0);
        // 10 символов — минимум оценки для короткого текста.
        assert_eq!(estimate_tokens("0123456789"), 4);
        let long = "а".repeat(3000);
        assert_eq!(estimate_tokens(&long), 1000);
    }

    #[test]
    fn usage_log_round_trip_filters_by_room() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-tokens-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("tokens.jsonl");
        for room in ["one", "two", "one"] {
            append_usage(
                &path,
                &TokenUsage {
                    ts: Utc::now(),
                    room_id: room.into(),
                    agent: AgentId::Claude,
                    prompt_tokens: 10,
                    response_tokens: 5,
                    context_used: None,
                    window: None,
                    after_compaction: false,
                },
            );
        }
        assert_eq!(read_usage(&path, Some("one"), 10).len(), 2);
        assert_eq!(read_usage(&path, None, 2).len(), 2, "новые записи первыми");
        assert_eq!(read_usage(&dir.join("missing.jsonl"), None, 10).len(), 0);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
