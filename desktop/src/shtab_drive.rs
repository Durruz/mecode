use std::{sync::Arc, time::Duration};

use mecode_core::{Hub, shtab_drive::{DriveStatus, SCOPES}};

static AUTHORIZATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Аргументы передаются как поля вызова Tauri.
pub async fn shtab_drive(
    window: tauri::WebviewWindow,
    hub: tauri::State<'_, Arc<Hub>>,
    op: String,
    client: Option<String>,
    secret: Option<String>,
    folder: Option<String>,
    agent: Option<String>,
    allow: Option<bool>,
) -> Result<DriveStatus, String> {
    if !matches!(window.label(), "main" | "shtab") { return Err("permission".into()); }
    match op.as_str() {
        "status" => Ok(hub.drive_status()),
        "connect" => {
            let _guard = AUTHORIZATION.try_lock().map_err(|_| "busy")?;
            let client = client.filter(|value| !value.is_empty() && value.len() <= 512).ok_or("auth")?;
            let secret = secret.filter(|value| !value.is_empty() && value.len() <= 512).ok_or("auth")?;
            let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(30)).build().map_err(|_| "network")?;
            let auth = super::shtab_calendar::authorize_scoped(&http, "https://oauth2.googleapis.com/token", &client, &secret, SCOPES).await?;
            let refresh = auth["refresh"].as_str().ok_or("auth")?.to_owned();
            hub.drive_connect(client, secret, refresh).await.map_err(str::to_owned)
        }
        "select" => hub.drive_select(folder.as_deref().ok_or("folder")?).await.map_err(str::to_owned),
        "grant" => hub.drive_grant(agent.as_deref().ok_or("permission")?, allow.ok_or("permission")?).await.map_err(str::to_owned),
        "disconnect" => {
            let _guard = AUTHORIZATION.try_lock().map_err(|_| "busy")?;
            hub.drive_disconnect().await.map_err(str::to_owned)
        }
        _ => Err("input".into()),
    }
}
