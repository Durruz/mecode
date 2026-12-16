//! Explicit stdio MCP diagnostic. Never calls a tool or returns process output.
use mecode_core::{mcp::McpServer, Hub};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines, Take};
use tokio::process::{ChildStdout, Command};

#[derive(Serialize, Debug)]
pub struct Inventory {
    names: Vec<String>,
    more: bool,
}

fn inventory(value: &Value) -> Result<Inventory, String> {
    let tools = value["tools"]
        .as_array()
        .ok_or("Сервер не вернул список инструментов")?;
    let mut names = Vec::new();
    for tool in tools.iter().take(100) {
        let name = tool["name"]
            .as_str()
            .filter(|n| !n.is_empty() && n.len() <= 128 && !n.chars().any(char::is_control))
            .ok_or("Сервер вернул некорректное имя инструмента")?;
        names.push(name.to_owned());
    }
    Ok(Inventory {
        names,
        more: tools.len() > 100 || value["nextCursor"].is_string(),
    })
}

async fn response(
    lines: &mut Lines<BufReader<Take<ChildStdout>>>,
    id: i64,
) -> Result<Value, String> {
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|_| "Ошибка чтения ответа MCP")?
    {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if value["jsonrpc"] != "2.0" || value.get("method").is_some() || value["id"] != id {
            continue;
        }
        return value
            .get("result")
            .cloned()
            .ok_or_else(|| "Сервер отклонил запрос MCP".into());
    }
    Err("Сервер завершился или ответ превысил 512 КиБ".into())
}

async fn probe(server: &McpServer) -> Result<Inventory, String> {
    use std::process::Stdio;
    let mut cmd = Command::new(&server.command);
    cmd.args(&server.args)
        .envs(&server.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd
        .spawn()
        .map_err(|_| "Не удалось запустить MCP. Проверьте путь к программе и аргументы.")?;
    let mut input = child.stdin.take().ok_or("Нет канала записи MCP")?;
    let mut lines = BufReader::new(
        child
            .stdout
            .take()
            .ok_or("Нет канала чтения MCP")?
            .take(512 * 1024),
    )
    .lines();
    let result = async {
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"Mecode","version":env!("CARGO_PKG_VERSION")}
        }});
        input
            .write_all(format!("{hello}\n").as_bytes())
            .await
            .map_err(|_| "Сервер не принял инициализацию")?;
        let init = response(&mut lines, 1).await?;
        if !matches!(
            init["protocolVersion"].as_str(),
            Some("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")
        ) {
            return Err("Неизвестная версия протокола MCP".to_string());
        }
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        if !init["capabilities"]["tools"].is_object() {
            input
                .write_all(format!("{ready}\n").as_bytes())
                .await
                .map_err(|_| "Соединение прервано")?;
            return Ok(Inventory {
                names: vec![],
                more: false,
            });
        }
        let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}});
        input
            .write_all(format!("{ready}\n{list}\n").as_bytes())
            .await
            .map_err(|_| "Не удалось запросить список инструментов")?;
        inventory(&response(&mut lines, 2).await?)
    }
    .await;
    drop(input);
    let _ = child.kill().await;
    result
}

#[tauri::command]
pub async fn check_mcp_server(
    hub: tauri::State<'_, Arc<Hub>>,
    id: String,
    command: String,
    args: Vec<String>,
) -> Result<Inventory, String> {
    let prefs = hub.preferences();
    let server = prefs
        .mcp_servers
        .servers
        .get(&id)
        .ok_or("MCP-сервер не найден")?;
    if server.disabled || server.command != command || server.args != args {
        return Err("Сервер отключён или изменился. Обновите список.".into());
    }
    tokio::time::timeout(std::time::Duration::from_secs(12), probe(server))
        .await
        .map_err(|_| "Сервер не ответил за 12 секунд")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_tool_names_are_exposed() {
        let data = inventory(
            &json!({"tools":[{"name":"read","description":"unused"}],"nextCursor":"abc"}),
        )
        .unwrap();
        assert_eq!(data.names, ["read"]);
        assert!(data.more);
        assert!(inventory(&json!({"tools":[{"name":"x\nline"}]})).is_err());
        assert!(inventory(&json!({"error":"bad"})).is_err());
    }
}
