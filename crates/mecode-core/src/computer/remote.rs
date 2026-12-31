//! Инструменты компьютера для моделей по API: у них нет своего клиента MCP, поэтому Mecode обращается к ядру сам,
//! теми же запросами, что и посредник для Claude Code и других программ.

use serde_json::{Value, json};
use std::time::Duration;

use super::{KEY_HEADER, PATH, PLACE, SERVER};
use crate::mcp::McpServerConfig;

/// С этого начинаются имена инструментов: «click» без приставки модель примет за что угодно.
const PREFIX: &str = "computer_";

pub(crate) struct Remote {
    url: String,
    key: String,
    client: reqwest::Client,
    tools: Vec<Value>,
}

impl Remote {
    /// `None` — в этом чате управление компьютером выключено.
    pub(crate) async fn open(servers: &[McpServerConfig]) -> Option<Self> {
        let place = servers.iter().find(|server| server.name == SERVER)?.env.get(PLACE)?;
        let (address, key) = place.split_once('/')?;
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(120)).build().ok()?;
        let mut remote = Self { url: format!("http://{address}{PATH}"), key: key.into(), client, tools: Vec::new() };
        let mut tools = remote.ask("tools/list", json!({})).await?["tools"].as_array()?.clone();
        for tool in &mut tools {
            // Снимок экрана этот цикл передать не может: остаётся список элементов.
            if let Some(fields) = tool["inputSchema"]["properties"].as_object_mut() { for name in ["picture", "x", "y"] { fields.remove(name); } }
            *tool = json!({ "name": format!("{PREFIX}{}", tool["name"].as_str()?), "description": tool["description"], "input_schema": tool["inputSchema"] });
        }
        remote.tools = tools;
        Some(remote)
    }

    async fn ask(&self, method: &str, params: Value) -> Option<Value> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let reply: Value = self.client.post(&self.url).header(KEY_HEADER, &self.key).json(&body).send().await.ok()?.json().await.ok()?;
        reply.get("result").cloned()
    }

    pub(crate) fn anthropic_tools(&self) -> impl Iterator<Item = Value> + '_ {
        self.tools.iter().cloned()
    }

    pub(crate) fn openai_tools(&self) -> impl Iterator<Item = Value> + '_ {
        self.tools.iter().map(|tool| json!({ "type": "function", "function": {
            "name": tool["name"], "description": tool["description"], "parameters": tool["input_schema"],
        }}))
    }

    /// `None` — это не инструмент компьютера.
    pub(crate) async fn call(&self, name: &str, input: &Value) -> Option<Result<String, String>> {
        let name = name.strip_prefix(PREFIX)?;
        let Some(result) = self.ask("tools/call", json!({ "name": name, "arguments": input })).await else {
            return Some(Err("Computer control did not answer. Try once more.".into()));
        };
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_owned();
        Some(if result["isError"] == true { Err(text) } else { Ok(text) })
    }
}
