//! Хранение на диске: `rooms/<id>/room.json` и `rooms/<id>/messages.jsonl`.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::model::{Attachment, Message, Room};

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(data_dir: &Path) -> anyhow::Result<Self> {
        let root = data_dir.join("rooms");
        std::fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    fn dir(&self, room_id: &str) -> PathBuf {
        self.root.join(room_id)
    }

    pub fn save_room(&self, room: &Room) -> anyhow::Result<()> {
        let dir = self.dir(&room.id);
        std::fs::create_dir_all(&dir)?;
        // Пишем во временный файл и переименовываем, чтобы не оставить битый JSON при сбое.
        let tmp = dir.join("room.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(room)?)?;
        std::fs::rename(tmp, dir.join("room.json"))?;
        Ok(())
    }

    pub fn append_message(&self, room_id: &str, msg: &Message) -> anyhow::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(self.dir(room_id).join("messages.jsonl"))?;
        let mut record = serde_json::to_vec(msg)?;
        record.push(b'\n');
        let len = f.metadata()?.len();
        if len > 0 {
            let mut last = [0u8; 1];
            f.seek(SeekFrom::Start(len - 1))?;
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                let mut prefixed = Vec::with_capacity(record.len() + 1);
                prefixed.push(b'\n');
                prefixed.extend_from_slice(&record);
                record = prefixed;
            }
        }
        f.write_all(&record)?;
        Ok(())
    }

    pub fn attachments_dir(&self, room_id: &str) -> PathBuf {
        self.dir(room_id).join("attachments")
    }

    /// Сохраняет вложение в `rooms/<id>/attachments/<aid>-<имя>`. Имя очищается от путей и спецсимволов.
    pub fn save_attachment(&self, room_id: &str, att_id: &str, name: &str, bytes: &[u8]) -> anyhow::Result<Attachment> {
        let base = Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut safe: String = base
            .chars()
            .map(|c| if c.is_alphanumeric() || "._- ".contains(c) { c } else { '_' })
            .collect();
        safe = safe.trim_matches(|c| c == '.' || c == ' ').chars().take(100).collect();
        if safe.is_empty() {
            safe = "file".into();
        }
        let dir = self.attachments_dir(room_id);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{att_id}-{safe}"));
        std::fs::write(&path, bytes)?;
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        Ok(Attachment {
            id: att_id.into(),
            name: safe,
            path: std::path::absolute(&path)?,
            size: bytes.len() as u64,
            local: None,
            is_image: matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"),
        })
    }

    /// Удаляет папку комнаты. Вызывается только для ID, найденного среди загруженных комнат.
    pub fn delete_room(&self, room_id: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            !room_id.is_empty() && room_id.chars().all(|c| c.is_ascii_alphanumeric()),
            "некорректный id комнаты"
        );
        let dir = self.dir(room_id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn load_rooms(&self) -> anyhow::Result<Vec<(Room, Vec<Message>)>> {
        self.load_mapped(|rows|rows)
    }

    pub(crate) fn load_mapped<T>(&self, map: impl Fn(Vec<Message>)->T) -> anyhow::Result<Vec<(Room,T)>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.root)? {
            let dir = entry?.path();
            let room_file = dir.join("room.json");
            if !room_file.exists() {
                continue;
            }
            let room: Room = match serde_json::from_str(&std::fs::read_to_string(&room_file)?) {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("пропускаю {}: {e}", room_file.display());
                    continue;
                }
            };
            if room.id.is_empty() || !room.id.chars().all(|c| c.is_ascii_alphanumeric())
                || dir.file_name() != Some(std::ffi::OsStr::new(&room.id)) {
                tracing::warn!("пропускаю комнату с несовпадающим ID: {}", dir.display());
                continue;
            }
            let mut messages = Vec::new();
            match std::fs::File::open(dir.join("messages.jsonl")) {
                Ok(file) => {
                    let mut reader = BufReader::with_capacity(64 * 1024, file);
                    let mut line = Vec::new();
                    loop {
                        line.clear();
                        if reader.read_until(b'\n', &mut line)? == 0 { break; }
                        if line.iter().all(u8::is_ascii_whitespace) { continue; }
                        match serde_json::from_slice::<Message>(&line) {
                            Ok(m) => messages.push(m),
                            Err(e) => tracing::warn!("битая строка в {}: {e}", dir.display()),
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            out.push((room, map(messages)));
        }
        out.sort_by_key(|(r, _)| r.created);
        Ok(out)
    }
}
