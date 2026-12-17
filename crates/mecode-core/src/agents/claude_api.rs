use anyhow::{Context, bail, ensure};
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

/// Модель из каталога провайдера. `chat` = её можно вызвать через Anthropic Messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogModel {
    pub id: String,
    pub chat: bool,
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

/// Identify Mecode on CCode hosts.
pub(crate) fn ccode_client_header(host: &str) -> Option<(&'static str, &'static str)> {
    (host == "ccode.si" || host.ends_with(".ccode.si")).then_some(("x-ccode-client", "mecode"))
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

    pub(crate) fn loopback(url: &Url) -> bool {
        match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain(host)) => host == "localhost",
            None => false,
        }
    }

    pub fn endpoint(&self) -> anyhow::Result<Url> {
        let url = Url::parse(&self.base_url).context("Укажите полный URL провайдера")?;
        let loopback = Self::loopback(&url);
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
        ensure!(Self::valid_model(&self.model), "Укажите ID модели или загрузите каталог");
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
            .filter(|model| Self::valid_model(model) && !hidden.contains(model.as_str()) && seen.insert(model.as_str()))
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

    /// Адрес шлюза без завершающего `/v1`: по нему сравниваются профили
    /// и привязывается ключ. `https://api.ccode.si` и `.../v1` — один адрес.
    pub fn normalized_base(&self) -> anyhow::Result<String> {
        self.gateway_base()
    }

    /// Identify Mecode on CCode hosts.
    pub fn ccode_client_header(&self) -> Option<(&'static str, &'static str)> {
        let host = self.endpoint().ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase));
        ccode_client_header(host.as_deref().unwrap_or_default())
    }

    /// ID моделей в порядке каталога. Сначала идут модели, совместимые с чатом,
    /// поэтому первая видимая модель — безопасный выбор по умолчанию.
    pub async fn models(&self, key: &str) -> anyhow::Result<Vec<String>> {
        Ok(self.catalog(key).await?.into_iter().map(|model| model.id).collect())
    }

    /// Каталог `GET /v1/models`. Поддерживает формы Anthropic/OpenAI (`data`),
    /// `models`, плоский массив и строки вместо объектов: провайдеры расходятся
    /// в форме, а не в адресе. Ошибки HTTP объясняются отдельно от ошибок чата.
    pub async fn catalog(&self, key: &str) -> anyhow::Result<Vec<CatalogModel>> {
        let client = Self::client(key)?;
        let url = self.route("models")?;
        let mut entries: Vec<CatalogModel> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut cursors = std::collections::HashSet::new();
        let mut after = None;
        loop {
            let mut request = client.get(&url).bearer_auth(key).header("anthropic-version", "2023-06-01");
            if let Some((name, value)) = self.ccode_client_header() {
                request = request.header(name, value);
            }
            if let Some(cursor) = after.as_deref() {
                request = request.query(&[("after_id", cursor)]);
            }
            let response = request.send().await.context("Не удалось связаться с API")?;
            let status = response.status().as_u16();
            let body = response.text().await.context("API вернул неверный каталог моделей")?;
            let payload: serde_json::Value = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
            if !(200..=299).contains(&status) {
                bail!("{}", catalog_error(status, &payload, &url));
            }
            if payload.is_null() {
                bail!("API вернул неверный каталог моделей: ожидался JSON");
            }
            for model in parse_catalog(&payload)
                .context("API вернул ответ без каталога моделей: ожидается data, models или массив")?
            {
                if seen.insert(model.id.clone()) {
                    entries.push(model);
                }
            }
            ensure!(entries.len() <= 5000, "Каталог превышает 5000 моделей");
            if payload["has_more"] != true {
                break;
            }
            let cursor = payload["last_id"].as_str().filter(|id| !id.is_empty())
                .context("В каталоге отсутствует ID следующей страницы")?;
            ensure!(cursors.len() < 100 && cursors.insert(cursor.to_owned()), "API не завершил загрузку каталога");
            after = Some(cursor.to_owned());
        }
        // Совместимые с чатом модели — первыми, порядок провайдера внутри групп сохраняется.
        let (mut chat, other): (Vec<_>, Vec<_>) = entries.into_iter().partition(|model| model.chat);
        chat.extend(other);
        Ok(chat)
    }

    pub async fn check(&self, key: &str) -> anyhow::Result<()> {
        self.validate()?;
        let model = self.selected_model("");
        let url = self.route("messages")?;
        let mut request = Self::client(key)?.post(&url)
            .bearer_auth(key).header("anthropic-version", "2023-06-01");
        if let Some((name, value)) = self.ccode_client_header() {
            request = request.header(name, value);
        }
        let response = request
            .json(&serde_json::json!({
                "model": model, "max_tokens": 16,
                "messages": [{"role": "user", "content": "Reply OK."}]
            }))
            .send().await.context("Не удалось связаться с API")?;
        let status = response.status().as_u16();
        let body = response.text().await.context("API вернул неверный ответ")?;
        if !(200..=299).contains(&status) {
            let payload: serde_json::Value = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
            bail!("{}", chat_error(status, &payload, &model, &url));
        }
        let payload: serde_json::Value = serde_json::from_str(&body).context("API вернул неверный ответ")?;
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
        let mut request = client
            .get(url)
            .bearer_auth(key)
            .header("accept", "application/json");
        if let Some((name, value)) = self.ccode_client_header() {
            request = request.header(name, value);
        }
        let response = request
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
        let mut request = client
            .get(&url)
            .bearer_auth(key)
            .header("anthropic-version", "2023-06-01");
        if let Some((name, value)) = self.ccode_client_header() {
            request = request.header(name, value);
        }
        let response = request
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
    fn credential_target_for(endpoint: &str, id: AgentId) -> Vec<u16> {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(endpoint.as_bytes());
        format!("Mecode/ClaudeApi/{}/{hash:x}", id.name()).encode_utf16().chain([0]).collect()
    }

    /// Ключ привязан к адресу шлюза, а не к форме записи `/v1`:
    /// `https://api.ccode.si` и `https://api.ccode.si/v1` — один и тот же провайдер.
    #[cfg(windows)]
    fn credential_target(&self, id: AgentId) -> anyhow::Result<Vec<u16>> {
        Ok(Self::credential_target_for(&self.gateway_base()?, id))
    }

    /// Ключ старых версий хранился под точной строкой URL (с `/v1`).
    #[cfg(windows)]
    fn legacy_credential_target(&self, id: AgentId) -> anyhow::Result<Option<Vec<u16>>> {
        let exact = self.endpoint()?.as_str().to_owned();
        let gateway = self.gateway_base()?;
        Ok((exact != gateway).then(|| Self::credential_target_for(&exact, id)))
    }

    #[cfg(windows)]
    pub fn store_key(&self, id: AgentId, key: &str) -> anyhow::Result<()> {
        Self::write_key(self.credential_target(id)?, key)
    }

    #[cfg(windows)]
    pub(super) fn write_key(mut target: Vec<u16>, key: &str) -> anyhow::Result<()> {
        use windows_sys::Win32::Security::Credentials::*;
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
    pub(super) fn read_key(target: &[u16]) -> anyhow::Result<String> {
        use windows_sys::Win32::Security::Credentials::*;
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

    #[cfg(windows)]
    pub fn load_key(&self, id: AgentId) -> anyhow::Result<String> {
        let target = self.credential_target(id)?;
        match Self::read_key(&target) {
            Ok(key) => Ok(key),
            Err(error) => match self.legacy_credential_target(id)? {
                Some(legacy) => Self::read_key(&legacy).map_err(|_| error),
                None => Err(error),
            },
        }
    }

    pub fn discard_new_key(&self, _id: AgentId) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};
            if let Ok(target) = self.credential_target(_id) {
                unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
            }
            if let Ok(Some(target)) = self.legacy_credential_target(_id) {
                unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
            }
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

    fn parse_catalog(payload: &serde_json::Value) -> Option<Vec<CatalogModel>> {
        let items = payload.as_array()
            .or_else(|| payload["data"].as_array())
            .or_else(|| payload["models"].as_array())
            .or_else(|| payload["result"].as_array())?;
        Some(items.iter().filter_map(parse_model).collect())
    }

    fn parse_model(item: &serde_json::Value) -> Option<CatalogModel> {
        let id = item.as_str().map(str::to_owned).or_else(|| {
            ["id", "name", "model"].iter().find_map(|key| item[*key].as_str()).map(str::to_owned)
        })?;
        if !ClaudeApi::valid_model(&id) {
            return None;
        }
        let mut kind = ["type", "object", "kind", "category"].iter()
            .filter_map(|key| item[*key].as_str())
            .collect::<Vec<_>>()
            .join(" ");
        kind.push(' ');
        kind.push_str(&item["modalities"].to_string());
        let embedding_only = item["capabilities"]["embeddings"].as_bool() == Some(true)
            && item["capabilities"]["chat"].as_bool() != Some(true);
        Some(CatalogModel { chat: !embedding_only && !looks_non_chat(&id, &kind), id })
    }

    /// Модели, которые заведомо не отвечают в формате Anthropic Messages.
    /// Проверяем только явные признаки, чтобы не спрятать обычную модель.
    fn looks_non_chat(id: &str, kind: &str) -> bool {
        let text = format!("{id} {kind}").to_ascii_lowercase();
        [
            "embedding", "embed-", "-embed", "ocr", "rerank", "moderation",
            "whisper", "text-to-speech", "speech-to-text",
        ]
        .iter()
        .any(|marker| text.contains(marker))
    }

    fn error_code(payload: &serde_json::Value) -> &str {
        payload["error"]["code"].as_str().or_else(|| payload["error"]["type"].as_str()).unwrap_or("")
    }

    fn status_suffix(payload: &serde_json::Value) -> String {
        let code = error_code(payload);
        if code.is_empty() { String::new() } else { format!(", {code}") }
    }

    /// Ошибка каталога: отдельно от ошибки чата, без ключа и тела ответа.
    fn catalog_error(status: u16, payload: &serde_json::Value, url: &str) -> String {
        let mut message = match status {
            401 | 403 => format!(
                "Каталог моделей: провайдер отклонил ключ или тариф (HTTP {status}{}).",
                status_suffix(payload)
            ),
            404 => format!(
                "Каталог моделей не найден: GET {url} вернул HTTP 404. Проверьте базовый URL и путь /v1/models."
            ),
            429 => "Каталог моделей: провайдер ограничил частоту запросов (HTTP 429). Повторите позже.".to_owned(),
            _ => format!("Каталог моделей вернул HTTP {status}{}.", status_suffix(payload)),
        };
        if url.contains("ccode.si") {
            message.push_str(
                " CCode: для формата Anthropic базовый URL — https://api.ccode.si, каталог — https://api.ccode.si/v1/models; \
                 для внешнего API нужен платный тариф."
            );
        } else {
            message.push_str(" Можно ввести ID модели вручную.");
        }
        message
    }

    /// Ошибка тестового запроса чата: 404 здесь чаще всего `model_not_found`,
    /// а не неверный путь, поэтому объясняем это отдельно от ошибки каталога.
    fn chat_error(status: u16, payload: &serde_json::Value, model: &str, url: &str) -> String {
        let code = error_code(payload);
        match (status, code) {
            (404, "model_not_found") => format!(
                "Модель «{model}» не найдена у провайдера (HTTP 404, model_not_found). \
                 Выберите ID из каталога GET /models или проверьте, что модель доступна на вашем тарифе."
            ),
            (403, "plan_required") => String::from(
                "Провайдер отклонил Free-ключ для внешнего инструмента (HTTP 403, plan_required). \
                 Для внешнего API нужен платный тариф."
            ),
            (403, "model_not_allowed") => format!(
                "Модель «{model}» недоступна на вашем тарифе (HTTP 403, model_not_allowed). Выберите другую модель из каталога."
            ),
            (401 | 403, _) => format!(
                "Провайдер отклонил ключ или запретил запрос (HTTP {status}{}). Проверьте ключ, тариф и доступ к модели.",
                status_suffix(payload)
            ),
            (404, _) => format!(
                "Провайдер ответил HTTP 404 на POST {url} для модели «{model}». Обычно это model_not_found: \
                 выберите ID из каталога GET /models. Если и каталог отвечает 404, проверьте базовый URL — \
                 для CCode (Anthropic) это https://api.ccode.si."
            ),
            _ => format!("API модели вернул HTTP {status}{}. Проверьте URL, ключ и ID модели.", status_suffix(payload)),
        }
    }

    /// Подсказка для @упоминания: имя (с транслитерацией) или домен, без конфликтов
    /// с занятыми и служебными псевдонимами.
    pub fn suggest_alias(name: &str, base_url: &str, taken: &[&str]) -> String {
        let from_name = alias_base(name);
        let base = if from_name.is_empty() { domain_alias(base_url) } else { from_name };
        let reserved = |alias: &str| matches!(alias, "claude" | "codex" | "acp" | "all" | "both" | "user" | "system");
        let free = |alias: &str| !reserved(alias) && !taken.contains(&alias);
        if free(&base) {
            return base;
        }
        for number in 2..=9 {
            let candidate = format!("{}_{number}", &base[..base.len().min(28)]);
            if free(&candidate) {
                return candidate;
            }
        }
        let suffix = &uuid::Uuid::new_v4().simple().to_string()[..4];
        format!("{}_{suffix}", &base[..base.len().min(26)])
    }

    fn alias_base(name: &str) -> String {
        let mut alias = String::new();
        for c in name.to_lowercase().chars() {
            let mapped = if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c.to_string()
            } else if let Some(text) = translit(c) {
                text.to_owned()
            } else if c.is_whitespace() || matches!(c, '-' | '_' | '.' | '/' | '\\') {
                "_".to_owned()
            } else {
                String::new()
            };
            alias.push_str(&mapped);
        }
        let alias = alias.trim_matches('_');
        let start = alias.find(|c: char| c.is_ascii_lowercase()).unwrap_or(alias.len());
        alias[start..].chars().take(28).collect::<String>().trim_end_matches('_').to_owned()
    }

    fn domain_alias(base_url: &str) -> String {
        let Ok(url) = Url::parse(base_url) else { return "agent".into() };
        let Some(host) = url.host_str() else { return "agent".into() };
        let label = host.split('.').find(|label| !matches!(*label, "api" | "www") && !label.is_empty()).unwrap_or("agent");
        let label = alias_base(label);
        if label.is_empty() { "agent".into() } else { label }
    }

    fn translit(c: char) -> Option<&'static str> {
        Some(match c {
            'а' => "a", 'б' => "b", 'в' => "v", 'г' => "g", 'д' => "d", 'е' => "e", 'ё' => "e",
            'ж' => "zh", 'з' => "z", 'и' => "i", 'й' => "i", 'к' => "k", 'л' => "l", 'м' => "m",
            'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r", 'с' => "s", 'т' => "t", 'у' => "u",
            'ф' => "f", 'х' => "h", 'ц' => "ts", 'ч' => "ch", 'ш' => "sh", 'щ' => "sch",
            'ъ' | 'ь' => "", 'ы' => "y", 'э' => "e", 'ю' => "yu", 'я' => "ya",
            _ => return None,
        })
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

    #[cfg(windows)]
    #[test]
    fn changing_the_endpoint_never_returns_the_old_key() -> anyhow::Result<()> {
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let old = ClaudeApi { base_url: "https://old.example.test".into(), model: "test-model".into(), ..Default::default() };
        let new = ClaudeApi { base_url: "https://new.example.test".into(), model: "test-model".into(), ..Default::default() };
        old.store_key(id, "old-credential")?;
        new.store_key(id, "new-credential")?;
        // Ключи привязаны к адресу: новый адрес получает только новый ключ,
        // а старый до явной миграции продолжает работать на прежнем.
        assert_eq!(new.load_key(id)?, "new-credential");
        assert_eq!(old.load_key(id)?, "old-credential");
        old.discard_new_key(id);
        assert_eq!(new.load_key(id)?, "new-credential");
        assert!(old.load_key(id).is_err());
        new.discard_new_key(id);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn plain_and_versioned_base_urls_share_one_credential() -> anyhow::Result<()> {
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        let plain = ClaudeApi { base_url: "https://creds.example.test".into(), model: "m".into(), ..Default::default() };
        let versioned = ClaudeApi { base_url: "https://creds.example.test/v1".into(), model: "m".into(), ..Default::default() };
        plain.store_key(id, "shared-credential")?;
        assert_eq!(versioned.load_key(id)?, "shared-credential");
        versioned.discard_new_key(id);
        assert!(plain.load_key(id).is_err());
        Ok(())
    }

    #[test]
    fn alias_is_suggested_from_name_or_domain_and_avoids_conflicts() {
        assert_eq!(suggest_alias("CCode", "https://api.ccode.si", &[]), "ccode");
        assert_eq!(suggest_alias("CCode", "https://api.ccode.si", &["ccode"]), "ccode_2");
        assert_eq!(suggest_alias("Claude", "https://api.ccode.si", &[]), "claude_2");
        assert_eq!(suggest_alias("Мой шлюз", "https://api.example.com", &[]), "moi_shlyuz");
        assert_eq!(suggest_alias("123", "https://api.ccode.si", &[]), "ccode");
        assert_eq!(suggest_alias("", "https://api.example.com", &[]), "example");
    }

    struct MockServer {
        base: String,
        requests: tokio::task::JoinHandle<Vec<String>>,
    }

    /// Мини-сервер на TcpListener: отвечает по очереди и запоминает сырые запросы,
    /// чтобы проверять точный путь, заголовки и ID модели в теле.
    async fn mock_server(responses: Vec<(u16, &'static str)>) -> MockServer {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = tokio::spawn(async move {
            let mut requests = Vec::new();
            for (status, body) in responses {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let mut data = Vec::new();
                let mut chunk = [0u8; 8192];
                loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&chunk[..n]);
                    let Some(head) = data.windows(4).position(|window| window == b"\r\n\r\n") else { continue };
                    let headers = String::from_utf8_lossy(&data[..head]).to_ascii_lowercase();
                    let length = headers.lines()
                        .find_map(|line| line.trim().strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if data.len() >= head + 4 + length {
                        break;
                    }
                    if headers.starts_with("get ") {
                        break;
                    }
                }
                requests.push(String::from_utf8_lossy(&data).into_owned());
                let reason = match status {
                    200 => "OK", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", _ => "Error",
                };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.flush().await;
            }
            requests
        });
        MockServer { base: format!("http://127.0.0.1:{port}"), requests }
    }

    #[tokio::test]
    async fn catalog_accepts_documented_shapes_and_puts_chat_models_first() {
        let server = mock_server(vec![(
            200,
            r#"{"data":[{"id":"text-embedding-3","type":"embedding"},{"id":"chat-a","type":"model"},{"id":"chat-b","object":"model"}]}"#,
        )])
        .await;
        let api = ClaudeApi { base_url: server.base.clone(), ..Default::default() };
        let catalog = api.catalog("test-key").await.unwrap();
        let requests = server.requests.await.unwrap();
        assert!(requests[0].starts_with("GET /v1/models "), "{}", requests[0]);
        assert_eq!(
            catalog.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
            ["chat-a", "chat-b", "text-embedding-3"]
        );
        assert_eq!(catalog.iter().map(|model| model.chat).collect::<Vec<_>>(), [true, true, false]);
    }

    #[tokio::test]
    async fn catalog_accepts_a_plain_array_and_a_models_key() {
        let server = mock_server(vec![
            (200, r#"[{"name":"one"},{"name":"two"}]"#),
            (200, r#"{"models":["three",{"id":"four"}]}"#),
        ])
        .await;
        let api = ClaudeApi { base_url: server.base.clone(), ..Default::default() };
        assert_eq!(api.catalog("test-key").await.unwrap().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        assert_eq!(api.catalog("test-key").await.unwrap().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["three", "four"]);
        server.requests.await.unwrap();
    }

    #[tokio::test]
    async fn empty_catalog_is_an_empty_list_not_a_parse_error() {
        let server = mock_server(vec![(200, r#"{"data":[]}"#)]).await;
        let api = ClaudeApi { base_url: server.base.clone(), ..Default::default() };
        assert!(api.catalog("test-key").await.unwrap().is_empty());
        server.requests.await.unwrap();
    }

    #[tokio::test]
    async fn catalog_without_a_models_collection_is_reported_as_unsupported() {
        let server = mock_server(vec![(200, r#"{"ok":true}"#)]).await;
        let api = ClaudeApi { base_url: server.base.clone(), ..Default::default() };
        let error = api.catalog("test-key").await.unwrap_err().to_string();
        assert!(error.contains("без каталога моделей"), "{error}");
        server.requests.await.unwrap();
    }

    #[tokio::test]
    async fn catalog_http_errors_are_distinct_and_never_echo_the_key() {
        let server = mock_server(vec![
            (404, r#"{"error":{"code":"not_found"}}"#),
            (401, r#"{"error":{"type":"invalid_api_key"}}"#),
        ])
        .await;
        let api = ClaudeApi { base_url: server.base.clone(), ..Default::default() };
        let missing = api.catalog("secret-key-value").await.unwrap_err().to_string();
        let denied = api.catalog("secret-key-value").await.unwrap_err().to_string();
        assert!(missing.contains("404") && missing.contains("/v1/models"), "{missing}");
        assert!(denied.contains("401") && denied.contains("invalid_api_key"), "{denied}");
        assert!(!missing.contains("secret-key-value") && !denied.contains("secret-key-value"));
        server.requests.await.unwrap();
    }

    #[test]
    fn ccode_catalog_error_names_the_documented_base_url_and_plan() {
        let message = catalog_error(404, &serde_json::json!({}), "https://api.ccode.si/v1/models");
        assert!(message.contains("https://api.ccode.si"), "{message}");
        assert!(message.contains("Starter") && message.contains("Pro"), "{message}");
    }

    #[test]
    fn ccode_client_header_is_added_only_for_ccode_hosts() {
        let api = |url: &str| ClaudeApi { base_url: url.into(), model: "m".into(), ..Default::default() };
        let header = Some(("x-ccode-client", "mecode"));
        assert_eq!(api("https://api.ccode.si").ccode_client_header(), header);
        assert_eq!(api("https://api.ccode.si/v1").ccode_client_header(), header);
        assert_eq!(api("https://ccode.si").ccode_client_header(), header);
        assert_eq!(api("https://API.CCODE.si").ccode_client_header(), header);
        assert_eq!(api("https://sub.ccode.si").ccode_client_header(), header);
        assert_eq!(api("https://api.example.com").ccode_client_header(), None);
        assert_eq!(api("https://notccode.si").ccode_client_header(), None);
        assert_eq!(api("https://ccode.si.example.com").ccode_client_header(), None);
    }

    #[tokio::test]
    async fn check_sends_the_selected_default_model_and_explains_404() {
        let server = mock_server(vec![
            (200, r#"{"type":"message","content":[]}"#),
            (200, r#"{"type":"message","content":[]}"#),
            (404, r#"{"type":"error","error":{"type":"not_found_error"}}"#),
        ])
        .await;
        let mut api = ClaudeApi {
            base_url: server.base.clone(),
            model: "chat-b".into(),
            catalog: vec!["chat-a".into(), "chat-b".into()],
            ..Default::default()
        };
        api.check("test-key").await.unwrap();
        api.model = "chat-a".into();
        api.check("test-key").await.unwrap();
        let missing = api.check("test-key").await.unwrap_err().to_string();
        assert!(missing.contains("404") && missing.contains("model_not_found"), "{missing}");
        let requests = server.requests.await.unwrap();
        assert!(requests[0].starts_with("POST /v1/messages "), "{}", requests[0]);
        assert!(requests[0].contains("\"model\":\"chat-b\""), "{}", requests[0]);
        assert!(requests[1].contains("\"model\":\"chat-a\""), "{}", requests[1]);
        // Не-ccode провайдер не получает заголовок x-ccode-client.
        assert!(!requests[0].to_ascii_lowercase().contains("x-ccode-client"), "{}", requests[0]);
    }
}
