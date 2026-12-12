//! Portable transcripts only. Never accept workspace paths, running jobs or agent sessions from a snapshot.
use super::*;
use anyhow::ensure;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufWriter, Read, Write},
};
use uuid::Uuid;
const MAX: usize = 64 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
struct Transcript {
    title: String,
    messages: Vec<Message>,
    files: Vec<String>,
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn decode(bytes: &[u8]) -> anyhow::Result<Transcript> {
    ensure!(bytes.len() <= MAX, "Архив больше 64 МиБ");
    let (header, body) = bytes.split_at_checked(75).context("Неполная копия")?;
    ensure!(
        header == format!("MECODE-V1 {}\n", digest(body)).as_bytes(),
        "Неизвестный формат или нарушена контрольная сумма"
    );
    let data: Transcript = serde_json::from_slice(body)?;
    ensure!(
        data.messages.len() <= 100000 && data.title.chars().count() <= 2048,
        "Превышен лимит чата"
    );
    ensure!(
        data.messages
            .iter()
            .map(|m| m.attachments.len())
            .sum::<usize>()
            == data.files.len(),
        "Не совпадает количество вложений"
    );
    Ok(data)
}
fn attachment(encoded: &str, size: u64) -> anyhow::Result<Vec<u8>> {
    ensure!(
        (1..=25 * 1024 * 1024).contains(&size),
        "Неверный размер файла"
    );
    let content = STANDARD.decode(encoded)?;
    ensure!(content.len() as u64 == size, "Неверный размер файла");
    Ok(content)
}
impl Hub {
    /// Check the entire transcript without registering rooms or writing attachments.
    pub fn verify_transcript(bytes: &[u8]) -> anyhow::Result<()> {
        let data = decode(bytes)?;
        let entries = data.messages.iter().flat_map(|m| &m.attachments);
        for (a, encoded) in entries.zip(data.files) {
            attachment(&encoded, a.size)?;
        }
        Ok(())
    }
    pub fn transcript(&self, id: &str) -> anyhow::Result<Vec<u8>> {
        let (title, mut messages) = {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(id).context("Нет чата")?;
            let snapshot = st.messages.read();
            ensure!(
                snapshot.len() <= 100000
                    && snapshot.iter().map(|m| m.text.len()).sum::<usize>() <= MAX,
                "Слишком большая переписка"
            );
            (st.room.title.clone(), snapshot.into_owned())
        };
        let root = self.data_dir.join("rooms").canonicalize()?;
        let mut files = vec![];
        let mut total = 0;
        for a in messages.iter_mut().flat_map(|m| &mut m.attachments) {
            let path = a
                .path
                .canonicalize()
                .with_context(|| format!("Отсутствует вложение {}", a.name))?;
            ensure!(
                path.starts_with(&root)
                    && path.parent().and_then(Path::file_name) == Some("attachments".as_ref()),
                "Вложение вне папки чатов"
            );
            let mut bytes = Vec::new();
            fs::File::open(path)?
                .take(25 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            total += bytes.len();
            ensure!(
                bytes.len() <= 25 * 1024 * 1024
                    && bytes.len() as u64 == a.size
                    && total <= MAX * 3 / 4,
                "Размер вложений изменился или превышен лимит"
            );
            files.push(STANDARD.encode(bytes));
            a.path.clear();
        }
        let data = Transcript {
            title,
            messages,
            files,
        };
        let body = serde_json::to_vec(&data)?;
        ensure!(body.len() + 75 <= MAX, "Архив больше 64 МиБ");
        let mut out = format!("MECODE-V1 {}\n", digest(&body)).into_bytes();
        out.extend(body);
        decode(&out)?;
        Ok(out)
    }
    pub fn restore_transcript(&self, bytes: &[u8]) -> anyhow::Result<Room> {
        let Transcript {
            title,
            mut messages,
            files,
        } = decode(bytes)?;
        let workspace = self.data_dir.join("workspace");
        fs::create_dir_all(&workspace)?;
        let mut room = self.new_room(&format!("Копия · {title}"), workspace)?;
        room.auto_title = false;
        let dir = self.data_dir.join("rooms").join(&room.id);
        fs::create_dir(&dir)?;
        // Write room.json last: interrupted imports are invisible to Store::load_rooms.
        let write = || -> anyhow::Result<()> {
            let mut files = files.into_iter();
            let mut log = BufWriter::new(fs::File::create(dir.join("messages.jsonl"))?);
            for (i, m) in messages.iter_mut().enumerate() {
                m.seq = i as u64 + 1;
                for a in &mut m.attachments {
                    let content = attachment(&files.next().context("Нет файла")?, a.size)?;
                    *a = self.store.save_attachment(
                        &room.id,
                        &Uuid::new_v4().simple().to_string()[..12],
                        &a.name,
                        &content,
                    )?;
                }
                serde_json::to_writer(&mut log, m)?;
                writeln!(log)?;
            }
            log.flush()?;
            log.get_ref().sync_all()?;
            self.store.save_room(&room)
        };
        if let Err(e) = write() {
            let _ = fs::remove_dir_all(dir);
            return Err(e);
        }
        self.rooms.lock().unwrap().insert(
            room.id.clone(),
            RoomState {
                room: room.clone(),
                messages: messages.into(),
                running: HashMap::new(),
                hops: 0,
                uploads: HashMap::new(),
                workflow_turn: None,
                run_ids: HashMap::new(),
                retry: HashMap::new(),
            },
        );
        self.emit(Event::RoomUpdated {
            room: Box::new(room.clone()),
        });
        Ok(room)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transcript_survives_restart_and_tampering_is_rejected() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let hub = Hub::new(Config::default(), &dir)?;
        let r = hub.create_quick_room("", None)?;
        let a = hub.add_attachment(&r.id, "файл.txt", b"hello")?;
        hub.rooms
            .lock()
            .unwrap()
            .get_mut(&r.id)
            .unwrap()
            .messages
            .push(Message {
                seq: 5,
                text: "тест".into(),
                kind: MessageKind::Chat,
                author: Author::User,
                ts: Utc::now(),
                attachments: vec![a.clone()],
                plan: false,
            });
        let mut bytes = hub.transcript(&r.id)?;
        Hub::verify_transcript(&bytes)?;
        let mut bad = decode(&bytes)?;
        bad.files[0] = STANDARD.encode(b"shortened");
        let body = serde_json::to_vec(&bad)?;
        let mut corrupted = format!("MECODE-V1 {}\n", digest(&body)).into_bytes();
        corrupted.extend(body);
        assert!(Hub::verify_transcript(&corrupted).is_err());
        assert_eq!(hub.list_rooms().len(), 1);
        let copy = hub.restore_transcript(&bytes)?;
        assert_ne!(copy.id, r.id);
        assert!(copy.sessions.is_empty());
        bytes[78] ^= 1;
        assert!(hub.restore_transcript(&bytes).is_err());
        assert!(hub.restore_transcript(&bytes[..54]).is_err());
        assert_eq!(hub.list_rooms().len(), 2);
        drop(hub);
        let hub = Hub::new(Config::default(), &dir)?;
        let m = hub.messages(&copy.id)?;
        assert_eq!(m[0].seq, 1);
        assert_ne!(m[0].attachments[0].path, a.path);
        assert_eq!(fs::read(&m[0].attachments[0].path)?, b"hello");
        drop(hub);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
