//! «Автопилот»: один агент работает шаг за шагом, пока не дойдёт до цели или до предела.
//! Здесь порядок, пределы и разбор ответов. Ходы запускает `hub::persistent`.
//! Достигнутая цель — это слова агента, а не независимая проверка.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use crate::{model::AgentId, say_format, words::say};

/// Столько шагов помнит журнал, старые уходят первыми.
const MAX_STEPS: usize = 80;

#[derive(Clone, Debug, Deserialize)]
pub struct PersistentStart {
    pub objective: String,
    pub agent: AgentId,
    #[serde(default = "default_rounds")]
    pub max_rounds: u32,
    #[serde(default = "default_minutes")]
    pub max_minutes: u32,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub queue: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
}
fn default_rounds() -> u32 { 50 }
fn default_minutes() -> u32 { 120 }
impl PersistentStart {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.objective.trim().is_empty() && self.objective.len() <= 16000, "цель — от 1 до 16000 байт");
        anyhow::ensure!((1..=500).contains(&self.max_rounds), "число раундов — от 1 до 500");
        anyhow::ensure!((1..=1440).contains(&self.max_minutes), "время — от 1 до 1440 минут");
        anyhow::ensure!(self.max_tokens.is_none_or(|n| (1..=1_000_000_000).contains(&n)), "Недопустимый бюджет токенов");
        anyhow::ensure!(self.queue.len() <= 49 && self.queue.iter().all(|s| !s.trim().is_empty() && s.len() <= 16000)
            && self.queue.iter().map(String::len).sum::<usize>() <= 64000, "Не больше 49 следующих целей и 64 000 байт в очереди");
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistentStatus { Active, Done, Stopped, Paused }

/// Пределы первого запуска: «Продолжить» добавляет столько же.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Grant { rounds: u32, minutes: u32, tokens: u64 }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersistentRun {
    pub id: String,
    pub objective: String,
    pub agent: AgentId,
    pub status: PersistentStatus,
    pub rounds: u32,
    pub max_rounds: u32,
    pub max_minutes: u32,
    pub started_at: DateTime<Utc>,
    pub reason: Option<String>,
    #[serde(default)]
    pub consecutive_errors: u32,
    /// Маркер ровно одного ожидающего хода; не является сообщением человека.
    #[serde(default)]
    pub pending_seq: Option<u64>,
    #[serde(default)]
    pub(crate) inflight: bool,
    #[serde(default)]
    pub max_tokens: Option<u64>,
    #[serde(default)]
    pub spent: u64,
    #[serde(default)]
    pub estimated: bool,
    #[serde(default)]
    pub queue: Vec<String>,
    #[serde(default)]
    pub completed: Vec<String>,
    /// Что агент сделал на каждом шаге, его словами.
    #[serde(default)]
    pub steps: Vec<String>,
    /// Пауза до ответа агента человеку: после него работа продолжится сама.
    #[serde(default)]
    pub hold: bool,
    /// Агент уже ответил человеку. Осталось дождаться остальных, если их тоже позвали.
    #[serde(default)]
    pub(crate) replied: bool,
    /// После сбоя следующий шаг начнётся не сразу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
    /// Сообщение с целью.
    #[serde(default)]
    pub task_seq: u64,
    #[serde(default)]
    grant: Grant,
    #[serde(default)]
    paused_at: Option<DateTime<Utc>>,
    #[serde(default)]
    repeats: u8,
    #[serde(default)]
    last_answer: Option<u64>,
}

impl PersistentRun {
    pub fn new(start: PersistentStart) -> Self {
        Self { id: uuid::Uuid::new_v4().to_string(), objective: start.objective.trim().into(), agent: start.agent,
            status: PersistentStatus::Active, rounds: 0, max_rounds: start.max_rounds, max_minutes: start.max_minutes,
            max_tokens: start.max_tokens, spent: 0, estimated: false, queue: start.queue,
            completed: Vec::new(), steps: Vec::new(), hold: false, replied: false, retry_at: None, finished_at: None, task_seq: 0,
            grant: Grant { rounds: start.max_rounds, minutes: start.max_minutes, tokens: start.max_tokens.unwrap_or(0) },
            repeats: 0, last_answer: None, paused_at: None,
            started_at: Utc::now(), reason: None, consecutive_errors: 0, pending_seq: None, inflight: false }
    }
    pub fn active(&self) -> bool { self.status == PersistentStatus::Active }

    /// Шаг сорвался, и автопилот сам повторит его через несколько секунд.
    pub fn retrying(&self) -> bool { self.active() && self.retry_at.is_some() }

    /// Работа закончена, итог уже не изменится.
    pub fn over(&self) -> bool { matches!(self.status, PersistentStatus::Done | PersistentStatus::Stopped) }

    fn seconds(&self, now: DateTime<Utc>) -> i64 {
        let end = self.finished_at.or(self.paused_at).unwrap_or(now);
        end.signed_duration_since(self.started_at).num_seconds().max(0)
    }

    pub fn limit(&self, now: DateTime<Utc>) -> Option<&'static str> {
        if self.max_tokens.is_some_and(|budget| self.spent >= budget) { Some("Достигнут бюджет токенов") }
        else if self.rounds >= self.max_rounds { Some("Достигнут лимит раундов") }
        else if now.signed_duration_since(self.started_at).num_seconds() >= i64::from(self.max_minutes) * 60 { Some("Истёк лимит времени") }
        else if self.consecutive_errors >= 3 { Some("Три сбойных раунда подряд") }
        else { None }
    }

    pub fn settle(&mut self, status: PersistentStatus, reason: impl Into<String>) {
        let now = Utc::now();
        self.paused_at = (status == PersistentStatus::Paused).then_some(now);
        self.finished_at = matches!(status, PersistentStatus::Done | PersistentStatus::Stopped).then_some(now);
        self.status = status;
        self.reason = Some(reason.into());
        self.pending_seq = None;
        self.retry_at = None;
        self.hold = false;
        self.replied = false;
    }

    /// Пауза не понадобилась: идущий шаг продолжается.
    pub(crate) fn keep_going(&mut self) {
        self.status = PersistentStatus::Active;
        self.reason = None;
        self.paused_at = None;
        self.hold = false;
    }

    /// `extend` добавляет к исчерпанному пределу столько, сколько было дано при запуске.
    pub fn resume(&mut self, extend: bool) -> anyhow::Result<()> {
        anyhow::ensure!(self.status == PersistentStatus::Paused && !self.inflight, "Дождитесь паузы");
        let now = Utc::now();
        if let Some(at) = self.paused_at.take() {
            self.started_at += (now - at).max(chrono::Duration::zero());
        }
        self.repeats = 0;
        self.last_answer = None;
        self.consecutive_errors = 0;
        if extend {
            // У запусков из прежних версий первые пределы не записаны.
            let first = |granted: u32, current: u32| if granted == 0 { current } else { granted };
            if self.rounds >= self.max_rounds { self.max_rounds = self.rounds + first(self.grant.rounds, self.max_rounds); }
            if self.seconds(now) >= i64::from(self.max_minutes) * 60 {
                let spent = u32::try_from(self.seconds(now) / 60).unwrap_or(u32::MAX);
                self.max_minutes = spent.saturating_add(first(self.grant.minutes, self.max_minutes));
            }
            if let Some(budget) = self.max_tokens.filter(|budget| self.spent >= *budget) {
                self.max_tokens = Some(self.spent + if self.grant.tokens == 0 { budget } else { self.grant.tokens });
            }
        }
        if let Some(reason) = self.limit(now) {
            self.paused_at = Some(now);
            anyhow::bail!("{reason}. Добавьте время или шаги, чтобы продолжить.");
        }
        self.status = PersistentStatus::Active;
        self.reason = None;
        self.hold = false;
        self.replied = false;
        Ok(())
    }

    pub fn record_answer(&mut self, said: &str) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for word in said.split_whitespace() { word.hash(&mut h); }
        let reply = h.finish();
        self.repeats = if self.last_answer == Some(reply) { self.repeats.saturating_add(1) } else { 1 };
        self.last_answer = Some(reply);
        if self.repeats >= 3 {
            self.settle(PersistentStatus::Paused, "Три одинаковых ответа подряд. Проверьте ход задачи.");
        }
    }

    /// Строка «Сделано: …», о которой просит Mecode. Если агент о ней забыл, берём последний абзац.
    pub fn note_step(&mut self, said: &str) {
        if self.note_done(said) { return; }
        let text = without_code(said).join("\n");
        if let Some(last) = text.rsplit("\n\n").map(str::trim).find(|part| !part.is_empty()) {
            self.push_step(&last.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }

    /// Только явная строка: в разговоре с человеком агент не обязан что-то делать.
    pub(crate) fn note_done(&mut self, said: &str) -> bool {
        let edges = |c: char| c.is_whitespace() || "*_".contains(c);
        let plain = without_code(said);
        let done = plain.iter().rev().find_map(|line| {
            let line = line.trim_matches(edges);
            line.strip_prefix("Сделано:").or_else(|| line.strip_prefix("Done:")) // i18n: слово из просьбы агенту
        }).map(|done| done.trim_matches(edges)).filter(|done| !done.is_empty());
        if let Some(done) = done { self.push_step(done); }
        done.is_some()
    }

    fn push_step(&mut self, text: &str) {
        self.steps.push(crate::agents::clip(text, 280));
        if self.steps.len() > MAX_STEPS { self.steps.remove(0); }
    }

    pub fn complete_goal(&mut self, summary: String) {
        self.completed.push(format!("{} — {}", self.objective, summary));
        if self.queue.is_empty() {
            self.settle(PersistentStatus::Done, summary);
        } else {
            self.objective = self.queue.remove(0);
            self.repeats = 0;
            self.last_answer = None;
        }
    }

    pub fn prompt(&self) -> String {
        self.round_prompt(false, false)
    }

    /// Для модели, которая каждый раз начинает с чистого листа. Номер шага уже увеличен.
    pub(crate) fn recall_prompt(&self) -> String {
        let mut run = self.clone();
        run.rounds = run.rounds.saturating_sub(1);
        run.round_prompt(false, true)
    }

    /// `continuing` — агент помнит начало разговора. `recall` — не помнит ничего, поэтому получает журнал шагов.
    pub(crate) fn round_prompt(&self, continuing: bool, recall: bool) -> String {
        let left = (i64::from(self.max_minutes) - self.seconds(Utc::now()) / 60).max(1);
        let mut text = say_format!(
            "<mecode_persistent_round>\nЦель: {}\nШаг {} из {}. Осталось {left} мин.\n",
            "<mecode_persistent_round>\nGoal: {}\nStep {} of {}. {left} min left.\n",
            serde_json::to_string(&self.objective).unwrap(), self.rounds + u32::from(!continuing), self.max_rounds
        );
        if !continuing {
            text.push_str(say(
                "Ты работаешь сам: после каждого ответа Mecode попросит продолжать, пока цель не достигнута.\n\
                 Сделай сейчас следующий полезный шаг, доведи его до конца и проверь. Закончи ответ одной строкой «Сделано: …»: что готово после этого шага.\n\
                 Человек читает твои ответы: о Mecode, номерах шагов и служебных блоках в них не пиши.\n\
                 Без решения человека не обойтись — закончи ответ вопросом в блоке mecode-question. О том, что можно решить самому, не спрашивай. Других агентов не зови: над этой целью ты работаешь один.\n",
                "You work on your own: after every answer Mecode asks you to go on until the goal is reached.\n\
                 Take the next useful step now, finish it and check it. End your answer with one line \"Done: …\": what is ready after this step.\n\
                 A person reads your answers: do not write about Mecode, step numbers or service blocks in them.\n\
                 If you cannot go on without the user's decision, end with a question in a mecode-question block. Do not ask about things you can decide yourself. Do not call other agents: you work on this goal alone.\n"));
        }
        if recall && !self.steps.is_empty() {
            text.push_str(say("Уже сделано:\n", "Already done:\n"));
            for (index, step) in self.steps.iter().enumerate() {
                text.push_str(&format!("{}. {step}\n", index + 1));
            }
        }
        text.push_str(if continuing {
            say("Продолжай со следующего шага. Цель достигнута и проверена или дальше никак — закончи ответ блоком:\n",
                "Go on with the next step. If the goal is reached and checked, or there is no way forward, end your answer with this block:\n")
        } else {
            say("Когда цель достигнута и ты это проверил, закончи ответ таким блоком. Раньше его не пиши:\n",
                "When the goal is reached and you have checked it, end your answer with this block. Do not write it earlier:\n")
        });
        text.push_str(&format!("```mecode-persistent\n{{\"run_id\":\"{}\",\"status\":\"done\",\"summary\":\"…\"}}\n```\n", self.id));
        if !continuing {
            text.push_str(say(
                "В summary — чего ты достиг и чем это проверил. Если продолжать нельзя, поставь status stopped и назови причину.\n\
                 Если цель написана по-русски, пиши по-русски, иначе на её языке.\n",
                "In summary say what you achieved and how you checked it. If you cannot go on, set status to stopped and give the reason.\n\
                 If the goal is in English, write in English. If it is in another language, write in that language.\n"));
        }
        text.push_str("</mecode_persistent_round>");
        text
    }

    pub fn completion(&self, text: &str) -> Option<(PersistentStatus, String)> {
        let text = text.replace("\r\n", "\n");
        let text = text.trim_end();
        let body = text.strip_prefix("```mecode-persistent\n")
            .or_else(|| text.rsplit_once("\n```mecode-persistent\n").map(|(_, body)| body))?
            .strip_suffix("\n```")?;
        if body.len() > 16000 { return None; }
        #[derive(Deserialize)]
        struct Completion { run_id: String, status: PersistentStatus, summary: String }
        let result: Completion = serde_json::from_str(body).ok()?;
        (result.run_id == self.id && matches!(result.status, PersistentStatus::Done | PersistentStatus::Stopped)
            && !result.summary.trim().is_empty()).then_some((result.status, result.summary))
    }

    /// Итог для чата: понятен и без интерфейса Mecode, данные для карточки лежат в блоке.
    pub fn summary(&self, files: &[String]) -> String {
        let head = self.reason.clone().unwrap_or_default();
        let data = serde_json::json!({
            "agent": self.agent, "status": self.status, "reason": self.reason, "objective": self.objective, "completed": self.completed,
            "queue": self.queue, "steps": self.steps, "rounds": self.rounds, "seconds": self.seconds(Utc::now()),
            "spent": self.spent, "estimated": self.estimated, "files": files,
        });
        format!("{head}\n\n```mecode-pilot\n{data}\n```")
    }
}

fn without_code(text: &str) -> Vec<&str> {
    let mut code = false;
    text.lines().filter(|line| {
        let fence = line.trim_start().starts_with("```");
        if fence { code = !code; }
        !fence && !code
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn start() -> PersistentStart {
        PersistentStart { objective: "Проверить тесты".into(), agent: AgentId::Claude, max_rounds: 2, max_minutes: 10, max_tokens: None, queue: vec![], attachments: vec![] }
    }
    #[test]
    fn continuation_has_one_id_correct_round_and_goal() {
        let mut run = PersistentRun::new(serde_json::from_value(serde_json::json!({"agent":"codex","objective":"fix"})).unwrap());
        run.rounds = 2;
        let short = run.round_prompt(true, false);
        assert!(short.contains("2 из 50") && short.contains("fix"));
        assert_eq!(short.matches(&run.id).count(), 1);
        assert!(short.len() < run.prompt().len());
    }

    #[test]
    fn a_model_without_memory_gets_the_journal() {
        let mut run = PersistentRun::new(start());
        run.note_step("Длинный рассказ.\n\n```js\nlet x;\n```\n\nСделал форму входа.\nДальше проверю пароль.");
        run.note_step("```js\nтолько код\n```");
        run.note_step("Проверил вход.\n**Сделано: пароль проверяется.**\n```mecode-persistent\n{}\n```");
        assert_eq!(run.steps.pop().unwrap(), "пароль проверяется.");
        assert_eq!(run.steps, ["Сделал форму входа. Дальше проверю пароль."]);
        assert!(run.round_prompt(false, true).contains("1. Сделал форму входа."));
        assert!(!run.prompt().contains("Сделал форму"), "агент с памятью помнит шаги сам");
        for n in 0..100 { run.note_step(&format!("шаг {n}")); }
        assert_eq!(run.steps.len(), MAX_STEPS);
        assert_eq!(run.steps.last().unwrap(), "шаг 99");
    }

    #[test]
    fn codex_queued_goals_share_limits_and_recover() {
        let mut run = PersistentRun::new(PersistentStart { agent: AgentId::Codex, queue: vec!["next".into()], max_tokens: Some(500), ..start() });
        run.complete_goal("ok".into());
        assert_eq!(run.objective, "next");
        assert!(run.active());
        for reply in ["same", "  same  ", "same"] { run.record_answer(reply); }
        assert_eq!(run.status, PersistentStatus::Paused);
        let mut restored: PersistentRun = serde_json::from_slice(&serde_json::to_vec(&run).unwrap()).unwrap();
        restored.resume(false).unwrap();
        assert_eq!(restored.completed.len(), 1);
        restored.spent = 510;
        assert!(restored.limit(Utc::now()).unwrap().contains("токенов"));
        restored.complete_goal("done".into());
        assert_eq!(restored.status, PersistentStatus::Done);
        assert!(restored.finished_at.is_some());
    }

    #[test]
    fn a_reached_limit_is_extended_by_the_first_grant() {
        let mut run = PersistentRun::new(PersistentStart { max_tokens: Some(100), ..start() });
        run.rounds = 2;
        run.spent = 130;
        run.settle(PersistentStatus::Paused, "лимит");
        assert!(run.resume(false).is_err() && run.status == PersistentStatus::Paused);
        run.resume(true).unwrap();
        assert_eq!((run.max_rounds, run.max_minutes, run.max_tokens), (4, 10, Some(230)), "время ещё есть, его не добавляем");
        run.started_at -= chrono::Duration::minutes(25);
        run.settle(PersistentStatus::Paused, "время");
        run.resume(true).unwrap();
        assert_eq!(run.max_minutes, 35);
    }

    #[test] fn limits_and_validation() {
        let mut s = start(); assert!(s.validate().is_ok()); s.max_rounds = 0; assert!(s.validate().is_err());
        let mut run = PersistentRun::new(start()); assert!(run.limit(Utc::now()).is_none());
        run.rounds = 2; assert!(run.limit(Utc::now()).is_some()); run.rounds = 0;
        assert!(run.limit(run.started_at + chrono::Duration::minutes(10)).is_some());
        run.consecutive_errors = 3; assert!(run.limit(Utc::now()).is_some());
    }
    #[test] fn completion_requires_terminal_fence_and_current_id() {
        let run = PersistentRun::new(start());
        let text = format!("Готово\n```mecode-persistent\n{{\"run_id\":\"{}\",\"status\":\"done\",\"summary\":\"тесты прошли\"}}\n```", run.id);
        assert_eq!(run.completion(&text).unwrap().0, PersistentStatus::Done);
        assert!(run.completion(&text.replace('\n', "\r\n")).is_some(), "переводы строк Windows");
        assert!(run.completion(&(text.clone() + "\nпродолжаю")).is_none());
        assert!(run.completion(&text.replace(&run.id, "old-run")).is_none());
        assert!(run.completion("готово").is_none());
        assert!(run.summary(&["a.js".into()]).contains("\"files\":[\"a.js\"]"));
    }
}
