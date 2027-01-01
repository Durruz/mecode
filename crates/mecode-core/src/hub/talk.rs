//! Общий и личные чаты «Штаба». История каждого собеседника хранится отдельно.
//!
//! Claude, Codex и модели API отвечают в обычном чате Mecode «Общий чат», ответ переносится в ленту.
//! Dot и Duet узнают о сообщении событием MCP и отвечают инструментом `reply`. Подписка агента живёт
//! в памяти: в ней чужой ключ подписи, на диск и в снимок он не попадает.
use super::{Hub, shared::uid};
use crate::{model::AgentId, shtab::Shared, words::say};
use anyhow::{Context, bail, ensure};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::{Arc, Mutex}};

const ROWS: usize = 300;
const TEXT: usize = 20_000;
/// Сколько прежних реплик получает тот, кто отвечает.
const CONTEXT: usize = 12;

/// Куда сообщать агенту о новом сообщении.
#[derive(Clone)]
pub struct Listener {
    pub url: String,
    pub secret: String,
    pub expires: DateTime<Utc>,
}
#[derive(Default)]
pub(super) struct Listeners(Mutex<(u64, HashMap<String, Listener>)>);

impl Listeners {
    // Вызывается под блокировкой Штаба. Проверка адреса могла ещё идти при отзыве доступа.
    pub(super) fn invalidate(&self, agent: Option<&str>) -> bool {
        let mut state = self.0.lock().unwrap();
        state.0 = state.0.wrapping_add(1);
        if let Some(id) = agent { return state.1.remove(id).is_some(); }
        let changed = !state.1.is_empty();
        state.1.clear();
        changed
    }
}

fn local_agent(id: &str) -> Option<AgentId> { serde_json::from_value(json!(id)).ok() }
fn text_of(value: &Value) -> anyhow::Result<&str> {
    let text = value.as_str().unwrap_or_default().trim();
    ensure!(!text.is_empty() && text.chars().count() <= TEXT, "talk_text");
    Ok(text)
}
fn row<'a>(talk: &'a mut [Value], id: &str) -> anyhow::Result<&'a mut Value> {
    talk.iter_mut().find(|r| r["id"] == id).context("message")
}
/// Номер сообщения выдаёт сервер. Ищем только в общей ленте и личной ленте адресата.
pub(super) fn thread<'a>(shared: &'a mut Shared, agent: &str, id: &str) -> &'a mut Vec<Value> {
    shared.direct.get_mut(agent).filter(|rows| rows.iter().any(|r| r["id"] == id)).unwrap_or(&mut shared.talk)
}
/// Назначение, которое ещё ждёт ответа.
pub(super) fn waiting<'a>(row: &'a mut Value, agent: &str) -> Option<&'a mut Value> {
    row["to"].as_array_mut()?.iter_mut().find(|t| t["id"] == agent && t["state"] == "wait")
}
pub(super) fn push(talk: &mut Vec<Value>, row: Value) {
    talk.push(row);
    let extra = talk.len().saturating_sub(ROWS);
    talk.drain(..extra);
}

impl Hub {
    pub fn subscription_version(&self) -> u64 { self.listeners.0.lock().unwrap().0 }
    pub fn listen(&self, agent: &str, key: &str, version: u64, listener: Listener) -> anyhow::Result<()> {
        {
            let d = self.shtab.lock().unwrap();
            ensure!(d.access.get(agent) == Some(&crate::shtab::digest(key)));
            ensure!(d.shared.permissions.get(agent).is_some_and(|mode| mode == "write"));
            let mut state = self.listeners.0.lock().unwrap();
            ensure!(state.0 == version);
            state.1.insert(agent.into(), listener);
        }
        // Снимок сам подписку не хранит, но окно должно узнать, что агент на связи.
        self.touch_desk();
        Ok(())
    }
    pub fn unlisten(&self, agent: &str) {
        if self.listeners.invalidate(Some(agent)) { self.touch_desk(); }
    }
    pub fn close_listeners(&self) {
        if self.listeners.invalidate(None) { self.touch_desk(); }
    }
    pub fn listener(&self, agent: &str) -> Option<Listener> {
        // Отозванная ссылка или снятый доступ прекращают и события.
        let allowed = { let d = self.shtab.lock().unwrap(); d.access.contains_key(agent) && d.shared.permissions.get(agent).is_some_and(|m| m == "write") };
        if !allowed { return None; }
        self.listeners.0.lock().unwrap().1.get(agent).filter(|l| l.expires > Utc::now()).cloned()
    }

    /// Сообщение человека. Возвращает его номер и облачных агентов, которым пора послать событие.
    pub fn talk_say(self: &Arc<Self>, c: &Value) -> anyhow::Result<(String, Vec<String>)> {
        let text = text_of(&c["text"])?.to_owned();
        let to: Vec<String> = serde_json::from_value(c["to"].clone())?;
        let direct = c["op"] == "direct";
        ensure!(!to.is_empty() && to.len() <= 20);
        ensure!(!direct || to.len() == 1, "{}", say("Выберите одного собеседника.", "Choose one recipient."));
        for (i, id) in to.iter().enumerate() {
            ensure!(!to[..i].contains(id), "дважды один агент");
            self.can_answer(id)?;
        }
        let id = uid();
        let now = Utc::now();
        self.change_desk(|d| {
            let rows = if direct { d.shared.direct.entry(to[0].clone()).or_default() } else { &mut d.shared.talk };
            push(rows, json!({"id": id, "author": "user", "text": text, "at": now, "to": to.iter().map(|a| json!({"id": a, "state": "wait", "at": now})).collect::<Vec<_>>()}));
            Ok(())
        })?;
        Ok((id.clone(), self.ask(&id, &text, &to, direct)))
    }

    /// Отвечать будет другой. Ответ прежнего после этого не принимается.
    pub fn talk_move(self: &Arc<Self>, c: &Value) -> anyhow::Result<(String, Vec<String>)> {
        let (id, from, to) = (c["id"].as_str().context("id")?, c["from"].as_str().context("from")?, c["to"].as_str().context("to")?);
        ensure!(from != to);
        self.can_answer(to)?;
        let text = self.change_desk(|d| {
            let row = row(&mut d.shared.talk, id)?;
            ensure!(waiting(row, to).is_none(), "уже назначен");
            waiting(row, from).context("уже ответил")?["state"] = json!("moved");
            row["to"].as_array_mut().context("to")?.push(json!({"id": to, "state": "wait", "at": Utc::now()}));
            Ok(row["text"].as_str().unwrap_or_default().to_owned())
        })?;
        let to = vec![to.to_owned()];
        Ok((id.into(), self.ask(id, &text, &to, false)))
    }

    fn can_answer(&self, id: &str) -> anyhow::Result<()> {
        if self.cloud_profile(id).is_some() {
            ensure!(self.listener(id).is_some(), "Этот агент не подписан на сообщения. С ним можно говорить только лично.");
        } else {
            let agent = local_agent(id).context("Неизвестный агент")?;
            ensure!(self.agent_enabled(&self.preferences(), agent), "{}", say("Исполнитель отключён в настройках.", "The recipient is disabled in settings."));
        }
        Ok(())
    }

    fn ask(self: &Arc<Self>, id: &str, text: &str, to: &[String], direct: bool) -> Vec<String> {
        let (cloud, local): (Vec<_>, Vec<_>) = to.iter().cloned().partition(|a| crate::shtab::cloud_id(a));
        for agent in local {
            let _guard = self.talk_dispatch.lock().unwrap();
            let Err(error) = self.ask_local(id, text, &agent, direct) else { continue };
            let _ = self.change_desk(|d| {
                if let Some(t) = waiting(row(thread(&mut d.shared, &agent, id), id)?, &agent) {
                    t["state"] = json!("error");
                    t["error"] = json!(crate::shtab::safe_line(&error.to_string(), 300));
                }
                Ok(())
            });
        }
        cloud
    }

    /// Вызывается под talk_dispatch: две одновременные отправки не заведут два диалога.
    fn direct_room(&self, agent: AgentId) -> anyhow::Result<String> {
        let rooms = self.rooms.lock().unwrap();
        if let Some(st) = rooms.values().find(|st| st.room.shtab_direct == Some(agent) && !st.room.archived) {
            return Ok(st.room.id.clone());
        }
        drop(rooms);
        let workspace = self.data_dir.join("shtab").join("direct").join(agent.name());
        std::fs::create_dir_all(&workspace)?;
        let title = format!("{} · {}", say("Лично", "Direct"), self.agent_name(agent));
        let mut room = self.new_room(&title, workspace)?;
        room.shtab_direct = Some(agent);
        room.default_target = agent.into();
        Ok(self.insert_room(room)?.id)
    }

    fn ask_local(self: &Arc<Self>, id: &str, text: &str, agent: &str, direct: bool) -> anyhow::Result<()> {
        let target = local_agent(agent).context("agent")?;
        let (room, text) = if direct {
            (self.direct_room(target)?, text.to_owned())
        } else {
            self.group_context(text, agent)?
        };
        self.deliver_desk(&room, &text, Default::default(), Some(target), super::desk_turns::Source::Talk(id))?;
        Ok(())
    }

    /// Между собой локальные участники видят общую историю сами, реплики Dot и Duet добавляем.
    fn group_context(&self, text: &str, agent: &str) -> anyhow::Result<(String, String)> {
        let (room, news) = {
            let d = self.shtab.lock().unwrap();
            let heard = d.shared.talk.iter().rposition(|r| r["author"] == agent).map_or(0, |i| i + 1);
            let names: HashMap<&str, &str> = d.shared.profiles.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect();
            let news: Vec<String> = d.shared.talk[heard..].iter().rev().take(CONTEXT)
                .filter_map(|r| Some(format!("{}: {}", names.get(r["author"].as_str()?)?, r["text"].as_str()?))).collect();
            (d.shared.talk_room.clone(), news)
        };
        let room = match room.filter(|id| self.room(id).is_ok_and(|r| r.room.shtab_direct.is_none())) {
            Some(id) => id,
            None => {
                let room = self.create_quick_room("", None)?;
                self.rename(&room.id, crate::words::say("Общий чат", "Group chat"))?;
                self.change_desk(|d| { d.shared.talk_room = Some(room.id.clone()); Ok(()) })?;
                room.id
            }
        };
        let text = if news.is_empty() { text.to_owned() } else {
            let news: Vec<_> = news.into_iter().rev().collect();
            format!("{}\n\n<group_chat>\n{}\n</group_chat>", text, news.join("\n"))
        };
        Ok((room, text))
    }

    /// Уведомляем только назначенного получателя, пока от него ждут ответа.
    pub fn talk_notification(&self, id: &str, agent: &str) -> Option<Value> {
        let d = self.shtab.lock().unwrap();
        let assigned = |r: &&Value| r["id"] == id && r["to"].as_array().is_some_and(|targets|
            targets.iter().any(|t| t["id"] == agent && t["state"] == "wait"));
        if let Some(r) = d.shared.talk.iter().find(assigned) {
            return Some(json!({"message": id, "text": r["text"]}));
        }
        let r = d.shared.direct.get(agent)?.iter().find(assigned)?;
        Some(json!({"message": id, "text": r["text"], "direct": true}))
    }

    /// Итог отправки события: видно, дошло ли оно до сервиса агента.
    pub fn talk_told(&self, id: &str, agent: &str, error: Option<String>) {
        let _ = self.change_desk(|d| {
            if let Some(t) = waiting(row(thread(&mut d.shared, agent, id), id)?, agent) {
                match &error { None => t["told_at"] = json!(Utc::now()), Some(e) => t["problem"] = json!(e) }
            }
            Ok(())
        });
    }
}

/// Одна выдача — один диалог. По событию берём его ленту. Старым клиентам без
/// номера сначала отдаём непрочитанные назначения, потом уже прочитанные.
pub(super) fn inbox(shared: &mut Shared, agent: &str, message: Option<&str>) -> Value {
    let priority = |rows: &[Value]| rows.iter()
        .filter(|r| message.is_none_or(|id| r["id"] == id))
        .filter_map(|r| r["to"].as_array()?.iter().find(|t| t["id"] == agent && t["state"] == "wait"))
        .map(|t| if t["got_at"].is_null() { 2 } else { 1 }).max().unwrap_or(0);
    let group = priority(&shared.talk);
    let direct = shared.direct.get(agent).map_or(0, |rows| priority(rows));
    if group == 0 && direct == 0 { return json!({"messages": []}); }
    let rows = if direct > group { shared.direct.get_mut(agent).unwrap() } else { &mut shared.talk };
    let now = Utc::now();
    let mut asked = vec![];
    for r in &mut *rows {
        if let Some(t) = waiting(r, agent) {
            if t["got_at"].is_null() { t["got_at"] = json!(now); }
            asked.push(json!({"message": r["id"], "text": r["text"], "at": r["at"]}));
        }
    }
    let recent: Vec<_> = rows.iter().rev().take(CONTEXT).map(|r| json!({"author": r["author"], "text": r["text"], "at": r["at"]})).collect();
    let mut result = json!({"messages": asked, "recent": recent.into_iter().rev().collect::<Vec<_>>()});
    if direct > group { result["direct"] = json!(true); }
    if direct > 0 && group > 0 { result["more"] = json!(true); }
    result
}
/// Инструмент `reply`. Отвечает только тот, кого назначили, и один раз.
pub(super) fn reply(shared: &mut crate::shtab::Shared, agent: &str, c: &Value) -> anyhow::Result<Value> {
    let id = c["message"].as_str().context("message")?;
    let text = text_of(&c["text"])?;
    let rows = thread(shared, agent, id);
    let found = row(rows, id)?;
    let Some(t) = waiting(found, agent) else {
        // Повтор того же ответа после обрыва связи ошибкой не считаем.
        if rows.iter().any(|r| r["re"] == id && r["author"] == agent && r["text"] == text) { return Ok(json!({"ok": true})); }
        bail!("not assigned");
    };
    t["state"] = json!("done");
    t["done_at"] = json!(Utc::now());
    push(rows, json!({"id": uid(), "author": agent, "text": text, "at": Utc::now(), "re": id}));
    Ok(json!({"ok": true}))
}
/// Подписка живёт не дольше суток: сервис агента продлевает её сам.
pub fn lifetime(wanted_ms: Option<u64>) -> DateTime<Utc> {
    Utc::now() + Duration::milliseconds(wanted_ms.unwrap_or(u64::MAX).clamp(60_000, 86_400_000) as i64)
}
