//! Daily aggregates. The client supplies local midnights (epoch ms), including DST changes.
use crate::tokens::{TokenUsage, UsageTotals};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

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
    pub estimated: bool,
}

impl Provider {
    fn add(&mut self, model: &str, tokens: u64, estimated: bool) {
        if tokens == 0 {
            return;
        }
        let value = self.models.entry(model.into()).or_default();
        value.tokens = value.tokens.saturating_add(tokens);
        value.estimated |= estimated;
    }
}

fn aggregate(rows: impl Iterator<Item = TokenUsage>, edges: &[i64]) -> Vec<Day> {
    let mut days: Vec<Day> = (1..edges.len()).map(|_| Day::default()).collect();
    for row in rows {
        let ts = row.ts.timestamp_millis();
        if ts < edges[0] || ts >= edges[days.len()] {
            continue;
        }
        let index = edges.partition_point(|edge| *edge <= ts) - 1;
        let id = row.profile.clone().unwrap_or_else(|| row.agent.name());
        let group = days[index].providers.entry(id).or_default();
        group.usage.add(&row);
        if row.models.is_empty() {
            group.add(
                row.model.as_deref().unwrap_or_default(),
                row.total_input().saturating_add(row.total_output()),
                !row.exact,
            );
        } else {
            for m in &row.models {
                let total = m
                    .input_tokens
                    .saturating_add(m.cache_read_tokens)
                    .saturating_add(m.cache_write_tokens)
                    .saturating_add(m.output_tokens);
                group.add(&m.model, total, !row.exact);
            }
        }
        if row.provider.is_some() {
            group.label = row.provider;
        }
    }
    days
}

pub fn daily(path: &Path, edges: &[i64]) -> anyhow::Result<Vec<Day>> {
    anyhow::ensure!(
        matches!(edges.len(), 8 | 31 | 91)
            && edges.windows(2).all(|pair| {
                (20 * 3600000..=28 * 3600000).contains(&pair[1].saturating_sub(pair[0]))
            }),
        "Некорректный диапазон календарных дней"
    );
    Ok(aggregate(crate::tokens::entries(path), edges))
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
        let days = aggregate(std::iter::once(r), &[0, 20]);
        let p = &days[0].providers["x"];
        assert_eq!(
            (p.usage.turns, p.usage.total(), p.usage.cache_read_tokens),
            (1, 18, 7)
        );
        assert_eq!((p.models["a"].tokens, p.models["b"].tokens), (15, 3));
    }
    #[test]
    fn malformed_period_rejected_before_io() {
        for edges in [&[][..], &[0; 8], &[i64::MAX; 91]] {
            assert!(daily(Path::new("."), edges).is_err());
        }
    }
}
