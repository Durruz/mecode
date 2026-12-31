//! Один проход по журналу. Для виджетов отдаём только итоги, для графика —
//! один ряд дней и готовые срезы с общими номерами и цветами моделей.
use super::{Day, Model, UsageTotals, aggregate, expenses::charge, validate};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
pub struct ReportRequest {
    edges: Vec<i64>,
    #[serde(default)]
    labels: BTreeMap<String, String>,
    #[serde(default)]
    chart: bool,
    /// Общий тариф виджета за вход, выход и чтение кэша.
    #[serde(default)]
    rates: [Option<f64>; 3],
}

#[derive(Default, Serialize)]
pub struct Report {
    first: Option<i64>,
    days: Vec<PlotDay>,
    periods: BTreeMap<usize, Period>,
}

#[derive(Default, Serialize)]
struct PlotDay {
    edge: i64,
    total: u64,
    parts: BTreeMap<usize, u64>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Period {
    total: u64,
    input: u64,
    output: u64,
    cached: u64,
    turns: usize,
    estimated: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    cost: Option<f64>,
    provider_list: Vec<(String, u64)>,
    rows: Vec<Row>,
    scale: Option<Scale>,
}

#[derive(Default, Serialize)]
struct Row {
    id: usize,
    agent: String,
    provider: String,
    model: String,
    slot: usize,
    total: u64,
    cached: u64,
    turns: usize,
    helped: usize,
    estimated: bool,
}

impl Row {
    fn add(&mut self, model: &Model) {
        self.total = self.total.saturating_add(model.tokens);
        self.cached = self.cached.saturating_add(model.cached);
        self.turns += model.turns;
        self.helped += model.helped;
        self.estimated |= model.estimated;
    }
}

#[derive(Serialize)]
struct Scale {
    top: f64,
    ticks: Vec<u64>,
}

fn scale(peak: u64) -> Scale {
    let power = 10_f64.powi(peak.max(1).ilog10() as i32);
    let step = [0.25, 0.5, 1., 2., 2.5, 5.]
        .map(|n| n * power)
        .into_iter()
        .find(|n| n.fract() == 0. && peak as f64 <= 4. * n)
        .unwrap_or(power);
    let top = (peak as f64).max(step) * 1.05;
    Scale {
        top,
        ticks: (0..=(top / step) as u64)
            .map(|i| (i as f64 * step) as u64)
            .collect(),
    }
}

// Цвета выбираются по убыванию расхода за весь интервал. Серый общий
// для моделей без названия и для тех, кому не хватило отдельных цветов.
fn paint(rows: &mut [Row]) {
    let mut taken = [false; 7];
    for row in rows.iter_mut().filter(|row| !row.model.is_empty()) {
        let own: &[usize] = match row.agent.as_str() {
            "claude" => &[1, 3],
            "codex" => &[2, 4],
            _ => &[],
        };
        if let Some(slot) = own
            .iter()
            .chain(&[5, 6, 3, 4])
            .copied()
            .find(|&slot| !taken[slot])
        {
            taken[slot] = true;
            row.slot = slot;
        }
    }
}

impl ReportRequest {
    pub fn read(self, path: &Path) -> anyhow::Result<Report> {
        validate(&self.edges, true)?;
        let days = aggregate(crate::tokens::entries(path), &self.edges, self.chart);
        Ok(self.build(&days))
    }

    fn build(&self, days: &[Day]) -> Report {
        let mut report = Report::default();
        let mut ids = BTreeMap::new();
        let mut slots = Vec::new();
        let periods: &[usize] = if self.chart && days.len() == 90 {
            &[90, 30, 7]
        } else {
            &[days.len()]
        };
        for &length in periods {
            let whole = length == days.len();
            let mut result = Period::default();
            let mut totals = UsageTotals::default();
            let mut providers = BTreeMap::new();
            let mut positions = BTreeMap::new();
            let mut peak = 0;
            let start = days.len() - length;
            for (day, &edge) in days[start..].iter().zip(&self.edges[start..]) {
                let mut plot = PlotDay {
                    edge,
                    ..Default::default()
                };
                for (agent, provider) in &day.providers {
                    let usage = &provider.usage;
                    totals.merge(usage);
                    plot.total = plot.total.saturating_add(usage.total());
                    let label = provider
                        .label
                        .as_ref()
                        .filter(|s| !s.is_empty())
                        .or_else(|| self.labels.get(agent).filter(|s| !s.is_empty()))
                        .unwrap_or(agent);
                    if !self.chart {
                        let amount = providers.entry(label.clone()).or_insert(0_u64);
                        *amount = amount.saturating_add(usage.total());
                        continue;
                    }
                    for (model, item) in &provider.models {
                        // Неизвестные модели всех провайдеров идут одной строкой.
                        let key = if model.is_empty() {
                            ("", "")
                        } else {
                            (agent.as_str(), model.as_str())
                        };
                        let next = ids.len();
                        let id = *ids.entry(key).or_insert(next);
                        let pos = *positions.entry(id).or_insert_with(|| {
                            result.rows.push(Row {
                                id,
                                agent: key.0.into(),
                                model: model.clone(),
                                provider: if model.is_empty() {
                                    String::new()
                                } else {
                                    label.clone()
                                },
                                slot: slots.get(id).copied().unwrap_or_default(),
                                ..Default::default()
                            });
                            result.rows.len() - 1
                        });
                        result.rows[pos].add(item);
                        if whole {
                            let part = plot.parts.entry(id).or_default();
                            *part = part.saturating_add(item.tokens);
                        }
                    }
                }
                peak = peak.max(plot.total);
                if self.chart && whole {
                    if plot.total > 0 {
                        report.first.get_or_insert(edge);
                    }
                    report.days.push(plot);
                }
            }
            result.total = totals.total();
            result.input = totals.input_tokens;
            result.output = totals.output_tokens;
            result.cached = totals.cache_read_tokens;
            result.turns = totals.turns;
            result.estimated = totals.estimated_turns;
            // В виджете запись в кэш всегда стоит как вход. Отдельная цена чтения необязательна.
            if let [Some(input), Some(output), read] = self.rates {
                result.cost = charge(&totals, [input, output, read.unwrap_or(input), input]);
            }
            result.provider_list = providers.into_iter().collect();
            result
                .provider_list
                .sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            if self.chart {
                result
                    .rows
                    .sort_by_key(|r| (r.model.is_empty(), std::cmp::Reverse(r.total)));
                result.scale = Some(scale(peak));
                if whole {
                    paint(&mut result.rows);
                    slots.resize(ids.len(), 0);
                    for row in &result.rows {
                        slots[row.id] = row.slot;
                    }
                }
            }
            report.periods.insert(length, result);
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage_chart::Provider;

    fn request(n: i64, chart: bool) -> ReportRequest {
        ReportRequest {
            edges: (0..=n).map(|d| d * 86_400_000).collect(),
            labels: BTreeMap::from([("claude".into(), "Claude".into())]),
            chart,
            rates: [None; 3],
        }
    }

    fn sample() -> Day {
        let mut p = Provider::default();
        p.usage.turns = 1;
        p.usage.input_tokens = 990;
        p.usage.output_tokens = 10;
        p.usage.cache_read_tokens = 790;
        p.models.insert(
            "opus".into(),
            Model {
                tokens: 900,
                cached: 700,
                turns: 1,
                ..Default::default()
            },
        );
        p.models.insert(
            "haiku".into(),
            Model {
                tokens: 100,
                cached: 90,
                helped: 1,
                ..Default::default()
            },
        );
        Day {
            providers: BTreeMap::from([("claude".into(), p)]),
        }
    }

    #[test]
    fn widget_rates_keep_writes_in_input_and_allow_free_reads() {
        let cost = |rates, cached| {
            let mut q = request(1, false);
            q.rates = rates;
            let mut day = sample();
            let usage = &mut day.providers.get_mut("claude").unwrap().usage;
            usage.input_tokens = 1_000_000;
            usage.output_tokens = 100_000;
            usage.cache_read_tokens = cached;
            usage.cache_write_tokens = 20_000;
            q.build(&[day]).periods[&1].cost
        };
        assert_eq!(cost([None, Some(0.), None], 0), None);
        assert_eq!(cost([Some(0.), Some(0.), None], 0), Some(0.));
        assert_eq!(cost([Some(2.), Some(5.), None], 800_000), Some(2.5));
        assert_eq!(cost([Some(2.), Some(5.), Some(0.2)], 800_000), Some(1.06));
        assert_eq!(cost([Some(2.), Some(5.), Some(0.)], 800_000), Some(0.9));
        assert_eq!(cost([Some(2.), Some(0.), Some(0.)], 2_000_000), Some(0.));
    }

    #[test]
    fn today_is_one_calendar_day_and_widgets_skip_the_chart() {
        let q = request(1, false);
        assert!(validate(&q.edges, true).is_ok());
        assert!(validate(&q.edges, false).is_err());
        let r = q.build(&[sample()]);
        let s = &r.periods[&1];
        assert_eq!((s.input, s.output, s.cached, s.turns), (990, 10, 790, 1));
        assert_eq!(s.provider_list, [("Claude".to_owned(), 1000)]);
        assert!(r.days.is_empty() && s.rows.is_empty() && s.scale.is_none());
    }

    #[test]
    fn one_timeline_preserves_totals_helpers_and_colors_in_each_slice() {
        let q = request(90, true);
        let days: Vec<_> = (0..90)
            .map(|i| if i < 60 { Day::default() } else { sample() })
            .collect();
        let r = q.build(&days);
        assert_eq!(r.first, Some(q.edges[60]));
        assert_eq!(r.days.len(), 90);
        for n in [7, 30, 90] {
            let s = &r.periods[&n];
            let k = n.min(30) as u64;
            assert_eq!(s.total, k * 1000);
            assert_eq!(s.cached, k * 790);
            assert_eq!(s.turns, k as usize);
            let (a, b) = (&s.rows[0], &s.rows[1]);
            assert_eq!((a.slot, b.slot), (1, 3));
            assert_eq!(a.total + b.total, s.total);
            assert_eq!(a.cached + b.cached, s.cached);
            assert_eq!((a.turns, b.turns, b.helped), (s.turns, 0, s.turns));
            assert_eq!(r.days[89].parts[&a.id], 900);
        }
    }

    #[test]
    fn unknown_models_merge_across_providers_and_keep_estimates() {
        let mut day = sample();
        for agent in ["claude", "codex"] {
            let p = day.providers.entry(agent.into()).or_default();
            p.models.insert(
                String::new(),
                Model {
                    tokens: 500,
                    turns: 2,
                    estimated: true,
                    ..Default::default()
                },
            );
            p.usage.input_tokens += 500;
            p.usage.turns += 2;
            p.usage.estimated_turns += 2;
        }
        let r = request(1, true).build(&[day]);
        let s = &r.periods[&1];
        let last = s.rows.last().unwrap();
        assert_eq!((s.total, s.estimated, s.rows.len()), (2000, 4, 3));
        assert!(last.model.is_empty() && last.estimated);
        assert_eq!(
            (last.slot, last.turns, r.days[0].parts[&last.id]),
            (0, 4, 1000)
        );
    }

    #[test]
    fn colors_and_scale() {
        let mut rows = [
            "codex", "claude", "acp-1", "claude", "claude", "codex", "acp-2", "claude",
        ]
        .map(|agent| Row {
            agent: agent.into(),
            model: "m".into(),
            ..Default::default()
        });
        rows[7].model.clear();
        paint(&mut rows);
        assert_eq!(rows.map(|r| r.slot), [2, 1, 5, 3, 6, 4, 0, 0]);
        for peak in [0, 1, 3, 7, 480, 6523, 99844, 593215, 20366154, 990000000] {
            let Scale { top, ticks } = scale(peak);
            assert!((2..=5).contains(&ticks.len()));
            assert!(top >= peak as f64 && *ticks.last().unwrap() as f64 <= top);
        }
    }
}
