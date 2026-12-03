use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::model::AgentId;

/// Какие лимиты/баланс умеет отдавать провайдер профиля.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitsKind {
    /// Квоту через API не отдаёт (только панель провайдера).
    Entrim,
    /// `GET /api/v1/key`: денежный лимит ключа.
    OpenRouter,
    /// `GET /user/balance`: баланс аккаунта, не квота.
    DeepSeek,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeApi {
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub catalog: Vec<String>,
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Явный адаптер для шлюзов и локального стенда: `openrouter` | `deepseek` | `entrim` | `none`.
    /// Пусто — определяется по хосту URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits_adapter: Option<String>,
}

/// Ответ `GET /api/v1/key` OpenRouter: денежный лимит ключа, не токены.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyLimit {
    pub limit: Option<f64>,
    pub remaining: Option<f64>,
    pub used: Option<f64>,
    /// `daily` | `weekly` | `monthly`; провайдер может не присылать.
    pub reset: Option<String>,
    /// Unix-время сброса, если провайдер прислал ISO-дату.
    pub resets_at: Option<i64>,
}

/// Ответ `GET /user/balance` DeepSeek: баланс аккаунта, не квота.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountBalance {
    pub available: bool,
    pub currency: String,
    pub total: f64,
    pub granted: f64,
    pub topped_up: f64,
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
        if let Some(adapter) = self.limits_adapter.as_deref().filter(|value| !value.trim().is_empty()) {
            ensure!(matches!(adapter.trim(), "openrouter" | "deepseek" | "entrim" | "none"),
                "Неизвестный адаптер лимитов: {adapter}");
        }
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

    /// Определяет адаптер лимитов: явное значение профиля важнее хоста.
    pub fn limits_kind(&self) -> LimitsKind {
        match self.limits_adapter.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
            Some("openrouter") => return LimitsKind::OpenRouter,
            Some("deepseek") => return LimitsKind::DeepSeek,
            Some("entrim") => return LimitsKind::Entrim,
            Some("none") => return LimitsKind::Other,
            _ => {}
        }
        let host = self
            .endpoint()
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();
        if host == "openrouter.ai" || host.ends_with(".openrouter.ai") {
            LimitsKind::OpenRouter
        } else if host == "deepseek.com" || host.ends_with(".deepseek.com") {
            LimitsKind::DeepSeek
        } else if host == "entrim.ai" || host.ends_with(".entrim.ai") {
            LimitsKind::Entrim
        } else {
            LimitsKind::Other
        }
    }

    fn origin(&self) -> Result<String, String> {
        let url = self.endpoint().map_err(|error| format!("{error:#}"))?;
        Ok(url.origin().ascii_serialization())
    }

    async fn get_json(&self, url: &str, key: &str) -> Result<serde_json::Value, String> {
        let client = Self::client(key).map_err(|error| format!("{error:#}"))?;
        let response = client
            .get(url)
            .bearer_auth(key)
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|error| format!("Нет связи с провайдером: {error}"))?;
        let status = response.status().as_u16();
        if !(200..=299).contains(&status) {
            return Err(match status {
                401 | 403 => "Провайдер отклонил ключ (HTTP 401/403).".to_string(),
                429 => "Провайдер ограничил частоту запросов (HTTP 429).".to_string(),
                _ => format!("Провайдер вернул HTTP {status}."),
            });
        }
        response
            .json()
            .await
            .map_err(|_| "Провайдер вернул неверный JSON.".to_string())
    }

    /// Денежный лимит ключа OpenRouter (`GET /api/v1/key`).
    pub async fn openrouter_key(&self, key: &str) -> Result<KeyLimit, String> {
        let gateway = self.gateway_base().map_err(|error| format!("{error:#}"))?;
        let body = self.get_json(&format!("{gateway}/v1/key"), key).await?;
        Self::parse_openrouter_key(&body)
    }

    pub fn parse_openrouter_key(body: &serde_json::Value) -> Result<KeyLimit, String> {
        let data = body.get("data").ok_or("В ответе нет данных ключа.")?;
        let number = |value: &serde_json::Value| {
            value
                .as_f64()
                .or_else(|| value.as_str().and_then(|text| text.parse::<f64>().ok()))
        };
        let limit = data.get("limit").and_then(number);
        let remaining = data.get("limit_remaining").and_then(number);
        let spent = data.pointer("/effective_budget/spend_usd").and_then(number);
        let used = spent.or_else(|| match (limit, remaining) {
            (Some(limit), Some(remaining)) => Some((limit - remaining).max(0.0)),
            _ => None,
        });
        let resets_at = data
            .pointer("/effective_budget/resets_at")
            .and_then(serde_json::Value::as_str)
            .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
            .map(|date| date.timestamp());
        Ok(KeyLimit {
            limit,
            remaining,
            used,
            reset: data.get("limit_reset").and_then(serde_json::Value::as_str).map(str::to_owned),
            resets_at,
        })
    }

    /// Баланс аккаунта DeepSeek (`GET /user/balance`), не токеновая квота.
    pub async fn deepseek_balance(&self, key: &str) -> Result<AccountBalance, String> {
        let origin = self.origin()?;
        let body = self.get_json(&format!("{origin}/user/balance"), key).await?;
        Self::parse_deepseek_balance(&body)
    }

    pub fn parse_deepseek_balance(body: &serde_json::Value) -> Result<AccountBalance, String> {
        let infos = body
            .get("balance_infos")
            .and_then(serde_json::Value::as_array)
            .ok_or("В ответе нет списка балансов.")?;
        let first = infos.first().ok_or("Список балансов пуст.")?;
        let money = |key: &str| {
            first
                .get(key)
                .and_then(serde_json::Value::as_str)
                .and_then(|text| text.parse::<f64>().ok())
        };
        Ok(AccountBalance {
            available: body.get("is_available").and_then(serde_json::Value::as_bool).unwrap_or(false),
            currency: first.get("currency").and_then(serde_json::Value::as_str).unwrap_or("").to_owned(),
            total: money("total_balance").ok_or("В балансе нет total_balance.")?,
            granted: money("granted_balance").unwrap_or(0.0),
            topped_up: money("topped_up_balance").unwrap_or(0.0),
        })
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

    #[test]
    fn limits_kind_follows_host_then_override() {
        let api = |url: &str| ClaudeApi { base_url: url.into(), model: "m".into(), ..Default::default() };
        assert_eq!(api("https://openrouter.ai/api").limits_kind(), LimitsKind::OpenRouter);
        assert_eq!(api("https://api.deepseek.com/anthropic").limits_kind(), LimitsKind::DeepSeek);
        assert_eq!(api("https://api.entrim.ai").limits_kind(), LimitsKind::Entrim);
        assert_eq!(api("https://gateway.test").limits_kind(), LimitsKind::Other);
        let mut local = api("http://127.0.0.1:8799");
        local.limits_adapter = Some("openrouter".into());
        assert_eq!(local.limits_kind(), LimitsKind::OpenRouter);
        local.limits_adapter = Some("none".into());
        assert_eq!(local.limits_kind(), LimitsKind::Other);
    }

    #[test]
    fn openrouter_key_reads_money_limit_and_reset() {
        let body = serde_json::json!({
            "data": {
                "label": "test-key",
                "limit": 10.0,
                "limit_remaining": 4.25,
                "limit_reset": "weekly",
                "effective_budget": { "spend_usd": 5.75, "resets_at": "2026-12-10T00:00:00Z" }
            }
        });
        let key = ClaudeApi::parse_openrouter_key(&body).unwrap();
        assert_eq!(key.limit, Some(10.0));
        assert_eq!(key.remaining, Some(4.25));
        assert_eq!(key.used, Some(5.75));
        assert_eq!(key.reset.as_deref(), Some("weekly"));
        assert_eq!(key.resets_at, Some(1796860800));
    }

    #[test]
    fn openrouter_key_supports_missing_limit() {
        let body = serde_json::json!({ "data": { "limit": null, "limit_remaining": null, "limit_reset": null } });
        let key = ClaudeApi::parse_openrouter_key(&body).unwrap();
        assert_eq!(key.limit, None);
        assert_eq!(key.remaining, None);
        assert_eq!(key.used, None);
        assert_eq!(key.reset, None);
        assert!(ClaudeApi::parse_openrouter_key(&serde_json::json!({ "error": "nope" })).is_err());
    }

    #[test]
    fn deepseek_balance_is_an_account_balance() {
        let body = serde_json::json!({
            "is_available": true,
            "balance_infos": [{ "currency": "CNY", "total_balance": "110.25", "granted_balance": "10.25", "topped_up_balance": "100.00" }]
        });
        let balance = ClaudeApi::parse_deepseek_balance(&body).unwrap();
        assert!(balance.available);
        assert_eq!(balance.currency, "CNY");
        assert_eq!(balance.total, 110.25);
        assert_eq!(balance.granted, 10.25);
        assert_eq!(balance.topped_up, 100.0);
        assert!(ClaudeApi::parse_deepseek_balance(&serde_json::json!({ "balance_infos": [] })).is_err());
    }
}
