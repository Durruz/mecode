//! Локальное решение по запуску: «Принять» или «Запросить правки».
//!
//! Запись привязана к чату, запуску, версии плана и версии набора изменений.
//! Она не отправляет ветку и не создаёт PR — это только решение пользователя.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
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
    #[serde(default)]
    pub resolved: bool,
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
            if note.target.len() > 300 || note.text.trim().is_empty() || note.text.len() > MAX_TEXT
            {
                return Err("Замечание пустое или слишком длинное".into());
            }
            if note.plan_version.len() > 200 || note.diff_version.len() > 200 {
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

fn save_record(store: &ReviewStore, record: ReviewRecord) -> Result<ReviewRecord, String> {
    record.validate()?;
    let _lock = store
        .lock
        .lock()
        .map_err(|_| "Хранилище решений занято".to_string())?;
    let mut file = store.read()?;
    let mut record = record;
    record.updated_at = Utc::now();
    file.rooms
        .insert(review_key(&record.room_id, &record.run_id), record.clone());
    store.write(&file)?;
    Ok(record)
}

#[tauri::command]
pub fn run_review_get(
    store: State<'_, ReviewStore>,
    room_id: String,
    run_id: Option<String>,
) -> Result<ReviewRecord, String> {
    if room_id.trim().is_empty() || room_id.len() > 100 {
        return Err("Недопустимый чат".into());
    }
    let _lock = store
        .lock
        .lock()
        .map_err(|_| "Хранилище решений занято".to_string())?;
    let file = store.read()?;
    let latest = || {
        file.rooms
            .values()
            .filter(|record| record.room_id == room_id)
            .max_by_key(|record| record.updated_at)
            .cloned()
    };
    let record = match run_id.clone().filter(|id| !id.is_empty()) {
        Some(run_id) => file
            .rooms
            .get(&review_key(&room_id, &run_id))
            .cloned()
            .or_else(latest),
        None => file
            .rooms
            .values()
            .filter(|record| record.room_id == room_id)
            .max_by_key(|record| record.updated_at)
            .cloned(),
    };
    Ok(record.unwrap_or_else(|| ReviewRecord {
        run_id: run_id.unwrap_or_default(),
        ..ReviewRecord::empty(&room_id)
    }))
}

#[tauri::command]
pub fn run_review_save(
    store: State<'_, ReviewStore>,
    record: ReviewRecord,
) -> Result<ReviewRecord, String> {
    save_record(&store, record)
}

#[tauri::command]
pub fn run_review_clear(
    store: State<'_, ReviewStore>,
    room_id: String,
    run_id: Option<String>,
) -> Result<(), String> {
    if room_id.trim().is_empty() || room_id.len() > 100 {
        return Err("Недопустимый чат".into());
    }
    let _lock = store
        .lock
        .lock()
        .map_err(|_| "Хранилище решений занято".to_string())?;
    let mut file = store.read()?;
    match run_id.filter(|id| !id.is_empty()) {
        Some(run_id) => {
            file.rooms.remove(&review_key(&room_id, &run_id));
        }
        None => file.rooms.retain(|_, record| record.room_id != room_id),
    }
    store.write(&file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (PathBuf, ReviewStore) {
        let dir = std::env::temp_dir().join(format!("mecode-review-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = ReviewStore::new(dir.join("run-reviews.json"));
        (dir, store)
    }

    #[test]
    fn decisions_and_notes_survive_reload_and_are_per_room() {
        let (dir, store) = store();
        let mut record = ReviewRecord::empty("room-a");
        record.run_id = "run-1".into();
        record.plan_version = "plan-1".into();
        record.diff_version = "diff-1".into();
        record.decision = Some(Decision::ChangesRequested);
        record.notes.push(ReviewNote {
            id: "n1".into(),
            target: "step:1".into(),
            text: "Уточнить шаг".into(),
            plan_version: "plan-1".into(),
            diff_version: "diff-1".into(),
            created_at: Utc::now(),
            resolved: false,
        });
        save_record(&store, record).unwrap();
        let reloaded = ReviewStore::new(store.path.clone());
        let file = reloaded.read().unwrap();
        assert_eq!(file.rooms[&review_key("room-a", "run-1")].notes.len(), 1);
        assert!(!file.rooms.contains_key(&review_key("room-b", "run-1")));
        assert_ne!(
            file.rooms[&review_key("room-a", "run-1")].notes[0].plan_version,
            "plan-2"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_empty_note_and_too_many_notes() {
        let (_dir, store) = store();
        let mut record = ReviewRecord::empty("room");
        record.notes.push(ReviewNote {
            id: "n".into(),
            target: "file:a".into(),
            text: "  ".into(),
            plan_version: String::new(),
            diff_version: String::new(),
            created_at: Utc::now(),
            resolved: false,
        });
        assert!(save_record(&store, record).is_err());
    }
}
