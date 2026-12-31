//! Предел сервиса в минуту: сколько запросов и токенов он пропускает. Предел один на все чаты, доску и «Команду», а бывает, что
//! и на несколько ключей, поэтому счётчик лежит в файле. Его же ведёт FreeHand, отдельная программа: правила и формат
//! в `desktop/freehand/pace.py` те же. Ближе к пределу запросы встают в очередь. Отказ 429 агент тоже ждёт, а не падает.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::ensure;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc::Sender;

use crate::agents::AgentEvent;
use crate::model::AgentId;
use crate::preferences::{AcpProfile, AcpProfiles, Preferences};

/// Минута сервиса и секунда запаса: часы у нас и у него идут не вровень.
const MINUTE: f64 = 61.0;
/// Сколько подряд ждём отказы. Предел в минуту за это время точно проходит: дальше кончилось что-то другое.
const PATIENCE: f64 = 15.0 * MINUTE;
/// Первая пауза после отказа, если сервис не сказал, сколько ждать. Каждая следующая вдвое длиннее, но не больше минуты.
const PAUSE: f64 = 5.0;
/// Сколько раз повторить запрос, на который пришёл код 400 без объяснения.
const BLANKS: u32 = 2;
/// Столько байт запроса приходится на токен, пока сервис не назвал токены сам.
const BYTES_PER_TOKEN: u64 = 5;
/// Как часто напоминать окну, что агент ждёт.
const REMIND: f64 = 10.0;

/// Предел подключения. Ноль — без предела.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pace {
    pub requests: u32,
    pub tokens: u64,
    /// С кем общий счётчик: второй ключ той же организации запас не прибавляет. Пусто — счётчик свой.
    pub group: String,
    /// Кому отдать работу, если ждать дольше минуты. Пусто — решает человек.
    pub spare: Option<AgentId>,
}

impl Pace {
    pub(crate) fn validate(&self, own: AgentId) -> anyhow::Result<()> {
        ensure!(self.requests <= 1_000_000 && self.tokens <= 1_000_000_000_000, "Проверьте предел запросов и токенов в минуту");
        ensure!(self.group.len() <= 100 && !self.group.chars().any(char::is_control), "Недопустимое имя общего лимита");
        ensure!(self.spare != Some(own), "Подключение не может быть запасным само для себя");
        Ok(())
    }
}

/// Счётчик, в который идут запросы подключения, и его предел.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Limit {
    pub key: String,
    pub requests: u32,
    pub tokens: u64,
}

fn key(id: AgentId, profile: &AcpProfile) -> String {
    profile.pace.as_ref().map(|pace| pace.group.clone()).filter(|group| !group.is_empty()).unwrap_or_else(|| id.name())
}

impl AcpProfiles {
    /// Предел общего счётчика — самый строгий среди его подключений: одно и то же число можно вписать только в одном.
    pub fn limit(&self, agent: AgentId) -> Option<Limit> {
        let key = key(agent, self.get(agent)?);
        let strictest = |now: u64, next: u64| if now == 0 || (next > 0 && next < now) { next } else { now };
        let (requests, tokens) = self.iter().filter(|(id, profile)| (*id == agent || !profile.archived) && self::key(*id, profile) == key)
            .filter_map(|(_, profile)| profile.pace.as_ref())
            .fold((0, 0), |(requests, tokens), pace| (strictest(requests, pace.requests.into()), strictest(tokens, pace.tokens)));
        Some(Limit { key, requests: requests as u32, tokens })
    }

    /// Подключение, которое человек выбрал запасным. С общим счётчиком оно ждало бы так же.
    pub(crate) fn spare(&self, agent: AgentId) -> Option<AgentId> {
        let spare = self.get(agent)?.pace.as_ref()?.spare?;
        let shared = || self.limit(spare).is_some_and(|other| Some(other.key) == self.limit(agent).map(|own| own.key));
        (spare != agent && !shared()).then_some(spare)
    }
}

/// Кто и когда отправляет. Время — секунды Unix. Место в очереди — это запись с временем в будущем.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    /// Сервис отказал: до этого времени не отправляет никто из делящих лимит.
    hold: f64,
    slots: Vec<(String, f64, u64)>,
}

impl Book {
    /// Занимает место и говорит, когда отправлять. Раньше занявших очередь никто не встаёт.
    fn take(&mut self, gate: &Gate, id: &str, now: f64, tokens: u64) -> f64 {
        let mut at = now.max(self.hold);
        if gate.requests == 0 && gate.tokens == 0 { return at; }
        self.slots.retain(|slot| slot.1 > now - gate.minute);
        self.slots.sort_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(last) = self.slots.last() { at = at.max(last.1); }
        if gate.requests > 0 && self.slots.len() >= gate.requests as usize {
            at = at.max(self.slots[self.slots.len() - gate.requests as usize].1 + gate.minute);
        }
        if gate.tokens > 0 {
            // Запрос больше всего предела когда-нибудь тоже должен уйти: ему хватит пустой минуты.
            let need = tokens.min(gate.tokens);
            let live: Vec<(f64, u64)> = self.slots.iter().map(|slot| (slot.1, slot.2)).filter(|slot| slot.0 > at - gate.minute).collect();
            let mut used: u64 = live.iter().map(|slot| slot.1).sum();
            for (sent, spent) in live {
                if used + need <= gate.tokens { break; }
                at = at.max(sent + gate.minute);
                used -= spent;
            }
        }
        self.slots.push((id.to_owned(), at, tokens));
        at
    }

    fn drop(&mut self, id: &str) { self.slots.retain(|slot| slot.0 != id); }

    /// Сервис назвал настоящий расход вместо нашей прикидки.
    fn settle(&mut self, id: &str, tokens: u64) {
        if let Some(slot) = self.slots.iter_mut().find(|slot| slot.0 == id) { slot.2 = tokens; }
    }
}

/// Счётчик, через который проходят запросы одного хода.
#[derive(Clone, Debug)]
pub(crate) struct Gate {
    /// Пусто — только в памяти, без соседей.
    file: Option<PathBuf>,
    memory: Arc<Mutex<Book>>,
    requests: u32,
    tokens: u64,
    minute: f64,
    /// Есть запасное подключение: дольше минуты не ждать, работу возьмёт оно.
    leaves: bool,
}

impl Default for Gate {
    fn default() -> Self { Self { file: None, memory: Arc::default(), requests: 0, tokens: 0, minute: MINUTE, leaves: false } }
}

fn now() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() }

impl Gate {
    pub(crate) fn of(preferences: &Preferences, data: &Path, agent: AgentId, leaves: bool) -> Self {
        let Some(limit) = preferences.acp_profiles.limit(agent) else { return Self::default() };
        let name = format!("{:x}", Sha256::digest(limit.key.as_bytes()));
        let file = std::path::absolute(data).ok().map(|data| data.join("pace").join(format!("{}.json", &name[..24])));
        Self { file, requests: limit.requests, tokens: limit.tokens, leaves, ..Self::default() }
    }

    /// То же самое для FreeHand.
    pub(crate) fn request(&self) -> Value {
        json!({"file": self.file, "requests": self.requests, "tokens": self.tokens, "leaves": self.leaves})
    }

    fn lock(file: &Path) -> std::io::Result<File> {
        if let Some(dir) = file.parent() { std::fs::create_dir_all(dir)?; }
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(file.with_extension("lock"))
    }

    /// Читает и меняет счётчик под замком. Счётчик не должен мешать работе: не открылся — считаем только свои запросы.
    async fn change<T>(&self, work: impl FnOnce(&mut Book) -> T) -> T {
        let Some(file) = &self.file else { return work(&mut self.memory.lock().unwrap()) };
        let lock = Self::lock(file).ok();
        for _ in 0..200 {
            if lock.as_ref().is_none_or(|lock| lock.try_lock().is_ok()) { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut book: Book = std::fs::read(file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        let result = work(&mut book);
        if let Ok(raw) = serde_json::to_vec(&book) && let Err(error) = std::fs::write(file, raw) {
            tracing::warn!("счётчик запросов не записан: {error}");
        }
        result
    }
}

/// Отказ из-за частоты. Деньги и дневная квота за минуту не вернутся, поэтому их не ждём. Код 400 — не лимит.
pub(crate) fn too_often(status: u16, body: &str) -> bool {
    let body = body.to_lowercase();
    let has = |marks: &[&str]| marks.iter().any(|mark| body.contains(mark));
    status == 429 && (has(&["per minute", "per_minute", "per-minute", "perminute", "/min", "retry in", "try again in"])
        || !has(&["quota", "billing", "credit", "balance", "payment", "insufficient", "per day", "per_day", "per-day", "perday", "daily", "weekly", "monthly", "usage limit", "usage_limit"]))
}

/// Что показать, пока агент ждёт. Окно считает секунды само (`activity.js`), поэтому здесь время, а не остаток.
pub(crate) fn waiting(until_ms: u64, refused: u64) -> AgentEvent {
    AgentEvent::Progress(match (until_ms, refused) {
        (0, _) => "Ждёт ответа модели".into(),
        (at, 0) => format!("Ждёт лимит до {at}"), // i18n: слова ядра
        (at, times) => format!("Ждёт лимит до {at}, отказ {times}"), // i18n: слова ядра
    })
}

/// Код 400 без объяснения. Причину знает только сервис, поэтому пишем всё, по чему он найдёт запрос у себя. Ни ключа, ни текста.
pub(crate) fn unexplained(model: &str, bytes: usize, request_id: &str) -> String {
    let id = if request_id.is_empty() { "сервис не прислал" } else { request_id };
    format!("HTTP 400. Сервис отказал и не назвал причину. Модель: {model}, размер запроса: {bytes} байт, номер запроса: {id}.")
}

#[derive(Debug, Default)]
struct Line { slot: String, counted: u64, refused: u32, since: f64, blanks: u32 }

/// Очередь одного хода. FreeHand ведёт такую же у себя.
pub(crate) struct Queue<'a> { gate: &'a Gate, tx: &'a Sender<AgentEvent>, line: Mutex<Line> }

impl<'a> Queue<'a> {
    pub(crate) fn new(gate: &'a Gate, tx: &'a Sender<AgentEvent>) -> Self { Self { gate, tx, line: Mutex::default() } }

    fn scale(&self) -> f64 { self.gate.minute / MINUTE }

    /// Ждёт своей очереди. Пока ждёт, сервис может отказать соседу: тогда место занимается заново.
    pub(crate) async fn enter(&self, bytes: usize) -> anyhow::Result<()> {
        let (tokens, refused) = { let line = self.line.lock().unwrap(); (if line.counted > 0 { line.counted } else { bytes as u64 / BYTES_PER_TOKEN }, line.refused) };
        let mut told = None;
        loop {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let at = self.gate.change(|book| book.take(self.gate, &id, now(), tokens)).await;
            let mut moved = false;
            while !moved {
                let left = at - now();
                if left <= 0.0 { break; }
                if self.gate.leaves && (left > self.gate.minute || refused > 1) {
                    self.gate.change(|book| book.drop(&id)).await;
                    anyhow::bail!("HTTP 429. Лимит подключения занят дольше минуты, работу берёт запасное подключение.");
                }
                if told.is_none_or(|before: f64| now() - before > REMIND) {
                    let _ = self.tx.send(waiting((at * 1000.0) as u64, refused.into())).await;
                    told = Some(now());
                }
                tokio::time::sleep(Duration::from_secs_f64(left.min(1.0))).await;
                moved = self.gate.change(|book| { let moved = book.hold > at; if moved { book.drop(&id); } moved }).await;
            }
            if moved { told = None; continue; }
            self.line.lock().unwrap().slot = id;
            if told.is_some() { let _ = self.tx.send(waiting(0, 0)).await; }
            return Ok(());
        }
    }

    /// Сервис отказал. `true` — запрос стоит отправить ещё раз: он просил подождать или не объяснил отказ.
    pub(crate) async fn again(&self, status: u16, body: &str, retry_after: Option<f64>) -> bool {
        if status == 400 && body.trim().is_empty() {
            let blanks = { let mut line = self.line.lock().unwrap(); line.blanks += 1; line.blanks };
            if blanks <= BLANKS { tokio::time::sleep(Duration::from_secs_f64(f64::from(blanks) * 2.0 * self.scale())).await; }
            return blanks <= BLANKS;
        }
        if !too_often(status, body) { return false; }
        let until = {
            let mut line = self.line.lock().unwrap();
            if line.refused == 0 { line.since = now(); }
            line.refused += 1;
            let pause = retry_after.unwrap_or_else(|| (PAUSE * f64::from(1 << (line.refused - 1).min(6))).min(60.0) * self.scale());
            let until = now() + pause;
            if until - line.since > PATIENCE * self.scale() { return false; }
            until
        };
        self.gate.change(|book| book.hold = book.hold.max(until)).await;
        true
    }

    /// Ответ пришёл. Прочитанное из кэша в минутный предел не входит: сервисы считают только новое.
    pub(crate) async fn answered(&self, tokens: u64) {
        let slot = {
            let mut line = self.line.lock().unwrap();
            (line.counted, line.refused, line.blanks) = (tokens.max(1), 0, 0);
            std::mem::take(&mut line.slot)
        };
        if self.gate.requests > 0 || self.gate.tokens > 0 { self.gate.change(|book| book.settle(&slot, tokens)).await; }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn gate(requests: u32, tokens: u64) -> Gate { Gate { requests, tokens, minute: 60.0, ..Gate::default() } }

    /// Минута длиной в полсекунды: паузы те же по смыслу, а тест не ждёт.
    pub(crate) fn quick() -> Gate { Gate { minute: 0.5, ..gate(0, 0) } }

    #[test]
    fn requests_take_their_place_in_the_queue() {
        let (gate, mut book) = (gate(3, 0), Book::default());
        let times: Vec<f64> = (0..8).map(|i| book.take(&gate, &i.to_string(), 100.0 + f64::from(i), 1)).collect();
        assert_eq!(times, [100.0, 101.0, 102.0, 160.0, 161.0, 162.0, 220.0, 221.0], "в любой минуте не больше трёх");
        book.drop("3");
        assert_eq!(book.take(&gate, "8", 170.0, 1), 222.0, "очередь не обгоняют");
        book.hold = 400.0;
        assert_eq!(book.take(&gate, "9", 300.0, 1), 400.0, "сервис отказал: ждут все");
        assert_eq!(book.slots.len(), 1, "прошедшая минута забыта");
    }

    #[test]
    fn tokens_are_counted_too_and_a_huge_request_still_goes() {
        let (gate, mut book) = (gate(0, 100), Book::default());
        assert_eq!([book.take(&gate, "a", 0.0, 60), book.take(&gate, "b", 10.0, 60), book.take(&gate, "c", 11.0, 30)], [0.0, 60.0, 60.0]);
        book.settle("b", 10);
        assert_eq!(book.take(&gate, "d", 61.0, 50), 61.0, "сервис назвал настоящий расход, места стало больше");
        assert_eq!(book.take(&gate, "e", 62.0, 5000), 121.0, "больше предела: ждёт пустой минуты, но уходит");
    }

    #[test]
    fn only_a_minute_limit_is_worth_waiting_for() {
        for body in ["", "Too Many Requests", r#"{"error":{"message":"Rate limit exceeded"}}"#, "You exceeded your current quota. Please retry in 21s", "quotaId: GenerateRequestsPerMinutePerProject"] {
            assert!(too_often(429, body), "{body}");
        }
        for body in [r#"{"error":{"code":"insufficient_quota"}}"#, "Rate limit exceeded: free-models-per-day", "Your credit balance is too low"] { assert!(!too_often(429, body), "{body}"); }
        assert!(!too_often(400, "") && !too_often(400, "rate limit") && !too_often(503, ""), "код 400 — не лимит");
    }

    #[tokio::test]
    async fn a_refusal_holds_everyone_who_shares_the_limit() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let dir = std::env::temp_dir().join(format!("mecode-pace-{}", uuid::Uuid::new_v4()));
        let gate = Gate { file: Some(dir.join("one.json")), minute: 1.2, ..gate(2, 0) };
        let (first, second) = (Queue::new(&gate, &tx), Queue::new(&gate, &tx));
        for _ in 0..2 { first.enter(10).await.unwrap(); }
        let began = std::time::Instant::now();
        second.enter(10).await.unwrap();
        assert!(began.elapsed().as_millis() >= 900, "третий запрос ждёт конца минуты");
        let AgentEvent::Progress(text) = rx.recv().await.unwrap() else { panic!() };
        assert!(text.starts_with("Ждёт лимит до 1") && !text.contains("отказ"), "{text}");
        assert_eq!(rx.recv().await, Some(waiting(0, 0)));
        // Отказ без Retry-After и без кода: ждут оба, потом повторяют.
        assert!(first.again(429, "", None).await && !first.again(429, "insufficient_quota", None).await && !first.again(422, "", None).await);
        let hold = gate.change(|book| book.hold).await;
        assert!(hold > now());
        // Код 400 без объяснения — не лимит: короткий повтор, соседи не ждут, на третий раз ошибка.
        assert_eq!([second.again(400, " ", None).await, second.again(400, "", None).await, second.again(400, "", None).await], [true, true, false]);
        assert_eq!(gate.change(|book| book.hold).await, hold);
        assert!(!second.again(400, "bad request", None).await);
        // Запасное подключение выбрано: после второго отказа работу берёт оно.
        let leaving = Gate { leaves: true, ..gate.clone() };
        let third = Queue::new(&leaving, &tx);
        assert!(third.again(429, "", Some(3.0)).await && third.again(429, "", Some(3.0)).await);
        let error = third.enter(10).await.unwrap_err().to_string();
        assert!(crate::issue::classify(&error, None).is_some_and(|issue| issue.id == crate::issue::Kind::Limit), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn freehand_keeps_the_same_book() {
        let dir = std::env::temp_dir().join(format!("mecode-pace-{}", uuid::Uuid::new_v4()));
        let gate = Gate { file: Some(dir.join("one.json")), minute: MINUTE, ..gate(2, 0) };
        let first = gate.change(|book| { book.take(&gate, "a", now(), 1); book.take(&gate, "b", now(), 1); book.slots[0].1 }).await;
        let script = "import json, sys; sys.path.insert(0, sys.argv[1]); from pace import Gate; gate = Gate(json.loads(sys.argv[2])); print(gate.take('c', 7))";
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/freehand");
        let run = std::process::Command::new(if cfg!(windows) { "python.exe" } else { "python3" }).args(["-I", "-B", "-c", script]).arg(folder).arg(gate.request().to_string()).output();
        let Ok(out) = run else { return };
        let at: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        assert!((at - first - MINUTE).abs() < 0.01, "FreeHand встал в очередь за ядром");
        let slots = gate.change(|book| { let id = "d"; book.take(&gate, id, now(), 1); book.slots.clone() }).await;
        assert_eq!(slots.iter().map(|slot| slot.0.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "d"], "ядро видит место FreeHand");
        assert!(slots[2].2 == 7 && slots[3].1 >= at);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_second_key_of_the_same_organization_adds_nothing() {
        let id = |n: u128| AgentId::AcpProfile(uuid::Uuid::from_u128(n));
        let profile = |pace: Value| json!({"name": "V", "alias": "v", "launch": {"bin": "x", "args": []}, "pace": pace});
        let profiles: AcpProfiles = serde_json::from_value(json!({"version": 1, "entries": {
            id(1).name(): profile(json!({"requests": 60, "tokens": 600_000})),
            id(2).name(): profile(json!({"group": id(1).name(), "requests": 180, "spare": id(1)})),
            id(3).name(): profile(json!({"spare": id(1)})),
            id(4).name(): profile(Value::Null),
        }})).unwrap();
        let limit = |n| profiles.limit(id(n)).unwrap();
        assert_eq!(limit(1), Limit { key: id(1).name(), requests: 60, tokens: 600_000 });
        assert_eq!(limit(2), limit(1), "общий счётчик, самый строгий предел");
        assert_eq!((limit(4).requests, limit(4).key), (0, id(4).name()));
        assert_eq!((profiles.spare(id(2)), profiles.spare(id(3)), profiles.spare(id(1))), (None, Some(id(1)), None), "с общим счётчиком запасное ждало бы так же");
    }
}
