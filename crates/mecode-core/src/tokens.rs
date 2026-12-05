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

/// Суммы по группе ходов.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TokenTotals {
    pub turns: usize,
    pub prompt_tokens: u64,
    pub response_tokens: u64,
}

impl TokenTotals {
    /// Средняя оценка запроса на ход. Округление вверх: консервативнее для бюджета.
    pub fn average_prompt_tokens(&self) -> u64 {
        if self.turns == 0 { 0 } else { self.prompt_tokens.div_ceil(self.turns as u64) }
    }

    fn add(&mut self, usage: &TokenUsage) {
        self.turns += 1;
        self.prompt_tokens += usage.prompt_tokens;
        self.response_tokens += usage.response_tokens;
    }
}

/// Сравнение одинаковых задач до и после сжатия контекста.
///
/// Используется интерфейсом, чтобы показать эффект сжатия: средняя оценка запроса
/// на ход до и после границы сводки, а также точная заполненность контекста провайдером.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TokenComparison {
    pub before: TokenTotals,
    pub after: TokenTotals,
}

/// Сводит журнал в две группы по пометке `after_compaction`.
pub fn compare_compaction(entries: &[TokenUsage]) -> TokenComparison {
    let mut comparison = TokenComparison::default();
    for usage in entries {
        if usage.after_compaction {
            comparison.after.add(usage);
        } else {
            comparison.before.add(usage);
        }
    }
    comparison
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(prompt_tokens: u64, after_compaction: bool) -> TokenUsage {
        TokenUsage {
            ts: Utc::now(),
            room_id: "one".into(),
            agent: AgentId::Claude,
            prompt_tokens,
            response_tokens: 5,
            context_used: None,
            window: None,
            after_compaction,
        }
    }

    #[test]
    fn comparison_splits_turns_by_compaction_and_averages() {
        let entries = [usage(900, false), usage(300, false), usage(120, true)];
        let comparison = compare_compaction(&entries);
        assert_eq!(comparison.before.turns, 2);
        assert_eq!(comparison.before.prompt_tokens, 1200);
        assert_eq!(comparison.before.average_prompt_tokens(), 600);
        assert_eq!(comparison.after.turns, 1);
        assert_eq!(comparison.after.average_prompt_tokens(), 120);
    }

    #[test]
    fn comparison_of_empty_log_is_zeroed() {
        let comparison = compare_compaction(&[]);
        assert_eq!(comparison.before.turns, 0);
        assert_eq!(comparison.before.average_prompt_tokens(), 0);
        assert_eq!(comparison.after.average_prompt_tokens(), 0);
    }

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
