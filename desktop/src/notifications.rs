pub fn activation_room(identifier: &str, url: &str) -> Option<String> {
    let url = tauri::Url::parse(url).ok()?;
    if url.scheme() != identifier
        || url.host_str() != Some("chat")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let id = url.path().strip_prefix('/')?;
    valid_room_id(id).then(|| id.to_owned())
}

fn valid_room_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(windows)]
pub fn set_app_user_model_id(identifier: &str) {
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows_core::{HSTRING, PCWSTR};

    let identifier = HSTRING::from(identifier);
    // The application ID is set before creating the first window.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(identifier.as_ptr())) };
}

// Reuse the desktop IPC name. Linux notifications do not launch a Windows protocol handler.
#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn show_windows_notification(title: String, body: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || linux_notify(&title, &body))
        .await.map_err(|e| e.to_string())?
}

#[cfg(target_os = "linux")]
fn linux_notify(title: &str, body: &str) -> Result<bool, String> {
    use gio::glib::{markup_escape_text, variant::ToVariant, Variant};
    use std::collections::HashMap;
    const FAILED: &str = "Служба уведомлений Linux недоступна.";
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).map_err(|_| FAILED)?;
    let clean = |value: &str, max| value.chars().filter(|ch| !ch.is_control()).take(max).collect::<String>();
    let args = (
        "Mecode", 0u32, "mecode", clean(title, 120), markup_escape_text(&clean(body, 240)).as_str(),
        Vec::<String>::new(), HashMap::<String, Variant>::new(), -1i32,
    ).to_variant();
    bus.call_sync(
        Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications", "Notify", Some(&args), None,
        gio::DBusCallFlags::NONE, 3000, gio::Cancellable::NONE,
    ).map_err(|_| FAILED)?;
    Ok(true)
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn show_windows_notification(
    app: tauri::AppHandle,
    default_profile: tauri::State<'_, DefaultProfile>,
    title: &str,
    body: &str,
    room_id: Option<&str>,
) -> Result<bool, String> {
    #[cfg(not(windows))]
    {
        let _ = (app, default_profile, title, body, room_id);
        Ok(false)
    }
    #[cfg(windows)]
    {
        use windows::{
            Data::Xml::Dom::XmlDocument,
            UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
        };
        use windows_core::HSTRING;
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};

        if !default_profile.0 {
            return Ok(false);
        }
        let identifier = &app.config().identifier;
        let installation = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(format!(r"Software\Classes\{identifier}"))
            .and_then(|key| key.get_value::<String, _>("InstallPath"))
            .ok()
            .and_then(|path| std::fs::canonicalize(path).ok());
        let exe = std::env::current_exe().and_then(std::fs::canonicalize).ok();
        match (&installation, &exe) {
            (Some(installed), Some(exe))
                if installed
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&exe.to_string_lossy()) => {}
            _ => return Ok(false),
        }

        let (attributes, actions) = match room_id {
            Some(id) if valid_room_id(id) => {
                let url = format!("{identifier}://chat/{id}");
                (
                    format!(r#" activationType="protocol" launch="{url}""#),
                    format!(
                        r#"<actions><action content="{}" activationType="protocol" arguments="{url}"/></actions>"#,
                        mecode_core::words::say("Открыть чат", "Open chat")
                    ),
                )
            }
            Some(_) => return Err("Некорректный ID чата".into()),
            None => (String::new(), String::new()),
        };
        let escape = |value: &str, max| {
            value
                .chars()
                .filter(|ch| !ch.is_control())
                .take(max)
                .collect::<String>()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let title = escape(title, 120);
        let body = escape(body, 240);
        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(identifier))
                .map_err(|error| format!("Windows не создала канал Mecode ({error})"))?;
        match notifier.Setting() {
            Ok(NotificationSetting::Enabled) => {}
            Ok(_) => return Err("Windows отключила уведомления Mecode".into()),
            // Windows may have no preference record before the app sends its first toast.
            Err(error) if error.code().0 as u32 == 0x80070490 => {}
            Err(error) => {
                return Err(format!(
                    "Не удалось прочитать состояние уведомлений Windows ({error})"
                ))
            }
        }
        let xml = XmlDocument::new().map_err(|error| error.to_string())?;
        xml.LoadXml(&HSTRING::from(format!(
            r#"<toast{attributes}><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual>{actions}</toast>"#
        ))).map_err(|error| error.to_string())?;
        let toast =
            ToastNotification::CreateToastNotification(&xml).map_err(|error| error.to_string())?;
        notifier
            .Show(&toast)
            .map_err(|error| format!("Windows отклонила уведомление ({error})"))?;
        Ok(true)
    }
}

pub struct DefaultProfile(pub bool);

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_app_chat_protocol_can_activate_a_room() {
        let identifier = "dev.mecode.desktop";
        assert_eq!(
            super::activation_room(identifier, "dev.mecode.desktop://chat/0123456789ab").as_deref(),
            Some("0123456789ab")
        );
        for url in [
            "https://chat/0123456789ab",
            "dev.mecode.desktop://other/0123456789ab",
            "dev.mecode.desktop://chat/0123456789ab/next",
            "dev.mecode.desktop://chat/0123456789ab?other=1",
            "dev.mecode.desktop://user@chat/0123456789ab",
        ] {
            assert!(super::activation_room(identifier, url).is_none(), "{url}");
        }
    }
}
