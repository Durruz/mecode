//! Расписания: планировщик живёт в ядре и работает, пока запущен процесс Mecode.
//!
//! Расписание задаётся интервалом или местным временем с днями недели. Часовой пояс
//! выбирается один раз на автоматизацию (`utc_offset_minutes`, по умолчанию смещение
//! машины на момент сохранения), поэтому смена пояса не сдвигает уже настроенные запуски.
//! Пропущенные запуски (машина была выключена) либо догоняются один раз, либо отмечаются
//! пропущенными — зависит от `catch_up`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;

use chrono::{DateTime, Days, FixedOffset, Local, NaiveTime, TimeDelta, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Наибольший размер файла расписаний.
const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
/// Допустимый интервал в минутах.
const INTERVAL_MINUTES: std::ops::RangeInclusive<u32> = 5..=10080;

/// Расписание запуска.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Через каждые `minutes` минут.
    Interval { minutes: u32 },
    /// В `time` (ЧЧ:ММ) по выбранным дням недели; пустой список — каждый день.
    Daily { time: String },
}

/// Одна автоматизация.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Automation {
    pub id: String,
    pub title: String,
    pub room_id: String,
    pub prompt: String,
    pub schedule: Schedule,
    pub enabled: bool,
    /// Дни недели для ежедневного расписания: 1 — понедельник, 7 — воскресенье.
    #[serde(default)]
    pub weekdays: Vec<u8>,
    /// Смещение пояса в минутах от UTC; по умолчанию — пояс машины при сохранении.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_minutes: Option<i32>,
    /// Догонять пропущенный запуск после простоя.
    #[serde(default)]
    pub catch_up: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_status: Option<String>,
    /// Момент, с которого считается расписание: сброс после изменения.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_since: Option<DateTime<Utc>>,
}

/// Черновик для сохранения.
#[derive(Clone, Debug, Deserialize)]
pub struct AutomationDraft {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    pub room_id: String,
    pub prompt: String,
    pub schedule: Schedule,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    #[serde(default)]
    pub utc_offset_minutes: Option<i32>,
    #[serde(default)]
    pub catch_up: bool,
}

fn yes() -> bool {
    true
}

/// Хранилище `automations.json`.
pub struct AutomationStore {
    path: PathBuf,
}

impl AutomationStore {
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

    fn read(&self) -> anyhow::Result<Vec<Automation>> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        anyhow::ensure!(bytes.len() <= MAX_FILE_BYTES, "файл расписаний больше 8 МБ");
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn write(&self, entries: &[Automation]) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(entries)?;
        anyhow::ensure!(bytes.len() <= MAX_FILE_BYTES, "файл расписаний больше 8 МБ");
        let temp = self.path.with_extension("tmp");
        let mut file = File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, &self.path)?;
        Ok(())
    }

    pub fn list(&self) -> anyhow::Result<Vec<Automation>> {
        let _lock = self.lock_file()?;
        self.read()
    }

    /// Создаёт или обновляет автоматизацию. Изменение расписания сбрасывает отсчёт.
    pub fn save(&self, draft: AutomationDraft) -> anyhow::Result<Automation> {
        let title = draft.title.trim();
        anyhow::ensure!(!title.is_empty() && title.chars().count() <= 120, "в названии должно быть от 1 до 120 символов");
        anyhow::ensure!(
            !draft.prompt.trim().is_empty() && draft.prompt.chars().count() <= 4000,
            "в промпте должно быть от 1 до 4000 символов"
        );
        anyhow::ensure!(!draft.room_id.trim().is_empty(), "выберите чат для автоматизации");
        validate_schedule(&draft.schedule)?;
        validate_weekdays(&draft.weekdays)?;

        let _lock = self.lock_file()?;
        let mut entries = self.read()?;
        let mut entry = Automation {
            id: String::new(),
            title: title.into(),
            room_id: draft.room_id.trim().into(),
            prompt: draft.prompt,
            schedule: draft.schedule,
            enabled: draft.enabled,
            weekdays: draft.weekdays,
            utc_offset_minutes: draft.utc_offset_minutes.or_else(|| Some(local_offset().local_minus_utc() / 60)),
            catch_up: draft.catch_up,
            last_run: None,
            last_status: None,
            schedule_since: Some(Utc::now()),
        };
        if let Some(id) = draft.id {
            let existing = entries
                .iter_mut()
                .find(|stored| stored.id == id)
                .ok_or_else(|| anyhow::anyhow!("автоматизация не найдена"))?;
            // Изменение расписания, дней или включение после паузы начинает отсчёт заново.
            if existing.schedule != entry.schedule
                || existing.weekdays != entry.weekdays
                || (!existing.enabled && entry.enabled)
            {
                existing.schedule_since = Some(Utc::now());
            }
            entry.id = id;
            entry.last_run.clone_from(&existing.last_run);
            entry.last_status.clone_from(&existing.last_status);
            entry.schedule_since = existing.schedule_since;
            *existing = entry.clone();
        } else {
            entry.id = Uuid::new_v4().to_string();
            entries.push(entry.clone());
        }
        self.write(&entries)?;
        Ok(entry)
    }

    pub fn delete(&self, id: &str) -> anyhow::Result<()> {
        let _lock = self.lock_file()?;
        let mut entries = self.read()?;
        let before = entries.len();
        entries.retain(|entry| entry.id != id);
        if entries.len() != before {
            self.write(&entries)?;
        }
        Ok(())
    }

    /// Отмечает запуск до отправки промпта: перезапуск не повторит тот же ход.
    pub fn mark(&self, id: &str, status: &str) -> anyhow::Result<Option<Automation>> {
        let _lock = self.lock_file()?;
        let mut entries = self.read()?;
        let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) else { return Ok(None) };
        entry.last_run = Some(Utc::now().to_rfc3339());
        entry.last_status = Some(status.to_string());
        let snapshot = entry.clone();
        self.write(&entries)?;
        Ok(Some(snapshot))
    }

    pub fn get(&self, id: &str) -> anyhow::Result<Option<Automation>> {
        Ok(self.read()?.into_iter().find(|entry| entry.id == id))
    }
}

/// Пояс автоматизации: сохранённое смещение или текущий пояс машины.
pub fn automation_offset(automation: &Automation) -> FixedOffset {
    automation
        .utc_offset_minutes
        .and_then(|minutes| FixedOffset::east_opt(minutes.saturating_mul(60)))
        .unwrap_or_else(local_offset)
}

fn local_offset() -> FixedOffset {
    *Local::now().offset()
}

fn validate_schedule(schedule: &Schedule) -> anyhow::Result<()> {
    match schedule {
        Schedule::Interval { minutes } => anyhow::ensure!(
            INTERVAL_MINUTES.contains(minutes),
            "интервал должен быть от 5 до 10080 минут"
        ),
        Schedule::Daily { time } => anyhow::ensure!(daily_time(time).is_some(), "укажите время в формате ЧЧ:ММ"),
    }
    Ok(())
}

fn validate_weekdays(days: &[u8]) -> anyhow::Result<()> {
    anyhow::ensure!(days.len() <= 7, "дней недели не может быть больше семи");
    anyhow::ensure!(days.iter().all(|day| (1..=7).contains(day)), "день недели — от 1 до 7");
    let mut seen = days.to_vec();
    seen.sort_unstable();
    seen.dedup();
    anyhow::ensure!(seen.len() == days.len(), "дни недели не должны повторяться");
    Ok(())
}

fn daily_time(time: &str) -> Option<NaiveTime> {
    let bytes = time.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' || !bytes[..2].iter().chain(&bytes[3..]).all(u8::is_ascii_digit) {
        return None;
    }
    NaiveTime::parse_from_str(time, "%H:%M").ok()
}

/// Следующий запуск строго после `after`.
pub fn next_run(schedule: &Schedule, after: DateTime<Utc>, weekdays: &[u8], offset: FixedOffset) -> Option<DateTime<Utc>> {
    match schedule {
        Schedule::Interval { minutes } => after.checked_add_signed(TimeDelta::minutes(i64::from(*minutes))),
        Schedule::Daily { time } => {
            let time = daily_time(time)?;
            let local_after = after.with_timezone(&offset);
            (0..=8).find_map(|days| {
                let day = local_after.date_naive().checked_add_days(Days::new(days))?;
                if !weekdays.is_empty() && !weekdays.contains(&(chrono::Datelike::weekday(&day).number_from_monday() as u8)) {
                    return None;
                }
                offset
                    .from_local_datetime(&day.and_time(time))
                    .earliest()
                    .filter(|candidate| candidate.to_utc() > after)
                    .map(|candidate| candidate.to_utc())
            })
        }
    }
}

/// Когда запуск должен был состояться: от последнего запуска или от сброса расписания.
pub fn scheduled_run(automation: &Automation, started: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let offset = automation_offset(automation);
    let last_run = automation
        .last_run
        .as_deref()
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .map(|time| time.with_timezone(&Utc));
    let anchor = last_run.max(automation.schedule_since).unwrap_or(started);
    // Просроченный срок возвращается как есть: решение «запустить или пропустить»
    // принимает `due_state`, поэтому долгий простой не теряет запуск молча.
    next_run(&automation.schedule, anchor, &automation.weekdays, offset)
}

/// Пора ли запускать: `Some(true)` — обычный запуск, `Some(false)` — догон после простоя.
/// `None` — рано.
pub fn due_state(automation: &Automation, started: DateTime<Utc>, now: DateTime<Utc>) -> Option<bool> {
    let due = scheduled_run(automation, started)?;
    if due > now {
        return None;
    }
    let offset = automation_offset(automation);
    // Если прошёл ещё целый цикл, запуск был пропущен из-за простоя.
    let next = next_run(&automation.schedule, due, &automation.weekdays, offset);
    Some(next.is_some_and(|next| next > now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn automation(schedule: Schedule, weekdays: &[u8]) -> Automation {
        Automation {
            id: "a".into(),
            title: "T".into(),
            room_id: "room".into(),
            prompt: "p".into(),
            schedule,
            enabled: true,
            weekdays: weekdays.to_vec(),
            utc_offset_minutes: Some(180),
            catch_up: false,
            last_run: None,
            last_status: None,
            schedule_since: None,
        }
    }

    fn utc(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, day, hour, minute, 0).unwrap()
    }

    // 2026-11-23 — понедельник.
    #[test]
    fn interval_and_daily_follow_the_schedule() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        assert_eq!(
            next_run(&Schedule::Interval { minutes: 20 }, utc(21, 9, 50), &[], tz),
            Some(utc(21, 10, 10))
        );
        // 09:30 по UTC+3 — это 06:30 UTC.
        assert_eq!(
            next_run(&Schedule::Daily { time: "09:30".into() }, utc(21, 5, 0), &[], tz),
            Some(utc(21, 6, 30))
        );
    }

    #[test]
    fn weekdays_skip_days_outside_the_list() {
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let schedule = Schedule::Daily { time: "09:30".into() };
        // Суббота — следующий запуск в понедельник.
        let saturday = utc(21, 5, 0);
        assert_eq!(chrono::Datelike::weekday(&saturday.with_timezone(&tz).date_naive()), chrono::Weekday::Sat);
        let next = next_run(&schedule, saturday, &[1, 2, 3, 4, 5], tz).unwrap();
        assert_eq!(chrono::Datelike::weekday(&next.with_timezone(&tz).date_naive()), chrono::Weekday::Mon);
        assert_eq!(next, utc(23, 6, 30));
    }

    #[test]
    fn missed_run_is_reported_separately_from_regular_one() {
        let schedule = Schedule::Interval { minutes: 60 };
        let mut entry = automation(schedule, &[]);
        entry.schedule_since = Some(utc(21, 8, 0));
        // Ровно в срок.
        assert_eq!(due_state(&entry, utc(21, 8, 0), utc(21, 9, 1)), Some(true));
        // Прошло два цикла: запуск был пропущен.
        assert_eq!(due_state(&entry, utc(21, 8, 0), utc(21, 10, 30)), Some(false));
        // Ещё рано.
        assert_eq!(due_state(&entry, utc(21, 8, 0), utc(21, 8, 30)), None);
    }

    #[test]
    fn reads_schedules_written_by_the_previous_version() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-automations-old-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("automations.json");
        // Так файл писала версия, где планировщик жил в десктопе.
        std::fs::write(
            &path,
            r#"[{"id":"8d1f0f56-0000-4000-8000-000000000001","title":"Сводка","room_id":"room","prompt":"p",
                "schedule":{"kind":"daily","time":"09:30"},"enabled":true,
                "last_run":"2026-11-20T06:30:00+00:00","last_status":"Промпт отправлен",
                "schedule_since":"2026-11-19T10:00:00Z"}]"#,
        )?;
        let store = AutomationStore::new(path);
        let entries = store.list()?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].last_status.as_deref(), Some("Промпт отправлен"));
        assert_eq!(entries[0].last_run.as_deref(), Some("2026-11-20T06:30:00+00:00"));
        assert!(entries[0].weekdays.is_empty(), "старые записи считаются ежедневными");
        assert!(!entries[0].catch_up);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn store_round_trips_and_validates() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("mecode-automations-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let store = AutomationStore::new(dir.join("automations.json"));
        let saved = store.save(AutomationDraft {
            id: None,
            title: "Сводка".into(),
            room_id: "room".into(),
            prompt: "Сделай сводку".into(),
            schedule: Schedule::Daily { time: "09:30".into() },
            enabled: true,
            weekdays: vec![1, 2, 3, 4, 5],
            utc_offset_minutes: Some(180),
            catch_up: true,
        })?;
        assert_eq!(saved.weekdays, vec![1, 2, 3, 4, 5]);
        assert!(saved.schedule_since.is_some());
        assert_eq!(store.list()?.len(), 1);
        let status = store.mark(&saved.id, "Промпт отправлен")?.expect("запись");
        assert_eq!(status.last_status.as_deref(), Some("Промпт отправлен"));

        let bad = store.save(AutomationDraft {
            id: None,
            title: "x".into(),
            room_id: "room".into(),
            prompt: "p".into(),
            schedule: Schedule::Interval { minutes: 1 },
            enabled: true,
            weekdays: vec![],
            utc_offset_minutes: None,
            catch_up: false,
        });
        assert!(bad.is_err(), "слишком короткий интервал должен отвергаться");
        let bad_days = store.save(AutomationDraft {
            id: None,
            title: "x".into(),
            room_id: "room".into(),
            prompt: "p".into(),
            schedule: Schedule::Daily { time: "10:00".into() },
            enabled: true,
            weekdays: vec![9],
            utc_offset_minutes: None,
            catch_up: false,
        });
        assert!(bad_days.is_err());

        store.delete(&saved.id)?;
        assert!(store.list()?.is_empty());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
