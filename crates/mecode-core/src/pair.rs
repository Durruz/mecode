//! «Сделать и проверить»: один агент делает, второй проверяет без права менять файлы, первый исправляет.
//! Здесь только порядок и разбор ответов. Ходы запускает `hub::pair`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{model::AgentId, say_format, words::say};

const MAX_FINDINGS: usize = 20;

#[derive(Clone, Debug, Deserialize)]
pub struct PairStart {
    pub task: String,
    pub doer: AgentId,
    pub reviewer: AgentId,
    #[serde(default = "default_rounds")]
    pub max_rounds: u8,
    #[serde(default)]
    pub attachments: Vec<String>,
}

fn default_rounds() -> u8 { 2 }

impl PairStart {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.task.trim().is_empty(), "Опишите задачу");
        anyhow::ensure!(self.doer != self.reviewer, "Выберите двух разных агентов: свою работу агент проверил бы сам");
        // У внешних ACP-агентов нет песочницы: запрет на правки они могут не соблюсти.
        anyhow::ensure!(matches!(self.reviewer, AgentId::Claude | AgentId::Codex), "Проверяют только Claude и Codex");
        anyhow::ensure!((1..=3).contains(&self.max_rounds), "Кругов проверки — от 1 до 3");
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairStage { Working, Reviewing, Fixing, Done, Stopped }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingState {
    /// Осталось после последнего круга.
    Open,
    Fixed,
    /// Исполнитель не согласен.
    Disputed,
    /// Проверяющий согласился с возражением.
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub state: FindingState,
    /// Возражение исполнителя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairRun {
    pub id: String,
    pub doer: AgentId,
    pub reviewer: AgentId,
    pub stage: PairStage,
    /// Номер проверки, которая идёт или была последней.
    pub round: u8,
    pub max_rounds: u8,
    pub started_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
    /// Сообщение с задачей.
    pub task_seq: u64,
    /// Просьба, которую агент ещё не взял в работу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_seq: Option<u64>,
    #[serde(default)]
    pub(crate) inflight: bool,
    pub findings: Vec<Finding>,
    /// Проверяющий подтвердил, что исправлять больше нечего.
    pub approved: bool,
    /// Почему работа остановилась раньше итога.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub spent: u64,
}

/// Что делать после ответа агента.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Ask { agent: AgentId, prompt: String, read_only: bool },
    Finish,
}

impl PairRun {
    pub fn new(start: &PairStart, task_seq: u64) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(), doer: start.doer, reviewer: start.reviewer, stage: PairStage::Working,
            round: 0, max_rounds: start.max_rounds, started_at: Utc::now(), finished_at: None, task_seq,
            pending_seq: None, inflight: false, findings: Vec::new(), approved: false, reason: None, spent: 0,
        }
    }

    pub fn active(&self) -> bool {
        !matches!(self.stage, PairStage::Done | PairStage::Stopped)
    }

    /// Чей сейчас ход.
    pub fn owner(&self) -> Option<AgentId> {
        match self.stage {
            PairStage::Working | PairStage::Fixing => Some(self.doer),
            PairStage::Reviewing => Some(self.reviewer),
            PairStage::Done | PairStage::Stopped => None,
        }
    }

    pub fn stop(&mut self, reason: impl Into<String>) {
        self.close(PairStage::Stopped);
        self.reason = Some(reason.into());
    }

    fn close(&mut self, stage: PairStage) {
        self.stage = stage;
        self.finished_at = Some(Utc::now());
        self.pending_seq = None;
        self.inflight = false;
    }

    /// `files` — изменённые файлы, `doer` и `reviewer` — имена для текста.
    pub fn advance(&mut self, said: &str, files: &[String], doer: &str, reviewer: &str) -> Next {
        match self.stage {
            PairStage::Working => self.review(files, doer),
            PairStage::Fixing => {
                self.take_fixes(said);
                self.review(files, doer)
            }
            PairStage::Reviewing => {
                let Some((opened, found)) = parse_review(said) else {
                    self.close(PairStage::Done);
                    self.reason = Some(format!("{reviewer} не назвал итог проверки. Прочитайте ответ в чате."));
                    return Next::Finish;
                };
                self.take_review(found);
                if !self.findings.iter().any(|f| f.state == FindingState::Open) {
                    self.approved = opened;
                    if !opened {
                        self.reason = Some(format!("{reviewer} не подтвердил, что открыл изменённые файлы. Его вывод может быть неточным."));
                    }
                } else if self.round < self.max_rounds {
                    self.stage = PairStage::Fixing;
                    return Next::Ask { agent: self.doer, prompt: self.fix_prompt(reviewer), read_only: false };
                }
                self.close(PairStage::Done);
                Next::Finish
            }
            PairStage::Done | PairStage::Stopped => Next::Finish,
        }
    }

    fn review(&mut self, files: &[String], doer: &str) -> Next {
        self.stage = PairStage::Reviewing;
        self.round += 1;
        Next::Ask { agent: self.reviewer, prompt: self.review_prompt(files, doer), read_only: true }
    }

    fn take_review(&mut self, found: Vec<Raised>) {
        // Чего нет в новом списке, то проверяющий принял: исправление или возражение.
        for finding in &mut self.findings {
            finding.state = match finding.state {
                FindingState::Disputed => FindingState::Dropped,
                FindingState::Dropped => FindingState::Dropped,
                _ => FindingState::Fixed,
            };
        }
        for raised in found {
            match raised.known.and_then(|n| self.findings.get_mut(n)) {
                Some(finding) => {
                    finding.state = FindingState::Open;
                    finding.text = raised.text;
                }
                None => self.findings.push(Finding { text: raised.text, file: raised.file, state: FindingState::Open, note: None }),
            }
        }
    }

    fn take_fixes(&mut self, said: &str) {
        let items = block(said, "mecode-fixes").and_then(|v| v["items"].as_array().cloned()).unwrap_or_default();
        for (index, finding) in self.findings.iter_mut().enumerate().filter(|(_, f)| f.state == FindingState::Open) {
            let item = items.iter().find(|item| item["n"].as_u64() == Some(index as u64 + 1));
            let disputed = item.is_some_and(|item| item["status"] == "disputed");
            finding.state = if disputed { FindingState::Disputed } else { FindingState::Fixed };
            finding.note = item.and_then(|item| item["note"].as_str()).map(|note| clip(note, 600)).filter(|note| !note.is_empty());
        }
    }

    fn review_prompt(&self, files: &[String], doer: &str) -> String {
        let mut text = say_format!(
            "<mecode_review round=\"{}\" of=\"{}\">\nПроверь, как {doer} выполнил последнюю задачу пользователя. \
            Файлы не меняй: их правит {doer}, а у тебя сейчас доступ только на чтение.\n",
            "<mecode_review round=\"{}\" of=\"{}\">\nCheck how {doer} did the user's last task. \
            Do not change files: {doer} edits them, and you have read-only access now.\n", self.round, self.max_rounds);
        if !files.is_empty() {
            text.push_str(&say_format!("Известные изменения: {}.\n", "Known changes: {}.\n", files.iter().take(40).cloned().collect::<Vec<_>>().join(", ")));
        }
        text.push_str(say("Открой изменённые файлы и сверь с задачей: ошибки, недоделанное, сломанное рядом, утверждения без проверки. \
            Называй только то, что действительно нужно исправить. Вкусовые замечания не пиши.\n",
            "Open the changed files and compare them with the task: bugs, unfinished parts, things broken nearby, claims nobody checked. \
            Name only what really needs fixing. Leave out matters of taste.\n"));
        if !self.findings.is_empty() {
            text.push_str(say("Прежние замечания и ответ на них:\n", "Earlier findings and the reply to them:\n"));
            for (index, finding) in self.findings.iter().enumerate().filter(|(_, f)| f.state != FindingState::Dropped) {
                let answer = match (finding.state, &finding.note) {
                    (FindingState::Disputed, Some(note)) => say_format!("не согласен: {note}", "disagrees: {note}"),
                    (FindingState::Disputed, None) => say("не согласен", "disagrees").into(),
                    _ => say("исправлено", "fixed").into(),
                };
                text.push_str(&format!("{}. {} — {answer}\n", index + 1, finding.line()));
            }
            text.push_str(say("В итог включи только то, что осталось неисправленным, с прежним номером в поле n, и новые ошибки из-за правок без номера. \
                Если возражение верное, замечание не повторяй.\n",
                "In the result include only what is still not fixed, with its earlier number in the n field, and new bugs caused by the edits without a number. \
                If the objection is right, do not repeat the finding.\n"));
        }
        text.push_str(say("Сначала напиши пользователю короткий вывод: по-русски, если он писал по-русски, иначе на языке его сообщения. Затем закончи ответ ровно таким блоком:\n\
            ```mecode-review\n{\"opened\":true,\"findings\":[{\"file\":\"src/app.js:12\",\"text\":\"что не так и чем это грозит\"}]}\n```\n\
            opened ставь true, только если сам прочитал изменённые файлы. Если открыть их не вышло, поставь false и скажи об этом в выводе. \
            Если исправлять нечего, оставь список findings пустым.\n</mecode_review>",
            "First write the user a short conclusion: in English if the [user] message is in English, otherwise in the language of that message. Then end your answer with exactly this block:\n\
            ```mecode-review\n{\"opened\":true,\"findings\":[{\"file\":\"src/app.js:12\",\"text\":\"what is wrong and what it leads to\"}]}\n```\n\
            Set opened to true only if you read the changed files yourself. If you could not open them, set it to false and say so in the conclusion. \
            If there is nothing to fix, leave the findings list empty.\n</mecode_review>"));
        text
    }

    fn fix_prompt(&self, reviewer: &str) -> String {
        let mut text = say_format!("<mecode_fix round=\"{}\" of=\"{}\">\n{reviewer} проверил твою работу. Замечания:\n",
            "<mecode_fix round=\"{}\" of=\"{}\">\n{reviewer} reviewed your work. Findings:\n", self.round, self.max_rounds);
        for (index, finding) in self.findings.iter().enumerate().filter(|(_, f)| f.state == FindingState::Open) {
            text.push_str(&format!("{}. {}\n", index + 1, finding.line()));
        }
        text.push_str(say("Проверь каждое по коду. Верное исправь и убедись, что исправление работает. \
            Если замечание ошибочно, файлы ради него не меняй и объясни, почему. \
            Коротко напиши пользователю, что сделал: по-русски, если он писал по-русски, иначе на языке его сообщения. Затем закончи ответ ровно таким блоком:\n\
            ```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"fixed\"},{\"n\":2,\"status\":\"disputed\",\"note\":\"почему\"}]}\n```\n</mecode_fix>",
            "Check each one against the code. Fix what is right and make sure the fix works. \
            If a finding is wrong, do not change files because of it and explain why. \
            Briefly tell the user what you did: in English if the [user] message is in English, otherwise in the language of that message. Then end your answer with exactly this block:\n\
            ```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"fixed\"},{\"n\":2,\"status\":\"disputed\",\"note\":\"why\"}]}\n```\n</mecode_fix>"));
        text
    }

    /// Итог для чата: понятен и без интерфейса Mecode, данные для карточки лежат в блоке.
    pub fn summary(&self, files: &[String], doer: &str, reviewer: &str) -> String {
        let count = |state| self.findings.iter().filter(|f| f.state == state).count();
        let (fixed, open) = (count(FindingState::Fixed), count(FindingState::Open));
        let head = match (&self.reason, self.approved, open) {
            (Some(reason), ..) => reason.clone(),
            (None, true, _) if self.findings.is_empty() => format!("{reviewer} проверил работу {doer}, замечаний нет."),
            (None, true, _) => format!("{reviewer} проверил работу {doer}. Исправлено замечаний: {fixed}."),
            (None, false, _) => format!("Круги проверки закончились. Исправлено: {fixed}, осталось: {open}."),
        };
        let data = serde_json::json!({
            "doer": self.doer, "reviewer": self.reviewer, "rounds": self.round, "approved": self.approved, "reason": self.reason,
            "stopped": self.stage == PairStage::Stopped, "files": files, "findings": self.findings, "spent": self.spent,
            "seconds": self.finished_at.map(|end| (end - self.started_at).num_seconds().max(0)),
        });
        format!("{head}\n\n```mecode-pair\n{data}\n```")
    }
}

impl Finding {
    fn line(&self) -> String {
        self.file.as_ref().map_or_else(|| self.text.clone(), |file| format!("{file}: {}", self.text))
    }
}

struct Raised { known: Option<usize>, file: Option<String>, text: String }

/// `None` — блока нет или он испорчен: догадываться об итоге по тексту нельзя.
/// Первым идёт ответ, открывал ли проверяющий файлы сам: без этого «замечаний нет» ничего не значит.
fn parse_review(said: &str) -> Option<(bool, Vec<Raised>)> {
    let found = block(said, "mecode-review")?;
    Some((found["opened"] == true, found["findings"].as_array()?.iter().take(MAX_FINDINGS).filter_map(|item| {
        let text = clip(item["text"].as_str().or(item.as_str())?, 1200);
        (!text.is_empty()).then(|| Raised {
            known: item["n"].as_u64().and_then(|n| usize::try_from(n).ok()?.checked_sub(1)),
            file: item["file"].as_str().map(|file| clip(file, 300)).filter(|file| !file.is_empty()),
            text,
        })
    }).collect()))
}

/// Последний блок с таким именем: в начале ответа агент мог его только процитировать.
fn block(said: &str, name: &str) -> Option<Value> {
    let start = said.rfind(&format!("```{name}"))? + 3 + name.len();
    let body = &said[start..];
    let end = body.find("\n```").unwrap_or(body.len());
    serde_json::from_str(body[..end].trim()).ok()
}

fn clip(text: &str, max: usize) -> String {
    crate::agents::clip(text, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(rounds: u8) -> PairRun {
        let start = PairStart { task: "t".into(), doer: AgentId::Claude, reviewer: AgentId::Codex, max_rounds: rounds, attachments: vec![] };
        start.validate().unwrap();
        PairRun::new(&start, 1)
    }
    fn step(run: &mut PairRun, said: &str) -> Next { run.advance(said, &["a.rs".into()], "Claude", "Codex") }
    fn review(findings: &str) -> String { format!("Вывод\n```mecode-review\n{{\"opened\":true,\"findings\":{findings}}}\n```") }

    #[test]
    fn clean_work_ends_after_one_review() {
        let mut run = run(2);
        let Next::Ask { agent, prompt, read_only } = step(&mut run, "Сделал") else { panic!() };
        assert!(agent == AgentId::Codex && read_only && prompt.contains("a.rs") && prompt.contains("Claude"));
        assert_eq!(step(&mut run, &review("[]")), Next::Finish);
        assert!(run.approved && run.stage == PairStage::Done && run.owner().is_none());
        assert!(run.summary(&[], "Claude", "Codex").starts_with("Codex проверил работу Claude, замечаний нет."));
    }

    #[test]
    fn findings_are_fixed_argued_and_counted() {
        let mut run = run(2);
        step(&mut run, "Сделал");
        let Next::Ask { agent, prompt, read_only } = step(&mut run, &review(
            r#"[{"file":"a.rs:1","text":"падает"},{"text":"лишнее"},{"text":"нет теста"}]"#)) else { panic!() };
        assert!(agent == AgentId::Claude && !read_only && prompt.contains("1. a.rs:1: падает") && prompt.contains("3. нет теста"));
        let Next::Ask { prompt, read_only, .. } = step(&mut run,
            "Готово\n```mecode-fixes\n{\"items\":[{\"n\":1,\"status\":\"fixed\"},{\"n\":2,\"status\":\"disputed\",\"note\":\"нужно по задаче\"}]}\n```") else { panic!() };
        assert!(read_only && run.round == 2 && prompt.contains("2. лишнее — не согласен: нужно по задаче"));
        // Тест так и не написан, а с возражением проверяющий согласился. Кругов больше нет.
        assert_eq!(step(&mut run, &review(r#"[{"n":3,"text":"теста всё ещё нет"}]"#)), Next::Finish);
        let states: Vec<_> = run.findings.iter().map(|f| f.state).collect();
        assert_eq!(states, [FindingState::Fixed, FindingState::Dropped, FindingState::Open]);
        assert!(!run.approved && run.stage == PairStage::Done);
        let text = run.summary(&["a.rs".into()], "Claude", "Codex");
        assert!(text.starts_with("Круги проверки закончились. Исправлено: 1, осталось: 1."), "{text}");
        assert_eq!(block(&text, "mecode-pair").unwrap()["findings"][2]["text"], "теста всё ещё нет");
    }

    #[test]
    fn review_without_verdict_is_not_an_approval() {
        for said in ["Всё отлично!", "```mecode-review\nне json\n```", "```mecode-review\n{\"verdict\":\"ok\"}\n```"] {
            let mut run = run(1);
            step(&mut run, "Сделал");
            assert_eq!(step(&mut run, said), Next::Finish);
            assert!(!run.approved && run.reason.as_deref().unwrap().contains("не назвал итог"), "{said}");
        }
    }

    #[test]
    fn unread_files_are_not_approved() {
        for block in [r#"{"opened":false,"findings":[]}"#, r#"{"findings":[]}"#] {
            let mut run = run(2);
            step(&mut run, "Сделал");
            assert_eq!(step(&mut run, &format!("```mecode-review\n{block}\n```")), Next::Finish);
            assert!(!run.approved && run.reason.as_deref().unwrap().contains("не подтвердил"), "{block}");
        }
    }

    #[test]
    fn pair_needs_two_agents_and_a_sandboxed_reviewer() {
        let start = |doer, reviewer, rounds| PairStart { task: "t".into(), doer, reviewer, max_rounds: rounds, attachments: vec![] }.validate();
        let acp = AgentId::AcpProfile(uuid::Uuid::new_v4());
        assert!(start(acp, AgentId::Claude, 2).is_ok());
        assert!(start(AgentId::Claude, AgentId::Claude, 2).is_err() && start(AgentId::Claude, acp, 2).is_err());
        assert!(start(AgentId::Claude, AgentId::Codex, 0).is_err() && start(AgentId::Claude, AgentId::Codex, 4).is_err());
    }
}
