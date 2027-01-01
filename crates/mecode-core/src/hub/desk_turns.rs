//! Один локальный запрос Штаба соответствует одному ходу конкретного исполнителя.
//! Порядок блокировок тот же, что у отправки сообщения: комнаты, журнал, Штаб.
use super::{Hub, RoomState, prompts::workflow_choices, shared::{field, uid}, talk};
use crate::{
    model::{AgentId, Author, Message, MessageKind},
    runs::{RunRecord, RunStatus},
    shtab::{LocalOwner, LocalTurn, Shtab, TaskStatus as Status, safe_line},
    words::say,
};
use anyhow::{Context, ensure};
use chrono::Utc;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) enum Source<'a> {
    User,
    Other,
    Task(&'a str),
    Talk(&'a str),
    Answer(&'a str, u64),
}

pub(super) struct Binding {
    owner: LocalOwner,
    reply_to: Option<u64>,
}

fn question<'a>(d: &'a Shtab, id: &str, seq: u64) -> anyhow::Result<&'a LocalTurn> {
    d.local_turns.iter().find(|t| {
        matches!(&t.owner, LocalOwner::Task(task) if task == id)
            && t.question.as_ref().is_some_and(|q| q["seq"] == seq)
    }).context(say("На этот вопрос уже ответили.", "This question was already answered."))
}

impl Hub {
    /// Предыдущие версии сохраняли только номер сообщения. Без привязки к
    /// запуску нельзя выбирать ответ из истории или навсегда блокировать карточку.
    /// Проверяем один раз при загрузке, до отправки новых сообщений.
    pub(super) fn recover_unbound_desk_chats(&self) {
        {
            let d = self.shtab.lock().unwrap();
            if d.shared.chat_seq.is_empty() && d.shared.talk.is_empty() && d.shared.direct.is_empty() { return; }
        }
        if let Err(e) = self.change_desk(|d| {
            let reason = say("Не удалось связать ответ с запросом. Проверьте исходный чат.",
                             "The reply could not be matched to the request. Check the original chat.");
            let at = Utc::now();
            for task in &mut d.tasks {
                if !d.shared.chat_seq.contains_key(&task.id) || d.local_turns.iter().any(|t|
                    matches!(&t.owner, LocalOwner::Task(id) if *id == task.id)) { continue; }
                d.shared.chat_seq.remove(&task.id);
                d.shared.chat_questions.remove(&task.id);
                task.status = Status::Review;
                task.updated_at = at;
                d.shared.results.entry(task.id.clone()).or_default().push(json!({
                    "text": reason, "author": task.agent_id, "at": at, "error": true
                }));
            }
            for row in d.shared.talk.iter_mut().chain(d.shared.direct.values_mut().flatten()) {
                let id = row["id"].clone();
                let Some(to) = row.get_mut("to").and_then(Value::as_array_mut) else { continue };
                for target in to.iter_mut().filter(|v| v["state"] == "wait") {
                    let Ok(agent) = serde_json::from_value::<AgentId>(target["id"].clone()) else { continue };
                    if d.local_turns.iter().any(|t| t.agent == agent && matches!(&t.owner,
                        LocalOwner::Talk(message) if id == *message)) { continue; }
                    target["state"] = json!("error");
                    target["error"] = json!(reason);
                    target["done_at"] = json!(at);
                }
            }
            Ok(())
        }) {
            tracing::warn!("Штаб не смог восстановить незавершённые запросы: {e}");
        }
    }

    pub fn answer_desk_chat(self: &Arc<Self>, c: &Value) -> anyhow::Result<()> {
        let id = field(c, "id", 64)?;
        let seq = c["seq"].as_u64().context("seq")?;
        let text = field(c, "text", 20_000)?;
        let (room, agent, prompt) = {
            let d = self.shtab.lock().unwrap();
            let turn = question(&d, id, seq)?;
            let task = d.tasks.iter().find(|t| t.id == id).context("task")?;
            let asked = turn.question.as_ref().and_then(|q| q["text"].as_str()).unwrap_or_default();
            let prompt = format!("{} «{}»\n{}\n{}", say("Ответ по задаче", "Reply to task"), task.title, asked, text);
            (turn.room.clone(), turn.agent, prompt)
        };
        self.deliver_desk(&room, &prompt, Default::default(), Some(agent), Source::Answer(id, seq))?;
        Ok(())
    }

    /// Проверка и запись идут под одной блокировкой комнаты. Два окна не ответят
    /// на один и тот же вопрос, даже если у них одинаковый снимок.
    pub(super) fn desk_binding(&self, st: &RoomState, source: Source<'_>, targets: &[AgentId]) -> anyhow::Result<Option<Binding>> {
        let (owner, reply_to) = match source {
            Source::Other => return Ok(None),
            Source::Task(id) => (LocalOwner::Task(id.into()), None),
            Source::Talk(id) => (LocalOwner::Talk(id.into()), None),
            Source::Answer(id, seq) => {
                let d = self.shtab.lock().unwrap();
                let t = question(&d, id, seq)?;
                ensure!(t.room == st.room.id && targets == [t.agent], "agent");
                (t.owner.clone(), Some(seq))
            }
            Source::User => {
                // Ответ из исходного чата однозначен, только если его последняя
                // содержательная реплика и есть вопрос назначенного исполнителя.
                let d = self.shtab.lock().unwrap();
                if d.shared.chat_questions.is_empty() { return Ok(None); }
                let Some(last) = st.messages.iter().rev().find(|m| matches!(m.kind, MessageKind::Chat | MessageKind::Error)) else { return Ok(None) };
                let Some(t) = d.local_turns.iter().find(|t| t.room == st.room.id
                    && targets.contains(&t.agent) && t.question.as_ref().is_some_and(|q| q["seq"] == last.seq)) else { return Ok(None) };
                (t.owner.clone(), Some(last.seq))
            }
        };
        ensure!(!targets.is_empty(), "{}", say("Исполнитель отключён в настройках.", "The recipient is disabled in settings."));
        Ok(Some(Binding { owner, reply_to }))
    }

    pub(super) fn attach_desk_turn(&self, room: &str, targets: &[AgentId], seq: u64, binding: Binding) -> anyhow::Result<()> {
        self.change_desk(|d| {
            let mut failed = false;
            let mut who = None;
            match &binding.owner {
                LocalOwner::Task(id) => {
                    if let Some(reply) = binding.reply_to {
                        let t = question(d, id, reply)?;
                        failed = t.failed;
                        who = Some(t.agent);
                        d.local_turns.retain(|t| t.room != room || t.question.as_ref().is_none_or(|q| q["seq"] != reply));
                    }
                    d.shared.chat_seq.insert(id.clone(), seq);
                }
                LocalOwner::Talk(id) => {
                    let agent = targets[0].name();
                    let rows = talk::thread(&mut d.shared, &agent, id);
                    let row = rows.iter_mut().find(|r| r["id"] == *id).context("message")?;
                    let target = talk::waiting(row, &agent).context("already moved")?;
                    ensure!(target["seq"].is_null(), "already sent");
                    target["seq"] = json!(seq);
                }
            }
            for &agent in targets.iter().filter(|&&a| who.is_none_or(|own| a == own)) {
                d.local_turns.push(LocalTurn {
                    room: room.into(), agent, seq, run: None, owner: binding.owner.clone(), question: None, failed,
                });
            }
            if let LocalOwner::Task(id) = &binding.owner { update_task(d, id, failed); }
            Ok(())
        })
    }

    pub(super) fn desk_queued(&self, room: &str, agent: Option<AgentId>) -> bool {
        self.shtab.lock().unwrap().local_turns.iter().any(|t| {
            t.room == room && t.run.is_none() && agent.is_none_or(|a| t.agent == a)
        })
    }

    /// Другой получатель мог уже начать и даже закончить следующий запрос.
    /// Границу берём из сообщения, а не из списка ещё незавершённых запусков.
    pub(super) fn desk_segment(&self, st: &RoomState, agent: AgentId, fresh: &mut Vec<Message>) -> (Option<u64>, bool) {
        let d = self.shtab.lock().unwrap();
        let pending = |m: &Message| m.author == Author::User && d.local_turns.iter().any(|t| {
            t.run.is_none() && t.room == st.room.id && t.agent == agent && t.seq == m.seq
        });
        let Some(index) = fresh.iter().position(pending) else { return (None, false) };
        let seq = fresh[index].seq;
        let more = fresh[index + 1..].iter().any(|m| m.author == Author::User && (m.to.contains(&agent) || pending(m)));
        fresh.truncate(index + 1);
        fresh.retain(|m| m.seq == seq || m.author != Author::User || m.to.is_empty() || m.to.contains(&agent));
        (Some(seq), more)
    }

    pub(super) fn bind_desk_run(&self, room: &str, agent: AgentId, seq: u64, run: &str) {
        if let Err(e) = self.change_desk(|d| {
            let t = d.local_turns.iter_mut().find(|t| t.room == room && t.agent == agent && t.seq == seq && t.run.is_none()).context("turn")?;
            t.run = Some(run.to_owned());
            Ok(())
        }) {
            tracing::warn!("Штаб не смог сохранить номер запуска: {e}");
        }
    }

    pub(super) fn finish_desk_run(&self, st: &RoomState, run: &RunRecord) {
        let matches = |t: &LocalTurn| t.run.as_deref() == Some(run.id.as_str()) && t.question.is_none();
        if !self.shtab.lock().unwrap().local_turns.iter().any(matches) { return; }
        let result = run_result(st, run);
        if let Err(e) = self.change_desk(|d| {
            if let Some(i) = d.local_turns.iter().position(matches) { finish(d, i, result); }
            Ok(())
        }) {
            tracing::warn!("Штаб не смог записать результат: {e}");
        }
    }

    /// Отмена до старта, удаление комнаты и перезапуск не дают finish обычного хода.
    /// При отсутствии точной записи не пробуем последнее сообщение в чате.
    pub(super) fn settle_desk_chats(&self) {
        if self.shtab.lock().unwrap().local_turns.is_empty() { return; }
        let rooms = self.rooms.lock().unwrap();
        let runs = self.runs.lock().unwrap();
        let pending = self.shtab.lock().unwrap().local_turns.clone();
        let mut updates = Vec::new();
        for t in pending {
            let result = if let Some(st) = rooms.get(&t.room) {
                if t.question.is_some() { continue; }
                if let Some(run) = runs.iter().find(|r| t.run.as_ref() == Some(&r.id)) {
                    if !run.status.is_terminal() { continue; }
                    run_result(st, run)
                } else {
                    if st.room.queued.contains(&t.agent) || st.room.in_flight.contains(&t.agent) || st.running.contains_key(&t.agent) { continue; }
                    Err(say("Ход не начался или был остановлен.", "The turn did not start or was stopped.").to_owned())
                }
            } else {
                Err(say("Чат удалён.", "The chat was deleted.").to_owned())
            };
            updates.push((t, result));
        }
        drop(runs);
        if updates.is_empty() { return; }
        if let Err(e) = self.change_desk(|d| {
            for (t, result) in updates {
                if let Some(i) = d.local_turns.iter().position(|v| v.room == t.room && v.agent == t.agent && v.seq == t.seq) {
                    finish(d, i, result);
                }
            }
            Ok(())
        }) {
            tracing::warn!("Штаб не смог восстановить результат: {e}");
        }
    }
}

type ResultText = Result<(u64, String), String>;

fn run_result(st: &RoomState, run: &RunRecord) -> ResultText {
    if run.status != RunStatus::Ok {
        let reason = match run.status {
            RunStatus::Canceled => say("Остановлено пользователем.", "Stopped by the user."),
            RunStatus::Interrupted => say("Ход прерван перезапуском.", "The turn was interrupted by a restart."),
            _ => say("Ошибка запуска.", "Run failed."),
        };
        return Err(run.error.clone().unwrap_or_else(|| reason.into()));
    }
    st.messages.read().iter().find(|m| {
        Some(m.seq) == run.response_seq && m.author == Author::from(run.agent)
            && m.kind == MessageKind::Chat && m.seq > run.last_seq && !m.text.trim().is_empty()
    }).map(|m| (m.seq, m.text.clone()))
      .ok_or_else(|| say("Исполнитель не прислал результат.", "The agent did not return a result.").into())
}

fn ask(text: &str, seq: u64, agent: AgentId) -> Option<Value> {
    let (text, options) = workflow_choices(text).or_else(|| {
        let body = text.split("\n```mecode-").next()?.trim();
        body.ends_with('?').then(|| (body.to_owned(), Vec::new()))
    })?;
    Some(json!({"text": text, "options": options, "seq": seq, "agent": agent}))
}

fn finish(d: &mut Shtab, index: usize, result: ResultText) {
    let mut t = d.local_turns.remove(index);
    let at = Utc::now();
    let (seq, text, failed) = match result {
        Ok((seq, text)) => (Some(seq), text, false),
        Err(reason) => (None, reason, true),
    };
    let question = seq.and_then(|seq| ask(&text, seq, t.agent));
    match t.owner.clone() {
        LocalOwner::Task(id) => {
            let any_failed = t.failed || failed;
            if question.is_some() {
                t.question = question;
                d.local_turns.push(t);
            } else {
                d.shared.results.entry(id.clone()).or_default().push(json!({
                    "text":text, "author":t.room, "agent":t.agent, "at":at, "error":failed,
                    "run":t.run, "request_seq":t.seq, "response_seq":seq
                }));
            }
            update_task(d, &id, any_failed);
        }
        LocalOwner::Talk(id) => {
            let agent = t.agent.name();
            let rows = talk::thread(&mut d.shared, &agent, &id);
            let Some(row) = rows.iter_mut().find(|r| r["id"] == id) else { return };
            let Some(target) = talk::waiting(row, &agent) else { return };
            if target["seq"] != t.seq { return; }
            target["run"] = json!(t.run);
            target["state"] = json!(if failed { "error" } else { "done" });
            target["done_at"] = json!(at);
            if failed {
                target["error"] = json!(safe_line(&text, 300));
            } else {
                let text = question.as_ref().and_then(|q| q["text"].as_str()).unwrap_or(&text);
                talk::push(rows, json!({
                    "id":uid(), "author":t.agent, "text":text, "at":at, "re":id,
                    "run":t.run, "response_seq":seq
                }));
            }
        }
    }
}

/// В одной комнате могут отвечать несколько адресатов. Вопрос остаётся открытым,
/// даже если сосед уже прислал результат. Ошибку тоже нельзя затереть успехом.
fn update_task(d: &mut Shtab, id: &str, failed: bool) {
    let Some(task) = d.tasks.iter_mut().find(|t| t.id == id) else { return };
    let mut pending = false;
    let mut question = None;
    for t in d.local_turns.iter_mut().filter(|t| matches!(&t.owner, LocalOwner::Task(task) if task == id)) {
        pending = true;
        t.failed |= failed;
        if question.is_none() { question = t.question.clone(); }
    }
    d.shared.chat_questions.remove(id);
    task.updated_at = Utc::now();
    task.status = if let Some(q) = question {
        d.shared.chat_questions.insert(id.to_owned(), q);
        Status::Waiting
    } else if pending {
        Status::Working
    } else {
        d.shared.chat_seq.remove(id);
        if failed { Status::Review } else { Status::Done }
    };
}
