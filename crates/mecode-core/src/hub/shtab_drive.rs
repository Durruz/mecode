use super::Hub;
use crate::{secrets, shtab_drive::{Credentials, Drive, DriveStatus, Folder, Output, Result}};
use anyhow::ensure;
use serde_json::Value;
use std::time::Duration;

const STORE: &str = "shtab-google-drive";
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Hub {
    fn drive_credentials(&self) -> Result<Credentials> {
        serde_json::from_str(&secrets::load(STORE, self.data_dir()).ok_or("auth")?).map_err(|_| "auth")
    }

    pub fn drive_status(&self) -> DriveStatus {
        let connected = self.drive_credentials().is_ok();
        let desk = self.shtab.lock().unwrap();
        let selected = desk.drive.as_ref().filter(|_| connected);
        DriveStatus {
            connected,
            folder: selected.map(|folder| folder.name.clone()),
            agents: selected.map(|folder| folder.agents.clone()).unwrap_or_default(),
        }
    }

    pub async fn drive_connect(&self, client: String, secret: String, refresh: String) -> Result<DriveStatus> {
        let _guard = LOCK.lock().await;
        self.clear_drive_folder()?;
        let cred = Credentials { client, secret, refresh };
        let encoded = serde_json::to_string(&cred).map_err(|_| "storage")?;
        secrets::save(STORE, self.data_dir(), &encoded).map_err(|_| "storage")?;
        Ok(self.drive_status())
    }

    pub async fn drive_disconnect(&self) -> Result<DriveStatus> {
        let _guard = LOCK.lock().await;
        self.clear_drive_folder()?;
        secrets::forget(STORE, self.data_dir());
        if self.drive_credentials().is_ok() { return Err("storage"); }
        Ok(self.drive_status())
    }

    fn clear_drive_folder(&self) -> Result<()> {
        self.change_desk(|desk| { desk.drive = None; Ok(()) }).map_err(|_| "storage")
    }

    pub async fn drive_select(&self, value: &str) -> Result<DriveStatus> {
        if value.len() > 2048 { return Err("folder"); }
        let _guard = LOCK.lock().await;
        let api = Drive::new()?;
        let token = api.access_token(&self.drive_credentials()?).await?;
        let mut folder = api.select(&token, value).await?;
        self.change_desk(|desk| {
            if let Some(old) = &desk.drive {
                if old.id == folder.id { folder.agents.clone_from(&old.agents); }
            }
            desk.drive = Some(folder);
            Ok(())
        }).map_err(|_| "storage")?;
        Ok(self.drive_status())
    }

    pub async fn drive_grant(&self, agent: &str, allow: bool) -> Result<DriveStatus> {
        let _guard = LOCK.lock().await;
        self.drive_credentials()?;
        if allow && self.cloud_profile(agent).is_none() && self.room(agent).is_err() { return Err("permission"); }
        self.change_desk(|desk| {
            if allow {
                ensure!(matches!(desk.shared.permissions.get(agent).map(String::as_str), Some("read" | "write")));
            }
            let folder = desk.drive.as_mut().ok_or_else(|| anyhow::anyhow!("folder"))?;
            if allow { folder.agents.insert(agent.to_owned()); }
            else { folder.agents.remove(agent); }
            Ok(())
        }).map_err(|_| "permission")?;
        Ok(self.drive_status())
    }

    pub fn hq_drive_enabled(&self, agent: &str) -> bool {
        self.shtab.lock().unwrap().drive.as_ref().is_some_and(|folder| folder.agents.contains(agent))
    }

    fn drive_access(&self, key: &str, local: bool, write: bool) -> Result<(Folder, String)> {
        let (agent, writable) = self.hq_identity(key, local).ok_or("permission")?;
        if write && !writable { return Err("permission"); }
        let desk = self.shtab.lock().unwrap();
        let folder = desk.drive.as_ref().filter(|folder| folder.agents.contains(&agent)).ok_or("permission")?;
        Ok((folder.clone(), agent))
    }

    pub async fn hq_drive_call(&self, key: &str, local: bool, tool: &str, args: &Value) -> Result<Output> {
        let write = match tool {
            "drive_list" | "drive_read" => false,
            "drive_create_document" => true,
            _ => return Err("input"),
        };
        self.drive_access(key, local, write)?;
        let _guard = LOCK.lock().await;
        let api = Drive::new()?;
        let (folder, agent) = self.drive_access(key, local, write)?;
        let token = api.access_token(&self.drive_credentials()?).await?;
        self.drive_access(key, local, write)?;
        let field = |key| args.get(key).map(|value| value.as_str().ok_or("input")).transpose();
        let required = |key| field(key)?.ok_or("input");
        let output = tokio::time::timeout(Duration::from_secs(30), async {
            match tool {
                "drive_list" => api.list(&token, &folder, field("folder_id")?, field("page")?).await,
                "drive_read" => api.read(&token, &folder, required("file_id")?).await,
                _ => api.create(&token, &folder, &agent, required("title")?, required("text")?, required("request_id")?).await,
            }
        }).await.map_err(|_| "network")??;
        self.drive_access(key, local, write)?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hq_permission_alone_never_exposes_drive_and_revocation_clears_the_grant() {
        let dir = std::env::temp_dir().join(format!("mecode-drive-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(crate::Config::default(), &dir).unwrap();
        for (id, mode) in [("dot", "read"), ("duet", "write")] {
            hub.desk_action(json!({"op":"permission","id":id,"mode":mode})).unwrap();
        }
        let dot = hub.desk_action(json!({"op":"rotate","id":"dot"})).unwrap();
        let duet = hub.desk_action(json!({"op":"rotate","id":"duet"})).unwrap();
        let dot = dot["key"].as_str().unwrap();
        let duet = duet["key"].as_str().unwrap();
        hub.change_desk(|desk| {
            desk.drive = Some(serde_json::from_value(json!({"id":"folder","name":"Work","agents":["dot"]}))?);
            Ok(())
        }).unwrap();
        assert!(hub.drive_access(dot, false, false).is_ok());
        assert!(hub.drive_access(dot, false, true).is_err());
        assert!(hub.drive_access(duet, false, false).is_err());
        hub.desk_action(json!({"op":"permission","id":"dot","mode":"off"})).unwrap();
        assert!(!hub.hq_drive_enabled("dot"));
        assert!(hub.drive_access(dot, false, false).is_err());
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
    }
}
