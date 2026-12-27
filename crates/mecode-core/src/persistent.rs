//! Ограниченный цикл автопродолжения. Завершение — отчёт модели, а не независимая проверка.
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use crate::{model::AgentId, say_format};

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
}
fn default_rounds() -> u32 { 50 }
fn default_minutes() -> u32 { 120 }
impl PersistentStart {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.objective.trim().is_empty() && self.objective.len() <= 16000, "цель — от 1 до 16000 байт");
        anyhow::ensure!((1..=500).contains(&self.max_rounds), "число раундов — от 1 до 500");
        anyhow::ensure!((1..=1440).contains(&self.max_minutes), "время — от 1 до 1440 минут");
        anyhow::ensure!(self.max_tokens.is_none_or(|n|(1..=1_000_000_000).contains(&n)), "Недопустимый бюджет токенов");
        anyhow::ensure!(self.queue.len()<=49 && self.queue.iter().all(|s|!s.trim().is_empty() && s.len()<=16000)
            && self.queue.iter().map(String::len).sum::<usize>()<=64000,"Не больше 49 следующих целей и 64 000 байт в очереди");
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistentStatus { Active, Done, Stopped, Paused }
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
            max_tokens:start.max_tokens, spent:0, estimated:false, queue:start.queue,
            completed:Vec::new(), repeats:0, last_answer:None, paused_at:None,
            started_at: Utc::now(), reason: None, consecutive_errors: 0, pending_seq: None, inflight: false }
    }
    pub fn active(&self) -> bool { self.status == PersistentStatus::Active }
    pub fn limit(&self, now: DateTime<Utc>) -> Option<&'static str> {
        if self.max_tokens.is_some_and(|budget|self.spent>=budget) {Some("Достигнут бюджет токенов")}
        else if self.rounds >= self.max_rounds { Some("Достигнут лимит раундов") }
        else if now.signed_duration_since(self.started_at).num_seconds() >= i64::from(self.max_minutes) * 60 { Some("Истёк лимит времени") }
        else if self.consecutive_errors >= 3 { Some("Три сбойных раунда подряд") }
        else { None }
    }
    pub fn settle(&mut self, status: PersistentStatus, reason: impl Into<String>) {
        self.paused_at = (status == PersistentStatus::Paused).then(Utc::now);
        self.status = status; self.reason = Some(reason.into()); self.pending_seq = None;
    }
    pub fn resume(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(self.status==PersistentStatus::Paused && !self.inflight, "Дождитесь паузы");
        let now=Utc::now();
        if let Some(at)=self.paused_at.take() {
            self.started_at += (now-at).max(chrono::Duration::zero());
        }
        self.repeats=0;
        self.last_answer=None;
        self.consecutive_errors=0;
        if let Some(reason)=self.limit(now){anyhow::bail!("{reason}. Начните новый запуск с новым бюджетом.");}
        self.status=PersistentStatus::Active;
        self.reason=None;
        Ok(())
    }
    pub fn record_answer(&mut self, said:&str) {
        use std::hash::{Hash,Hasher};
        let mut h=std::collections::hash_map::DefaultHasher::new();
        for word in said.split_whitespace(){word.hash(&mut h);}
        let reply=h.finish();
        self.repeats=if self.last_answer==Some(reply){self.repeats.saturating_add(1)}else{1};
        self.last_answer=Some(reply);
        if self.repeats>=3 {
            self.settle(PersistentStatus::Paused,"Три одинаковых ответа подряд. Проверьте ход задачи.");
        }
    }
    pub fn complete_goal(&mut self, summary:String){
        self.completed.push(format!("{} — {}",self.objective,summary));
        if self.queue.is_empty(){
            self.settle(PersistentStatus::Done,summary);
        }else{
            self.objective=self.queue.remove(0);
            self.repeats=0;
            self.last_answer=None;
        }
    }
    pub fn prompt(&self) -> String {
        self.round_prompt(false)
    }

    pub(crate) fn round_prompt(&self, continuing: bool) -> String {
        let mut text = say_format!(
            "<mecode_persistent_round>\nЦель: {}\nРаунд: {}/{}. Бюджет: {} мин с {}.\n",
            "<mecode_persistent_round>\nGoal: {}\nRound: {}/{}. Budget: {} min from {}.\n",
            serde_json::to_string(&self.objective).unwrap(), self.rounds + u32::from(!continuing), self.max_rounds, self.max_minutes, self.started_at
        );
        if !continuing {
            text.push_str(crate::words::say(
                "Сделай проверяемый шаг в рамках разрешений. Продолжение автоматическое. Для решения пользователя задай mecode-question. Только после проверки всей цели или при блокировке заверши блоком mecode-persistent со статусом done или stopped и итогом проверки либо причиной.\n",
                "Take a verifiable step within permissions. Continue automatically. Ask via mecode-question if needed. Only when the full goal is verified or blocked, end with a mecode-persistent block, status done or stopped and the verification or reason. If the goal is in English, write in English. If it is in another language, write in that language.\n"));
        } else {
            text.push_str(crate::words::say(
                "Продолжай. Только для проверенного итога или блокировки (done/stopped) заверши блоком\n",
                "Continue. Only for a verified outcome or blocker (done/stopped), finish with\n"));
        }
        text.push_str(&format!("```mecode-persistent\n{{\"run_id\":\"{}\",\"status\":\"done\",\"summary\":\"…\"}}\n```\n</mecode_persistent_round>", self.id));
        text
    }
    pub fn completion(&self, text: &str) -> Option<(PersistentStatus, String)> {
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
}
#[cfg(test)]
mod tests {
    use super::*;
    fn start() -> PersistentStart { PersistentStart { objective: "Проверить тесты".into(), agent: AgentId::Claude, max_rounds: 2, max_minutes: 10, max_tokens:None,queue:vec![] } }
    #[test]
    fn continuation_has_one_id_correct_round_and_goal() {
        let mut run = PersistentRun::new(serde_json::from_value(serde_json::json!({"agent":"codex","objective":"fix"})).unwrap());
        run.rounds = 2;
        let short = run.round_prompt(true);
        assert!(short.contains("2/50") && short.contains("fix"));
        assert_eq!(short.matches(&run.id).count(), 1);
        assert!(short.len() < run.prompt().len());
    }

    #[test]
    fn codex_queued_goals_share_limits_and_recover() {
        let mut run=PersistentRun::new(PersistentStart{agent:AgentId::Codex,queue:vec!["next".into()],max_tokens:Some(500),..start()});
        run.complete_goal("ok".into());
        assert_eq!(run.objective,"next");
        assert!(run.active());
        for reply in ["same", "  same  ", "same"] {run.record_answer(reply);}
        assert_eq!(run.status,PersistentStatus::Paused);
        let mut restored:PersistentRun=serde_json::from_slice(&serde_json::to_vec(&run).unwrap()).unwrap();
        restored.resume().unwrap();
        assert_eq!(restored.completed.len(),1);
        restored.spent=510;
        assert!(restored.limit(Utc::now()).unwrap().contains("токенов"));
        restored.complete_goal("done".into());
        assert_eq!(restored.status,PersistentStatus::Done);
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
        assert!(run.completion(&(text.clone() + "\nпродолжаю")).is_none());
        assert!(run.completion(&text.replace(&run.id, "old-run")).is_none());
        assert!(run.completion("готово").is_none());
    }
}
