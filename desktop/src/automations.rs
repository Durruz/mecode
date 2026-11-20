use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Days, Local, NaiveTime, TimeDelta, TimeZone, Utc};
use mecode_core::{hub::SendOptions, Hub};
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const INTERVAL_MINUTES: std::ops::RangeInclusive<u32> = 5..=10080;

#[derive(Clone)]
pub struct Automations {
    path: PathBuf,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Schedule {
    Interval { minutes: u32 },
    Daily { time: String },
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Automation {
    id: String,
    title: String,
    room_id: String,
    prompt: String,
    schedule: Schedule,
    enabled: bool,
    last_run: Option<String>,
    last_status: Option<String>,
}

#[derive(Deserialize)]
pub struct AutomationDraft {
    id: Option<String>,
    title: String,
    room_id: String,
    prompt: String,
    schedule: Schedule,
    enabled: bool,
}

#[derive(Deserialize, Serialize)]
struct StoredAutomation {
    #[serde(flatten)]
    entry: Automation,
    #[serde(default)]
    schedule_since: Option<DateTime<Utc>>,
}

fn daily_time(time: &str) -> Option<NaiveTime> {
    let bytes = time.as_bytes();
    if bytes.len() != 5
        || bytes[2] != b':'
        || !bytes[..2].iter().chain(&bytes[3..]).all(u8::is_ascii_digit)
    {
        return None;
    }
    NaiveTime::parse_from_str(time, "%H:%M").ok()
}

fn next_run<Tz: TimeZone>(schedule: &Schedule, after: DateTime<Tz>) -> Option<DateTime<Tz>> {
    match schedule {
        Schedule::Interval { minutes } if INTERVAL_MINUTES.contains(minutes) => {
            after.checked_add_signed(TimeDelta::minutes(i64::from(*minutes)))
        }
        Schedule::Interval { .. } => None,
        Schedule::Daily { time } => {
            let time = daily_time(time)?;
            let zone = after.timezone();
            (0..=2).find_map(|days| {
                let day = after.date_naive().checked_add_days(Days::new(days))?;
                // In a repeated hour use the first occurrence; skip nonexistent local times.
                zone.from_local_datetime(&day.and_time(time))
                    .earliest()
                    .filter(|candidate| *candidate > after)
            })
        }
    }
}

fn scheduled_run(stored: &StoredAutomation, started: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let last_run = stored
        .entry
        .last_run
        .as_deref()
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|time| time.to_utc());
    let anchor = last_run.max(stored.schedule_since).unwrap_or(started);
    // Keep a pending run that is still in the future at startup.
    let due = next_run(&stored.entry.schedule, anchor.with_timezone(&Local))?.to_utc();
    if due < started {
        return next_run(&stored.entry.schedule, started.with_timezone(&Local))
            .map(|time| time.to_utc());
    }
    Some(due)
}

impl Automations {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn lock_file(&self) -> io::Result<File> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn read_file(&self) -> Result<Vec<StoredAutomation>, String> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err("Файл автоматизаций превышает 8 МБ".into());
        }
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("Не удалось прочитать автоматизации: {error}"))
    }

    fn write_file(&self, entries: &[StoredAutomation]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(entries).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err("Файл автоматизаций превышает 8 МБ".into());
        }
        let temp = self.path.with_extension("tmp");
        let mut file = File::create(&temp).map_err(|error| error.to_string())?;
        file.write_all(&bytes).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        fs::rename(temp, &self.path).map_err(|error| error.to_string())
    }

    fn list(&self) -> Result<Vec<Automation>, String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        Ok(self
            .read_file()?
            .into_iter()
            .map(|stored| stored.entry)
            .collect())
    }

    fn save(&self, draft: AutomationDraft) -> Result<Automation, String> {
        let title = draft.title.trim();
        if title.is_empty() || title.chars().count() > 120 {
            return Err("В названии должно быть от 1 до 120 символов".into());
        }
        if draft.prompt.trim().is_empty() || draft.prompt.chars().count() > 4000 {
            return Err("В промпте должно быть от 1 до 4000 символов".into());
        }
        let room_id = draft.room_id.trim();
        if room_id.is_empty() {
            return Err("Выберите чат для автоматизации".into());
        }
        match &draft.schedule {
            Schedule::Interval { minutes } if !INTERVAL_MINUTES.contains(minutes) => {
                return Err("Интервал должен быть от 5 до 10080 минут".into());
            }
            Schedule::Daily { time } if daily_time(time).is_none() => {
                return Err("Укажите местное время в формате ЧЧ:ММ".into());
            }
            _ => {}
        }

        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let mut entries = self.read_file()?;
        let mut entry = Automation {
            id: String::new(),
            title: title.into(),
            room_id: room_id.into(),
            prompt: draft.prompt,
            schedule: draft.schedule,
            enabled: draft.enabled,
            last_run: None,
            last_status: None,
        };
        if let Some(id) = draft.id {
            Uuid::parse_str(&id).map_err(|_| "Некорректный ID автоматизации")?;
            let existing = entries
                .iter_mut()
                .find(|stored| stored.entry.id == id)
                .ok_or("Автоматизация не найдена")?;
            if existing.entry.schedule != entry.schedule
                || (!existing.entry.enabled && entry.enabled)
            {
                existing.schedule_since = Some(Utc::now());
            }
            entry.id = id;
            entry.last_run.clone_from(&existing.entry.last_run);
            entry.last_status.clone_from(&existing.entry.last_status);
            existing.entry = entry.clone();
        } else {
            entry.id = Uuid::new_v4().to_string();
            entries.push(StoredAutomation {
                entry: entry.clone(),
                schedule_since: Some(Utc::now()),
            });
        }
        self.write_file(&entries)?;
        Ok(entry)
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let mut entries = self.read_file()?;
        let before = entries.len();
        entries.retain(|stored| stored.entry.id != id);
        if entries.len() != before {
            self.write_file(&entries)?;
        }
        Ok(())
    }

    fn run_now(&self, hub: &Arc<Hub>, id: &str) -> Result<Automation, String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let mut entries = self.read_file()?;
        let index = entries
            .iter()
            .position(|stored| stored.entry.id == id)
            .ok_or("Автоматизация не найдена")?;
        self.run(hub, &mut entries, index)?;
        Ok(entries[index].entry.clone())
    }

    fn run_due(&self, hub: &Arc<Hub>, started: DateTime<Utc>) -> Result<(), String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let mut entries = self.read_file()?;
        let now = Utc::now();
        for index in 0..entries.len() {
            let stored = &entries[index];
            if stored.entry.enabled && scheduled_run(stored, started).is_some_and(|due| due <= now)
            {
                self.run(hub, &mut entries, index)?;
            }
        }
        Ok(())
    }

    fn run(
        &self,
        hub: &Arc<Hub>,
        entries: &mut [StoredAutomation],
        index: usize,
    ) -> Result<(), String> {
        let entry = &mut entries[index].entry;
        entry.last_run = Some(Utc::now().to_rfc3339());
        entry.last_status = Some("Запуск прерван".into());
        // Record the attempt before sending so a restart or failed status write cannot replay it.
        self.write_file(entries)?;
        let entry = &mut entries[index].entry;
        entry.last_status = Some(send_prompt(hub, entry));
        self.write_file(entries)
    }
}

fn send_prompt(hub: &Arc<Hub>, entry: &Automation) -> String {
    match hub.room(&entry.room_id) {
        Err(_) => "Пропущено: чат не найден".into(),
        Ok(view) if view.room.archived => "Пропущено: чат в архиве".into(),
        Ok(view) if !view.busy.is_empty() => "Пропущено: агент занят".into(),
        Ok(_) => match hub.send(&entry.room_id, &entry.prompt, SendOptions::default()) {
            Ok(_) => "Промпт отправлен".into(),
            Err(error) => format!("Ошибка отправки: {error}"),
        },
    }
}

#[tauri::command]
pub fn automations_list(automations: State<'_, Automations>) -> Result<Vec<Automation>, String> {
    automations.list()
}

#[tauri::command]
pub fn automations_save(
    automations: State<'_, Automations>,
    entry: AutomationDraft,
) -> Result<Automation, String> {
    automations.save(entry)
}

#[tauri::command]
pub fn automations_delete(automations: State<'_, Automations>, id: String) -> Result<(), String> {
    automations.delete(&id)
}

#[tauri::command]
pub async fn automations_run_now(
    automations: State<'_, Automations>,
    hub: State<'_, Arc<Hub>>,
    id: String,
) -> Result<Automation, String> {
    let store = automations.inner().clone();
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || store.run_now(&hub, &id))
        .await
        .map_err(|error| error.to_string())?
}

pub fn start(hub: Arc<Hub>, store: Automations) {
    let started = Utc::now();
    tauri::async_runtime::spawn(async move {
        let period = Duration::from_secs(20);
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            let (hub, store) = (hub.clone(), store.clone());
            match tauri::async_runtime::spawn_blocking(move || store.run_due(&hub, started)).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => eprintln!("Планировщик автоматизаций: {error}"),
                Err(error) => eprintln!("Задача планировщика автоматизаций: {error}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn local(day: u32, hour: u32, minute: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(3 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 11, day, hour, minute, 0)
            .unwrap()
    }

    fn daily(time: &str) -> Schedule {
        Schedule::Daily { time: time.into() }
    }

    #[test]
    fn interval_adds_minutes() {
        let schedule = Schedule::Interval { minutes: 20 };
        assert_eq!(
            next_run(&schedule, local(21, 9, 50)),
            Some(local(21, 10, 10))
        );
    }

    #[test]
    fn daily_uses_local_time_and_is_strictly_after_anchor() {
        let schedule = daily("09:30");
        assert_eq!(next_run(&schedule, local(21, 9, 0)), Some(local(21, 9, 30)));
        assert_eq!(
            next_run(&schedule, local(21, 9, 30)),
            Some(local(22, 9, 30))
        );
    }

    #[test]
    fn daily_crosses_midnight() {
        assert_eq!(
            next_run(&daily("00:05"), local(21, 23, 55)),
            Some(local(22, 0, 5))
        );
    }

    #[test]
    fn rejects_invalid_times_and_intervals() {
        for time in ["24:00", "09:60", "9:30", "09:30:00", "09.30"] {
            assert_eq!(next_run(&daily(time), local(21, 9, 0)), None);
        }
        for minutes in [4, 10081] {
            assert_eq!(
                next_run(&Schedule::Interval { minutes }, local(21, 9, 0)),
                None
            );
        }
    }

    #[test]
    fn startup_preserves_future_run_and_skips_missed_run() {
        let stored = StoredAutomation {
            entry: Automation {
                id: String::new(),
                title: String::new(),
                room_id: String::new(),
                prompt: String::new(),
                schedule: Schedule::Interval { minutes: 20 },
                enabled: true,
                last_run: Some(local(21, 9, 0).to_rfc3339()),
                last_status: None,
            },
            schedule_since: None,
        };
        assert_eq!(
            scheduled_run(&stored, local(21, 9, 10).to_utc()),
            Some(local(21, 9, 20).to_utc())
        );
        assert_eq!(
            scheduled_run(&stored, local(21, 9, 30).to_utc()),
            Some(local(21, 9, 50).to_utc())
        );
    }

    #[test]
    fn store_preserves_skip_result_when_editing() {
        let dir = std::env::temp_dir().join(format!("mecode-automations-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("automations.json");
        let store = Automations::new(path.clone());
        let draft = AutomationDraft {
            id: None,
            title: "Резюме".into(),
            room_id: "missing".into(),
            prompt: "📝".repeat(4000),
            schedule: daily("09:00"),
            enabled: false,
        };
        let saved = store.save(draft).unwrap();
        assert!(Uuid::parse_str(&saved.id).is_ok());

        let hub = Hub::new(mecode_core::Config::default(), &dir.join("hub")).unwrap();
        let result = store.run_now(&hub, &saved.id).unwrap();
        assert_eq!(
            result.last_status.as_deref(),
            Some("Пропущено: чат не найден")
        );
        assert!(DateTime::parse_from_rfc3339(result.last_run.as_deref().unwrap()).is_ok());

        let reopened = Automations::new(path);
        let edited = reopened
            .save(AutomationDraft {
                id: Some(saved.id.clone()),
                title: "Новый заголовок".into(),
                room_id: saved.room_id,
                prompt: saved.prompt,
                schedule: saved.schedule,
                enabled: true,
            })
            .unwrap();
        assert_eq!(edited.last_run, result.last_run);
        assert_eq!(edited.last_status, result.last_status);
        assert_eq!(reopened.list().unwrap()[0].title, "Новый заголовок");
        reopened.delete(&saved.id).unwrap();
        assert!(reopened.list().unwrap().is_empty());
        drop(hub);
        fs::remove_dir_all(dir).unwrap();
    }
}
