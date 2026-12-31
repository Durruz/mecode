//! Поток Chat Completions: текст печатается по мере прихода, а в конце собирается в тот же ответ, что приходит без потока.
//! Дальше по коду разницы нет: инструменты, расход и причина остановки лежат на своих местах.
use super::*;

/// Поток идёт с обёрткой вокруг каждого слова, поэтому он в разы больше самого ответа.
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_CALLS: usize = 128;

#[derive(Default)]
struct Parts {
    message: serde_json::Map<String, Value>,
    text: String,
    calls: Vec<Value>,
    finish: Value,
    usage: Value,
    /// Сервис начал отвечать, а потом сообщил об ошибке.
    error: Value,
    done: bool,
}

impl Parts {
    /// Одна строка потока. Возвращает текст, который пора напечатать.
    fn take(&mut self, line: &str) -> Option<String> {
        let data = line.trim().strip_prefix("data:")?.trim();
        if data == "[DONE]" { self.done = true; return None; }
        let part: Value = serde_json::from_str(data).ok()?;
        if !part["error"].is_null() { self.error = part; return None; }
        if !part["usage"].is_null() { self.usage = part["usage"].clone(); }
        let choice = &part["choices"][0];
        if !choice["finish_reason"].is_null() { self.finish = choice["finish_reason"].clone(); }
        let delta = &choice["delta"];
        for call in delta["tool_calls"].as_array().into_iter().flatten() { self.call(call); }
        // Рассуждение некоторые модели ждут обратно вместе с результатом инструмента.
        for name in ["reasoning_content", "reasoning"] {
            if let Some(text) = delta[name].as_str() {
                let known = self.message.entry(name).or_insert_with(|| json!("")).as_str().unwrap_or_default().to_owned();
                self.message.insert(name.into(), json!(known + text));
            }
        }
        if let Some(details) = delta["reasoning_details"].as_array()
            && let Some(known) = self.message.entry("reasoning_details").or_insert_with(|| json!([])).as_array_mut() { known.extend(details.iter().cloned()); }
        let text = delta["content"].as_str().filter(|text| !text.is_empty())?;
        self.text.push_str(text);
        Some(text.to_owned())
    }

    /// Вызов инструмента приходит по кускам: сначала имя, потом аргументы. Без номера новый вызов узнают по новому ID.
    fn call(&mut self, part: &Value) {
        let id = part["id"].as_str().unwrap_or_default();
        let index = part["index"].as_u64().map_or_else(|| if id.is_empty() { self.calls.len().saturating_sub(1) } else { self.calls.len() }, |index| index as usize);
        if index >= MAX_CALLS { return; }
        while self.calls.len() <= index { self.calls.push(json!({"id": "", "type": "function", "function": {"name": "", "arguments": ""}})); }
        let call = &mut self.calls[index];
        if !id.is_empty() { call["id"] = json!(id); }
        for name in ["name", "arguments"] {
            let (Some(more), Some(known)) = (part["function"][name].as_str(), call["function"][name].as_str()) else { continue };
            if name == "name" && known == more { continue; }
            call["function"][name] = json!(format!("{known}{more}"));
        }
    }

    fn finish(mut self) -> Result<(u16, String)> {
        if !self.error.is_null() {
            let code = &self.error["error"]["code"];
            let status = code.as_u64().or_else(|| code.as_str()?.parse().ok()).filter(|code| (400..=599).contains(code)).map(|code| code as u16)
                .unwrap_or(if code == "rate_limit_exceeded" { 429 } else { 502 });
            // Часть ответа уже напечатана: повтор напечатал бы её второй раз.
            return Ok((if self.text.is_empty() { status } else { 502 }, self.error.to_string()));
        }
        ensure!(self.done || !self.finish.is_null(), "Поток завершился до конца ответа.");
        self.message.insert("role".into(), json!("assistant"));
        self.message.insert("content".into(), json!(self.text));
        if !self.calls.is_empty() { self.message.insert("tool_calls".into(), json!(self.calls)); }
        let finish = if self.finish.is_null() { json!("stop") } else { self.finish };
        Ok((200, json!({"choices": [{"message": self.message, "finish_reason": finish}], "usage": self.usage, "streamed": true}).to_string()))
    }
}

/// Код состояния и тело, как если бы ответ пришёл целиком.
pub(in crate::agents) async fn read(mut response: reqwest::Response, live: &Sender<AgentEvent>) -> Result<(u16, String)> {
    let (mut parts, mut tail, mut total) = (Parts::default(), Vec::<u8>::new(), 0);
    while let Some(chunk) = response.chunk().await? {
        total += chunk.len();
        if total > MAX_BYTES { return Err(crate::agents::claude_api::ResponseTooLarge.into()); }
        tail.extend_from_slice(&chunk);
        let Some(end) = tail.iter().rposition(|byte| *byte == b'\n') else { continue };
        let ready: Vec<u8> = tail.drain(..=end).collect();
        let text: String = String::from_utf8_lossy(&ready).lines().filter_map(|line| parts.take(line)).collect();
        if !text.is_empty() { let _ = live.send(AgentEvent::Delta(text)).await; }
    }
    if let Some(text) = parts.take(&String::from_utf8_lossy(&tail)) { let _ = live.send(AgentEvent::Delta(text)).await; }
    parts.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gather(lines: &[&str]) -> (String, Result<(u16, Value)>) {
        let mut parts = Parts::default();
        let text = lines.iter().filter_map(|line| parts.take(line)).collect();
        (text, parts.finish().map(|(status, body)| (status, serde_json::from_str(&body).unwrap())))
    }

    #[test]
    fn a_stream_becomes_an_ordinary_answer() {
        let (text, answer) = gather(&[": keep-alive", r#"data: {"choices":[{"delta":{"role":"assistant","content":""}}]}"#, r#"data: {"choices":[{"delta":{"reasoning_content":"ду"}}]}"#,
            r#"data:{"choices":[{"delta":{"reasoning_content":"маю","content":"При"}}]}"#, "", r#"data: {"choices":[{"delta":{"content":"вет"},"finish_reason":"stop"}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":3}}"#, "data: [DONE]"]);
        let (status, answer) = answer.unwrap();
        assert_eq!((text.as_str(), status, super::super::reply(&answer).unwrap()), ("Привет", 200, "Привет"));
        assert_eq!((answer["choices"][0]["message"]["reasoning_content"].as_str(), usage(&answer, "m").unwrap().total_input()), (Some("думаю"), 12));
    }

    #[test]
    fn tool_calls_are_glued_from_pieces() {
        let (_, answer) = gather(&[r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read_file","arguments":""}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"path\":"}},{"index":1,"id":"b","function":{"name":"list_files","arguments":"{}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"a.js\"}"}}]},"finish_reason":"tool_calls"}]}"#]);
        let calls = &answer.unwrap().1["choices"][0]["message"]["tool_calls"];
        assert_eq!([&calls[0]["id"], &calls[0]["function"]["name"], &calls[0]["function"]["arguments"], &calls[1]["function"]["name"]], ["a", "read_file", "{\"path\":\"a.js\"}", "list_files"]);
        // Без номеров: каждый новый ID — новый вызов.
        let (_, answer) = gather(&[r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"one","arguments":"{}"}}]}}]}"#, r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"b","function":{"name":"two","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#]);
        assert_eq!(answer.unwrap().1["choices"][0]["message"]["tool_calls"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_broken_stream_is_not_an_answer() {
        assert!(gather(&[r#"data: {"choices":[{"delta":{"content":"При"}}]}"#]).1.is_err(), "оборвался на полуслове");
        assert_eq!(gather(&[r#"data: {"error":{"message":"slow down","code":"rate_limit_exceeded"}}"#]).1.unwrap().0, 429);
        assert_eq!(gather(&[r#"data: {"choices":[{"delta":{"content":"При"}}]}"#, r#"data: {"error":{"code":429}}"#]).1.unwrap().0, 502, "начатый ответ не повторяют");
    }
}
