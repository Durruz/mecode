//! OpenAI-compatible profiles. Workspace tools require explicit per-room opt-in.
pub(crate) mod project;
pub(super) mod stream;
use super::{AgentEvent, TurnSpec, claude_api::{ClaudeApi, send_watched}, tuning::Tuning};
use crate::{AgentId, AgentSettings, Message, pace::{Gate, Queue, unexplained}, tokens::TurnUsage};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    time::Duration,
};
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatApi {
    pub base_url: String,
    pub models: Vec<String>,
    /// Только явно известные уровни. При обновлении каталога массив заменяется целиком.
    #[serde(default)]
    pub model_efforts: Vec<(String, Vec<String>)>,
    pub keyed: bool,
    /// Настройка прежних версий, одна на все модели. Новая лежит в `AcpProfile::tuning`.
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
    pub(crate) fn tuning(&self) -> Tuning {
        Tuning { temperature: Some(self.temperature_percent.into()), top_p: Some(self.top_p_percent.into()), max_tokens: Some(self.max_tokens), ..Default::default() }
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
        let mut seen = HashSet::new();
        ensure!(
            self.models.iter().all(|m| valid_model(m) && seen.insert(m)),
            "Уберите недопустимые или повторяющиеся ID моделей"
        );
        let mut known = HashSet::new();
        ensure!(
            self.model_efforts.iter().all(|(id, levels)| seen.contains(id) && known.insert(id)
                && levels.len() <= super::tuning::LEVELS.len()
                && levels.iter().all(|level| super::tuning::LEVELS.contains(&level.as_str()))),
            "Проверьте настройку моделей"
        );
        Ok(())
    }

    pub fn model_ids(&self) -> Vec<String> {
        self.models.iter().map(|m| model_id(m)).collect()
    }
    /// В интерфейсе модель может иметь безопасный ID вместо имени с пробелами.
    pub(crate) fn slider_levels(&self, tunings: &super::tuning::Tunings) -> BTreeMap<String, Vec<String>> {
        let known: BTreeMap<_, _> = self.model_efforts.iter().map(|(id, levels)| (id, levels.as_slice())).collect();
        self.models.iter().filter_map(|name| {
            let levels = known.get(name).copied();
            let chosen = tunings.get(name).or_else(|| tunings.get("")).and_then(|t| t.reasoning.as_deref());
            // Для обычной тройки окно уже знает значения по умолчанию.
            if levels.is_none() && chosen.is_none() { return None; }
            Some((model_id(name), slider_levels(levels, chosen)))
        }).collect()
    }

    /// Выбор в чате важнее карточки. Если каталог изменился, устаревший выбор означает «Авто».
    pub(crate) fn turn_tuning(&self, name: &str, mut tuning: Tuning, effort: &mut String) -> Tuning {
        let known = self.model_efforts.iter().find(|(id, _)| id == name).map(|(_, levels)| levels.as_slice());
        let levels = slider_levels(known, tuning.reasoning.as_deref());
        if levels.contains(effort) {
            tuning.reasoning = Some(effort.clone());
        } else {
            effort.clear();
            tuning.reasoning = tuning.reasoning.filter(|level| levels.contains(level));
        }
        tuning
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
        #[cfg(target_os = "linux")]
        {
            super::secret_service::load("chat", _id, &self.base_url).map(Some)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            bail!("Хранилище ключей доступно в Windows и Linux")
        }
    }

    pub fn save_key(&self, _id: AgentId, key: &str) -> Result<()> {
        validate_key(key)?;
        #[cfg(windows)]
        {
            ClaudeApi::write_key(self.target(_id), key)
        }
        #[cfg(target_os = "linux")]
        {
            super::secret_service::store("chat", _id, &self.base_url, key)
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            bail!("Хранилище ключей доступно в Windows и Linux")
        }
    }

    pub fn forget_key(&self, _id: AgentId) {
        #[cfg(target_os = "linux")]
        super::secret_service::forget("chat", _id, &self.base_url);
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
        tuning: &Tuning,
        gate: &Gate,
        tx: Sender<AgentEvent>,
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
        let _ = tx.send(AgentEvent::Progress(format!("Ожидание ответа · {model}"))).await;
        let queue = Queue::new(gate, &tx);
        let mut body = json!({"model":model,"messages":messages});
        tuning.apply(&mut body);
        let result = tokio::select! {
            biased;
            _=cancel.cancelled()=>bail!("Запрос остановлен"),
            data=answer(&self.base_url,key.as_deref(),body,!tuning.whole,&queue,&tx)=>data?,
        };
        if let Some(usage) = usage(&result, model) {
            let _ = tx.send(AgentEvent::Usage(usage)).await;
        }
        if result["choices"][0]["finish_reason"] == "length" && result["streamed"] != true
            && let Some(text) = result["choices"][0]["message"]["content"].as_str()
            && !text.is_empty()
        {
            let end = text.floor_char_boundary(2 * 1024 * 1024);
            let _ = tx.send(AgentEvent::Delta(text[..end].to_owned())).await;
        }
        let text = reply(&result)?;
        let _ = tx.send(AgentEvent::Text(text.to_owned())).await;
        Ok(())
    }
}

/// `forgot` — сообщение, до которого агент разговор не помнит.
pub(crate) fn history(messages: &[Message], before: u64, forgot: u64, budget: usize) -> String {
    let end = messages.partition_point(|m| m.seq < before);
    let start = messages[..end]
        .iter()
        .rposition(|m| m.is_context_boundary() || m.seq == forgot)
        .map_or(0, |i| i + 1);
    crate::hub::limited_transcript(&messages[start..end], budget)
}

fn validate_key(s: &str) -> Result<()> {
    ensure!(
        (1..=2048).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()),
        "Проверьте API-ключ"
    );
    Ok(())
}

pub(crate) const MODEL_NOT_READY: &str = "Локальная модель не готова (HTTP 400). Проверьте выбранную модель, дождитесь загрузки на сервере и повторите запрос.";

/// `live` — куда печатать ответ по мере прихода. Длинный ответ идёт дольше пяти минут, поэтому там ограничена только тишина.
async fn request(base: &str, key: Option<&str>, mut body: Option<Value>, queue: Option<&Queue<'_>>, live: Option<&Sender<AgentEvent>>) -> Result<Value> {
    let base = endpoint(base)?;
    let limit = Duration::from_secs(if body.is_some() { 300 } else { 15 });
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none());
    builder = if live.is_some() { builder.read_timeout(limit) } else { builder.timeout(limit) };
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
    if let Some(k) = key {
        validate_key(k)?;
    }
    // CCode отвечает 403 plan_required Free-ключу отвергнутому идентификатору;
    // send_identified перебирает варианты x-ccode-client и запоминает прошедший.
    let host_name = host.host_str().unwrap_or_default().to_ascii_lowercase();
    let send = async |body: &Option<Value>| {
        let build = |value: Option<&'static str>| {
            let mut req = if let Some(payload) = body {
                client.post(format!("{base}/chat/completions")).json(payload)
            } else {
                client.get(format!("{base}/models"))
            };
            if let Some(k) = key {
                req = req.bearer_auth(k);
            }
            if let Some(value) = value {
                req = req.header("x-ccode-client", value);
            }
            req
        };
        send_watched(build, &host_name, live).await
    };
    let bytes = body.as_ref().map_or(0, |body| body.to_string().len());
    let identified = loop {
        if let Some(queue) = queue { queue.enter(bytes).await?; }
        // Retry a failed connection before submission. A lost POST response may
        // have already incurred usage, so never replay it after transmission.
        let first = send(&body).await;
        let retry = match &first {
            Err(e) => e.downcast_ref::<reqwest::Error>().is_some_and(|err| err.is_connect()),
            Ok(response) => body.is_none() && matches!(response.status, 502..=504),
        };
        let answer = if retry {
            tokio::time::sleep(Duration::from_millis(500)).await;
            send(&body).await
        } else {
            first
        }
        .map_err(|e| {
            if e.is::<super::claude_api::ResponseTooLarge>() {
                e
            } else if e.downcast_ref::<reqwest::Error>().is_some_and(|error| error.is_timeout()) {
                anyhow::anyhow!("Время ожидания API истекло")
            } else {
                anyhow::anyhow!("Не удалось подключиться. Проверьте адрес, запуск сервера и TLS.")
            }
        })?;
        // Отказ по частоте и отказ без объяснения модель не запускали: повтор ничего не удвоит.
        if let Some(queue) = queue && queue.again(answer.status, &answer.body, answer.retry_after).await { continue; }
        // Не каждый сервис умеет присылать расход вместе с потоком.
        if matches!(answer.status, 400 | 422) && answer.body.contains("stream_options")
            && body.as_mut().and_then(Value::as_object_mut).is_some_and(|body| body.remove("stream_options").is_some()) { continue; }
        break answer;
    };
    let status = identified.status;
    if status == 400 && identified.body.trim().is_empty() && let Some(body) = &body {
        bail!("{}", unexplained(body["model"].as_str().unwrap_or_default(), bytes, &identified.request_id));
    }
    if !(200..=299).contains(&status) {
        if status == 400 && ClaudeApi::loopback(&host)
            && identified.body.to_ascii_lowercase().contains("this model is not ready") {
            bail!("{MODEL_NOT_READY}");
        }
        let reason = match status {
            400 => "Некорректный запрос к провайдеру. Проверьте настройки модели.",
            401 => "Неверный API-ключ. Проверьте ключ в настройках.",
            403 => "Доступ запрещён. Проверьте права ключа.",
            404 => "Модель или адрес API не найдены. Проверьте ID модели и базовый URL.",
            422 => "Провайдер отклонил параметры запроса. Проверьте настройки.",
            429 => "Достигнут лимит запросов или исчерпана квота.",
            502 => "Провайдер вернул ошибку шлюза. Повторите позже.",
            503 => "Сервис недоступен. Повторите позже.",
            504 => "Провайдер не ответил вовремя. Повторите позже.",
            s if (500..600).contains(&s) => "Ошибка на стороне провайдера. Повторите позже.",
            s if (300..400).contains(&s) => "Перенаправление запрещено. Проверьте базовый URL.",
            _ => "Неизвестная ошибка провайдера.",
        };
        // Слова сервиса нужны, когда дело в самом запросе. В отказах о ключе они могут его повторять.
        let said = if matches!(status, 400 | 404 | 413 | 422) { said(&identified.body, key) } else { String::new() };
        bail!("HTTP {status}. {reason}{said}");
    }
    let value: Value = serde_json::from_str(&identified.body)
        .map_err(|_| anyhow::anyhow!("Сервер не вернул JSON. Проверьте базовый URL API."))?;
    // Расход прислали не все: тогда в счётчике остаётся прикидка по размеру.
    if let Some(queue) = queue {
        queue.answered(usage(&value, "").map_or(bytes as u64 / 5, |usage| usage.input_tokens + usage.output_tokens)).await;
    }
    Ok(value)
}

/// Объяснение из ответа сервиса: `{"error": {"message"}}`, `{"message"}` или `{"detail"}`.
fn said(body: &str, key: Option<&str>) -> String {
    let data: Value = serde_json::from_str(body).unwrap_or_default();
    let text = [&data["error"]["message"], &data["error"], &data["message"], &data["detail"]].into_iter().find_map(Value::as_str).unwrap_or_default();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = key.filter(|key| !key.is_empty()).map_or(text.clone(), |key| text.replace(key, "•••"));
    if text.is_empty() { String::new() } else { format!(" Ответ сервиса: {}", super::clip(&text, 400)) }
}

fn slider_levels(known: Option<&[String]>, chosen: Option<&str>) -> Vec<String> {
    super::tuning::LEVELS.into_iter().filter(|&level| match known {
        Some(levels) => levels.iter().any(|item| item == level),
        None => matches!(level, "low" | "medium" | "high") || chosen == Some(level),
    }).map(str::to_owned).collect()
}

/// Что сервис рассказал о модели в каталоге. Большинство не говорит ничего.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ability {
    /// Имена параметров запроса, которые модель принимает.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub supported: Vec<String>,
    /// Нет сведений об уровнях — None. Параметр точно недоступен — пустой список.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub efforts: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
}

#[derive(Debug, Default, Serialize)]
pub struct Catalog {
    pub models: Vec<String>,
    pub abilities: BTreeMap<String, Ability>,
}

fn ability(model: &Value) -> Option<Ability> {
    let supported: Vec<_> = model["supported_parameters"].as_array().into_iter().flatten().filter_map(Value::as_str).take(100).map(|name| super::clip(name, 60)).collect();
    let max_tokens = [&model["top_provider"]["max_completion_tokens"], &model["max_completion_tokens"], &model["max_output_tokens"]].into_iter().find_map(Value::as_u64);
    // Имя параметра подтверждает только его наличие, но не конкретные значения.
    let efforts = ["supported_reasoning_levels", "supported_reasoning_efforts"].into_iter()
        .filter_map(|key| model[key].as_array()).find(|list| !list.is_empty())
        .map(|list| super::tuning::LEVELS.into_iter().filter(|&level| {
            list.iter().any(|item| item.as_str().or_else(|| item["effort"].as_str()) == Some(level))
        }).map(str::to_owned).collect())
        .or_else(|| (!supported.is_empty() && !supported.iter().any(|name| {
            matches!(name.as_str(), "reasoning_effort" | "reasoning" | "include_reasoning")
        })).then(Vec::new));
    Some(Ability { supported, max_tokens, efforts }).filter(|ability| *ability != Ability::default())
}

pub async fn catalog(base: &str, key: Option<&str>) -> Result<Catalog> {
    let value = request(base, key, None, None, None).await?;
    let list = value["data"]
        .as_array()
        .or_else(|| value["models"].as_array())
        .context("В ответе нет каталога моделей")?;
    let mut seen = HashSet::new();
    let mut models = Vec::new();
    let mut abilities = BTreeMap::new();
    for m in list {
        if let Some(name) = m["id"].as_str().or_else(|| m["name"].as_str())
            && valid_model(name)
            && seen.insert(name)
        {
            models.push(name.to_owned());
            if let Some(ability) = ability(m) { abilities.insert(name.to_owned(), ability); }
            if models.len() == 2048 {
                break;
            }
        }
    }
    ensure!(
        !models.is_empty(),
        "Каталог пуст. Загрузите модель на сервере или введите ID вручную."
    );
    Ok(Catalog { models, abilities })
}

/// Один ответ модели. Со `stream` он печатается по мере прихода и собирается в тот же вид, что и без него.
async fn answer(base: &str, key: Option<&str>, mut body: Value, stream: bool, queue: &Queue<'_>, tx: &Sender<AgentEvent>) -> Result<Value> {
    ensure!(body["model"].as_str().is_some_and(valid_model), "Укажите ID модели");
    body["stream"] = json!(stream);
    if stream { body["stream_options"] = json!({"include_usage": true}); }
    request(base, key, Some(body), Some(queue), stream.then_some(tx)).await
}

fn ping(model: &str) -> Value {
    json!({"model": model, "messages": [{"role": "user", "content": "Reply with OK only."}], "stream": false})
}

/// Принимает ли модель эту настройку. Сервисы редко сообщают это сами, поэтому спрашиваем коротким запросом: сначала со всем сразу,
/// а после отказа по одному. Возвращает имена полей, от которых модель отказалась, и её слова.
pub async fn check(base: &str, key: Option<&str>, model: &str, tuning: &Tuning) -> Result<Vec<(String, String)>> {
    ensure!(valid_model(model), "Укажите ID модели");
    let ask = async |fields: Vec<(String, Value)>| {
        let mut body = ping(model);
        for (name, value) in fields { body[name] = value; }
        tokio::time::timeout(Duration::from_secs(60), request(base, key, Some(body), None, None)).await.context("Модель не ответила за минуту.")?
    };
    // Параметр виноват, только если сервис не принял сам запрос. Занят или не пускает — настройка ни при чём.
    let about_request = |error: &anyhow::Error| ["HTTP 400", "HTTP 422"].iter().any(|code| error.to_string().starts_with(code));
    let fields: Vec<(String, Value)> = tuning.fields().into_iter().collect();
    let Err(together) = ask(fields.clone()).await else { return Ok(Vec::new()) };
    if fields.is_empty() || !about_request(&together) { return Err(together); }
    // Без настройки модель тоже должна ответить.
    ask(Vec::new()).await?;
    let mut refused = Vec::new();
    for field in fields {
        let name = field.0.clone();
        match ask(vec![field]).await {
            Err(error) if about_request(&error) => refused.push((name, error.to_string())),
            answer => { answer?; }
        }
    }
    if refused.is_empty() { refused.push((String::new(), together.to_string())); }
    Ok(refused)
}

pub async fn probe(base: &str, key: Option<&str>, model: &str) -> anyhow::Result<String> {
    ensure!(valid_model(model), "Укажите ID модели");
    let first = tokio::time::timeout(
        std::time::Duration::from_secs(25),
        request(base, key, Some(ping(model)), None, None),
    )
    .await
    .context("Первый запрос проверки не завершился за 25 секунд.")??;
    reply(&first)?;
    let tools = serde_json::json!([{
        "type": "function",
        "function": {
            "name": "mecode_ping",
            "description": "Diagnostic ping.",
            "parameters": {
                "type": "object",
                "properties": {"ok": {"type": "boolean"}},
                "required": ["ok"]
            }
        }
    }]);
    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": "Call mecode_ping with ok=true. Do not answer in text."}],
        "tools": tools,
        "tool_choice": "auto", "stream": false
    });
    let second = tokio::time::timeout(
        std::time::Duration::from_secs(25),
        request(base, key, Some(body), None, None),
    )
    .await;
    match second {
        Err(_) => Ok("Модель ответила. Проверка инструментов превысила 25 секунд.".into()),
        Ok(Ok(payload)) => {
            if openai_has_ping(&payload) {
                Ok("Модель ответила. Поддержка инструментов подтверждена.".to_string())
            } else {
                Ok("Модель ответила. Поддержка инструментов не подтверждена.".to_string())
            }
        }
        Ok(Err(e)) => Ok(format!("Модель ответила. Проверка инструментов не удалась. {e}")),
    }
}

fn openai_has_ping(payload: &Value) -> bool {
    payload["choices"][0]["message"]["tool_calls"].as_array().is_some_and(|calls| {
        calls.iter().any(|c| {
            c["type"] == "function"
                && c["id"].as_str().is_some_and(|s| !s.is_empty())
                && c["function"]["name"] == "mecode_ping"
                && c["function"]["arguments"].as_str().is_some_and(|a| {
                    serde_json::from_str::<Value>(a)
                        .is_ok_and(|v| v["ok"] == true)
                })
        })
    })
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
            model_efforts: vec![],
            models: vec!["Qwen 3.8 27B".into(), "vendor/model:free".into()],
        };
        assert!(api.validate().is_ok());
        let ids = api.model_ids();
        assert_eq!(api.select(&ids[0]).unwrap(), "Qwen 3.8 27B");
        assert_eq!(ids[1], "vendor/model:free");
        assert!(api.select("unknown").is_err());
    }
    #[test]
    fn catalog_levels_and_slider_reach_both_request_formats() {
        let all = super::super::tuning::LEVELS;
        let known = ability(&json!({"supported_reasoning_efforts": all})).unwrap().efforts.unwrap();
        let subset = ability(&json!({"supported_reasoning_levels": [{"effort":"max"}, "low", "low", "unknown"]})).unwrap().efforts.unwrap();
        assert_eq!(subset, ["low", "max"]);
        assert_eq!(ability(&json!({"supported_parameters":["temperature"]})).unwrap().efforts, Some(vec![]));
        assert_eq!(ability(&json!({"supported_parameters":["reasoning_effort"]})).unwrap().efforts, None);
        let profile: crate::preferences::AcpProfile = serde_json::from_value(json!({
            "name":"Test","alias":"test","launch":{"bin":"","args":[]},
            "chat_api":{"base_url":"https://example.org/v1","models":["Local M","b","c","d","e"],"keyed":false,
                        "model_efforts":[["Local M",known],["b",subset],["c",[]]]},
            "tuning":{"":{"reasoning":"xhigh"},"Local M":{"reasoning":"none","seed":42},"e":{"reasoning":"max"}}
        })).unwrap();
        let api = profile.chat_api.as_ref().unwrap();
        api.validate().unwrap();
        let levels = api.slider_levels(&profile.tuning);
        assert_eq!(levels[&api.model_ids()[0]], all);
        assert_eq!(levels["b"], ["low", "max"]);
        assert!(levels["c"].is_empty());
        assert_eq!(levels["d"], ["low", "medium", "high", "xhigh"]);
        assert_eq!(levels["e"], ["low", "medium", "high", "max"]);
        for effort in all.into_iter().chain([""]) {
            let tuning = api.turn_tuning("Local M", profile.tuning("Local M"), &mut effort.to_owned());
            let mut body = json!({});
            tuning.apply(&mut body);
            let expected = if effort.is_empty() { "none" } else { effort };
            assert_eq!(body, json!({"reasoning_effort": expected, "seed": 42}));
            assert_eq!(tuning.request()["body"], body);
        }
        let mut stale = "xhigh".to_owned();
        assert!(api.turn_tuning("b", profile.tuning("b"), &mut stale).reasoning.is_none());
        assert!(stale.is_empty());
        assert_eq!(api.turn_tuning("d", profile.tuning("d"), &mut stale).reasoning.as_deref(), Some("xhigh"));
        assert!(api.turn_tuning("d", Tuning::default(), &mut stale).fields().is_empty());
    }

    #[test]
    fn settings_of_earlier_versions_still_work() {
        let profile: crate::preferences::AcpProfile = serde_json::from_value(json!({"name": "V", "alias": "v", "launch": {"bin": "", "args": []},
            "chat_api": {"base_url": "https://example.org/v1", "models": ["a", "b"], "keyed": false, "generation": {"temperature_percent": 65, "top_p_percent": 90, "max_tokens": 100}}})).unwrap();
        assert_eq!(profile.tuning("a").fields(), *json!({"temperature": 0.65, "top_p": 0.9, "max_tokens": 100}).as_object().unwrap());
        // Своя настройка модели заменяет общую целиком.
        let own = |reasoning: &str| Tuning { reasoning: Some(reasoning.into()), ..Default::default() };
        let profile = crate::preferences::AcpProfile { tuning: [(String::new(), own("low")), ("a".into(), own("none"))].into(), ..profile };
        assert_eq!([profile.tuning("a"), profile.tuning("b")], [own("none"), own("low")]);
    }

    #[tokio::test]
    async fn a_model_names_the_settings_it_refuses() {
        const OK: &str = r#"{"choices":[{"message":{"content":"OK"},"finish_reason":"stop"}]}"#;
        const NO: &str = r#"{"error":{"message":"this model always reasons"}}"#;
        let tuning = Tuning { temperature: Some(50), reasoning: Some("none".into()), ..Default::default() };
        let ask = async |responses| {
            let server = crate::agents::claude_api::tests::mock_server(responses).await;
            check(&format!("{}/v1", server.base), None, "m", &tuning).await
        };
        assert_eq!(ask(vec![(200, OK)]).await.unwrap(), []);
        let one_by_one = tuning.fields().into_iter().map(|(name, _)| if name == "reasoning_effort" { (400, NO) } else { (200, OK) });
        let refused = ask([(400, NO), (200, OK)].into_iter().chain(one_by_one).collect()).await.unwrap();
        assert!(refused.len() == 1 && refused[0].0 == "reasoning_effort" && refused[0].1.contains("this model always reasons"), "{refused:?}");
        assert!(ask(vec![(429, "")]).await.is_err(), "сервис занят, настройка ни при чём");
        assert!(ask(vec![(400, NO), (400, NO)]).await.is_err(), "модель не отвечает и без настройки");
    }

    #[test]
    fn the_catalog_tells_what_a_model_accepts() {
        let told = ability(&json!({"id": "m", "supported_parameters": ["temperature", "seed"], "top_provider": {"max_completion_tokens": 64000}})).unwrap();
        assert_eq!((told.supported, told.max_tokens), (vec!["temperature".to_owned(), "seed".into()], Some(64000)));
        assert_eq!(ability(&json!({"id": "m", "object": "model"})), None);
        assert_eq!(said(r#"{"error":{"message":"level  none\nfor secret-key"}}"#, Some("secret-key")), " Ответ сервиса: level none for •••");
        assert_eq!(said("<html>", None), "");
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
