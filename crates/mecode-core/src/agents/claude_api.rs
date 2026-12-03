use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::model::AgentId;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeApi {
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub catalog: Vec<String>,
    #[serde(default)]
    pub hidden: Vec<String>,
}

impl ClaudeApi {
    pub fn provider_name(&self) -> String {
        let domain = self.endpoint().ok().and_then(|url| url.host_str().map(str::to_owned));
        let Some(domain) = domain else { return "API".into() };
        let name = domain.split('.').find(|label| !matches!(*label, "api" | "www") && !label.is_empty());
        match name {
            Some(name) if name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) => {
                let mut letters = name.chars();
                letters.next().unwrap().to_uppercase().chain(letters).collect()
            }
            _ => domain,
        }
    }

    pub fn display_name(&self, saved: &str) -> String {
        let legacy_default: String = self.model.chars().take(25).collect();
        if saved == legacy_default { self.provider_name() } else { saved.to_owned() }
    }

    pub fn endpoint(&self) -> anyhow::Result<Url> {
        let url = Url::parse(&self.base_url).context("Укажите полный URL провайдера")?;
        let loopback = match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain(host)) => host == "localhost",
            None => false,
        };
        ensure!(url.scheme() == "https" || url.scheme() == "http" && loopback,
            "Используйте HTTPS или локальный HTTP");
        ensure!(url.host().is_some() && url.username().is_empty() && url.password().is_none()
            && url.query().is_none() && url.fragment().is_none(), "Укажите базовый URL без параметров и учётных данных");
        Ok(url)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        self.endpoint()?;
        ensure!(Self::valid_model(&self.model), "Укажите ID модели");
        ensure!(self.catalog.len() <= 5000 && self.catalog.iter().all(|model| Self::valid_model(model)),
            "Каталог содержит недопустимые ID моделей");
        ensure!(self.hidden.len() <= 5000 && self.hidden.iter().all(|model| self.catalog.contains(model) || model == &self.model),
            "Скрытые модели должны быть в каталоге");
        ensure!(!self.visible_models().is_empty(), "Оставьте хотя бы одну видимую модель");
        Ok(())
    }

    fn valid_model(model: &str) -> bool {
        !model.is_empty() && model.len() <= 200 && !model.chars().any(|c| c.is_control() || c.is_whitespace())
    }

    pub fn visible_models(&self) -> Vec<String> {
        let hidden: std::collections::HashSet<_> = self.hidden.iter().map(String::as_str).collect();
        let mut seen = std::collections::HashSet::new();
        std::iter::once(&self.model).chain(&self.catalog)
            .filter(|model| !hidden.contains(model.as_str()) && seen.insert(model.as_str()))
            .cloned().collect()
    }

    pub fn selected_model(&self, requested: &str) -> String {
        let models = self.visible_models();
        if models.iter().any(|model| model == requested) {
            requested.to_owned()
        } else {
            models.into_iter().next().unwrap_or_else(|| self.model.clone())
        }
    }

    fn client(key: &str) -> anyhow::Result<reqwest::Client> {
        ensure!((4..=2048).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic()), "Введите корректный API-ключ");
        Ok(reqwest::Client::builder().redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(20)).build()?)
    }

    fn route(&self, route: &str) -> anyhow::Result<String> {
        Ok(format!("{}/v1/{route}", self.gateway_base()?))
    }

    pub(crate) fn gateway_base(&self) -> anyhow::Result<String> {
        let endpoint = self.endpoint()?;
        let base = endpoint.as_str().trim_end_matches('/');
        let versioned = endpoint.path().trim_end_matches('/').ends_with("/v1");
        Ok(if versioned { &base[..base.len() - "/v1".len()] } else { base }.to_owned())
    }

    pub async fn models(&self, key: &str) -> anyhow::Result<Vec<String>> {
        let client = Self::client(key)?;
        let url = self.route("models")?;
        let mut models = std::collections::BTreeSet::new();
        let mut cursors = std::collections::HashSet::new();
        let mut after = None;
        loop {
            let mut request = client.get(&url).bearer_auth(key).header("anthropic-version", "2023-06-01");
            if let Some(cursor) = after.as_deref() {
                request = request.query(&[("after_id", cursor)]);
            }
            let response = request.send().await.context("Не удалось связаться с API")?;
            ensure!(response.status().is_success(), "Каталог моделей вернул HTTP {}. Можно ввести ID модели вручную.", response.status().as_u16());
            let payload: serde_json::Value = response.json().await.context("API вернул неверный каталог моделей")?;
            let data = payload["data"].as_array().context("В ответе API отсутствует каталог моделей")?;
            models.extend(data.iter().filter_map(|entry| entry["id"].as_str()).filter(|id| Self::valid_model(id)).map(str::to_owned));
            ensure!(models.len() <= 5000, "Каталог превышает 5000 моделей");
            if payload["has_more"] != true {
                return Ok(models.into_iter().collect());
            }
            let cursor = payload["last_id"].as_str().filter(|id| !id.is_empty()).context("В каталоге отсутствует ID следующей страницы")?;
            ensure!(cursors.len() < 100 && cursors.insert(cursor.to_owned()), "API не завершил загрузку каталога");
            after = Some(cursor.to_owned());
        }
    }

    pub async fn check(&self, key: &str) -> anyhow::Result<()> {
        self.validate()?;
        let response = Self::client(key)?.post(self.route("messages")?)
            .bearer_auth(key).header("anthropic-version", "2023-06-01")
            .json(&serde_json::json!({
                "model": self.selected_model(""), "max_tokens": 16,
                "messages": [{"role": "user", "content": "Reply OK."}]
            }))
            .send().await.context("Не удалось связаться с API")?;
        ensure!(response.status().is_success(), "API модели вернул HTTP {}. Проверьте URL, ключ и ID модели.", response.status().as_u16());
        let payload: serde_json::Value = response.json().await.context("API вернул неверный ответ")?;
        ensure!(payload["type"] == "message" && payload["content"].is_array(),
            "API должен поддерживать Anthropic Messages");
        Ok(())
    }

    /// Проверяет ключ и связь по документированному `GET /v1/models`.
    /// Квоту и баланс провайдер через API не отдаёт — это проверка доступа.
    /// Сообщения об ошибке не содержат ключ и тело ответа.
    pub async fn probe(&self, key: &str) -> Result<(), String> {
        let client = Self::client(key).map_err(|error| format!("{error:#}"))?;
        let url = self.route("models").map_err(|error| format!("{error:#}"))?;
        let response = client
            .get(&url)
            .bearer_auth(key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
            .map_err(|error| format!("Нет связи с провайдером: {error}"))?;
        match response.status().as_u16() {
            200..=299 => Ok(()),
            401 | 403 => Err("Провайдер отклонил ключ (HTTP 401/403).".into()),
            429 => Err("Провайдер ограничил частоту запросов (HTTP 429); квоту он не сообщает.".into()),
            status => Err(format!("Проверка провайдера вернула HTTP {status}.")),
        }
    }

    #[cfg(windows)]
    fn credential_target(&self, id: AgentId) -> anyhow::Result<Vec<u16>> {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(self.endpoint()?.as_str().as_bytes());
        Ok(format!("Mecode/ClaudeApi/{}/{hash:x}", id.name()).encode_utf16().chain([0]).collect())
    }

    #[cfg(windows)]
    pub fn store_key(&self, id: AgentId, key: &str) -> anyhow::Result<()> {
        use windows_sys::Win32::Security::Credentials::*;
        let mut target = self.credential_target(id)?;
        let mut blob = key.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        ensure!(unsafe { CredWriteW(&credential, 0) } != 0, "Windows не сохранила API-ключ");
        Ok(())
    }

    #[cfg(windows)]
    pub fn load_key(&self, id: AgentId) -> anyhow::Result<String> {
        use windows_sys::Win32::Security::Credentials::*;
        let target = self.credential_target(id)?;
        let mut credential = std::ptr::null_mut();
        ensure!(unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } != 0,
            "API-ключ не найден. Добавьте его в настройках агентов.");
        let bytes = unsafe {
            let entry = &*credential;
            let bytes = if entry.CredentialBlobSize == 0 || entry.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(entry.CredentialBlob, entry.CredentialBlobSize as usize).to_vec()
            };
            CredFree(credential.cast());
            bytes
        };
        let key = String::from_utf8(bytes).context("Не удалось прочитать API-ключ")?;
        ensure!(!key.is_empty(), "Сохранённый API-ключ пуст");
        Ok(key)
    }

    pub fn discard_new_key(&self, _id: AgentId) {
        #[cfg(windows)]
        if let Ok(target) = self.credential_target(_id) {
            use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};
            unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        }
    }

    #[cfg(not(windows))]
    pub fn store_key(&self, _id: AgentId, _key: &str) -> anyhow::Result<()> {
        anyhow::bail!("Хранилище ключей доступно в Windows")
    }

    #[cfg(not(windows))]
    pub fn load_key(&self, _id: AgentId) -> anyhow::Result<String> {
        anyhow::bail!("Хранилище ключей доступно в Windows")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gateway_routes_keep_the_provider_prefix() -> anyhow::Result<()> {
        let mut api = ClaudeApi { base_url: "https://example.test/anthropic/".into(), model: "test-model".into(), ..Default::default() };
        assert_eq!(api.route("messages")?, "https://example.test/anthropic/v1/messages");
        api.base_url = "http://example.test".into();
        assert!(api.validate().is_err());
        api.base_url = "http://127.0.0.1:8080".into();
        api.validate()?;
        api.base_url = "https://example.test/?credential=bad".into();
        assert!(api.validate().is_err());
        Ok(())
    }

    #[test]
    fn versioned_base_works_for_catalog_and_claude_code() -> anyhow::Result<()> {
        for prefix in ["", "/anthropic"] {
            let base = format!("https://example.test{prefix}");
            for suffix in ["", "/", "/v1", "/v1/"] {
                let api = ClaudeApi { base_url: format!("{base}{suffix}"), model: "test-model".into(), ..Default::default() };
                assert_eq!(api.gateway_base()?, base);
                assert_eq!(api.route("models")?, format!("{base}/v1/models"));
                assert_eq!(api.route("messages")?, format!("{base}/v1/messages"));
            }
        }
        Ok(())
    }

    #[test]
    fn hidden_models_fall_back_without_changing_other_selections() -> anyhow::Result<()> {
        let mut api: ClaudeApi = serde_json::from_value(serde_json::json!({
            "base_url": "https://example.test/v1", "model": "legacy"
        }))?;
        assert_eq!(api.visible_models(), ["legacy"]);
        api.catalog = vec!["legacy".into(), "first".into(), "second".into()];
        api.hidden = vec!["legacy".into()];
        api.validate()?;
        assert_eq!(api.visible_models(), ["first", "second"]);
        assert_eq!(api.selected_model("legacy"), "first");
        assert_eq!(api.selected_model("second"), "second");
        api.hidden.extend(["first".into(), "second".into()]);
        assert!(api.validate().is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_key_is_bound_to_profile_and_endpoint() -> anyhow::Result<()> {
        let api = ClaudeApi { base_url: "https://example.test".into(), model: "test-model".into(), ..Default::default() };
        let other_api = ClaudeApi { base_url: "https://other.example.test".into(), ..api.clone() };
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let key = "test-credential";
        api.store_key(id, key)?;
        let stored = api.load_key(id);
        let wrong_endpoint = other_api.load_key(id);
        api.discard_new_key(id);
        assert!(stored? == key);
        assert!(wrong_endpoint.is_err());
        assert!(api.load_key(id).is_err());
        Ok(())
    }
}
