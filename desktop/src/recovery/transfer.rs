//! A local project snapshot. Never use an imported absolute path or overwrite a file.
use std::sync::Arc;
use super::*;
use crate::workspace::{is_sensitive_path, looks_sensitive};
use std::io::Write;
use uuid::Uuid;
const LIMIT: usize = 128 * 1024 * 1024;
const COUNT: usize = 20000;
const MAGIC: &[u8] = b"MECODE-PROJECT-1\n";
type Result<T> = std::result::Result<T, String>;
fn err(e: std::io::Error) -> String {
    e.to_string()
}
fn allowed(name: &str) -> bool {
    let path = Path::new(name);
    !is_sensitive_path(path)
        && name.len() < 1024
        && name.split('/').count() <= 40
        && name.split('/').all(|part| {
            let lower = part.to_ascii_lowercase();
            let stem = lower.split('.').next().unwrap().trim_end();
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !part.chars().any(char::is_control)
                && !matches!(stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
                && !(stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")))
                && !matches!(
                    lower.as_str(),
                    "node_modules"
                        | "target"
                        | ".venv"
                        | ".mecode"
                        | ".claude"
                        | ".codex"
                        | ".cache"
                        | ".github"
                        | ".vscode"
                        | ".idea"
                )
                && ![
                    ".pem",
                    ".pfx",
                    ".key",
                    ".p12",
                    ".mworkspace",
                    ".mchat",
                    ".lnk",
                    ".url",
                ]
                .iter()
                .any(|ext| lower.ends_with(ext))
        })
}
fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}
#[derive(Default)]
struct Pack {
    body: Vec<u8>,
    files: usize,
    skip: usize,
    omissions: Vec<(String, &'static str)>,
    chats: usize,
}
impl Pack {
    // Only the local UI sees these relative paths. Never put them into the archive.
    fn omit(&mut self, name: String, reason: &'static str) {
        self.skip += 1;
        if self.omissions.len() < 100 {
            self.omissions.push((name, reason));
        }
    }
    fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        if self.files + self.chats >= COUNT || self.body.len() + data.len() + name.len() + 8 > LIMIT
        {
            return Err("Предел проекта: 128 МиБ и 20 000 записей".into());
        }
        for field in [name.as_bytes(), data] {
            self.body.extend((field.len() as u32).to_le_bytes());
            self.body.extend(field)
        }
        if name.is_empty() {
            self.chats += 1
        } else {
            self.files += 1
        }
        Ok(())
    }
    fn scan(&mut self, root: &Path, dir: &Path) -> Result<()> {
        for entry in fs::read_dir(dir).map_err(err)? {
            let path = entry.map_err(err)?.path();
            let meta = fs::symlink_metadata(&path).map_err(err)?;
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .ok_or("Имя файла не в UTF-8")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if linked(&meta) || (!meta.is_dir() && !meta.is_file()) {
                self.omit(name, "Ссылка или специальный файл");
                continue;
            }
            if !allowed(&name) {
                self.omit(name, "Исключено по имени или пути");
                continue;
            }
            if !path.canonicalize().map_err(err)?.starts_with(root) {
                return Err("Файл вне проекта".into());
            }
            if meta.is_dir() {
                self.scan(root, &path)?;
                continue;
            }
            let mut data = vec![];
            fs::File::open(path)
                .map_err(err)?
                .take((LIMIT - self.body.len() + 1) as u64)
                .read_to_end(&mut data)
                .map_err(err)?;
            if std::str::from_utf8(&data).is_ok_and(looks_sensitive) {
                self.omit(name, "Возможные секреты в тексте");
                continue;
            }
            self.add(&name, &data)?;
        }
        Ok(())
    }
}
fn field<'a>(input: &mut &'a [u8]) -> Result<&'a [u8]> {
    let (len, rest) = input.split_at_checked(4).ok_or("Повреждён заголовок")?;
    let (data, tail) = rest
        .split_at_checked(u32::from_le_bytes(len.try_into().unwrap()) as usize)
        .ok_or("Повреждены данные")?;
    *input = tail;
    Ok(data)
}
fn restore(hub: &Arc<Hub>, mut data: &[u8]) -> Result<Value> {
    let mut files = vec![];
    let mut chats = vec![];
    while !data.is_empty() {
        if files.len() + chats.len() >= COUNT {
            return Err("Слишком много записей".into());
        }
        let name = std::str::from_utf8(field(&mut data)?).map_err(|_| "Некорректное имя")?;
        let content = field(&mut data)?;
        if name.is_empty() {
            chats.push(content)
        } else if allowed(name) {
            files.push((name, content))
        } else {
            return Err("Недопустимый путь в архиве".into());
        }
    }
    if chats.is_empty() {
        return Err("Нет чатов проекта".into());
    }
    let dir = hub.data_dir().join(format!(
        "Project-{}",
        &Uuid::new_v4().simple().to_string()[..12]
    ));
    fs::create_dir(&dir).map_err(err)?;
    let mut ids = vec![];
    let result = (|| -> Result<Value> {
        for (name, bytes) in &files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
            fs::File::create_new(path)
                .and_then(|mut f| f.write_all(bytes))
                .map_err(err)?;
        }
        for chat in chats {
            let room = hub.restore_transcript(chat).map_err(|e| e.to_string())?;
            ids.push(room.id.clone());
            hub.set_room_workspace(&room.id, dir.clone())
                .map_err(|e| e.to_string())?;
        }
        Ok(json!({"workspace":dir,"files":files.len(),"chats":ids.len()}))
    })();
    if result.is_err() {
        for id in ids {
            let _ = hub.delete(&id);
        }
        let _ = fs::remove_dir_all(&dir);
    }
    result
}
pub(super) fn run(hub: &Arc<Hub>, arg: &str, id: &str, export: bool) -> Result<Value> {
    let path = Path::new(arg);
    if !path.is_absolute() || path.extension().is_none_or(|e| e != "mworkspace") {
        return Err("Выберите файл .mworkspace".into());
    }
    if export {
        let root = hub
            .room(id)
            .map_err(|e| e.to_string())?
            .room
            .workspace
            .canonicalize()
            .map_err(err)?;
        let profile = hub.data_dir().canonicalize().map_err(err)?;
        if profile.starts_with(&root) || root.parent().is_none() {
            return Err("Нельзя копировать весь диск или профиль Mecode".into());
        }
        let mut pack = Pack::default();
        pack.scan(&root, &root)?;
        for r in hub.list_rooms() {
            if r.room.workspace.canonicalize().ok().as_ref() == Some(&root) {
                pack.add("", &hub.transcript(&r.room.id).map_err(|e| e.to_string())?)?
            }
        }
        let mut out = MAGIC.to_vec();
        out.extend(digest(&pack.body).as_bytes());
        out.append(&mut pack.body);
        configs::write_atomic(path, &out)?;
        Ok(
            json!({"files":pack.files,"skipped":pack.skip,"omissions":pack.omissions,"chats":pack.chats,"bytes":out.len()}),
        )
    } else {
        let mut buf = vec![];
        fs::File::open(path)
            .map_err(err)?
            .take((LIMIT + MAGIC.len() + 65) as u64)
            .read_to_end(&mut buf)
            .map_err(err)?;
        let (hash, body) = buf
            .strip_prefix(MAGIC)
            .and_then(|b| b.split_at_checked(64))
            .ok_or("Неизвестный формат")?;
        if body.len() > LIMIT || hash != digest(body).as_bytes() {
            return Err("Размер или контрольная сумма не совпадают".into());
        }
        restore(hub, body)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_paths() {
        for p in [
            "../escape",
            "/absolute",
            "D:/test",
            "src/.. /oops",
            "nul.txt",
            "test:stream",
            ".git/config",
            "keys/.env.local",
            "x\\a",
            "a//b",
        ] {
            assert!(!allowed(p), "{p}")
        }
    }
    #[test]
    fn omissions_are_bounded_and_not_archived() {
        let mut pack = Pack::default();
        for i in 0..110 {
            pack.omit(format!("dir{i}/.env"), "skip");
        }
        assert_eq!(pack.skip, 110);
        assert_eq!(pack.omissions.len(), 100);
        assert!(pack.body.is_empty());
    }
    #[test]
    fn project_roundtrip() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let hub = Hub::new(mecode_core::Config::default(), &dir).unwrap();
        let room = hub.create_quick_room("", None).unwrap();
        fs::write(room.workspace.join("app.rs"), "hello").unwrap();
        fs::write(room.workspace.join(".env"), "private").unwrap();
        let file = dir.join("a.mworkspace");
        let arg = file.to_str().unwrap();
        let s = run(&hub, arg, &room.id, true).unwrap();
        assert_eq!(s["skipped"], 1);
        assert_eq!(s["omissions"][0][0], ".env");
        assert_eq!(s["bytes"], fs::metadata(&file).unwrap().len());
        assert!(!fs::read(&file).unwrap().windows(4).any(|w| w == b".env"));
        let r = run(&hub, arg, "", false).unwrap();
        let root = Path::new(r["workspace"].as_str().unwrap());
        assert_eq!(fs::read(root.join("app.rs")).unwrap(), b"hello");
        assert!(!root.join(".env").exists());
        assert_eq!(hub.list_rooms().len(), 2);
        let mut b = fs::read(&file).unwrap();
        b.pop();
        fs::write(&file, b).unwrap();
        assert!(run(&hub, arg, "", false).is_err());
        assert_eq!(hub.list_rooms().len(), 2);
        drop(hub);
        fs::remove_dir_all(dir).unwrap();
    }
}
