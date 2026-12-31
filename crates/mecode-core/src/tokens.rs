//! Замеры токенов: консервативная оценка расхода контекста и журнал по ходам.
//!
//! Журнал позволяет сравнивать одинаковые задачи до и после сжатия контекста:
//! каждая запись хранит оценку запроса и ответа, измерение провайдера и пометку «ход после сжатия».

use std::io::{BufRead, BufReader, Write};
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

/// Сколько токенов займёт столько символов у этого агента. Отношение измерено разницей настоящих запросов
/// с русским текстом и кодом по 12 000 символов: у Claude (Haiku 5.5, Sonnet 5.6) 2,46 и 2,52, у Codex (Luna) 3,72 и 4,13.
pub fn tokens_of(agent: AgentId, chars: u64) -> u64 {
    let tenths = match agent {
        AgentId::Claude => 25,
        AgentId::Codex => 39,
        _ => 30,
    };
    (chars * 10).div_ceil(tenths)
}

/// Точный расход одной модели в ходе (из `modelUsage` провайдера).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub model: String,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
}

impl ModelUsage {
    pub fn total_input(&self) -> u64 {
        self.input_tokens.saturating_add(self.cache_read_tokens).saturating_add(self.cache_write_tokens)
    }

    pub fn total(&self) -> u64 {
        self.total_input().saturating_add(self.output_tokens)
    }
}

/// Точный usage хода из финального события провайдера.
///
/// `input_tokens` — только некэшированный вход, как его считает API; кэш хранится
/// отдельно, поэтому сумма «вход + кэш» не удваивает токены.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// Фактически использованная модель (самая крупная в ходе).
    pub model: Option<String>,
    pub models: Vec<ModelUsage>,
}

impl TurnUsage {
    /// Итоговый вход: некэшированный вход плюс запись и чтение кэша.
    pub fn total_input(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.cache_read_tokens)
            .saturating_add(self.cache_write_tokens)
    }

    /// Ход из нескольких ответов: провайдер называет расход каждого отдельно.
    pub fn add(&mut self, other: Self) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
        self.model = other.model.or(self.model.take());
        for usage in other.models {
            match self.models.iter_mut().find(|m| m.model == usage.model) {
                Some(known) => {
                    known.input_tokens += usage.input_tokens;
                    known.output_tokens += usage.output_tokens;
                    known.cache_read_tokens += usage.cache_read_tokens;
                    known.cache_write_tokens += usage.cache_write_tokens;
                }
                None => self.models.push(usage),
            }
        }
    }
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
    /// ID профиля API-провайдера (`acp-<uuid>`), если ход шёл через профиль.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Отображаемое имя провайдера на момент хода (например, «Entrim»).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Фактически использованная модель из usage провайдера. Для старых записей отсутствует.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Точный некэшированный вход из usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_tokens: Option<u64>,
    /// `true` — числа взяты из usage провайдера, `false` — текстовая оценка.
    #[serde(default)]
    pub exact: bool,
    /// Символов в запросе без экономии Mecode и в отправленном. Самого текста здесь нет.
    #[serde(default, alias = "codex_prompt_chars", skip_serializing_if = "Option::is_none")]
    pub prompt_chars: Option<[u64; 2]>,
    /// Разбивка по моделям, если провайдер её сообщил.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelUsage>,
}

impl TokenUsage {
    /// Запись о запросе вне чата: расход известен от провайдера.
    pub(crate) fn measured(agent: AgentId, usage: &TurnUsage) -> Self {
        Self {
            ts: Utc::now(), room_id: String::new(), agent, prompt_tokens: 0, response_tokens: usage.output_tokens,
            context_used: None, window: None, after_compaction: false, profile: None, provider: None, model: usage.model.clone(),
            input_tokens: Some(usage.input_tokens), output_tokens: Some(usage.output_tokens),
            cache_read_tokens: Some(usage.cache_read_tokens), cache_write_tokens: Some(usage.cache_write_tokens),
            exact: true, prompt_chars: None, models: usage.models.clone(),
        }
    }

    /// Расход хода по моделям. Все суммы считаются из этого списка, поэтому доли моделей всегда дают целое.
    ///
    /// Claude Code поручает часть работы модели поменьше, и в общий usage хода её токены не входят:
    /// они есть только в разбивке. Когда разбивки нет или она не про этот ход, верим usage.
    pub fn by_model(&self) -> Vec<ModelUsage> {
        let turn = ModelUsage {
            model: self.model.clone().unwrap_or_default(),
            input_tokens: self.input_tokens.unwrap_or(self.prompt_tokens),
            output_tokens: self.output_tokens.unwrap_or(self.response_tokens),
            cache_read_tokens: self.cache_read_tokens.unwrap_or(0),
            cache_write_tokens: self.cache_write_tokens.unwrap_or(0),
        };
        let main = self.models.iter().find(|m| m.model == turn.model).map_or(0, ModelUsage::total);
        let known = self.models.iter().fold(0u64, |sum, m| sum.saturating_add(m.total()));
        // Главная модель крупнее самого хода: CLI прислал сумму за весь сеанс, а не прирост.
        if known < turn.total() || main > turn.total() { vec![turn] } else { self.models.clone() }
    }

    /// Вход для сумм: точный (вход + кэш) либо оценка по тексту.
    pub fn total_input(&self) -> u64 {
        self.by_model().iter().fold(0, |sum, m| sum.saturating_add(m.total_input()))
    }

    /// Выход для сумм: точный либо оценка.
    pub fn total_output(&self) -> u64 {
        self.by_model().iter().fold(0, |sum, m| sum.saturating_add(m.output_tokens))
    }

    pub fn cached_tokens(&self) -> u64 {
        self.by_model().iter().fold(0, |sum, m| sum.saturating_add(m.cache_read_tokens))
    }
}

/// Суммы по группе ходов с разделением точных и оценочных записей.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub turns: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// Ходы без точного usage: их токены — текстовая оценка.
    pub estimated_turns: usize,
}

impl UsageTotals {
    pub fn total(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    pub fn add(&mut self, usage: &TokenUsage) {
        self.add_models(&usage.by_model(), usage.exact);
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        self.turns += other.turns;
        self.estimated_turns += other.estimated_turns;
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(other.cache_read_tokens);
        self.cache_write_tokens = self.cache_write_tokens.saturating_add(other.cache_write_tokens);
    }

    pub(crate) fn add_models(&mut self, models: &[ModelUsage], exact: bool) {
        self.turns += 1;
        self.estimated_turns += usize::from(!exact);
        for model in models {
            self.input_tokens = self.input_tokens.saturating_add(model.total_input());
            self.output_tokens = self.output_tokens.saturating_add(model.output_tokens);
            self.cache_read_tokens = self.cache_read_tokens.saturating_add(model.cache_read_tokens);
            self.cache_write_tokens = self.cache_write_tokens.saturating_add(model.cache_write_tokens);
        }
    }
}

pub fn summarize<'a>(entries: impl IntoIterator<Item = &'a TokenUsage>) -> UsageTotals {
    let mut totals = UsageTotals::default();
    for entry in entries {
        totals.add(entry);
    }
    totals
}

/// Учтённый локально расход по профилю: используется панелью лимитов.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountedUsage {
    pub turns: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub estimated_turns: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<DateTime<Utc>>,
}

impl AccountedUsage {
    pub fn from_entries<'a>(entries: impl IntoIterator<Item = &'a TokenUsage>) -> Self {
        let mut total = Self::default();
        for entry in entries { total.add(entry); }
        total
    }

    fn add(&mut self, entry: &TokenUsage) {
        let usage = summarize([entry]);
        self.turns += 1;
        self.input_tokens = self.input_tokens.saturating_add(usage.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(usage.output_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(usage.cache_read_tokens);
        self.cache_write_tokens = self.cache_write_tokens.saturating_add(usage.cache_write_tokens);
        self.estimated_turns += usage.estimated_turns;
        self.last_at = self.last_at.max(Some(entry.ts));
    }

    pub fn is_empty(&self) -> bool {
        self.turns == 0
    }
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

// Разбираем по одной строке: оборванная запись не скрывает остальные ходы.
pub(crate) fn entries(path: &Path) -> impl Iterator<Item = TokenUsage> {
    std::fs::File::open(path).into_iter()
        .flat_map(|file| BufReader::new(file).split(b'\n').map_while(Result::ok))
        .filter_map(|line| serde_json::from_slice(&line).ok())
}

/// Ограниченный хвост журнала, новые записи первыми.
pub fn read_usage(path: &Path, room_id: Option<&str>, limit: usize) -> Vec<TokenUsage> {
    report(path, room_id, limit.max(1)).0
}

/// Сравнение по всей истории и ограниченный хвост берутся из одного снимка.
pub(crate) fn report(path: &Path, room_id: Option<&str>, limit: usize) -> (Vec<TokenUsage>, TokenComparison) {
    let mut out = std::collections::VecDeque::new();
    let mut comparison = TokenComparison::default();
    for entry in entries(path).filter(|e| room_id.is_none_or(|id| e.room_id == id)) {
        comparison.add(&entry);
        if limit == 0 { continue; }
        if out.len() == limit { out.pop_front(); }
        out.push_back(entry);
    }
    out.make_contiguous().reverse();
    (out.into(), comparison)
}

/// Один проход для всех запрошенных профилей, включая старые записи без profile.
pub(crate) fn by_profile<'a>(path: &Path, ids: impl Iterator<Item = &'a str>)
    -> std::collections::HashMap<&'a str, AccountedUsage>
{
    let mut result: std::collections::HashMap<_, _> = ids.map(|id| (id, AccountedUsage::default())).collect();
    for entry in entries(path) {
        let agent = entry.agent.name();
        let profile = entry.profile.as_deref().filter(|id| *id != agent);
        for id in std::iter::once(agent.as_str()).chain(profile) {
            if let Some(total) = result.get_mut(id) { total.add(&entry); }
        }
    }
    result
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
        self.prompt_tokens = self.prompt_tokens.saturating_add(usage.prompt_tokens);
        self.response_tokens = self.response_tokens.saturating_add(usage.response_tokens);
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

impl TokenComparison {
    fn add(&mut self, usage: &TokenUsage) {
        let totals = if usage.after_compaction { &mut self.after } else { &mut self.before };
        totals.add(usage);
    }
}

/// Сводит журнал в две группы по пометке `after_compaction`.
pub fn compare_compaction(entries: &[TokenUsage]) -> TokenComparison {
    let mut comparison = TokenComparison::default();
    for usage in entries {
        comparison.add(usage);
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
            profile: None,
            provider: None,
            model: None,
            input_tokens: None,
            output_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            exact: false,
            prompt_chars: None,
            models: Vec::new(),
        }
    }

    fn exact(model: &str, input: u64, output: u64, cache_read: u64, cache_write: u64) -> TokenUsage {
        TokenUsage {
            ts: Utc::now(),
            room_id: "one".into(),
            agent: AgentId::AcpProfile(uuid::Uuid::nil()),
            prompt_tokens: 999_999,
            response_tokens: 999_999,
            context_used: None,
            window: None,
            after_compaction: false,
            profile: Some("acp-00000000-0000-0000-0000-000000000000".into()),
            provider: Some("Entrim".into()),
            model: Some(model.into()),
            input_tokens: Some(input),
            output_tokens: Some(output),
            cache_read_tokens: Some(cache_read),
            cache_write_tokens: Some(cache_write),
            exact: true,
            prompt_chars: None,
            models: vec![ModelUsage {
                model: model.into(),
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: cache_read,
                cache_write_tokens: cache_write,
            }],
        }
    }

    #[test]
    fn exact_usage_beats_estimate_and_cache_is_not_double_counted() {
        let entry = exact("deepseek-ai/DeepSeek-V4.1-Flash-1017", 1200, 42, 500, 300);
        // Вход = 1200 некэшированных + 500 чтения + 300 записи кэша; оценка не используется.
        assert_eq!(entry.total_input(), 2000);
        assert_eq!(entry.total_output(), 42);
        assert_eq!(entry.cached_tokens(), 500);
        let totals = summarize([&entry]);
        assert_eq!(totals.turns, 1);
        assert_eq!(totals.input_tokens, 2000);
        assert_eq!(totals.output_tokens, 42);
        assert_eq!(totals.cache_read_tokens, 500);
        assert_eq!(totals.estimated_turns, 0);
    }

    #[test]
    fn old_entries_stay_estimates_without_invented_model() {
        let entry = usage(300, false);
        assert_eq!(entry.total_input(), 300);
        assert_eq!(entry.total_output(), 5);
        assert!(entry.model.is_none());
        assert!(entry.provider.is_none());
        assert!(entry.profile.is_none());
        let totals = summarize([&entry]);
        assert_eq!(totals.estimated_turns, 1);
    }

    #[test]
    fn accounted_usage_sums_only_matching_profile_and_keeps_last_turn() {
        let mut a = exact("model-a", 100, 10, 20, 5);
        a.ts = Utc::now() - chrono::Duration::hours(3);
        let mut b = exact("model-b", 50, 8, 0, 0);
        b.ts = Utc::now();
        let accounted = AccountedUsage::from_entries([&a, &b]);
        assert_eq!(accounted.turns, 2);
        assert_eq!(accounted.input_tokens, 175);
        assert_eq!(accounted.output_tokens, 18);
        assert_eq!(accounted.cache_read_tokens, 20);
        assert_eq!(accounted.last_at, Some(b.ts));
    }

    #[test]
    fn legacy_json_without_usage_fields_still_reads() {
        let line = r#"{"ts":"2026-01-02T03:04:05Z","room_id":"r","agent":"claude","prompt_tokens":12,"response_tokens":3,"context_used":null,"window":null,"after_compaction":false}"#;
        let entry: TokenUsage = serde_json::from_str(line).expect("старый формат читается");
        assert!(!entry.exact);
        assert_eq!(entry.total_input(), 12);
        assert!(entry.model.is_none());
        assert!(entry.models.is_empty());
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
    fn streaming_usage_preserves_order_and_counts_each_profile_once() -> anyhow::Result<()> {
        let path = std::env::temp_dir().join(format!("mecode-{}.jsonl", uuid::Uuid::new_v4()));
        let mut row = usage(12, false);
        row.agent = AgentId::Claude;
        row.profile = None;
        append_usage(&path, &row);
        std::fs::OpenOptions::new().append(true).open(&path)?.write_all(b"{bad\n\xff\n")?;
        row.profile = Some("claude".into());
        row.prompt_tokens = 13;
        append_usage(&path, &row);
        row.profile = Some("second".into());
        row.prompt_tokens = 14;
        append_usage(&path, &row);
        let (tail, comparison) = report(&path, None, 2);
        assert_eq!(comparison.before.turns, 3);
        assert_eq!((tail[0].prompt_tokens, tail[1].prompt_tokens), (14, 13));
        let totals = by_profile(&path, ["claude", "second", "empty"].into_iter());
        assert_eq!(totals["claude"].turns, 3);
        assert_eq!(totals["second"].turns, 1);
        assert!(totals["empty"].is_empty());
        std::fs::remove_file(path)?;
        Ok(())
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
                    profile: None,
                    provider: None,
                    model: None,
                    input_tokens: None,
                    output_tokens: None,
                    cache_read_tokens: None,
                    cache_write_tokens: None,
                    exact: false,
                    prompt_chars: None,
                    models: Vec::new(),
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
