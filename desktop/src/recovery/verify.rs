//! Read-only verification of managed snapshots. Never use a path supplied by the UI.
use super::*;
use mecode_core::portable::{Bundle, MAX_BYTES};
use std::io;

fn verify_file(path: &Path, settings: bool) -> Result<(), String> {
    let limit = if settings { MAX_BYTES as u64 } else { MAX };
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("Превышен размер копии".into());
    }
    let stem = path
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or_default();
    if !stem.ends_with(&format!("-{}", digest(&bytes))) {
        return Err("Не совпадает SHA-256".into());
    }
    if settings {
        Bundle::parse(&bytes).map(|_| ()).map_err(|e| e.to_string())
    } else {
        Hub::verify_transcript(&bytes).map_err(|e| e.to_string())
    }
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
pub(super) fn scan(root: &Path) -> io::Result<Value> {
    let mut checked = 0;
    let mut failed = 0;
    let mut issues = vec![];
    if root.try_exists()? {
        if linked(&fs::symlink_metadata(root)?) {
            return Err(io::Error::other("Папка копий является ссылкой"));
        }
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if !meta.is_dir() || linked(&meta) {
                continue;
            }
            let key = entry.file_name();
            let settings = key == "_settings";
            if !settings
                && !key
                    .to_string_lossy()
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric())
            {
                continue;
            }
            let ext = if settings { "json" } else { "mchat" };
            for file in fs::read_dir(entry.path())? {
                let path = file?.path();
                if path.extension().is_none_or(|x| x != ext) || !managed(&path) {
                    continue;
                }
                checked += 1;
                let result = match fs::symlink_metadata(&path) {
                    Ok(m) if m.is_file() && !linked(&m) => verify_file(&path, settings),
                    Ok(_) => Err("Не обычный файл".into()),
                    Err(e) => Err(e.to_string()),
                };
                if let Err(error) = result {
                    failed += 1;
                    if issues.len() < 50 {
                        issues.push(json!({"file":path.strip_prefix(root).unwrap(),"error":error}))
                    }
                }
            }
        }
    }
    Ok(json!({"checked":checked,"failed":failed,"issues":issues}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_both_types_without_modifying_profile() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let hub = Hub::new(mecode_core::Config::default(), &dir).unwrap();
        let room = hub.create_quick_room("", None).unwrap();
        let check = || perform(&hub, "verify", "", "").unwrap();
        assert_eq!(check()["checked"], 0);
        assert!(!root(&hub).exists());
        perform(&hub, "backup", "", "").unwrap();
        assert_eq!(check(), json!({"checked":2,"failed":0,"issues":[]}));
        let path = versions(&root(&hub).join(room.id), "mchat").remove(0);
        fs::write(&path, b"broken").unwrap();
        save(&root(&hub).join("_settings"), "json", b"{}").unwrap();
        let v = check();
        assert_eq!(v["checked"], 3);
        assert_eq!(v["failed"], 2);
        assert_eq!(fs::read(path).unwrap(), b"broken");
        assert_eq!(hub.list_rooms().len(), 1);
        drop(hub);
        fs::remove_dir_all(dir).unwrap();
    }
}
