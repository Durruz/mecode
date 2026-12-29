mod transfer;
mod verify;
use crate::{configs, ui_config::UiConfigStore};
use mecode_core::{portable::digest, Hub};
use serde_json::{json, Value};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::State;
pub(crate) static LOCK: Mutex<()> = Mutex::new(());
const MAX: u64 = mecode_core::model::MAX_TRANSCRIPT_BYTES as u64;
fn root(hub: &Hub) -> PathBuf {
    hub.data_dir().join("recovery-v1")
}
fn versions(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == ext))
        .collect();
    entries.sort_unstable_by(|a, b| b.cmp(a));
    entries
}
fn save(dir: &Path, ext: &str, data: &[u8]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let hash = digest(data);
    let old = versions(dir, ext);
    if old.first().is_some_and(|p| {
        p.to_string_lossy().ends_with(&format!("-{hash}.{ext}"))
            && fs::read(p).is_ok_and(|b| b == data)
    }) {
        return Ok(());
    }
    let path = dir.join(format!(
        "{}-{hash}.{ext}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S-%f")
    ));
    configs::write_atomic(&path, data)?;
    for f in old.iter().skip(2) {
        if managed(f) {
            fs::remove_file(f).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
fn managed(p: &Path) -> bool {
    p.file_stem().and_then(|v| v.to_str()).is_some_and(|v| {
        v.len() == 90
            && v.as_bytes()[25] == b'-'
            && v.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
    })
}
fn snapshot(hub: &Hub) -> Result<Value, String> {
    let dir = root(hub);
    let mut count = 0;
    let mut problems = Vec::new();
    for view in hub.list_rooms() {
        let r = view.room;
        if r.workflow || r.id.is_empty() || !r.id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            continue;
        }
        match hub
            .transcript(&r.id)
            .map_err(|e| e.to_string())
            .and_then(|b| save(&dir.join(&r.id), "mchat", &b))
        {
            Ok(()) => count += 1,
            Err(e) => problems.push(format!("{}: {e}", r.id)),
        }
    }
    let store = UiConfigStore::new(hub.data_dir().join("ui-config.json"));
    let settings = configs::build_export(hub, &store, None, true, false, store.path().exists())
        .and_then(|b| {
            if !b.scan().is_clean() {
                return Err(
                    "Настройки пропущены: проверьте предупреждения в ручном экспорте".into(),
                );
            }
            // Preserve the actual timestamp, but ignore it for deduplication.
            if let Some(mut previous) = versions(&dir.join("_settings"), "json")
                .first()
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| {
                    serde_json::from_slice::<mecode_core::portable::Bundle>(&bytes).ok()
                })
            {
                previous.created_at = b.created_at;
                if serde_json::to_value(previous).ok() == serde_json::to_value(&b).ok() {
                    return Ok(());
                }
            }
            let bytes = serde_json::to_vec_pretty(&b).map_err(|e| e.to_string())?;
            if bytes.len() > 4 * 1024 * 1024 {
                return Err("Конфиг превышает лимит импорта 4 МиБ".into());
            }
            save(&dir.join("_settings"), "json", &bytes)
        });
    if let Err(e) = settings {
        problems.push(e)
    }
    let result = json!({"time":chrono::Utc::now(),"count":count,"problems":problems});
    configs::write_atomic(&dir.join("result.json"), result.to_string().as_bytes())?;
    Ok(result)
}
pub fn schedule(hub: &Arc<Hub>) {
    let weak = Arc::downgrade(hub);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            let Some(hub) = weak.upgrade() else { break };
            let _ = tauri::async_runtime::spawn_blocking(move || {
                if let Ok(_lock) = LOCK.lock() {
                    let dir = root(&hub);
                    if dir.join("enabled").is_file() {
                        if let Err(e) = snapshot(&hub) {
                            eprintln!("Резервная копия: {e}")
                        }
                    }
                }
            })
            .await;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}
fn checked(path: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    if !p.is_absolute() || p.extension().is_none_or(|x| x != "mchat") {
        return Err("Укажите файл .mchat".into());
    }
    Ok(p)
}
fn perform(hub: &Arc<Hub>, action: &str, arg: &str, id: &str) -> Result<Value, String> {
    let _lock = LOCK.lock().map_err(|_| "Сервис копирования недоступен")?;
    let dir = root(hub);
    if action == "verify" {
        return verify::scan(&dir).map_err(|e| e.to_string());
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let flag = dir.join("enabled");
    match action {
        "pack" | "unpack" => return transfer::run(hub, arg, id, action == "pack"),
        "enable" => configs::write_atomic(&flag, b"1")?,
        "disable" => {
            if flag.exists() {
                fs::remove_file(&flag).map_err(|e| e.to_string())?
            }
        }
        "backup" => {
            snapshot(hub)?;
        }
        "export" => {
            let path = checked(arg)?;
            let data = hub.transcript(id).map_err(|e| e.to_string())?;
            configs::write_atomic(&path, &data)?;
            return Ok(json!({"bytes":data.len()}));
        }
        "restore" => {
            let path = checked(arg)?;
            let mut data = Vec::new();
            fs::File::open(path)
                .map_err(|e| e.to_string())?
                .take(MAX + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            let r = hub.restore_transcript(&data).map_err(|e| e.to_string())?;
            return Ok(json!({"id":r.id}));
        }
        "status" => {}
        _ => return Err("Неизвестная операция".into()),
    }
    let result = fs::read(dir.join("result.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let mut copies = vec![];
    let mut size = 0;
    let rooms = hub.list_rooms();
    for e in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let key = e.file_name().to_string_lossy().into_owned();
        let title = rooms
            .iter()
            .find(|r| r.room.id == key)
            .map(|r| r.room.title.as_str())
            .unwrap_or(&key);
        for path in versions(&e.path(), "mchat") {
            if managed(&path) {
                size += fs::metadata(&path).map_or(0, |m| m.len());
                copies.push(json!({"path":path,"title":title,"stamp":path.file_name().unwrap().to_string_lossy()}));
            }
        }
    }
    copies.sort_by(|a, b| b["stamp"].as_str().cmp(&a["stamp"].as_str()));
    Ok(
        json!({"history":hub.history_stats(),"unavailable":rooms.iter().filter(|r|!r.room.workspace.is_dir()).count(),"auto":flag.is_file(),"directory":dir,"last":result,"copies":copies,"bytes":size,"rooms":rooms.len(),"version":env!("CARGO_PKG_VERSION"),"settings":versions(&dir.join("_settings"),"json")}),
    )
}
#[tauri::command]
pub async fn recovery(
    hub: State<'_, Arc<Hub>>,
    action: String,
    arg: String,
    id: String,
) -> Result<Value, String> {
    let hub = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || perform(&hub, &action, &arg, &id))
        .await
        .map_err(|e| e.to_string())?
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fresh_profile_backup_and_restore() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let hub = Hub::new(mecode_core::Config::default(), &dir).unwrap();
        let room = hub.create_quick_room("", None).unwrap();
        assert_eq!(perform(&hub, "status", "", "").unwrap()["auto"], false);
        assert_eq!(perform(&hub, "enable", "", "").unwrap()["auto"], true);
        for _ in 0..2 {
            let state = perform(&hub, "backup", "", "").unwrap();
            assert_eq!(state["last"]["problems"], json!([]));
            assert_eq!(state["settings"].as_array().unwrap().len(), 1);
            assert_eq!(state["copies"].as_array().unwrap().len(), 1);
        }
        let data = perform(&hub, "disable", "", "").unwrap();
        assert_eq!(data["auto"], false);
        let restored = perform(
            &hub,
            "restore",
            data["copies"][0]["path"].as_str().unwrap(),
            "",
        )
        .unwrap();
        assert_ne!(restored["id"], room.id);
        drop(hub);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn rotation_and_no_duplicates() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        for i in [1, 2, 3, 4, 4] {
            save(&dir, "mchat", &[i]).unwrap();
            std::thread::sleep(Duration::from_millis(3));
        }
        let v = versions(&dir, "mchat");
        assert_eq!(v.len(), 3);
        assert_eq!(fs::read(&v[0]).unwrap(), [4]);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn no_relative_paths() {
        assert!(checked("../chat.mchat").is_err());
        assert!(checked("file.txt").is_err())
    }
}
