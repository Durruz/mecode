//! Привязанные устройства для доступа через HTTPS-прокси.
//!
//! Владелец создаёт одноразовый код привязки; устройство обменивает его на токен сессии.
//! Токен живёт в cookie браузера, на сервере хранится только SHA-256 хеш. Отзыв
//! устройства лишает его доступа, пока владелец не привяжет его заново.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

/// Одноразовый код живёт пять минут.
const CODE_TTL: Duration = Duration::from_secs(5 * 60);
/// Сколько кодов может ждать привязки одновременно.
const MAX_PENDING_CODES: usize = 8;
/// Предел записей в журнале попыток привязки.
const MAX_ATTEMPTS: usize = 50;

pub struct Devices {
    file: PathBuf,
    pub(crate) revoke_signal: tokio::sync::watch::Sender<u64>,
    state: Mutex<Store>,
}

struct Store {
    devices: BTreeMap<String, Device>,
    codes: BTreeMap<String, (u64, Access)>,
    attempts: Vec<Attempt>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub(crate) enum Access {
    #[default]
    Legacy,
    Chat,
    ChatGit,
    View,
    /// Телефон с полным окном Mecode: вход через свой слушатель, см. `phone`.
    Full,
}

#[derive(Clone, Serialize, Deserialize)]
struct Device {
    id: String,
    name: String,
    token_sha256: String,
    created_at: u64,
    last_seen_at: Option<u64>,
    revoked: bool,
    #[serde(default)]
    access: Access,
}

#[derive(Serialize)]
struct Attempt {
    at: u64,
    outcome: &'static str,
}

/// Устройство без секретов: то, что можно показать владельцу.
#[derive(Serialize, Deserialize, Clone)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub last_seen_at: Option<u64>,
    pub revoked: bool,
    pub(crate) access: Access,
}

#[derive(Deserialize)]
struct PairRequest {
    code: String,
    #[serde(default)]
    name: String,
}

#[derive(Serialize)]
pub struct Paired {
    pub(super) id: String,
    name: String,
    /// Токен сессии. Сервер хранит только его хеш, поэтому вернуть его можно один раз.
    pub(super) token: String,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn sha256_hex(value: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(value.as_bytes());
    format!("{:x}", hash.finalize())
}

/// Код привязки: читаемый без неоднозначных символов, без смысла для подбора.
fn new_code() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let bytes = uuid::Uuid::new_v4().into_bytes();
    bytes
        .iter()
        .map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char)
        .take(9)
        .collect()
}

fn new_token() -> String {
    // Два UUID подряд: 32 байта случайных данных = 64 шестнадцатеричных символа,
    // каких ждёт `authorize`.
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

impl Devices {
    pub fn open(data_dir: &Path) -> Result<Arc<Self>> {
        let file = data_dir.join("devices.json");
        let state = match fs::read(&file) {
            Ok(raw) => serde_json::from_slice::<serde_json::Value>(&raw)
                .ok()
                .and_then(|value| {
                    let devices = value
                        .get("devices")?
                        .as_array()?
                        .iter()
                        .filter_map(|device| serde_json::from_value::<Device>(device.clone()).ok())
                        .map(|device| (device.id.clone(), device))
                        .collect::<BTreeMap<_, _>>();
                    Some(Store { devices, codes: BTreeMap::new(), attempts: Vec::new() })
                })
                .unwrap_or_else(|| Store {
                    devices: BTreeMap::new(),
                    codes: BTreeMap::new(),
                    attempts: Vec::new(),
                }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Store {
                devices: BTreeMap::new(),
                codes: BTreeMap::new(),
                attempts: Vec::new(),
            },
            Err(error) => return Err(error).context("Не удалось прочитать устройства"),
        };
        Ok(Arc::new(Self { file, revoke_signal: tokio::sync::watch::channel(0).0, state: Mutex::new(state) }))
    }

    /// Выдаёт новый одноразовый код привязки. Действует пять минут и один раз.
    pub async fn create_code(self: &Arc<Self>) -> Result<String> {
        self.issue(Access::Legacy).await
    }

    pub(crate) async fn issue(&self, access: Access) -> Result<String> {
        let mut state = self.state.lock().await;
        let now = now();
        state.codes.retain(|_, (expires_at, _)| *expires_at > now);
        anyhow::ensure!(
            state.codes.len() < MAX_PENDING_CODES,
            "Слишком много активных кодов привязки: используйте уже созданный или дождитесь срока"
        );
        let code = new_code();
        state.codes.insert(code.clone(), (now + CODE_TTL.as_secs(), access));
        Ok(code)
    }

    /// Выданные коды больше не действуют: кто-то подбирает их наугад.
    pub(crate) async fn burn_codes(&self) {
        self.state.lock().await.codes.clear();
    }

    /// Хотя бы одно из этих устройств человек отвязал.
    pub(crate) async fn revoked(&self, ids: &[String]) -> bool {
        let state = self.state.lock().await;
        ids.iter().any(|id| state.devices.get(id).is_none_or(|device| device.revoked))
    }

    /// Обмен кода на токен сессии. Код одноразовый.
    pub async fn pair(self: &Arc<Self>, code: &str, name: &str) -> Result<Paired> {
        let mut state = self.state.lock().await;
        let now = now();
        let (expires_at, access) = state
            .codes
            .remove(code.trim())
            .ok_or_else(|| anyhow::anyhow!("Код привязки не найден или истёк"))?;
        if expires_at <= now {
            return Err(anyhow::anyhow!("Код привязки истёк"));
        }
        let name = name.trim().to_string();
        // Обрезка по символам: байтовый срез по многобайтовой строке паникует.
        let name = if name.is_empty() { "Устройство".to_string() } else { name.chars().take(64).collect() };
        let id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        let token = new_token();
        state.devices.insert(
            id.clone(),
            Device {
                id: id.clone(),
                name,
                token_sha256: sha256_hex(&token),
                created_at: now,
                last_seen_at: Some(now),
                revoked: false,
                access,
            },
        );
        self.journal(&mut state, now, "paired");
        self.persist(&state)?;
        Ok(Paired { id: id.clone(), name: state.devices[&id].name.clone(), token })
    }

    /// Проверяет токен сессии. Отозванное устройство доступа не получает.
    pub async fn authorize(self: &Arc<Self>, token: &str) -> bool {
        self.authorized_access(token).await.is_some()
    }
    pub(crate) async fn authorized_access(&self, token: &str) -> Option<Access> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let hash = sha256_hex(token);
        let mut state = self.state.lock().await;
        let now = now();
        if let Some(device) = state.devices.values_mut().find(|device| device.token_sha256 == hash) {
            if device.revoked {
                self.journal(&mut state, now, "revoked-token");
                let _ = self.persist(&state);
                return None;
            }
            device.last_seen_at = Some(now);
            return Some(device.access);
        }
        None
    }

    /// Список устройств для владельца.
    pub async fn list(self: &Arc<Self>) -> Vec<DeviceView> {
        let state = self.state.lock().await;
        state
            .devices
            .values()
            .map(|device| DeviceView {
                id: device.id.clone(),
                name: device.name.clone(),
                created_at: device.created_at,
                last_seen_at: device.last_seen_at,
                revoked: device.revoked,
                access: device.access,
            })
            .collect()
    }

    /// Отзыв доступа. Сессия устройства прекращает действовать немедленно.
    pub async fn revoke(self: &Arc<Self>, id: &str) -> Result<()> {
        let mut state = self.state.lock().await;
        let device = state
            .devices
            .get_mut(id)
            .ok_or_else(|| anyhow::anyhow!("Устройство не найдено"))?;
        device.revoked = true;
        self.revoke_signal.send_modify(|n| *n=n.wrapping_add(1));
        self.journal(&mut state, now(), "revoked");
        self.persist(&state)?;
        Ok(())
    }

    fn journal(&self, state: &mut Store, at: u64, outcome: &'static str) {
        state.attempts.push(Attempt { at, outcome });
        let extra = state.attempts.len().saturating_sub(MAX_ATTEMPTS);
        if extra > 0 {
            state.attempts.drain(..extra);
        }
    }

    fn persist(&self, state: &Store) -> Result<()> {
        let payload = serde_json::json!({
            "devices": state.devices.values().collect::<Vec<_>>(),
        });
        let temp = self.file.with_extension("tmp");
        fs::write(&temp, serde_json::to_vec_pretty(&payload)?)?;
        fs::rename(&temp, &self.file)?;
        Ok(())
    }
}

pub fn routes(devices: Arc<Devices>) -> Router<Arc<mecode_core::Hub>> {
    Router::new()
        .route("/api/devices", get(list_devices))
        .route("/api/devices/{id}", axum::routing::delete(revoke_device))
        .route("/api/devices/pairing-codes", axum::routing::post(create_pairing_code))
        .route("/api/devices/pair", axum::routing::post(pair_device))
        .with_state(devices)
}

async fn list_devices(State(devices): State<Arc<Devices>>) -> Json<serde_json::Value> {
    let devices = devices.list().await;
    Json(serde_json::json!({ "devices": devices }))
}

async fn revoke_device(
    State(devices): State<Arc<Devices>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, crate::ApiError> {
    devices.revoke(&id).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct PairScope { access: Option<Access> }
async fn create_pairing_code(State(devices): State<Arc<Devices>>, axum::extract::Query(scope): axum::extract::Query<PairScope>) -> Result<Json<serde_json::Value>, crate::ApiError> {
    let code = match scope.access {
        Some(access) => devices.issue(access).await?,
        None => devices.create_code().await?,
    };
    Ok(Json(serde_json::json!({ "code": code, "ttl_sec": CODE_TTL.as_secs() })))
}

async fn pair_device(
    State(devices): State<Arc<Devices>>,
    Json(body): Json<PairRequest>,
) -> Result<(axum::http::HeaderMap, Json<Paired>), crate::ApiError> {
    let paired = devices.pair(&body.code, &body.name).await?;
    // Cookie живёт год: отзыв — единственный способ прекратить сессию.
    let cookie = format!(
        "mecode_device={}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax",
        paired.token
    );
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        axum::http::header::SET_COOKIE,
        cookie.parse().expect("корректный Set-Cookie"),
    );
    Ok((headers, Json(paired)))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> Arc<Devices> {
        let dir = std::env::temp_dir().join(format!("mecode-devices-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Devices::open(&dir).unwrap()
    }

    #[tokio::test]
    async fn pairing_roundtrip_authorizes_the_device() {
        let devices = store().await;
        let code = devices.create_code().await.unwrap();
        let paired = devices.pair(&code, "Телефон").await.unwrap();
        assert_eq!(paired.name, "Телефон");
        assert!(devices.authorize(&paired.token).await);
        assert!(!devices.authorize("невозможный токен").await);
        let list = devices.list().await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Телефон");
        assert!(!list[0].revoked);
    }

    #[tokio::test]
    async fn lan_scope_cannot_be_chosen_by_the_browser() {
        let devices = store().await;
        let code = devices.issue(Access::View).await.unwrap();
        let paired = devices.pair(&code, "экран").await.unwrap();
        assert!(devices.authorized_access(&paired.token).await == Some(Access::View));
        devices.revoke(&paired.id).await.unwrap();
        assert!(devices.authorized_access(&paired.token).await.is_none());
    }

    #[tokio::test]
    async fn code_is_single_use_and_unknown_codes_fail() {
        let devices = store().await;
        let code = devices.create_code().await.unwrap();
        assert!(devices.pair(&code, "первый").await.is_ok());
        assert!(devices.pair(&code, "второй").await.is_err());
        assert!(devices.pair("несуществующий", "третий").await.is_err());
    }

    #[tokio::test]
    async fn revocation_immediately_ends_the_session() {
        let devices = store().await;
        let code = devices.create_code().await.unwrap();
        let paired = devices.pair(&code, "планшет").await.unwrap();
        devices.revoke(&paired.id).await.unwrap();
        assert!(!devices.authorize(&paired.token).await);
        let list = devices.list().await;
        assert!(list[0].revoked);
    }

    #[tokio::test]
    async fn long_multibyte_name_is_truncated_by_chars() {
        let devices = store().await;
        let code = devices.create_code().await.unwrap();
        let name = "а".repeat(100);
        let paired = devices.pair(&code, &name).await.unwrap();
        assert_eq!(paired.name.chars().count(), 64);
    }

    #[tokio::test]
    async fn token_survives_restart_but_not_in_plaintext() {
        let dir = std::env::temp_dir().join(format!("mecode-devices-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let devices = Devices::open(&dir).unwrap();
        let code = devices.create_code().await.unwrap();
        let paired = devices.pair(&code, "ноутбук").await.unwrap();
        drop(devices);
        let reopened = Devices::open(&dir).unwrap();
        assert!(reopened.authorize(&paired.token).await);
        let stored = fs::read_to_string(dir.join("devices.json")).unwrap();
        assert!(!stored.contains(&paired.token), "токен не должен лежать открытым текстом");
        assert!(stored.contains(&sha256_hex(&paired.token)));
        let _ = fs::remove_dir_all(&dir);
    }
}
