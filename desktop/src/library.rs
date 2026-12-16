use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MAX_ENTRIES: usize = 500;
const MAX_TITLE_CHARS: usize = 120;
const MAX_TEXT_BYTES: usize = 32 * 1024;

pub struct Library {
    path: PathBuf,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    Memory,
    Workflow,
    Skill,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct LibraryEntry {
    id: String,
    kind: LibraryKind,
    title: String,
    text: String,
}

#[derive(Deserialize)]
pub struct LibraryDraft {
    id: Option<String>,
    kind: LibraryKind,
    title: String,
    text: String,
}

#[derive(Deserialize, Serialize)]
struct LibraryFile {
    next_id: u64,
    entries: Vec<LibraryEntry>,
}

impl Default for LibraryFile {
    fn default() -> Self {
        Self {
            next_id: 1,
            entries: Vec::new(),
        }
    }
}

impl Library {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub(crate) fn workflow(&self, id: &str) -> Result<(String, String), String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        self.read_file()?
            .entries
            .into_iter()
            .find(|entry| entry.kind == LibraryKind::Workflow && entry.id == id)
            .map(|entry| (entry.title, entry.text))
            .ok_or_else(|| "Сценарий не найден".into())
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

    fn read_file(&self) -> Result<LibraryFile, String> {
        match File::open(&self.path) {
            Ok(file) => serde_json::from_reader(io::BufReader::new(file))
                .map_err(|error| format!("Не удалось прочитать библиотеку: {error}")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(LibraryFile::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn write_file(&self, library: &LibraryFile) -> Result<(), String> {
        let temp_path = self.path.with_extension("tmp");
        let file = File::create(&temp_path).map_err(|error| error.to_string())?;
        let mut writer = io::BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, library).map_err(|error| error.to_string())?;
        writer.flush().map_err(|error| error.to_string())?;
        writer
            .get_ref()
            .sync_all()
            .map_err(|error| error.to_string())?;
        drop(writer);
        fs::rename(&temp_path, &self.path).map_err(|error| error.to_string())
    }

    fn list(&self, query: &str, kind: Option<LibraryKind>) -> Result<Vec<LibraryEntry>, String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let query = query.trim().to_lowercase();
        Ok(self
            .read_file()?
            .entries
            .into_iter()
            .rev()
            .filter(|entry| kind.is_none_or(|kind| entry.kind == kind))
            .filter(|entry| {
                query.is_empty()
                    || entry.title.to_lowercase().contains(&query)
                    || entry.text.to_lowercase().contains(&query)
            })
            .collect())
    }

    fn save(&self, draft: LibraryDraft) -> Result<LibraryEntry, String> {
        let title = draft.title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
            return Err(format!(
                "В названии должно быть от 1 до {MAX_TITLE_CHARS} символов"
            ));
        }
        if draft.text.trim().is_empty() || draft.text.len() > MAX_TEXT_BYTES {
            return Err("Введите текст размером до 32 КБ".into());
        }

        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let mut library = self.read_file()?;
        if draft.kind == LibraryKind::Skill && crate::workspace::looks_sensitive(&draft.text) {
            return Err("Проверьте инструкции и удалите возможные ключи доступа".into());
        }
        let mut entry = LibraryEntry {
            id: String::new(),
            kind: draft.kind,
            title: title.into(),
            text: draft.text,
        };
        if let Some(id) = draft.id {
            let existing = library
                .entries
                .iter_mut()
                .find(|entry| entry.id == id)
                .ok_or("Запись уже удалена")?;
            entry.id = id;
            *existing = entry.clone();
        } else {
            if library.entries.len() >= MAX_ENTRIES {
                return Err(format!("В библиотеке может быть до {MAX_ENTRIES} записей"));
            }
            entry.id = library.next_id.to_string();
            library.next_id = library
                .next_id
                .checked_add(1)
                .ok_or("Закончились номера записей")?;
            library.entries.push(entry.clone());
        }
        self.write_file(&library)?;
        Ok(entry)
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        let _lock = self.lock_file().map_err(|error| error.to_string())?;
        let mut library = self.read_file()?;
        let previous_count = library.entries.len();
        library.entries.retain(|entry| entry.id != id);
        if library.entries.len() != previous_count {
            self.write_file(&library)?;
        }
        Ok(())
    }
}

#[tauri::command]
pub fn list_library(
    library: tauri::State<'_, Library>,
    query: Option<String>,
    kind: Option<LibraryKind>,
) -> Result<Vec<LibraryEntry>, String> {
    if kind == Some(LibraryKind::Skill) {
        return Library::new(library.path.with_file_name("skills.json"))
            .list(query.as_deref().unwrap_or_default(), kind);
    }
    library.list(query.as_deref().unwrap_or_default(), kind)
}

#[tauri::command]
pub fn save_library_entry(
    library: tauri::State<'_, Library>,
    entry: LibraryDraft,
) -> Result<LibraryEntry, String> {
    if entry.kind == LibraryKind::Skill {
        return Library::new(library.path.with_file_name("skills.json")).save(entry);
    }
    library.save(entry)
}

#[tauri::command]
pub fn delete_library_entry(library: tauri::State<'_, Library>, id: String, kind: Option<LibraryKind>) -> Result<(), String> {
    if kind == Some(LibraryKind::Skill) {
        return Library::new(library.path.with_file_name("skills.json")).delete(&id);
    }
    library.delete(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(kind: LibraryKind, title: &str, text: &str) -> LibraryDraft {
        LibraryDraft {
            id: None,
            kind,
            title: title.into(),
            text: text.into(),
        }
    }

    #[test]
    fn library_survives_reopen_and_searches_unicode() {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("mecode-library-{}-{timestamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("library.json");
        let library = Library::new(path.clone());
        let memo = library
            .save(draft(LibraryKind::Memory, "Сборка", "Использовать Rust"))
            .unwrap();
        let workflow = library
            .save(draft(
                LibraryKind::Workflow,
                "Проверка",
                "Запусти cargo test",
            ))
            .unwrap();
        drop(library);

        let library = Library::new(path.clone());
        assert_eq!(
            library.list("СБОРКА", Some(LibraryKind::Memory)).unwrap(),
            vec![memo.clone()]
        );
        assert_eq!(
            library.list("CARGO", Some(LibraryKind::Workflow)).unwrap(),
            vec![workflow]
        );
        let edited = library
            .save(LibraryDraft {
                id: Some(memo.id.clone()),
                ..draft(LibraryKind::Memory, "Сборка", "Использовать Rust и Cargo")
            })
            .unwrap();
        assert_eq!(edited.id, memo.id);
        library.delete(&memo.id).unwrap();
        assert!(library
            .list("", Some(LibraryKind::Memory))
            .unwrap()
            .is_empty());
        assert!(library
            .save(LibraryDraft {
                id: Some(memo.id),
                ..draft(LibraryKind::Memory, "Старая запись", "Запись удалена")
            })
            .is_err());

        // A second desktop instance can write while the first app is open.
        let other_path = path.clone();
        let writer = std::thread::spawn(move || {
            Library::new(other_path)
                .save(draft(
                    LibraryKind::Memory,
                    "Заметка",
                    "Открыта копия Mecode",
                ))
                .unwrap()
        });
        let first = library
            .save(draft(LibraryKind::Memory, "Заметка", "Открыт Mecode"))
            .unwrap();
        let second = writer.join().unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(
            library
                .list("ЗАМЕТКА", Some(LibraryKind::Memory))
                .unwrap()
                .len(),
            2
        );

        fs::remove_file(path).unwrap();
        fs::remove_file(dir.join("library.lock")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
