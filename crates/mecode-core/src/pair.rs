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
    /// Исполнитель спросил человека. После ответа работа пойдёт дальше сама.
    #[serde(default)]
    pub hold: bool,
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
            pending_seq: None, inflight: false, hold: false, findings: Vec::new(), approved: false, reason: None, spent: 0,
        }
    }

    pub fn active(&self) -> bool {
        !matches!(self.stage, PairStage::Done | PairStage::Stopped)
    }

    /// Работа идёт сама, человек ей сейчас не нужен.
    pub fn working(&self) -> bool { self.active() && !self.hold }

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
        self.hold = false;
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
                }
                self.fix_or_finish(reviewer)
            }
            PairStage::Done | PairStage::Stopped => Next::Finish,
        }
    }

    fn fix_or_finish(&mut self, reviewer: &str) -> Next {
        if self.findings.iter().any(|f| f.state == FindingState::Open) && self.round < self.max_rounds {
            self.stage = PairStage::Fixing;
            return Next::Ask { agent: self.doer, prompt: self.fix_prompt(reviewer), read_only: false };
        }
        self.close(PairStage::Done);
        Next::Finish
    }

    /// Работу проверила команда, а не агент, и она не прошла: круг засчитан, исполнитель получает её вывод замечанием.
    pub(crate) fn fail_check(&mut self, said: &str, command: &str, found: String, reviewer: &str) -> Next {
        if self.stage == PairStage::Fixing { self.take_fixes(said); }
        self.round += 1;
        // Та же команда падает снова: это прежнее замечание, а не новое.
        let known = self.findings.iter().position(|f| f.text.contains(&format!("`{command}`")));
        self.take_review(vec![Raised { known, file: None, text: clip(&found, 4000) }]);
        self.fix_or_finish(reviewer)
    }

    /// Человек продолжил остановленную работу: исполнитель снова получает то, что осталось.
    pub(crate) fn reopen(&mut self, reviewer: &str) -> Next {
        (self.finished_at, self.reason) = (None, None);
        self.fix_or_finish(reviewer)
    }

    /// Дальше идти незачем: работа закончена, но не до цели.
    pub(crate) fn give_up(&mut self, reason: impl Into<String>) {
        self.close(PairStage::Done);
        self.reason = Some(reason.into());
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
            "<mecode_review round=\"{}\" of=\"{}\">\nТолько чтение. Открой изменённые файлы и сверь работу {doer} с задачей [user]. Только ошибки, пропуски, регрессии и слова, которым противоречит код. Проверки, которые ты не смог запустить, замечанием не считай.\n",
            "<mecode_review round=\"{}\" of=\"{}\">\nRead only. Open changed files and check {doer}'s work against the [user] task. Report only bugs, omissions, regressions and claims the code contradicts. Checks you could not run are not findings.\n", self.round, self.max_rounds);
        if !files.is_empty() {
            text.push_str(&say_format!("Файлы: {}\n", "Files: {}\n", files.iter().take(40).cloned().collect::<Vec<_>>().join(", ")));
        }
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
        text.push_str(say(
            "JSON. Краткий summary и замечания: по-русски, если [user] писал по-русски, иначе на языке его сообщения. Не прочитал файлы сам — opened=false и причина. Новые ошибки с n=null. Нет ошибок — findings=[].",
            "JSON. Brief summary and findings: in English if the [user] message is in English, otherwise in the language of that message. If you did not read the files yourself, explain and set opened=false. New issues have n=null. No issues: findings=[]."));
        text.push_str("\n</mecode_review>");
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
        self.summary_with(files, doer, reviewer, serde_json::json!({}))
    }

    /// `more` — что ещё нужно карточке итога.
    pub(crate) fn summary_with(&self, files: &[String], doer: &str, reviewer: &str, more: Value) -> String {
        let count = |state| self.findings.iter().filter(|f| f.state == state).count();
        let (fixed, open) = (count(FindingState::Fixed), count(FindingState::Open));
        let head = match (&self.reason, self.approved, open) {
            (Some(reason), ..) => reason.clone(),
            (None, true, _) if self.findings.is_empty() => format!("{reviewer} проверил работу {doer}, замечаний нет."),
            (None, true, _) if fixed == 0 => format!("{reviewer} проверил работу {doer} и согласился с возражениями."),
            (None, true, _) => format!("{reviewer} проверил работу {doer}. Исправлено замечаний: {fixed}."),
            (None, false, _) => format!("Круги проверки закончились. Исправлено: {fixed}, осталось: {open}."),
        };
        let mut data = serde_json::json!({
            "doer": self.doer, "reviewer": self.reviewer, "rounds": self.round, "approved": self.approved, "reason": self.reason,
            "stopped": self.stage == PairStage::Stopped, "files": files, "findings": self.findings, "spent": self.spent,
            "seconds": self.finished_at.map(|end| (end - self.started_at).num_seconds().max(0)),
        });
        if let (Some(data), Value::Object(more)) = (data.as_object_mut(), more) { data.extend(more); }
        format!("{head}\n\n```mecode-pair\n{data}\n```")
    }
}

impl Finding {
    pub(crate) fn line(&self) -> String {
        self.file.as_ref().map_or_else(|| self.text.clone(), |file| format!("{file}: {}", self.text))
    }
}

/// Native output contract. Keep the existing fenced representation inside Mecode so
/// old histories, UI rendering and the state machine can keep the same format.
pub(crate) fn review_schema() -> Value {
    serde_json::json!({
        "type":"object", "additionalProperties":false,
        "required":["summary","opened","findings"],
        "properties":{
            "summary":{"type":"string"}, "opened":{"type":"boolean"},
            "findings":{"type":"array","items":{
                "type":"object","additionalProperties":false,
                "required":["file","text","n"],
                "properties":{"file":{"type":"string"},"text":{"type":"string"},"n":{"type":["integer","null"]}}
            }}
        }
    })
}

/// Тот же договор словами: для агентов, которым нельзя передать схему.
pub(crate) const REVIEW_SHAPE: &str = "\nJSON: {\"summary\":\"…\",\"opened\":true,\"findings\":[{\"file\":\"path:line\",\"text\":\"…\",\"n\":null}]}";

pub(crate) fn display_review(raw: &str) -> Option<String> {
    // Без схемы (`codex exec`) вокруг JSON бывают слова и разметка. Итог — последний подходящий объект.
    let value = raw.match_indices('{')
        .filter(|(at, _)| raw[..*at].rsplit('\n').next().is_some_and(|line| line.trim().is_empty()))
        .filter_map(|(at, _)| serde_json::Deserializer::from_str(&raw[at..]).into_iter::<Value>().next()?.ok())
        .rfind(|value| value["summary"].is_string() && value["findings"].is_array())?;
    let summary = value["summary"].as_str()?.trim();
    let opened = value["opened"].as_bool()?;
    let findings = value["findings"].as_array()?;
    if summary.is_empty() || findings.iter().any(|f| f["text"].as_str().is_none_or(|t| t.trim().is_empty())) {
        return None;
    }
    let report = serde_json::json!({"opened":opened,"findings":findings});
    Some(format!("{summary}\n```mecode-review\n{report}\n```"))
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

/// Убираем только конечный отчёт, уже разобранный автоматом пары.
pub(crate) fn without_report(text: &str) -> Option<&str> {
    let end = text.trim_end();
    for (name, field) in [("mecode-review", "findings"), ("mecode-fixes", "items")] {
        let marker = format!("```{name}");
        let Some((before, body)) = end.rsplit_once(&marker) else { continue };
        if !before.is_empty() && !before.ends_with('\n') { continue; }
        let json = body.strip_suffix("\n```")?.trim();
        if serde_json::from_str::<Value>(json).ok()?[field].is_array() {
            return Some(before.trim_end());
        }
    }
    None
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
    fn native_review_round_trip() {
        let response = display_review(r#"{"opened":true,"summary":"OK","findings":[]}"#).unwrap();
        assert!(response.starts_with("OK\n"));
        assert_eq!(parse_review(&response).map(|(ok, f)| (ok, f.len())), Some((true, 0)));
        assert!(display_review(r#"{"summary":"OK","findings":[]}"#).is_none());
        assert!(display_review(r#"{"opened":true,"summary":"OK","findings":[{}]}"#).is_none());
        let wrapped = "Прочитал файл.\n```json\n{\n \"summary\":\"Итог\",\n \"opened\":true,\"findings\":[]\n}\n```\nГотово.";
        assert!(display_review(wrapped).unwrap().starts_with("Итог\n"));
        assert!(display_review("Пример: {\"summary\":\"x\",\"opened\":true,\"findings\":[]}").is_none(), "цитата внутри строки — не итог");
    }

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
    fn pair_needs_two_agents_and_sane_rounds() {
        let start = |doer, reviewer, rounds| PairStart { task: "t".into(), doer, reviewer, max_rounds: rounds, attachments: vec![] }.validate();
        let acp = AgentId::AcpProfile(uuid::Uuid::new_v4());
        assert!(start(acp, AgentId::Claude, 2).is_ok());
        assert!(start(AgentId::Claude, AgentId::Claude, 2).is_err() && start(AgentId::Claude, acp, 2).is_ok());
        assert!(start(AgentId::Claude, AgentId::Codex, 0).is_err() && start(AgentId::Claude, AgentId::Codex, 4).is_err());
    }
}
