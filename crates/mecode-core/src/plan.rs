//! План агента: список шагов, который он ведёт сам, и состояние каждого.
//!
//! Codex, ACP и старый Claude Code присылают список целиком. Новый Claude Code создаёт и меняет шаги по одному,
//! поэтому номера шагов нужны и в следующем ходе того же разговора.

use serde::{Deserialize, Serialize};

const MAX_STEPS: usize = 60;
const MAX_TEXT: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    InProgress,
    Completed,
}

impl StepState {
    /// Claude Code и ACP пишут `in_progress`, Codex — `inProgress`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "pending" => Some(Self::Pending),
            "in_progress" | "inProgress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlanStep {
    #[serde(skip)]
    id: String,
    pub text: String,
    pub state: StepState,
}

impl PlanStep {
    pub fn new(text: &str, state: StepState) -> Self {
        Self { id: String::new(), text: text.into(), state }
    }
}

/// Что агент сделал со своим планом.
#[derive(Clone, Debug, PartialEq)]
pub enum PlanChange {
    /// Новый список вместо прежнего. `note` — пояснение агента, если он его дал.
    All { note: String, steps: Vec<PlanStep> },
    Add { id: String, text: String },
    Set { id: String, text: Option<String>, state: Option<StepState> },
    Remove { id: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Plan {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub steps: Vec<PlanStep>,
    /// Агент трогал план в этом ходе. Нетронутый прошлый план не показываем.
    #[serde(skip)]
    pub shown: bool,
}

impl Plan {
    /// `clean` убирает из текста закрытые данные. Возвращает, изменился ли план.
    pub fn apply(&mut self, change: PlanChange, clean: impl Fn(String) -> String) -> bool {
        let line = |text: &str| -> String {
            let text = clean(text.split_whitespace().collect::<Vec<_>>().join(" "));
            if text.chars().count() <= MAX_TEXT { text } else { text.chars().take(MAX_TEXT - 1).chain(['…']).collect() }
        };
        let before = self.clone();
        match change {
            PlanChange::All { note, steps } => {
                self.note = line(&note);
                self.steps = steps.into_iter().map(|step| PlanStep { text: line(&step.text), ..step })
                    .filter(|step| !step.text.is_empty()).take(MAX_STEPS).collect();
            }
            PlanChange::Add { id, text } => {
                let text = line(&text);
                if !text.is_empty() && self.steps.len() < MAX_STEPS && !self.steps.iter().any(|step| step.id == id) {
                    self.steps.push(PlanStep { id, text, state: StepState::Pending });
                }
            }
            PlanChange::Set { id, text, state } => {
                if let Some(step) = self.steps.iter_mut().find(|step| step.id == id) {
                    if let Some(text) = text.map(|text| line(&text)).filter(|text| !text.is_empty()) { step.text = text; }
                    if let Some(state) = state { step.state = state; }
                }
            }
            PlanChange::Remove { id } => self.steps.retain(|step| step.id != id),
        }
        if self.steps == before.steps && self.note == before.note { return false; }
        self.shown = true;
        true
    }

    /// Новый ход. Остаётся только незаконченный список с номерами шагов: агент продолжит менять его по одному.
    pub fn next_turn(&mut self) {
        if self.steps.iter().all(|step| step.id.is_empty() || step.state == StepState::Completed) {
            *self = Self::default();
        }
        self.shown = false;
    }

    /// Запись в истории чата. Её разбирает `parsePlan` в `activity.js`.
    pub fn entry(&self) -> Option<String> {
        if !self.shown || self.steps.is_empty() { return None; }
        let mut text = String::from("План");
        if !self.note.is_empty() {
            text.push_str(": ");
            text.push_str(&self.note);
        }
        for step in &self.steps {
            let mark = match step.state {
                StepState::Pending => ' ',
                StepState::InProgress => '~',
                StepState::Completed => 'x',
            };
            text.push_str(&format!("\n[{mark}] {}", step.text));
        }
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(text: String) -> String { text }
    fn add(id: &str, text: &str) -> PlanChange { PlanChange::Add { id: id.into(), text: text.into() } }
    fn set(id: &str, state: StepState) -> PlanChange { PlanChange::Set { id: id.into(), text: None, state: Some(state) } }

    #[test]
    fn steps_change_one_by_one_and_continue_in_the_next_turn() {
        let mut plan = Plan::default();
        assert_eq!(plan.entry(), None);
        assert!(plan.apply(add("1", "Прочитать\nфайлы"), same));
        assert!(plan.apply(add("2", "Проверить"), same));
        assert!(!plan.apply(add("2", "Проверить"), same), "повтор не создаёт второй шаг");
        assert!(plan.apply(set("1", StepState::InProgress), same));
        assert!(!plan.apply(set("1", StepState::InProgress), same), "то же состояние не изменение");
        assert!(!plan.apply(set("9", StepState::Completed), same), "неизвестный шаг пропускается");
        assert_eq!(plan.entry().unwrap(), "План\n[~] Прочитать файлы\n[ ] Проверить");
        assert!(plan.apply(set("1", StepState::Completed), same));

        plan.next_turn();
        assert_eq!(plan.entry(), None, "нетронутый прошлый план не показывается");
        assert!(plan.apply(set("2", StepState::Completed), same));
        assert_eq!(plan.entry().unwrap(), "План\n[x] Прочитать файлы\n[x] Проверить");
        plan.next_turn();
        assert!(plan.steps.is_empty(), "законченный план не переходит в новый ход");
    }

    #[test]
    fn whole_list_replaces_the_previous_one() {
        let mut plan = Plan::default();
        let steps = vec![PlanStep::new("Раз", StepState::Completed), PlanStep::new(" ", StepState::Pending), PlanStep::new("key-1", StepState::Pending)];
        assert!(plan.apply(PlanChange::All { note: "Сначала тесты".into(), steps }, |text| text.replace("key-1", "***")));
        assert_eq!(plan.entry().unwrap(), "План: Сначала тесты\n[x] Раз\n[ ] ***");
        assert!(plan.apply(PlanChange::All { note: String::new(), steps: vec![PlanStep::new("Два", StepState::Pending)] }, same));
        assert_eq!(plan.steps.len(), 1);
        plan.next_turn();
        assert!(plan.steps.is_empty(), "без номеров шагов продолжить прежний список нельзя");
    }

    #[test]
    fn long_plans_are_bounded() {
        let mut plan = Plan::default();
        for i in 0..100 { plan.apply(add(&i.to_string(), &"я".repeat(1000)), same); }
        assert_eq!(plan.steps.len(), MAX_STEPS);
        assert!(plan.steps.iter().all(|step| step.text.chars().count() == MAX_TEXT));
    }
}
