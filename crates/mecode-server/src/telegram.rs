//! Личный бот в Telegram: его кнопка открывает полное окно Mecode прямо в Telegram, а сообщения говорят, что агент закончил.
//!
//! Компьютер сам забирает сообщения (`getUpdates`), порт наружу не открывается. Бот слушает одного человека: того, кто
//! открыл его по ссылке с одноразовым кодом. Переписка в Telegram не уходит, только название чата и что в нём случилось.
//! Кто открыл мини-приложение, подписывает Telegram: <https://core.telegram.org/bots/webapps#validating-data-received-via-the-mini-app>.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use aws_lc_rs::hmac::{self, HMAC_SHA256, Key};
use chrono::{DateTime, Utc};
use mecode_core::model::Author;
use mecode_core::{AgentId, Event, Hub, MessageKind, say_format, secrets, words::say};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::phone::Commands;

const SERVICE: &str = "Telegram";
const OFFICIAL: &str = "https://api.telegram.org";
/// Ссылка с кодом живёт десять минут, пять ошибок её сжигают.
const CODE_LIFE: Duration = Duration::from_secs(10 * 60);
const CODE_ERRORS: u8 = 5;
/// Столько секунд Telegram держит запрос открытым, пока сообщений нет.
const LISTEN: u64 = 50;
/// Столько секунд подпись годится для входа. Дальше страницу открывают из бота заново.
const FRESH: i64 = 60 * 60;
/// Часы компьютера и Telegram могут расходиться.
const SKEW: i64 = 10 * 60;
/// Столько входов из Telegram помним: телефон, планшет, программа на другом компьютере.
const DEVICES: usize = 5;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Owner {
    user: i64,
    chat: i64,
    name: String,
}

/// `telegram.json`. Токена здесь нет: он там же, где другие ключи.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    bot: String,
    owner: Option<Owner>,
    offset: i64,
    /// Адрес, который сейчас открывает кнопка «Mecode» у поля ввода.
    button: Option<String>,
    /// Входы, выданные мини-приложению. Отозвали хоть один — бот больше не впускает.
    devices: Vec<String>,
    quiet: bool,
}

struct Invite {
    code: String,
    until: Instant,
    wrong: u8,
}

struct State {
    saved: Saved,
    stage: &'static str,
    error: Option<String>,
    invite: Option<Invite>,
    url: Option<String>,
    seal: Option<Key>,
}

pub struct Telegram {
    hub: Arc<Hub>,
    commands: Commands,
    folder: PathBuf,
    base: String,
    state: Mutex<State>,
    worker: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

enum Fail {
    Network,
    Refused { code: i64, why: String },
}

impl Fail {
    /// Токен отозван или введён с ошибкой: повторять незачем.
    fn lost(&self) -> bool {
        matches!(self, Self::Refused { code: 401 | 404, .. })
    }

    fn explain(&self) -> String {
        match self {
            Self::Network => say("Нет связи с Telegram. Проверьте интернет и прокси.", "Cannot reach Telegram. Check the internet connection and the proxy.").into(),
            Self::Refused { code: 401 | 404, .. } => say("Telegram не принял токен. Скопируйте его из @BotFather ещё раз.", "Telegram did not accept the token. Copy it from @BotFather again.").into(),
            Self::Refused { code: 409, .. } => say("Этого бота уже читает другая программа. Каждому компьютеру нужен свой бот.", "Another program is already reading this bot. Each computer needs its own bot.").into(),
            Self::Refused { why, .. } => format!("Telegram: {why}"),
        }
    }
}

struct Api {
    client: reqwest::Client,
    root: String,
}

impl Api {
    fn new(base: &str, token: &str) -> Result<Self> {
        let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(15));
        let client = if base == OFFICIAL { client } else { client.no_proxy() };
        Ok(Self { client: client.build()?, root: format!("{base}/bot{token}") })
    }

    /// Ошибки reqwest содержат адрес вместе с токеном, поэтому наружу и в журнал они не попадают.
    async fn call(&self, method: &str, body: Value) -> Result<Value, Fail> {
        let wait = Duration::from_secs(if method == "getUpdates" { LISTEN + 20 } else { 30 });
        for _ in 0..4 {
            let request = self.client.post(format!("{}/{method}", self.root)).timeout(wait).header("content-type", "application/json").body(body.to_string());
            let raw = request.send().await.map_err(|_| Fail::Network)?.bytes().await.map_err(|_| Fail::Network)?;
            let mut value: Value = serde_json::from_slice(&raw).map_err(|_| Fail::Network)?;
            if value["ok"] == true { return Ok(value["result"].take()); }
            let code = value["error_code"].as_i64().unwrap_or(0);
            if code != 429 {
                return Err(Fail::Refused { code, why: value["description"].as_str().unwrap_or_default().chars().take(200).collect() });
            }
            tokio::time::sleep(Duration::from_secs(value["parameters"]["retry_after"].as_u64().unwrap_or(3).clamp(1, 60))).await;
        }
        Err(Fail::Network)
    }
}

fn looks_like_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, key)| {
        (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
            && (30..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

/// Ключ подписи. Получен из токена, но сам токен по нему не восстановить.
fn seal(token: &str) -> Key {
    Key::new(HMAC_SHA256, hmac::sign(&Key::new(HMAC_SHA256, b"WebAppData"), token.as_bytes()).as_ref())
}

/// Номер человека, который открыл страницу. `None` — подпись не сошлась или она старая.
fn visitor(seal: &Key, data: &str, now: i64) -> Option<i64> {
    let mut fields = BTreeMap::new();
    for (name, value) in reqwest::Url::parse(&format!("https://t.me/?{data}")).ok()?.query_pairs() {
        if fields.insert(name.into_owned(), value.into_owned()).is_some() { return None; }
    }
    let hash = fields.remove("hash").filter(|hash| hash.len() == 64 && hash.is_ascii())?;
    let hash: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16)).collect::<Result<_, _>>().ok()?;
    let line = fields.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("\n");
    hmac::verify(seal, line.as_bytes(), &hash).ok()?;
    let at: i64 = fields.get("auth_date")?.parse().ok()?;
    if !(now - FRESH..=now + SKEW).contains(&at) { return None; }
    serde_json::from_str::<Value>(fields.get("user")?).ok()?["id"].as_i64()
}

impl Telegram {
    pub(crate) fn new(hub: Arc<Hub>, commands: Commands, folder: PathBuf) -> Arc<Self> {
        // Подставной Telegram для проверок принимается только на этом же компьютере.
        let base = std::env::var("MECODE_TEST_TELEGRAM").ok().filter(|url| url.starts_with("http://127.0.0.1:"));
        Self::with(hub, commands, folder, base.unwrap_or_else(|| OFFICIAL.into()))
    }

    fn with(hub: Arc<Hub>, commands: Commands, folder: PathBuf, base: String) -> Arc<Self> {
        let saved = std::fs::read(folder.join("telegram.json")).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let state = State { saved, stage: "off", error: None, invite: None, url: None, seal: None };
        Arc::new(Self { hub, commands, folder, base, state: Mutex::new(state), worker: Default::default() })
    }

    /// Меняет сохранённое и пишет его на диск. Потерять запись не страшно: бота подключают заново.
    fn change(&self, edit: impl FnOnce(&mut Saved)) {
        let mut state = self.state.lock().unwrap();
        edit(&mut state.saved);
        let raw = serde_json::to_vec_pretty(&state.saved).unwrap_or_default();
        if let Err(error) = std::fs::create_dir_all(&self.folder).and_then(|()| std::fs::write(self.folder.join("telegram.json"), raw)) {
            tracing::warn!("не удалось сохранить telegram.json: {error}"); // i18n: слова ядра
        }
    }

    fn owner(&self) -> Option<Owner> {
        self.state.lock().unwrap().saved.owner.clone()
    }

    pub fn status(&self) -> Value {
        let state = self.state.lock().unwrap();
        let invite = state.invite.as_ref().filter(|invite| invite.until > Instant::now());
        json!({
            "stage": if state.stage == "on" && state.saved.owner.is_none() { "waiting" } else { state.stage },
            "bot": state.saved.bot, "error": state.error, "notify": !state.saved.quiet,
            "owner": state.saved.owner.as_ref().map(|owner| &owner.name),
            "link": invite.map(|invite| format!("https://t.me/{}?start={}", state.saved.bot, invite.code)),
        })
    }

    pub fn notify(&self, on: bool) {
        self.change(|saved| saved.quiet = !on);
    }

    /// Новый адрес страницы. Кнопку в боте меняет рабочий цикл, когда Telegram на связи.
    pub(crate) fn offer(&self, url: Option<&str>) {
        self.state.lock().unwrap().url = url.map(str::to_owned);
    }

    /// Бот подключён раньше: продолжаем после запуска Mecode или включения доступа с телефона.
    pub(crate) async fn restore(self: &Arc<Self>) {
        if self.state.lock().unwrap().saved.bot.is_empty() { return; }
        match secrets::load(SERVICE, &self.folder) {
            Some(token) => { let _ = self.launch(&token).await; }
            None => {
                let mut state = self.state.lock().unwrap();
                (state.stage, state.error) = ("refused", Some(say("Не нашёлся сохранённый токен бота. Вставьте его ещё раз.", "The saved bot token was not found. Paste it again.").into()));
            }
        }
    }

    pub async fn connect(self: &Arc<Self>, token: &str) -> Result<()> {
        let token = token.trim();
        ensure!(looks_like_token(token), "{}", say(
            "Токен выглядит как 123456789:AAF… Скопируйте его целиком из сообщения @BotFather.",
            "The token looks like 123456789:AAF… Copy all of it from the @BotFather message."));
        let me = Api::new(&self.base, token)?.call("getMe", json!({})).await.map_err(|fail| anyhow!(fail.explain()))?;
        let bot = me["username"].as_str().context("Telegram не назвал имя бота")?.to_owned();
        self.pause().await;
        secrets::save(SERVICE, &self.folder, token)?;
        self.change(|saved| *saved = Saved { bot, quiet: saved.quiet, ..Default::default() });
        self.invite();
        self.launch(token).await
    }

    async fn launch(self: &Arc<Self>, token: &str) -> Result<()> {
        self.pause().await;
        let api = Api::new(&self.base, token)?;
        {
            let mut state = self.state.lock().unwrap();
            (state.stage, state.error, state.seal) = ("on", None, Some(seal(token)));
        }
        let this = self.clone();
        *self.worker.lock().await = Some(tokio::spawn(async move {
            // Вебхук прошлой программы не дал бы забирать сообщения. Написанное до привязки никого не касается.
            let _ = api.call("deleteWebhook", json!({ "drop_pending_updates": this.owner().is_none() })).await;
            tokio::select! { () = this.listen(&api) => {}, () = this.report(&api) => {} }
        }));
        Ok(())
    }

    /// Доступ с телефона выключен: бот молчит, но остаётся подключённым.
    pub(crate) async fn pause(&self) {
        if let Some(task) = self.worker.lock().await.take() {
            task.abort();
            let _ = task.await;
        }
        let mut state = self.state.lock().unwrap();
        (state.stage, state.error, state.seal, state.url) = ("off", None, None, None);
    }

    /// Возвращает входы, которые выдали мини-приложению: их нужно закрыть.
    pub async fn disconnect(&self) -> Vec<String> {
        // Без Mecode кнопка в боте вела бы в никуда. Нет связи — не ждём.
        if let (Some(token), Some(owner)) = (secrets::load(SERVICE, &self.folder), self.owner()) && let Ok(api) = Api::new(&self.base, &token) {
            let plain = json!({ "chat_id": owner.chat, "menu_button": { "type": "default" } });
            let _ = tokio::time::timeout(Duration::from_secs(5), api.call("setChatMenuButton", plain)).await;
        }
        self.pause().await;
        secrets::forget(SERVICE, &self.folder);
        let saved = std::mem::take(&mut self.state.lock().unwrap().saved);
        let _ = std::fs::remove_file(self.folder.join("telegram.json"));
        saved.devices
    }

    /// Новая ссылка с кодом. Прежний хозяин остаётся, пока по ней не пришли.
    pub fn invite(&self) {
        const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZabcdefghjkmnpqrstuvwxyz";
        let bytes = [uuid::Uuid::new_v4().into_bytes(), uuid::Uuid::new_v4().into_bytes()].concat();
        let code = bytes.iter().map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char).take(24).collect();
        self.state.lock().unwrap().invite = Some(Invite { code, until: Instant::now() + CODE_LIFE, wrong: 0 });
    }

    /// Кто-то открыл бота по ссылке. Верный код действует один раз.
    fn welcome(&self, code: &str, owner: Owner) -> bool {
        let right = {
            let mut state = self.state.lock().unwrap();
            let Some(invite) = state.invite.as_mut() else { return false };
            let right = invite.until > Instant::now() && invite.code == code;
            invite.wrong += u8::from(!right);
            if right || invite.wrong >= CODE_ERRORS { state.invite = None; }
            right
        };
        if right { self.change(|saved| *saved = Saved { bot: std::mem::take(&mut saved.bot), offset: saved.offset, quiet: saved.quiet, owner: Some(owner), ..Default::default() }); }
        right
    }

    /// Кто открыл мини-приложение. Впускаем только хозяина бота. Возвращает прежние входы: отозванный закрывает и этот.
    pub(crate) fn vouch(&self, data: &str) -> Result<Vec<String>> {
        let state = self.state.lock().unwrap();
        let user = state.seal.as_ref().and_then(|seal| visitor(seal, data, Utc::now().timestamp()))
            .context("Telegram не подтвердил, кто вы. Закройте страницу и откройте её из бота ещё раз.")?;
        ensure!(state.saved.owner.as_ref().is_some_and(|owner| owner.user == user), "К этому Mecode подключён другой аккаунт Telegram.");
        Ok(state.saved.devices.clone())
    }

    /// Запоминает новый вход и возвращает самый старый, если их стало слишком много.
    pub(crate) fn seat(&self, device: String) -> Option<String> {
        let mut old = None;
        self.change(|saved| {
            saved.devices.push(device);
            if saved.devices.len() > DEVICES { old = Some(saved.devices.remove(0)); }
        });
        old
    }

    async fn listen(self: &Arc<Self>, api: &Api) {
        let mut pause = 1;
        loop {
            let offset = self.state.lock().unwrap().saved.offset;
            match api.call("getUpdates", json!({ "offset": offset, "timeout": LISTEN, "allowed_updates": ["message"] })).await {
                Ok(updates) => {
                    pause = 1;
                    self.state.lock().unwrap().error = None;
                    for update in updates.as_array().into_iter().flatten() {
                        let Some(id) = update["update_id"].as_i64() else { continue };
                        self.change(|saved| saved.offset = id + 1);
                        self.message(api, &update["message"]).await;
                    }
                }
                Err(fail) => {
                    {
                        let mut state = self.state.lock().unwrap();
                        state.error = Some(fail.explain());
                        if fail.lost() { state.stage = "refused"; }
                    }
                    if fail.lost() { return; }
                    tokio::time::sleep(Duration::from_secs(pause)).await;
                    pause = (pause * 2).min(60);
                }
            }
        }
    }

    async fn message(&self, api: &Api, message: &Value) {
        if message["chat"]["type"] != "private" { return; }
        let (Some(user), Some(chat)) = (message["from"]["id"].as_i64(), message["chat"]["id"].as_i64()) else { return };
        let text = message["text"].as_str().unwrap_or_default();
        if let Some(code) = text.strip_prefix("/start ") {
            let name = message["from"]["first_name"].as_str().unwrap_or("Telegram").chars().take(60).collect();
            if self.welcome(code.trim(), Owner { user, chat, name }) { return; }
        }
        // Чужим бот не отвечает. Хозяину подсказывает, где писать.
        if self.owner().is_some_and(|owner| owner.user == user) {
            self.tell(api, say("Чаты открываются кнопкой «Mecode» слева от поля ввода.", "Open the chats with the \"Mecode\" button to the left of the message field."), None).await;
        }
    }

    async fn tell(&self, api: &Api, text: &str, room: Option<&str>) {
        let Some(owner) = self.owner() else { return };
        let mut body = json!({ "chat_id": owner.chat, "text": text });
        if let Some(url) = self.state.lock().unwrap().saved.button.clone() {
            let (label, url) = room.map_or_else(|| (say("Открыть Mecode", "Open Mecode"), format!("{url}/")), |room| (say("Открыть чат", "Open the chat"), format!("{url}/?room={room}")));
            body["reply_markup"] = json!({ "inline_keyboard": [[{ "text": label, "web_app": { "url": url } }]] });
        }
        let _ = api.call("sendMessage", body).await;
    }

    /// Держит кнопку «Mecode» с действующим адресом и сообщает о законченной работе.
    async fn report(self: &Arc<Self>, api: &Api) {
        let (mut events, mut dirty) = (self.hub.subscribe(), HashSet::new());
        let (started, mut told) = (Utc::now(), HashMap::<String, (DateTime<Utc>, Option<bool>)>::new());
        let mut ticks = tokio::time::interval(Duration::from_secs(if self.base == OFFICIAL { 2 } else { 1 }));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(Event::AgentStatus { room_id, busy: false, .. }) => { dirty.insert(room_id); }
                    Ok(Event::RoomUpdated { room }) => { dirty.insert(room.id.clone()); }
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                },
                _ = ticks.tick() => {
                    self.refresh_button(api).await;
                    for room in std::mem::take(&mut dirty) {
                        // Ещё работает: следующее событие придёт, когда закончит.
                        let Some((title, word, team)) = self.hub.settled(&room) else { continue };
                        let mark = (word.ts, team);
                        if told.get(&room) == Some(&mark) || team.is_none() && word.ts <= started { continue; }
                        told.insert(room.clone(), mark);
                        let news = match team {
                            Some(true) => Some(say("Команда закончила. Посмотрите правки и перенесите их в проект.", "The team has finished. Look at the changes and move them to the project.").into()),
                            Some(false) => Some(say("Команда ждёт вашего решения.", "The team is waiting for your decision.").into()),
                            None => self.news(word.author, word.kind, word.asks),
                        };
                        let Some(news) = news else { continue };
                        if self.owner().is_none() || self.state.lock().unwrap().saved.quiet || self.at_the_computer().await { continue; }
                        self.tell(api, &format!("{title}\n{news}"), Some(&room)).await;
                    }
                }
            }
        }
    }

    /// Человек только что двигал мышь или печатал в окне Mecode: он видит всё сам.
    async fn at_the_computer(&self) -> bool {
        (self.commands)("person_here".into(), Value::Null).await.is_ok_and(|here| here == true)
    }

    fn news(&self, author: Author, kind: MessageKind, asks: bool) -> Option<String> {
        let agent = match author {
            Author::Claude => Some(AgentId::Claude),
            Author::Codex => Some(AgentId::Codex),
            Author::Acp => Some(AgentId::Acp),
            Author::AcpProfile(id) => Some(AgentId::AcpProfile(id)),
            Author::User | Author::System => None,
        };
        let name = agent.map(|agent| self.hub.agent_name(agent)).unwrap_or_else(|| say("Агент", "The agent").into());
        Some(match kind {
            MessageKind::Pair => say("Проверка закончена.", "The review is finished.").into(),
            MessageKind::Persistent => say("Автопилот закончил работу.", "The autopilot has finished.").into(),
            MessageKind::Error => say_format!("{name} остановился с ошибкой.", "{name} stopped with an error."),
            MessageKind::Chat if agent.is_some() && asks => say_format!("{name} спрашивает и ждёт ответа.", "{name} has a question and is waiting."),
            MessageKind::Chat if agent.is_some() => say_format!("{name} закончил работу.", "{name} has finished."),
            _ => return None,
        })
    }

    async fn refresh_button(&self, api: &Api) {
        let (url, known) = { let state = self.state.lock().unwrap(); (state.url.clone(), state.saved.button.clone()) };
        let (Some(url), Some(owner)) = (url, self.owner()) else { return };
        if known.as_ref() == Some(&url) { return; }
        let button = json!({ "type": "web_app", "text": "Mecode", "web_app": { "url": format!("{url}/") } });
        if api.call("setChatMenuButton", json!({ "chat_id": owner.chat, "menu_button": button })).await.is_err() { return; }
        self.change(|saved| saved.button = Some(url));
        let text = if known.is_some() {
            say("У Mecode новый адрес. Кнопки под старыми сообщениями больше не сработают, открывайте отсюда.", "Mecode has a new address. Buttons under old messages no longer work, open it from here.")
        } else {
            say("Mecode подключён. Кнопка «Mecode» слева от поля ввода открывает его целиком: чаты, доску, изменения.\n\nНовый адрес появляется в интернете не сразу. Не открылось — попробуйте через пару минут.",
                "Mecode is connected. The \"Mecode\" button to the left of the message field opens all of it: chats, the canvas, changes.\n\nA new address does not appear on the internet right away. If it does not open, try again in a couple of minutes.")
        };
        self.tell(api, text, None).await;
    }
}

/// Так подписал бы Telegram: для проверок.
#[cfg(test)]
pub(crate) fn sign(token: &str, user: i64, at: i64) -> String {
    let fields = BTreeMap::from([("auth_date", at.to_string()), ("query_id", "AAF+q".into()), ("user", json!({ "id": user, "first_name": "Вера" }).to_string())]);
    let line = fields.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("\n");
    let hash: String = hmac::sign(&seal(token), line.as_bytes()).as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    let mut url = reqwest::Url::parse("https://t.me/").unwrap();
    url.query_pairs_mut().extend_pairs(&fields).append_pair("hash", &hash);
    url.query().unwrap().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Path, extract::State as With, routing::post};

    const TOKEN: &str = "123456:AAF0123456789abcdefghijklmnopqrstuv";

    #[test]
    fn only_telegram_can_sign_a_visit() {
        let key = seal(TOKEN);
        // Подпись посчитана отдельно, на Python: `hmac` и `hashlib` из стандартной библиотеки.
        let data = "query_id=AAHdF6IQAAAAAN0XohDhrOrc&user=%7B%22id%22%3A5%2C%22first_name%22%3A%22%D0%92%D0%B5%D1%80%D0%B0%22%2C%22username%22%3A%22vera%22%2C%22language_code%22%3A%22ru%22%2C%22photo_url%22%3A%22https%3A%2F%2Ft.me%2Fi%2Fuserpic%2F320%2Fa.svg%22%7D&auth_date=1798000000&signature=6fbdaab833d39f54518bd5c3eb3f511d035e68cb_-A&hash=bfda7d2b00676bbf72c282f1334cbd42577e7c507831713314070c5669439d1c";
        assert_eq!(visitor(&key, data, 1_798_000_100), Some(5));
        assert_eq!(visitor(&key, data, 1_798_000_000 + FRESH + 1), None, "старая подпись");
        assert_eq!(visitor(&key, data, 1_798_000_000 - SKEW - 1), None, "подпись из будущего");
        assert_eq!(visitor(&seal("123456:другой"), data, 1_798_000_100), None, "другой бот");
        assert_eq!(visitor(&key, &data.replace("%22id%22%3A5", "%22id%22%3A7"), 1_798_000_100), None, "подменили человека");
        assert_eq!(visitor(&key, &format!("{data}&user=%7B%22id%22%3A7%7D"), 1_798_000_100), None, "дописали второго человека");
        for bad in ["", "hash=", "hash=zz", "user=%7B%7D", &data.replace("hash=", "hush=")] { assert_eq!(visitor(&key, bad, 1_798_000_100), None, "{bad}"); }
        assert_eq!(visitor(&key, &sign(TOKEN, 9, 50), 60), Some(9));
    }

    /// Подставной Telegram: отдаёт заготовленные сообщения и запоминает всё, о чём его просят.
    #[derive(Clone, Default)]
    struct Fake {
        updates: Arc<Mutex<Vec<Value>>>,
        asked: Arc<Mutex<Vec<(String, Value)>>>,
    }

    impl Fake {
        async fn start(&self) -> String {
            let app = Router::new().route("/{bot}/{method}", post(async |With(fake): With<Fake>, Path((_, method)): Path<(String, String)>, Json(body): Json<Value>| {
                let result = match method.as_str() {
                    "getMe" => json!({ "username": "vera_bot" }),
                    "getUpdates" => {
                        let ready = std::mem::take(&mut *fake.updates.lock().unwrap());
                        if ready.is_empty() { tokio::time::sleep(Duration::from_millis(30)).await; }
                        return Json(json!({ "ok": true, "result": ready }));
                    }
                    _ => json!({ "message_id": 1 }),
                };
                fake.asked.lock().unwrap().push((method, body));
                Json(json!({ "ok": true, "result": result }))
            })).with_state(self.clone());
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            base
        }

        fn write(&self, id: i64, user: i64, text: &str) {
            self.updates.lock().unwrap().push(json!({ "update_id": id, "message": { "text": text, "from": { "id": user, "first_name": "Вера" }, "chat": { "id": user, "type": "private" } } }));
        }

        async fn wait(&self, method: &str, count: usize) -> Vec<Value> {
            for _ in 0..200 {
                let found: Vec<Value> = self.asked.lock().unwrap().iter().filter(|(name, _)| name == method).map(|(_, body)| body.clone()).collect();
                if found.len() >= count { return found; }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            panic!("{method}: {:?}", self.asked.lock().unwrap());
        }
    }

    #[tokio::test]
    async fn the_bot_serves_one_person_and_opens_the_window() {
        let dir = std::env::temp_dir().join(format!("mecode-telegram-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(mecode_core::Config::default(), &dir).unwrap();
        let fake = Fake::default();
        let base = fake.start().await;
        let away: Commands = Arc::new(|_, _| Box::pin(async { Ok(json!(false)) }));
        let bot = Telegram::with(hub.clone(), away.clone(), dir.join("phone"), base.clone());
        assert!(bot.connect("не токен").await.is_err());
        bot.connect(TOKEN).await.unwrap();
        bot.offer(Some("https://two-words.trycloudflare.com"));
        assert_eq!((bot.status()["stage"].as_str(), bot.status()["bot"].as_str()), (Some("waiting"), Some("vera_bot")));
        assert!(bot.vouch(&sign(TOKEN, 5, Utc::now().timestamp())).is_err(), "бот ещё никому не принадлежит");

        // Код подходит один раз, чужой человек ничего не получает.
        let link = bot.status()["link"].as_str().unwrap().to_owned();
        let code = link.split("start=").nth(1).unwrap();
        fake.write(1, 7, "/start угадал");
        fake.write(2, 7, "привет");
        fake.write(3, 5, &format!("/start {code}"));
        fake.write(4, 7, &format!("/start {code}"));
        let button = &fake.wait("setChatMenuButton", 1).await[0];
        assert_eq!((button["chat_id"].as_i64(), button["menu_button"]["web_app"]["url"].as_str()), (Some(5), Some("https://two-words.trycloudflare.com/")));
        let sent = fake.wait("sendMessage", 1).await;
        assert!(sent.iter().all(|body| body["chat_id"] == 5) && sent[0]["reply_markup"]["inline_keyboard"][0][0]["web_app"]["url"] == "https://two-words.trycloudflare.com/");
        assert_eq!((bot.status()["stage"].as_str(), bot.status()["owner"].as_str(), bot.status()["link"].is_null()), (Some("on"), Some("Вера"), true));

        // Вход: только хозяин. Токена в файле нет.
        assert!(bot.vouch(&sign(TOKEN, 7, Utc::now().timestamp())).is_err());
        assert_eq!(bot.vouch(&sign(TOKEN, 5, Utc::now().timestamp())).unwrap(), Vec::<String>::new());
        for n in 0..DEVICES { assert_eq!(bot.seat(n.to_string()), None); }
        assert_eq!(bot.seat("новый".into()).as_deref(), Some("0"));
        assert!(!std::fs::read_to_string(dir.join("phone/telegram.json")).unwrap().contains("AAF0123456789"));

        // После перезапуска бот тот же, а выключенный доступ никого не впускает.
        bot.pause().await;
        assert!(bot.vouch(&sign(TOKEN, 5, Utc::now().timestamp())).is_err());
        let again = Telegram::with(hub, away, dir.join("phone"), base);
        again.restore().await;
        assert_eq!(again.status()["stage"], "on");
        assert_eq!(again.vouch(&sign(TOKEN, 5, Utc::now().timestamp())).unwrap().len(), DEVICES);
        assert_eq!(again.disconnect().await.len(), DEVICES);
        assert_eq!(fake.wait("setChatMenuButton", 2).await[1]["menu_button"]["type"], "default");
        assert!(secrets::load(SERVICE, &dir.join("phone")).is_none() && again.status()["stage"] == "off");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn it_tells_when_the_work_is_done_and_the_person_is_away() {
        let dir = std::env::temp_dir().join(format!("mecode-telegram-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(mecode_core::Config::default(), &dir).unwrap();
        let bot = Telegram::with(hub, Arc::new(|_, _| Box::pin(async { Ok(json!(true)) })), dir.join("phone"), OFFICIAL.into());
        assert!(bot.at_the_computer().await);
        let news = |author, kind, asks| bot.news(author, kind, asks);
        assert!(news(Author::Claude, MessageKind::Chat, false).unwrap().starts_with("Claude закончил"));
        assert!(news(Author::Codex, MessageKind::Chat, true).unwrap().contains("ждёт ответа"));
        assert!(news(Author::Codex, MessageKind::Error, false).unwrap().contains("ошибкой"));
        assert_eq!(news(Author::System, MessageKind::Pair, false).as_deref(), Some("Проверка закончена."));
        assert_eq!(news(Author::User, MessageKind::Chat, false), None, "о своих же сообщениях не напоминаем");
        let _ = std::fs::remove_dir_all(dir);
    }
}
