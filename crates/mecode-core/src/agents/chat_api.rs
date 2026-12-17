//! Direct OpenAI-compatible text profiles. No subprocess, filesystem tools or implicit keys.
use super::{AgentEvent, TurnSpec, claude_api::{ClaudeApi, ccode_client_header}};
use crate::{AgentId, AgentSettings, Message, MessageKind, tokens::TurnUsage};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatApi {
    pub base_url: String,
    pub models: Vec<String>,
    pub keyed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<Generation>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Generation {
    pub temperature_percent: u16,
    pub top_p_percent: u8,
    pub max_tokens: u32,
}
impl Generation {
    fn apply(&self, body: &mut Value) -> Result<()> {
        ensure!(
            self.temperature_percent <= 200
                && (1..=100).contains(&self.top_p_percent)
                && (1..=131072).contains(&self.max_tokens),
            "Проверьте параметры генерации"
        );
        body["temperature"] = json!(f64::from(self.temperature_percent) / 100.);
        body["top_p"] = json!(f64::from(self.top_p_percent) / 100.);
        body["max_tokens"] = json!(self.max_tokens);
        Ok(())
    }
}

pub fn endpoint(raw: &str) -> Result<String> {
    let base = raw.trim();
    ensure!(
        base.len() <= 1024
            && !base.chars().any(|c| c.is_control() || c.is_whitespace())
            && !base.contains('\\'),
        "Проверьте адрес API"
    );
    let url = ClaudeApi {
        base_url: base.into(),
        ..Default::default()
    }
    .endpoint()?;
    let value = url.as_str().trim_end_matches('/');
    ensure!(
        !value.ends_with("/chat/completions") && !value.ends_with("/models"),
        "Нужен базовый URL API без /models или /chat/completions"
    );
    Ok(value.into())
}

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 256
        && model.trim() == model
        && !model.chars().any(char::is_control)
}

// Preserve exact names (including spaces in llama.cpp aliases) without relaxing validation for CLI arguments.
fn model_id(name: &str) -> String {
    if !name.starts_with("model-sha256-")
        && (AgentSettings {
            model: name.into(),
            ..Default::default()
        })
        .validate()
        .is_ok()
    {
        name.to_owned()
    } else {
        format!("model-sha256-{:x}", Sha256::digest(name.as_bytes()))
    }
}

impl ChatApi {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.base_url == endpoint(&self.base_url)?,
            "Проверьте адрес API"
        );
        ensure!(
            (1..=2048).contains(&self.models.len()),
            "Выберите от 1 до 2048 моделей"
        );
        if let Some(g) = &self.generation {
            g.apply(&mut json!({}))?;
        }
        let mut seen = HashSet::new();
        ensure!(
            self.models.iter().all(|m| valid_model(m) && seen.insert(m)),
            "Уберите недопустимые или повторяющиеся ID моделей"
        );
        Ok(())
    }

    pub fn model_ids(&self) -> Vec<String> {
        self.models.iter().map(|m| model_id(m)).collect()
    }
    pub fn model_names(&self) -> BTreeMap<String, String> {
        self.models
            .iter()
            .filter_map(|m| {
                let id = model_id(m);
                (id != *m).then(|| (id, m.clone()))
            })
            .collect()
    }
    pub(crate) fn select(&self, id: &str) -> Result<&str> {
        self.models
            .iter()
            .find(|m| id.is_empty() || model_id(m) == id)
            .map(String::as_str)
            .context("Модель удалена из профиля. Выберите другую модель в чате.")
    }

    #[cfg(windows)]
    fn target(&self, id: AgentId) -> Vec<u16> {
        let hash = Sha256::digest(self.base_url.as_bytes());
        format!("Mecode/ChatApi/{}/{hash:x}", id.name())
            .encode_utf16()
            .chain([0])
            .collect()
    }

    pub fn key(&self, _id: AgentId) -> Result<Option<String>> {
        if !self.keyed {
            return Ok(None);
        }
        #[cfg(windows)]
        {
            ClaudeApi::read_key(&self.target(_id)).map(Some)
        }
        #[cfg(not(windows))]
        {
            bail!("Хранилище ключей доступно в Windows")
        }
    }

    pub fn save_key(&self, _id: AgentId, key: &str) -> Result<()> {
        validate_key(key)?;
        #[cfg(windows)]
        {
            ClaudeApi::write_key(self.target(_id), key)
        }
        #[cfg(not(windows))]
        {
            bail!("Хранилище ключей доступно в Windows")
        }
    }

    pub fn forget_key(&self, _id: AgentId) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
            // SAFETY: target is a NUL-terminated UTF-16 string scoped to this profile and URL.
            unsafe {
                CredDeleteW(self.target(_id).as_ptr(), CRED_TYPE_GENERIC, 0);
            }
        }
    }

    pub(crate) async fn run(
        &self,
        spec: TurnSpec,
        key: Option<String>,
        tx: UnboundedSender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<()> {
        self.validate()?;
        let model = self.select(&spec.settings.model)?;
        let system = format!(
            "{}\nYou are a text-only participant. You have no tools, shell or file access. Never claim to have edited files or run commands. Work from the text provided.",
            spec.system
        );
        let messages =
            json!([{"role":"system","content":system},{"role":"user","content":spec.prompt}]);
        let _ = tx.send(AgentEvent::Progress(format!("Ожидание ответа · {model}")));
        let result = tokio::select! {
            biased;
            _=cancel.cancelled()=>bail!("Запрос остановлен"),
            data=complete(&self.base_url,key.as_deref(),model,messages,self.generation.as_ref())=>data?,
        };
        if let Some(usage) = usage(&result, model) {
            let _ = tx.send(AgentEvent::Usage(usage));
        }
        let text = reply(&result)?;
        let _ = tx.send(AgentEvent::Text(text.to_owned()));
        Ok(())
    }
}

pub(crate) fn history(messages: &[Message], before: u64) -> String {
    let end = messages.partition_point(|m| m.seq < before);
    let start = messages[..end]
        .iter()
        .rposition(|m| matches!(m.kind, MessageKind::Clear | MessageKind::Compact))
        .map_or(0, |i| i + 1);
    crate::hub::handoff_transcript(&messages[start..end])
}

fn validate_key(s: &str) -> Result<()> {
    ensure!(
        (1..=2048).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()),
        "Проверьте API-ключ"
    );
    Ok(())
}

pub(crate) const MODEL_NOT_READY: &str = "Локальная модель не готова (HTTP 400). Проверьте выбранную модель, дождитесь загрузки на сервере и повторите запрос.";

async fn request(base: &str, key: Option<&str>, body: Option<Value>) -> Result<Value> {
    let base = endpoint(base)?;
    let seconds = if body.is_some() { 300 } else { 15 };
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(seconds))
        .redirect(reqwest::redirect::Policy::none());
    let host = url::Url::parse(&base)?;
    if matches!(host.host(),Some(url::Host::Ipv4(ip)) if ip.is_loopback())
        || matches!(host.host(),Some(url::Host::Ipv6(ip)) if ip.is_loopback())
        || host.host_str() == Some("localhost")
    {
        builder = builder.no_proxy();
    }
    let client = builder
        .build()
        .map_err(|_| anyhow::anyhow!("Ошибка настройки HTTP"))?;
    let mut req = if let Some(payload) = body {
        client
            .post(format!("{base}/chat/completions"))
            .json(&payload)
    } else {
        client.get(format!("{base}/models"))
    };
    if let Some(k) = key {
        validate_key(k)?;
        req = req.bearer_auth(k);
    }
    // CCode отвечает 403 plan_required Free-ключу без заголовка x-ccode-client.
    let host_name = host.host_str().unwrap_or_default().to_ascii_lowercase();
    if let Some((name, value)) = ccode_client_header(&host_name) {
        req = req.header(name, value);
    }
    let mut response = req.send().await.map_err(|e| {
        if e.is_timeout() {
            anyhow::anyhow!("Время ожидания API истекло")
        } else {
            anyhow::anyhow!("Не удалось подключиться. Проверьте адрес, запуск сервера и TLS.")
        }
    })?;
    let status = response.status();
    if !status.is_success() {
        if status.as_u16() == 400 && ClaudeApi::loopback(&host) {
            let mut diagnostic = Vec::new();
            while let Ok(Some(chunk)) = response.chunk().await {
                if diagnostic.len() + chunk.len() > 8192 { break; }
                diagnostic.extend_from_slice(&chunk);
            }
            if String::from_utf8_lossy(&diagnostic).to_ascii_lowercase().contains("this model is not ready") {
                bail!("{MODEL_NOT_READY}");
            }
        }
        let reason = match status.as_u16() {
            300..=399 => "Перенаправление запрещено. Укажите конечный адрес API.",
            401 | 403 => "Проверьте ключ и разрешения.",
            404 => "Проверьте базовый URL и ID модели.",
            429 => "Достигнут лимит запросов или исчерпана квота.",
            400 | 422 => "Проверьте модель и поддержку Chat Completions.",
            _ => "Провайдер не обработал запрос.",
        };
        bail!("HTTP {}. {reason}", status.as_u16());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("Ответ API прерван"))?
    {
        ensure!(
            bytes.len() + chunk.len() <= 8 * 1024 * 1024,
            "Слишком большой ответ API"
        );
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("Сервер не вернул JSON. Проверьте базовый URL API."))
}

pub async fn catalog(base: &str, key: Option<&str>) -> Result<Vec<String>> {
    let value = request(base, key, None).await?;
    let list = value["data"]
        .as_array()
        .or_else(|| value["models"].as_array())
        .context("В ответе нет каталога моделей")?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    for m in list {
        if let Some(name) = m["id"].as_str().or_else(|| m["name"].as_str())
            && valid_model(name)
            && seen.insert(name)
        {
            models.push(name.to_owned());
            if models.len() == 2048 {
                break;
            }
        }
    }
    ensure!(
        !models.is_empty(),
        "Каталог пуст. Загрузите модель на сервере или введите ID вручную."
    );
    Ok(models)
}

async fn complete(
    base: &str,
    key: Option<&str>,
    model: &str,
    messages: Value,
    generation: Option<&Generation>,
) -> Result<Value> {
    ensure!(valid_model(model), "Укажите ID модели");
    let mut body = json!({"model":model,"messages":messages,"stream":false});
    if let Some(g) = generation {
        g.apply(&mut body)?;
    }
    request(base, key, Some(body)).await
}

pub async fn probe(base: &str, key: Option<&str>, model: &str) -> Result<()> {
    let result = complete(
        base,
        key,
        model,
        json!([{"role":"user","content":"Reply with OK only."}]),
        None,
    )
    .await?;
    reply(&result)?;
    Ok(())
}

fn reply(value: &Value) -> Result<&str> {
    ensure!(
        value["choices"][0]["finish_reason"] != "length",
        "Ответ оборван лимитом генерации. Сократите запрос."
    );
    let text = value["choices"][0]["message"]["content"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("Модель не вернула текст Chat Completions")?;
    ensure!(
        text.len() <= 2 * 1024 * 1024,
        "Слишком длинный ответ модели"
    );
    Ok(text)
}

fn usage(result: &Value, model: &str) -> Option<TurnUsage> {
    let u = &result["usage"];
    let input = u["prompt_tokens"].as_u64()?;
    let output = u["completion_tokens"].as_u64()?;
    let read = u["prompt_tokens_details"]["cached_tokens"]
        .as_u64()
        .or_else(|| u["prompt_cache_hit_tokens"].as_u64())
        .unwrap_or(0)
        .min(input);
    Some(TurnUsage {
        input_tokens: input - read,
        output_tokens: output,
        cache_read_tokens: read,
        model: Some(model.to_owned()),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_endpoint_and_preserve_alias() {
        for raw in [
            "https://a:b@example.org/v1",
            "http://example.org/v1",
            "http://127.0.0.1:8080/v1?key=x",
            "https://example.org/v1/models",
            "file:///tmp/llm",
        ] {
            assert!(endpoint(raw).is_err());
        }
        assert_eq!(
            endpoint("http://[::1]:8080/v1/").unwrap(),
            "http://[::1]:8080/v1"
        );
        let api = ChatApi {
            base_url: "https://example.org/v1".into(),
            keyed: false,
            generation: None,
            models: vec!["Qwen 3.8 27B".into(), "vendor/model:free".into()],
        };
        assert!(api.validate().is_ok());
        let ids = api.model_ids();
        assert_eq!(api.select(&ids[0]).unwrap(), "Qwen 3.8 27B");
        assert_eq!(ids[1], "vendor/model:free");
        assert!(api.select("unknown").is_err());
    }
    #[test]
    fn generation_ranges() {
        let mut params = Generation {
            temperature_percent: 65,
            top_p_percent: 90,
            max_tokens: 100,
        };
        let mut body = json!({});
        params.apply(&mut body).unwrap();
        assert_eq!(
            body,
            json!({"temperature":0.65,"top_p":0.9,"max_tokens":100})
        );
        params.max_tokens = 0;
        assert!(params.apply(&mut body).is_err());
    }
    #[test]
    fn usage_cache_and_interrupted_output() {
        let data = json!({"usage":{"prompt_tokens":120,"completion_tokens":9,"prompt_cache_hit_tokens":70}});
        let u = usage(&data, "a").unwrap();
        assert_eq!(
            (u.input_tokens, u.total_input(), u.output_tokens),
            (50, 120, 9)
        );
        assert!(
            reply(&json!({"choices":[{"finish_reason":"length","message":{"content":"partial"}}]}))
                .is_err()
        );
        assert!(usage(&json!({}), "a").is_none());
    }
}
