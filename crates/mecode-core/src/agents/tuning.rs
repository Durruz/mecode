//! Настройка модели подключения: рассуждение, длина ответа, температура и остальное, что сервис принимает вместе с запросом.
//! Пустое поле не отправляется: тогда решает сервис. Одна настройка годится всем моделям подключения, у любой может быть своя.

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Уровни рассуждения по возрастанию. `none` выключает его, но модели, которые рассуждают всегда, отвечают на него отказом.
pub const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Дробные числа хранятся в сотых: 70 — это 0,7.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    /// Строки, на которых модель останавливается.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// Дополнение к правилам чата только для этой модели.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub system: String,
    /// Получать ответ целиком, а не по мере печати: некоторым моделям поток мешает вызывать инструменты.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

/// Ключ — ID модели, пустой — для всех остальных.
pub type Tunings = BTreeMap<String, Tuning>;

pub(crate) fn validate(tunings: &Tunings) -> Result<()> {
    ensure!(tunings.len() <= 200 && tunings.keys().all(|model| model.len() <= 256 && !model.chars().any(char::is_control)), "Проверьте настройку моделей");
    tunings.values().try_for_each(Tuning::validate)
}

impl Tuning {
    fn validate(&self) -> Result<()> {
        let within = |value: Option<i32>, low: i32, high: i32| value.is_none_or(|value| (low..=high).contains(&value));
        ensure!(within(self.temperature, 0, 200) && within(self.top_p, 0, 100) && within(self.frequency, -200, 200) && within(self.presence, -200, 200)
            && self.max_tokens.is_none_or(|n| (1..=1 << 20).contains(&n)) && self.seed.is_none_or(|n| n <= i32::MAX as u32), "Проверьте параметры генерации");
        ensure!(self.stop.len() <= 4 && self.stop.iter().all(|text| !text.is_empty() && text.chars().count() <= 200), "Можно задать до 4 стоп-последовательностей");
        ensure!(self.reasoning.as_deref().is_none_or(|level| LEVELS.contains(&level)), "Неизвестный уровень рассуждения");
        ensure!(self.system.chars().count() <= 2000, "Инструкция для модели длиннее 2000 символов");
        Ok(())
    }

    /// Поля запроса Chat Completions. Только то, что человек задал.
    pub(crate) fn fields(&self) -> Map<String, Value> {
        let part = |value: Option<i32>| value.map(|value| json!(f64::from(value) / 100.0));
        [
            ("temperature", part(self.temperature)), ("top_p", part(self.top_p)),
            ("frequency_penalty", part(self.frequency)), ("presence_penalty", part(self.presence)),
            ("max_tokens", self.max_tokens.map(|n| json!(n))), ("seed", self.seed.map(|n| json!(n))),
            ("stop", (!self.stop.is_empty()).then(|| json!(self.stop))), ("reasoning_effort", self.reasoning.as_ref().map(|level| json!(level))),
        ].into_iter().filter_map(|(name, value)| Some((name.to_owned(), value?))).collect()
    }

    pub(crate) fn apply(&self, body: &mut Value) {
        for (name, value) in self.fields() { body[name] = value; }
    }

    /// То же самое для FreeHand: запрос собирает он сам.
    pub(crate) fn request(&self) -> Value { json!({"body": self.fields(), "whole": self.whole}) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_chosen_settings_reach_the_service() {
        assert_eq!(Tuning::default().fields(), Map::new());
        let tuning: Tuning = serde_json::from_value(json!({"temperature": 70, "top_p": 100, "max_tokens": 308_546, "frequency": 0, "presence": -150, "seed": 1234, "stop": ["\n\n"], "reasoning": "none"})).unwrap();
        let mut body = json!({"model": "m", "max_tokens": 8192});
        tuning.apply(&mut body);
        assert_eq!(body, json!({"model": "m", "temperature": 0.7, "top_p": 1.0, "max_tokens": 308_546, "frequency_penalty": 0.0, "presence_penalty": -1.5, "seed": 1234, "stop": ["\n\n"], "reasoning_effort": "none"}));
        assert!(validate(&Tunings::from([(String::new(), tuning)])).is_ok());
        for wrong in [json!({"temperature": 201}), json!({"top_p": -1}), json!({"max_tokens": 0}), json!({"stop": ["1", "2", "3", "4", "5"]}), json!({"stop": [""]}), json!({"reasoning": "huge"}), json!({"seed": 2_147_483_648u32}), json!({"system": "я".repeat(2001)})] {
            assert!(validate(&Tunings::from([(String::new(), serde_json::from_value(wrong.clone()).unwrap())])).is_err(), "{wrong}");
        }
    }
}
