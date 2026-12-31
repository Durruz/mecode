//! Daily aggregates. The client supplies local midnights (epoch ms), including DST changes.
use crate::tokens::{TokenUsage, UsageTotals};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

mod expenses;
mod report;
pub use expenses::{ExpenseRequest, Expenses};
pub use report::{Report, ReportRequest};

#[derive(Default, Serialize)]
pub struct Day {
    pub providers: BTreeMap<String, Provider>,
}

#[derive(Default, Serialize)]
pub struct Provider {
    pub label: Option<String>,
    pub usage: UsageTotals,
    pub models: BTreeMap<String, Model>,
}

#[derive(Default, Serialize)]
pub struct Model {
    pub tokens: u64,
    /// Часть tokens, прочитанная из кэша: она стоит намного дешевле нового текста.
    pub cached: u64,
    /// Ответы, которые дала сама модель, и чужие ответы, где она была помощником.
    pub turns: usize,
    pub helped: usize,
    pub estimated: bool,
}

impl Provider {
    fn add(&mut self, usage: crate::tokens::ModelUsage, main: bool, estimated: bool) {
        if usage.total() == 0 {
            return;
        }
        let tokens = usage.total();
        let value = self.models.entry(usage.model).or_default();
        value.tokens = value.tokens.saturating_add(tokens);
        value.cached = value.cached.saturating_add(usage.cache_read_tokens);
        *(if main { &mut value.turns } else { &mut value.helped }) += 1;
        value.estimated |= estimated;
    }
}

fn aggregate(rows: impl Iterator<Item = TokenUsage>, edges: &[i64], by_model: bool) -> Vec<Day> {
    let mut days: Vec<Day> = (1..edges.len()).map(|_| Day::default()).collect();
    for row in rows {
        let ts = row.ts.timestamp_millis();
        if ts < edges[0] || ts >= edges[days.len()] {
            continue;
        }
        let index = edges.partition_point(|edge| *edge <= ts) - 1;
        let models = row.by_model();
        let id = row.profile.unwrap_or_else(|| row.agent.name());
        let group = days[index].providers.entry(id).or_default();
        group.usage.add_models(&models, row.exact);
        if row.provider.is_some() {
            group.label = row.provider;
        }
        // Виджеты и расходы учитывают помощников в сумме, но им не нужны ряды моделей.
        if by_model {
            let main = row.model.or_else(|| models.iter().max_by_key(|m| m.total()).map(|m| m.model.clone())).unwrap_or_default();
            for usage in models {
                let own = usage.model == main;
                group.add(usage, own, !row.exact);
            }
        }
    }
    days
}

fn validate(edges: &[i64], allow_today: bool) -> anyhow::Result<()> {
    anyhow::ensure!(
        (matches!(edges.len(), 8 | 31 | 91) || (allow_today && edges.len() == 2))
            && edges.windows(2).all(|pair| {
                (20 * 3600000..=28 * 3600000).contains(&pair[1].saturating_sub(pair[0]))
            }),
        "Некорректный диапазон календарных дней"
    );
    Ok(())
}

pub fn daily(path: &Path, edges: &[i64]) -> anyhow::Result<Vec<Day>> {
    validate(edges, false)?;
    Ok(aggregate(crate::tokens::entries(path), edges, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(ms: i64) -> TokenUsage {
        serde_json::from_value(serde_json::json!({"ts":chrono::DateTime::from_timestamp_millis(ms).unwrap(),
            "agent":"claude","room_id":"qa","prompt_tokens":8,"response_tokens":2,"after_compaction":false})).unwrap()
    }
    #[test]
    fn local_midnights_dst_and_end_exclusive() {
        let hour = 3600000;
        let days = aggregate(
            [-1, 0, 23 * hour - 1, 23 * hour, 48 * hour]
                .into_iter()
                .map(row),
            &[0, 23 * hour, 48 * hour],
            true,
        );
        assert_eq!(days[0].providers["claude"].usage.estimated_turns, 2);
        assert_eq!(days[1].providers["claude"].models[""].tokens, 10);
    }
    #[test]
    fn one_turn_two_models_counts_cache_once() {
        let mut r = row(10);
        r.profile = Some("x".into());
        r.exact = true;
        r.input_tokens = Some(8);
        r.cache_read_tokens = Some(7);
        r.output_tokens = Some(3);
        r.models = serde_json::from_str(r#"[{"model":"a","input_tokens":8,"cache_read_tokens":7},{"model":"b","output_tokens":3}]"#).unwrap();
        let compact = aggregate(std::iter::once(r.clone()), &[0, 20], false);
        let days = aggregate(std::iter::once(r), &[0, 20], true);
        let p = &days[0].providers["x"];
        assert!(compact[0].providers["x"].models.is_empty());
        assert_eq!(compact[0].providers["x"].usage, p.usage);
        assert_eq!(
            (p.usage.turns, p.usage.total(), p.usage.cache_read_tokens),
            (1, 18, 7)
        );
        assert_eq!((p.models["a"].tokens, p.models["b"].tokens), (15, 3));
    }
    #[test]
    fn helper_model_is_part_of_the_total_and_session_sums_are_not() {
        // Числа из настоящего журнала: ход Opus, часть работы сделал Haiku, в usage его нет.
        let turn = |models: serde_json::Value| {
            let mut r = row(10);
            r.exact = true;
            r.model = Some("opus".into());
            (r.input_tokens, r.output_tokens) = (Some(6), Some(2597));
            (r.cache_read_tokens, r.cache_write_tokens) = (Some(486_370), Some(19_624));
            r.models = serde_json::from_value(models).unwrap();
            aggregate(std::iter::once(r), &[0, 20], true).remove(0).providers.remove("claude").unwrap()
        };
        let opus = serde_json::json!({"model":"opus","input_tokens":6,"output_tokens":2597,"cache_read_tokens":486_370,"cache_write_tokens":19_624});
        let p = turn(serde_json::json!([opus, {"model":"haiku","input_tokens":300,"output_tokens":34,"cache_read_tokens":160_000}]));
        assert_eq!((p.usage.total(), p.usage.cache_read_tokens), (668_931, 646_370));
        assert_eq!(p.usage.total(), p.models.values().map(|m| m.tokens).sum::<u64>());
        let (opus, haiku) = (&p.models["opus"], &p.models["haiku"]);
        assert_eq!((opus.turns, opus.helped, haiku.turns, haiku.helped), (1, 0, 0, 1));
        assert_eq!((haiku.tokens, haiku.cached), (160_334, 160_000));
        // Старый CLI присылает расход за весь сеанс: главная модель в нём больше самого хода.
        let p = turn(serde_json::json!([{"model":"opus","cache_read_tokens":9_000_000}, {"model":"haiku","input_tokens":50_000}]));
        assert_eq!((p.usage.total(), p.models.len(), p.models["opus"].tokens), (508_597, 1, 508_597));
    }
    #[test]
    fn malformed_period_rejected_before_io() {
        for edges in [&[][..], &[0; 8], &[i64::MAX; 91]] {
            assert!(daily(Path::new("."), edges).is_err());
        }
    }
}
