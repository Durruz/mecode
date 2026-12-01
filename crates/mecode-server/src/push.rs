use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::State,
    http::{StatusCode, header},
    routing::{get, put},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mecode_core::{Event, Hub, MessageKind, model::Author};
use p256::{
    SecretKey,
    ecdsa::{Signature, SigningKey, signature::Signer},
    pkcs8::DecodePrivateKey,
};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify, broadcast};

const MAX_SUBSCRIPTIONS: usize = 32;

pub struct WebPush {
    client: Client,
    key: SigningKey,
    public_key: String,
    origin: String,
    file: PathBuf,
    endpoints: Mutex<BTreeSet<String>>,
}

#[derive(Deserialize)]
struct Subscription {
    endpoint: String,
}

#[derive(Serialize)]
struct PublicKey {
    public_key: String,
}

impl WebPush {
    pub fn open(origin: &str, data_dir: &Path, key_file: &Path) -> Result<Self> {
        let secret = SecretKey::from_pkcs8_pem(
            &fs::read_to_string(key_file).context("Не удалось прочитать файл ключа Web Push")?,
        )
        .map_err(|_| {
            anyhow::anyhow!("Для Web Push нужен закрытый ключ P-256 в формате PKCS#8 PEM")
        })?;
        let key = SigningKey::from(secret);
        let public_key =
            URL_SAFE_NO_PAD.encode(key.verifying_key().to_encoded_point(false).as_bytes());
        let file = data_dir.join("web-push.json");
        let endpoints = match fs::read(&file) {
            Ok(raw) => serde_json::from_slice::<BTreeSet<String>>(&raw)
                .context("Не удалось прочитать подписки Web Push")?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(error) => return Err(error).context("Не удалось прочитать подписки Web Push"),
        };
        let endpoints = endpoints
            .into_iter()
            .filter(|endpoint| push_endpoint(endpoint).is_ok())
            .take(MAX_SUBSCRIPTIONS)
            .collect();
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()?,
            key,
            public_key,
            origin: origin.to_owned(),
            file,
            endpoints: Mutex::new(endpoints),
        })
    }

    pub fn routes(self: Arc<Self>) -> Router<Arc<Hub>> {
        Router::new()
            .route("/api/push/key", get(public_key))
            .route(
                "/api/push/subscriptions",
                put(subscribe).delete(unsubscribe),
            )
            .with_state(self)
    }

    async fn update(&self, subscription: Subscription, enabled: bool) -> Result<()> {
        let endpoint = push_endpoint(&subscription.endpoint)?.to_string();
        let mut endpoints = self.endpoints.lock().await;
        let mut updated = endpoints.clone();
        if enabled {
            updated.insert(endpoint);
            ensure!(
                updated.len() <= MAX_SUBSCRIPTIONS,
                "Достигнут предел подписок Web Push"
            );
        } else {
            updated.remove(&endpoint);
        }
        if *endpoints != updated {
            let temp = self.file.with_extension("tmp");
            fs::write(&temp, serde_json::to_vec(&updated)?)?;
            fs::rename(&temp, &self.file)?;
            *endpoints = updated;
        }
        Ok(())
    }

    pub async fn deliver_replies(self: Arc<Self>, mut events: broadcast::Receiver<Event>) {
        let pending = Notify::new();
        let watch = async {
            loop {
                match events.recv().await {
                    Ok(Event::Message { message, .. })
                        if message.kind == MessageKind::Chat
                            && matches!(
                                message.author,
                                Author::Claude | Author::Codex | Author::Acp | Author::AcpProfile(_)
                            ) =>
                    {
                        pending.notify_one();
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                    _ => {}
                }
            }
        };
        let send = async {
            loop {
                pending.notified().await;
                self.send_to_subscribers().await;
            }
        };
        tokio::select! {
            _ = watch => {}
            _ = send => {}
        }
    }

    async fn send_to_subscribers(&self) {
        let endpoints = self.endpoints.lock().await.clone();
        // Use small concurrent groups so an unavailable endpoint cannot delay all others.
        for chunk in endpoints.into_iter().collect::<Vec<_>>().chunks(8) {
            let mut sends = tokio::task::JoinSet::new();
            for endpoint in chunk {
                let Ok(url) = push_endpoint(endpoint) else {
                    continue;
                };
                let authorization = vapid_header(&self.key, &self.public_key, &self.origin, &url);
                let request = self
                    .client
                    .post(url)
                    .header(header::AUTHORIZATION, authorization)
                    .header("TTL", "300")
                    .header("Topic", "mecode-reply")
                    .header(header::CONTENT_LENGTH, "0");
                let endpoint = endpoint.clone();
                sends.spawn(async move { (endpoint, request.send().await) });
            }
            while let Some(result) = sends.join_next().await {
                let Ok((endpoint, response)) = result else {
                    continue;
                };
                match response.map(|response| response.status()) {
                    Ok(StatusCode::NOT_FOUND | StatusCode::GONE) => {
                        if self.update(Subscription { endpoint }, false).await.is_err() {
                            tracing::warn!("Не удалось сохранить подписки Web Push");
                        }
                    }
                    Ok(status) if status.is_success() => {}
                    Ok(status) => tracing::warn!(%status, "Служба Web Push отклонила уведомление"),
                    Err(_) => tracing::warn!("Служба Web Push недоступна"),
                }
            }
        }
    }
}

fn push_endpoint(text: &str) -> Result<Url> {
    ensure!(text.len() <= 4096, "Некорректный адрес подписки Web Push");
    let url =
        Url::parse(text).map_err(|_| anyhow::anyhow!("Некорректный адрес подписки Web Push"))?;
    let host = url.host_str().unwrap_or_default();
    let supported = matches!(
        host,
        "fcm.googleapis.com" | "updates.push.services.mozilla.com" | "web.push.apple.com"
    ) || host.ends_with(".push.apple.com")
        || host.ends_with(".notify.windows.com");
    ensure!(
        supported
            && url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.path() != "/",
        "Некорректный адрес подписки Web Push"
    );
    Ok(url)
}

fn vapid_header(key: &SigningKey, public_key: &str, origin: &str, endpoint: &Url) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let claims = serde_json::json!({
        "aud": endpoint.origin().ascii_serialization(),
        "exp": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() + 3600,
        "sub": origin,
    });
    let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
    let jwt = format!("{header}.{claims}");
    let signature: Signature = key.sign(jwt.as_bytes());
    let signature = URL_SAFE_NO_PAD.encode(signature.to_bytes());
    format!("vapid t={jwt}.{signature}, k={public_key}")
}

async fn public_key(State(push): State<Arc<WebPush>>) -> Json<PublicKey> {
    Json(PublicKey {
        public_key: push.public_key.clone(),
    })
}

async fn subscribe(
    State(push): State<Arc<WebPush>>,
    Json(subscription): Json<Subscription>,
) -> Result<StatusCode, crate::ApiError> {
    push.update(subscription, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unsubscribe(
    State(push): State<Arc<WebPush>>,
    Json(subscription): Json<Subscription>,
) -> Result<StatusCode, crate::ApiError> {
    push.update(subscription, false).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;

    #[test]
    fn accepts_only_https_endpoints_at_supported_push_providers() {
        assert!(push_endpoint("https://fcm.googleapis.com/fcm/send/test").is_ok());
        assert!(push_endpoint("https://updates.push.services.mozilla.com/wpush/test").is_ok());
        assert!(push_endpoint("https://example.notify.windows.com/w/test").is_ok());
        for invalid in [
            "http://fcm.googleapis.com/fcm/send/test",
            "https://fcm.googleapis.com.example.test/test",
            "https://fcm.googleapis.com@127.0.0.1/test",
            "https://fcm.googleapis.com:8443/test",
            "https://127.0.0.1/test",
        ] {
            assert!(push_endpoint(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn signs_vapid_jwt_for_the_push_service_origin() {
        let key = SigningKey::from_slice(&[1; 32]).unwrap();
        let public = URL_SAFE_NO_PAD.encode(key.verifying_key().to_encoded_point(false).as_bytes());
        let endpoint = push_endpoint("https://fcm.googleapis.com/fcm/send/test").unwrap();
        let authorization = vapid_header(&key, &public, "https://mecode.example.test", &endpoint);
        let (signed, key_parameter) = authorization
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(key_parameter, public);
        let (jwt, signature) = signed.rsplit_once('.').unwrap();
        let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
        key.verifying_key()
            .verify(jwt.as_bytes(), &signature)
            .unwrap();
        let (_, encoded) = jwt.split_once('.').unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["sub"], "https://mecode.example.test");
    }
}
