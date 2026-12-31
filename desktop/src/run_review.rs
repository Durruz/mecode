//! Проверка правок: замечания человека и его решение «Принять» или «Запросить правки».
//!
//! Замечание лежит в записи того запуска, при котором его написали, но показываются вместе все замечания чата:
//! новый запуск не прячет то, что ещё не исправлено. «Запросить правки» отправляет их агенту одним сообщением.
//! Ветку это не отправляет и PR не создаёт.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use mecode_core::{say_format, words::say, Hub};
use serde::{Deserialize, Serialize};
use tauri::State;

pub mod context;

pub const FORMAT: &str = "mecode.run-reviews";
const VERSION: u32 = 1;
const MAX_NOTES: usize = 50;
const MAX_TEXT: usize = 4_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Accepted,
    ChangesRequested,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewNote {
    pub id: String,
    pub target: String,
    pub text: String,
    pub plan_version: String,
    pub diff_version: String,
    pub created_at: DateTime<Utc>,
    /// Замечание уже отправлено агенту.
    #[serde(default)]
    pub resolved: bool,
    /// Строка файла и её текст: по тексту агент найдёт место, даже если номера сдвинулись.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

impl ReviewNote {
    /// О каком месте речь, словами для агента и человека.
    fn place(&self) -> String {
        if let Some(step) = self.target.strip_prefix("step:") {
            return say_format!("Шаг плана {step}", "Plan step {step}");
        }
        let Some(path) = self.target.strip_prefix("file:") else { return say("Общее", "Overall").into() };
        if let Some(line) = self.line {
            let quote = self.quote.as_deref().map(str::trim).filter(|quote| !quote.is_empty()).map(|quote| format!(" `{}`", quote.replace('`', "'"))).unwrap_or_default();
            return say_format!("{path}, строка {line}{quote}", "{path}, line {line}{quote}");
        }
        // Прежний экран считал вместе со строками и заголовки Git, поэтому номер приблизительный.
        match path.rsplit_once(':').filter(|(_, line)| !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit())) {
            Some((path, line)) => say_format!("{path}, около строки {line}", "{path}, around line {line}"),
            None => path.to_owned(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub room_id: String,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    #[serde(default)]
    pub plan_version: String,
    #[serde(default)]
    pub diff_version: String,
    #[serde(default)]
    pub notes: Vec<ReviewNote>,
    pub updated_at: DateTime<Utc>,
}

impl ReviewRecord {
    fn empty(room_id: &str) -> Self {
        Self {
            room_id: room_id.to_owned(),
            run_id: String::new(),
            decision: None,
            plan_version: String::new(),
            diff_version: String::new(),
            notes: Vec::new(),
            updated_at: Utc::now(),
        }
    }

    fn validate(&self) -> Result<(), String> {
        if self.room_id.trim().is_empty() || self.room_id.len() > 100 {
            return Err("Недопустимый чат для решения".into());
        }
        if self.run_id.len() > 100 || self.plan_version.len() > 200 || self.diff_version.len() > 200
        {
            return Err("Недопустимые версии плана или изменений".into());
        }
        if self.notes.len() > MAX_NOTES {
            return Err(format!("Не больше {MAX_NOTES} замечаний на запуск"));
        }
        for note in &self.notes {
            if note.id.is_empty() || note.id.len() > 100 {
                return Err("Недопустимый ID замечания".into());
            }
            // Предел в символах, а не в байтах: русская буква занимает два.
            if note.target.chars().count() > 300 || note.text.trim().is_empty() || note.text.chars().count() > MAX_TEXT
            {
                return Err("Замечание пустое или слишком длинное".into());
            }
            if note.plan_version.len() > 200 || note.diff_version.len() > 200 || note.quote.as_ref().is_some_and(|quote| quote.len() > 1_000) {
                return Err("Недопустимая версия замечания".into());
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    version: u32,
    rooms: BTreeMap<String, ReviewRecord>,
}

pub struct ReviewStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl ReviewStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<File, String> {
        if !self.path.exists() {
            return Ok(File {
                format: FORMAT.into(),
                version: VERSION,
                rooms: BTreeMap::new(),
            });
        }
        let bytes =
            std::fs::read(&self.path).map_err(|_| "Не удалось прочитать решения".to_string())?;
        let file: File =
            serde_json::from_slice(&bytes).map_err(|_| "Файл решений повреждён".to_string())?;
        if file.format != FORMAT || file.version != VERSION {
            return Err("Неизвестный формат файла решений".into());
        }
        Ok(file)
    }

    fn write(&self, file: &File) -> Result<(), String> {
        let parent = self.path.parent().ok_or("У файла решений нет папки")?;
        std::fs::create_dir_all(parent)
            .map_err(|_| "Не удалось создать папку решений".to_string())?;
        let temp = parent.join(format!(".run-reviews-{}.tmp", uuid::Uuid::new_v4()));
        let bytes = serde_json::to_vec_pretty(file)
            .map_err(|_| "Не удалось сохранить решение".to_string())?;
        {
            let mut handle = std::fs::File::create(&temp)
                .map_err(|_| "Не удалось сохранить решение".to_string())?;
            handle
                .write_all(&bytes)
                .map_err(|_| "Не удалось сохранить решение".to_string())?;
            handle
                .sync_all()
                .map_err(|_| "Не удалось сохранить решение".to_string())?;
        }
        if std::fs::rename(&temp, &self.path).is_err() {
            let _ = std::fs::remove_file(&self.path);
            std::fs::rename(&temp, &self.path)
                .map_err(|_| "Не удалось заменить файл решений".to_string())?;
        }
        Ok(())
    }
}

fn review_key(room_id: &str, run_id: &str) -> String {
    format!("{room_id}\u{1f}{run_id}")
}

/// Прочитать, изменить и записать одним действием.
fn change<T>(store: &ReviewStore, edit: impl FnOnce(&mut File) -> Result<T, String>) -> Result<T, String> {
    let _lock = store.lock.lock().map_err(|_| "Хранилище решений занято".to_string())?;
    let mut file = store.read()?;
    let result = edit(&mut file)?;
    store.write(&file)?;
    Ok(result)
}

fn checked_room(room_id: &str) -> Result<(), String> {
    if room_id.trim().is_empty() || room_id.len() > 100 { Err("Недопустимый чат".into()) } else { Ok(()) }
}

/// Запись этого запуска. Её ещё нет — заводим пустую.
fn record_of<'a>(file: &'a mut File, room_id: &str, run_id: &str) -> &'a mut ReviewRecord {
    let record = file.rooms.entry(review_key(room_id, run_id))
        .or_insert_with(|| ReviewRecord { run_id: run_id.into(), ..ReviewRecord::empty(room_id) });
    record.updated_at = Utc::now();
    record
}

/// Все замечания чата, сколько бы запусков ни прошло: сначала старые.
fn notes_of(file: &File, room_id: &str) -> Vec<ReviewNote> {
    let mut notes: Vec<_> = file.rooms.values().filter(|record| record.room_id == room_id).flat_map(|record| record.notes.iter().cloned()).collect();
    notes.sort_by_key(|note| note.created_at);
    notes
}

/// Сообщение агенту. Место стоит перед текстом, чтобы он не искал его заново.
fn request_text(notes: &[&ReviewNote]) -> String {
    let lines: Vec<_> = notes.iter().enumerate().map(|(index, note)| format!("{}. {}: {}", index + 1, note.place(), note.text.trim())).collect();
    format!("{}\n\n{}", say("Исправь замечания к последним правкам:", "Fix these review notes on the latest changes:"), lines.join("\n"))
}

/// Добавить замечание или заменить своё прежнее с тем же номером.
fn put_note(store: &ReviewStore, room_id: &str, run_id: &str, note: ReviewNote) -> Result<(), String> {
    change(store, |file| {
        let known = file.rooms.values_mut().filter(|record| record.room_id == room_id).flat_map(|record| record.notes.iter_mut()).find(|old| old.id == note.id);
        if let Some(old) = known {
            *old = note;
        } else {
            record_of(file, room_id, run_id).notes.push(note);
        }
        file.rooms.values().filter(|record| record.room_id == room_id).try_for_each(ReviewRecord::validate)
    })
}

#[tauri::command]
pub fn run_review_note(store: State<'_, ReviewStore>, room_id: String, run_id: Option<String>, note: ReviewNote) -> Result<(), String> {
    checked_room(&room_id)?;
    put_note(&store, &room_id, run_id.as_deref().unwrap_or_default(), note)
}

#[tauri::command]
pub fn run_review_note_remove(store: State<'_, ReviewStore>, room_id: String, id: String) -> Result<(), String> {
    checked_room(&room_id)?;
    change(&store, |file| {
        for record in file.rooms.values_mut().filter(|record| record.room_id == room_id) {
            record.notes.retain(|note| note.id != id);
        }
        Ok(())
    })
}

#[tauri::command]
pub fn run_review_decide(store: State<'_, ReviewStore>, room_id: String, run_id: Option<String>, decision: Option<Decision>) -> Result<(), String> {
    checked_room(&room_id)?;
    change(&store, |file| {
        record_of(file, &room_id, run_id.as_deref().unwrap_or_default()).decision = decision;
        Ok(())
    })
}

/// Что ушло агенту по кнопке «Запросить правки».
#[derive(Serialize)]
pub struct Requested {
    agent: String,
    count: usize,
}

/// «Запросить правки»: все ещё не отправленные замечания уходят тому, кто делал правки.
/// Команда асинхронная: ход агента запускается только внутри среды tokio, в главном потоке её нет.
#[tauri::command]
pub async fn run_review_request(hub: State<'_, Arc<Hub>>, store: State<'_, ReviewStore>, room_id: String, run_id: Option<String>) -> Result<Requested, String> {
    checked_room(&room_id)?;
    let agent = match hub.runs(Some(&room_id), 1).pop() {
        Some(run) => run.agent,
        None => hub.room(&room_id).map_err(|error| error.to_string())?.room.default_target.agent().ok_or("Выберите, кому отправить замечания")?,
    };
    change(&store, |file| {
        let notes = notes_of(file, &room_id);
        let open: Vec<_> = notes.iter().filter(|note| !note.resolved).collect();
        if open.is_empty() {
            return Err("Сначала добавьте замечание".into());
        }
        hub.send_to(&room_id, &request_text(&open), agent).map_err(|error| error.to_string())?;
        for note in file.rooms.values_mut().filter(|record| record.room_id == room_id).flat_map(|record| record.notes.iter_mut()) {
            note.resolved = true;
        }
        record_of(file, &room_id, run_id.as_deref().unwrap_or_default()).decision = Some(Decision::ChangesRequested);
        Ok(Requested { agent: hub.agent_name(agent), count: open.len() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ReviewStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ReviewStore::new(dir.path().join("run-reviews.json"));
        (dir, store)
    }

    fn note(id: &str, target: &str, text: &str) -> ReviewNote {
        serde_json::from_value(serde_json::json!({"id": id, "target": target, "text": text, "plan_version": "", "diff_version": "", "created_at": "2026-12-31T10:00:00Z"})).unwrap()
    }

    #[test]
    fn notes_of_every_run_are_seen_together_and_survive_reload() {
        let (_dir, store) = store();
        // Так замечания лежат у тех, кто пользовался прежним экраном.
        std::fs::write(&store.path, r#"{"format":"mecode.run-reviews","version":1,"rooms":{"room-a\u001frun-1":{"room_id":"room-a","run_id":"run-1","decision":"changes_requested",
            "plan_version":"p","diff_version":"d","updated_at":"2026-12-30T10:00:00Z","notes":[{"id":"old","target":"file:src/a.rs:14","text":"Проверь границу","plan_version":"p","diff_version":"d","created_at":"2026-12-30T10:00:00Z"}]}}}"#).unwrap();
        put_note(&store, "room-a", "run-2", note("new", "file:src/b.rs", "Лишний файл")).unwrap();
        put_note(&store, "room-b", "run-9", note("other", "overall", &"я".repeat(MAX_TEXT))).unwrap();
        assert!(put_note(&store, "room-b", "run-9", note("long", "overall", &"я".repeat(MAX_TEXT + 1))).is_err());
        let again = ReviewStore::new(store.path.clone());
        let ids = |file: &File| notes_of(file, "room-a").iter().map(|note| note.id.clone()).collect::<Vec<_>>();
        let file = again.read().unwrap();
        assert_eq!(ids(&file), ["old", "new"]);
        assert_eq!(file.rooms[&review_key("room-a", "run-1")].decision, Some(Decision::ChangesRequested), "прежнее решение на месте");
        // Правка своего замечания не переносит его в другой запуск.
        put_note(&again, "room-a", "run-2", ReviewNote { text: "Проверь обе границы".into(), ..notes_of(&file, "room-a")[0].clone() }).unwrap();
        let file = again.read().unwrap();
        assert_eq!(file.rooms[&review_key("room-a", "run-1")].notes[0].text, "Проверь обе границы");
        assert_eq!(ids(&file), ["old", "new"]);
    }

    #[test]
    fn the_agent_gets_a_place_for_every_note() {
        let line = ReviewNote { line: Some(12), quote: Some("  let a = `1`;".into()), ..note("1", "file:ui/app.js", " Лишняя переменная ") };
        let notes = [line, note("2", "file:src/a.rs:14", "Граница"), note("3", "step:2", "Уже сделано"), note("4", "overall", "Добавь тест"), note("5", "file:README.md", "Опечатка")];
        assert_eq!(request_text(&notes.iter().collect::<Vec<_>>()), "Исправь замечания к последним правкам:\n\n1. ui/app.js, строка 12 `let a = '1';`: Лишняя переменная\n\
            2. src/a.rs, около строки 14: Граница\n3. Шаг плана 2: Уже сделано\n4. Общее: Добавь тест\n5. README.md: Опечатка");
    }

    #[test]
    fn a_wrong_note_changes_nothing() {
        let (_dir, store) = store();
        assert!(put_note(&store, "room", "run", note("n", "file:a", "  ")).is_err());
        assert!(!store.path.exists());
        for index in 0..MAX_NOTES { put_note(&store, "room", "run", note(&index.to_string(), "overall", "x")).unwrap(); }
        assert!(put_note(&store, "room", "run", note("one more", "overall", "x")).is_err());
        assert_eq!(notes_of(&store.read().unwrap(), "room").len(), MAX_NOTES);
    }
}
