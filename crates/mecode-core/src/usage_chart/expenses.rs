//! Расходы по профилям. Смена тарифа пересчитывает готовые строки без чтения журнала.
use super::{Day, UsageTotals, aggregate, validate};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeMap, path::Path};

#[derive(Deserialize)]
pub struct ExpenseRequest {
    source: Source,
    #[serde(default)]
    rates: BTreeMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Edges(Vec<i64>),
    Periods(Expenses),
}

pub type Expenses = BTreeMap<usize, Period>;

#[derive(Default, Deserialize, Serialize)]
pub struct Period {
    rows: Vec<Row>,
    #[serde(skip_deserializing)]
    total: u64,
    #[serde(skip_deserializing)]
    estimates: usize,
    #[serde(skip_deserializing)]
    priced: usize,
    #[serde(skip_deserializing)]
    cost: f64,
}

#[derive(Default, Deserialize, Serialize)]
struct Row {
    id: String,
    label: Option<String>,
    #[serde(flatten)]
    usage: UsageTotals,
    #[serde(skip_deserializing)]
    total: u64,
    #[serde(skip_deserializing)]
    amount: Option<f64>,
}

// Вход уже включает оба вида кэша. Нулевой тариф отличается от отсутствующего.
pub(super) fn charge(usage: &UsageTotals, prices: [f64; 4]) -> Option<f64> {
    if !prices.iter().all(|n| n.is_finite() && *n >= 0.0) {
        return None;
    }
    let [input, output, read, write] = prices;
    let cached = usage.cache_read_tokens.min(usage.input_tokens);
    let written = usage.cache_write_tokens.min(usage.input_tokens - cached);
    let raw = usage.input_tokens - cached - written;
    let amount = (raw as f64 * input
        + usage.output_tokens as f64 * output
        + cached as f64 * read
        + written as f64 * write)
        / 1_000_000.0;
    amount.is_finite().then_some(amount)
}

fn profile_charge(usage: &UsageTotals, rates: &serde_json::Value) -> Option<f64> {
    charge(usage, <[f64; 4]>::deserialize(rates).ok()?)
}

impl ExpenseRequest {
    pub fn read(self, path: &Path) -> anyhow::Result<Expenses> {
        let mut periods = match self.source {
            Source::Edges(edges) => {
                validate(&edges, false)?;
                anyhow::ensure!(edges.len() == 31, "Некорректный диапазон календарных дней");
                let days = aggregate(crate::tokens::entries(path), &edges, false);
                [1, 7, 30]
                    .map(|n| (n, period(&days[days.len() - n..])))
                    .into()
            }
            Source::Periods(periods) => periods,
        };
        for period in periods.values_mut() {
            for row in &mut period.rows {
                row.total = row.usage.total();
                period.total = period.total.saturating_add(row.total);
                period.estimates = period.estimates.saturating_add(row.usage.estimated_turns);
                row.amount = self
                    .rates
                    .get(&row.id)
                    .and_then(|rates| profile_charge(&row.usage, rates));
                if let Some(amount) = row.amount {
                    period.priced += 1;
                    period.cost += amount;
                }
            }
        }
        Ok(periods)
    }
}

fn period(days: &[Day]) -> Period {
    let mut result = Period::default();
    let mut positions = BTreeMap::new();
    for day in days {
        for (id, provider) in &day.providers {
            let pos = *positions.entry(id).or_insert_with(|| {
                result.rows.push(Row {
                    id: id.clone(),
                    ..Default::default()
                });
                result.rows.len() - 1
            });
            let row = &mut result.rows[pos];
            row.usage.merge(&provider.usage);
            if provider.label.as_ref().is_some_and(|s| !s.is_empty()) {
                row.label.clone_from(&provider.label);
            }
        }
    }
    result.rows.sort_by_key(|row| Reverse(row.usage.total()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn query(value: serde_json::Value) -> ExpenseRequest {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn calendar_periods_group_by_id_and_include_today() {
        let day = 86_400_000;
        let edges: Vec<_> = (0..=30)
            .map(|d: i64| d * day - if d >= 29 { 3_600_000 } else { 0 })
            .collect();
        let log = std::env::temp_dir().join(format!("mecode-{}.jsonl", uuid::Uuid::new_v4()));
        for (ts, id, n) in [
            (-1, "outside", 99),
            (edges[0], "a", 9),
            (edges[23] - 1, "a", 9),
            (edges[23], "b", 50),
            (edges[29] - 1, "a", 8),
            (edges[29], "a", 1),
            (edges[30] - 1, "a", 2),
            (edges[30], "outside", 99),
        ] {
            let entry = serde_json::from_value(json!({
                "ts": chrono::DateTime::from_timestamp_millis(ts).unwrap(), "room_id":"r",
                "agent":"claude", "provider":"Same", "profile":id, "prompt_tokens":n,
                "response_tokens":1, "after_compaction":false,
            }))
            .unwrap();
            crate::tokens::append_usage(&log, &entry);
        }
        let periods = query(json!({"source":{"edges":edges}, "rates":{"a":[0,0,0,0]}}))
            .read(&log)
            .unwrap();
        std::fs::remove_file(log).unwrap();
        let (today, week, month) = (&periods[&1], &periods[&7], &periods[&30]);
        assert_eq!((today.total, week.total, month.total), (5, 65, 85));
        assert_eq!(
            (today.estimates, week.estimates, month.estimates),
            (2, 4, 6)
        );
        assert_eq!((week.rows.len(), week.priced, week.cost), (2, 1, 0.0));
        assert_eq!(week.rows[0].id, "b");
        assert_eq!(week.rows[0].amount, None);
        assert_eq!(week.rows[1].amount, Some(0.0));
        assert_eq!(week.rows[1].usage.turns, 3);
    }

    #[test]
    fn repricing_ignores_old_totals_and_charges_cache_once() {
        let source = json!({"periods":{"1":{
            "total":999, "priced":4, "cost":42,
            "rows":[{"id":"a","turns":1,"estimated_turns":0,
                     "input_tokens":10,"output_tokens":2,"cache_read_tokens":3,
                     "cache_write_tokens":1,"amount":42}]
        }}});
        for (rates, cost) in [(json!([2, 10, 1, 3]), 38e-6), (json!([2, 10, 2, 2]), 40e-6)] {
            let report = query(json!({"source":source,"rates":{"a":rates}}))
                .read(Path::new("."))
                .unwrap();
            let period = &report[&1];
            assert_eq!((period.total, period.priced, period.cost), (12, 1, cost));
            let reset = query(json!({"source":{"periods":report}}))
                .read(Path::new("."))
                .unwrap();
            assert_eq!(
                (reset[&1].priced, reset[&1].cost, reset[&1].rows[0].amount),
                (0, 0., None)
            );
        }
    }

    #[test]
    fn compact_periods_match_daily_breakdown_with_helper_models() {
        let edges: Vec<_> = (0..=30).map(|d: i64| d * 86_400_000).collect();
        let log = std::env::temp_dir().join(format!("mecode-{}.jsonl", uuid::Uuid::new_v4()));
        for &ts in &edges[..30] {
            for id in ["a", "b", "c"] {
                let entry = serde_json::from_value(json!({
                    "ts": chrono::DateTime::from_timestamp_millis(ts).unwrap(), "room_id":"r",
                    "agent":"claude", "profile":id, "prompt_tokens":50,"response_tokens":10,
                    "after_compaction":false, "exact":true, "input_tokens":8, "output_tokens":2,
                    "model":"main", "models":[
                        {"model":"main","input_tokens":8,"output_tokens":2},
                        {"model":"helper","input_tokens":1,"cache_read_tokens":30,"cache_write_tokens":4},
                    ]
                })).unwrap();
                crate::tokens::append_usage(&log, &entry);
            }
        }
        let days = super::super::daily(&log, &edges).unwrap();
        let report = query(json!({"source":{"edges":edges}})).read(&log).unwrap();
        std::fs::remove_file(log).unwrap();
        for (&n, period) in &report {
            let total: u64 = days[30 - n..]
                .iter()
                .flat_map(|d| d.providers.values())
                .map(|p| p.usage.total())
                .sum();
            assert_eq!(period.total, total);
            assert_eq!(period.total, 3 * n as u64 * 45);
            assert_eq!(period.rows[0].usage.cache_write_tokens, 4 * n as u64);
        }
        let daily_bytes = serde_json::to_vec(&days).unwrap().len();
        let report_bytes = serde_json::to_vec(&report).unwrap().len();
        println!("daily={daily_bytes} expenses={report_bytes}");
        assert!(report_bytes < daily_bytes);
    }

    #[test]
    fn malformed_period_or_tariff() {
        for n in [0, 7, 30, 90] {
            let mut edges: Vec<_> = (0..=n).map(|d: i64| d * 86_400_000).collect();
            if n == 30 {
                edges[2] = edges[1];
            }
            assert!(
                query(json!({"source":{"edges":edges}}))
                    .read(Path::new("."))
                    .is_err()
            );
        }
        for rates in [
            json!(null),
            json!([-1, 1, 1, 1]),
            json!([0, null, 0, 0]),
            json!([0, 0]),
            json!([1, 1, 1, 1, 1]),
        ] {
            assert_eq!(profile_charge(&UsageTotals::default(), &rates), None);
        }
    }
}
