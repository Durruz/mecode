//! Чем занято окно Claude: тот же подсчёт, что показывает `/context` в Claude Code.
//! Сообщений пользователя нет, поэтому модель не вызывается, а сессия не меняется.
use super::{TurnSpec, claude, claude_catalog};
use crate::config::AgentConfig;
use crate::model::{ContextItem, ContextList, ContextPart, ContextReport};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::time::Duration;

pub(crate) async fn report(cfg: &AgentConfig, spec: &TurnSpec) -> Result<ContextReport> {
    // Хуки и MCP-серверы пользователя рассчитаны на настоящий ход: второй экземпляр им не нужен.
    let mut cmd = claude::launch(cfg, spec, json!({"disableAllHooks": true}));
    cmd.args(["--input-format", "stream-json", "--no-session-persistence", "--strict-mcp-config"]);
    let requests = [
        ("mecode-init", json!({"subtype": "initialize", "hooks": {}})),
        ("mecode-context", json!({"subtype": "get_context_usage"})),
    ];
    let reply = tokio::time::timeout(Duration::from_secs(30), claude_catalog::control(cmd, &requests))
        .await
        .context("Claude Code не ответил за 30 с")??;
    parse(&reply).context("Эта версия Claude Code не сообщает, чем занято окно. Обновите её.")
}

/// Запас для автосжатия и свободное место интерфейс считает сам: окно модели бывает больше заданного порога.
pub(super) fn parse(reply: &Value) -> Option<ContextReport> {
    let rows = |kind: &str| {
        reply["categories"]
            .as_array()?
            .iter()
            .filter(|row| row["kind"] == kind)
            .map(|row| {
                Some(ContextPart {
                    id: row["id"].as_str()?.into(),
                    name: row["name"].as_str()?.into(),
                    tokens: row["tokens"].as_u64()?,
                })
            })
            .collect::<Option<Vec<_>>>()
            .map(|rows| rows.into_iter().filter(|part| part.tokens > 0).collect::<Vec<_>>())
    };
    let parts = rows("used")?;
    (!parts.is_empty()).then_some(())?;
    Some(ContextReport {
        used: reply["totalTokens"].as_u64()?,
        window: reply["rawMaxTokens"].as_u64().filter(|&n| n > 0)?,
        compact_at: reply["autoCompactThreshold"].as_u64().filter(|_| reply["isAutoCompactEnabled"] == true),
        parts,
        deferred: rows("deferred")?,
        lists: lists(reply),
    })
}

/// Состав разделов. Здесь нет обязательных полей: без списка панель покажет только сумму.
fn lists(reply: &Value) -> Vec<ContextList> {
    let mut lists: Vec<ContextList> = Vec::new();
    let mut add = |id: &str, name: Option<&str>, tokens: &Value| {
        let Some(name) = name.filter(|name| !name.is_empty()) else { return };
        let item = ContextItem { name: super::clip(name, 200), tokens: tokens.as_u64().unwrap_or(0) };
        match lists.iter_mut().find(|list| list.id == id) {
            Some(list) => list.items.push(item),
            None => lists.push(ContextList { id: id.into(), items: vec![item] }),
        }
    };
    let rows = |value: &'_ Value| value.as_array().cloned().unwrap_or_default();
    for tool in rows(&reply["mcpTools"]) {
        let id = if tool["isLoaded"] == false { "mcp_tools_deferred" } else { "mcp_tools" };
        let name = tool["name"].as_str().map(|name| {
            // mcp__сервер__инструмент: сервер один на десятки строк, поэтому стоит после имени.
            match (name.rsplit_once("__"), tool["serverName"].as_str()) {
                (Some((_, short)), Some(server)) => format!("{short} · {}", server.replace('_', " ")),
                _ => name.to_owned(),
            }
        });
        add(id, name.as_deref(), &tool["tokens"]);
    }
    for skill in rows(&reply["skills"]["skillFrontmatter"]) {
        add("skills", skill["name"].as_str(), &skill["tokens"]);
    }
    for file in rows(&reply["memoryFiles"]) {
        add("memory_files", file["path"].as_str(), &file["tokens"]);
    }
    for agent in rows(&reply["agents"]) {
        add("custom_agents", agent["agentType"].as_str(), &agent["tokens"]);
    }
    for list in &mut lists {
        list.items.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));
    }
    lists
}

#[cfg(test)]
#[test]
fn context_report_counts_only_occupied_space() {
    let row = |id: &str, tokens: u64, kind: &str| json!({"id":id,"name":id,"tokens":tokens,"kind":kind});
    let mut reply = json!({
        "categories":[row("system_prompt",3000,"used"),row("messages",60000,"used"),row("skills",0,"used"),
            row("system_tools_deferred",16000,"deferred"),row("autocompact_buffer",33000,"buffer"),row("free_space",904000,"free")],
        "totalTokens":63000,"rawMaxTokens":1000000,"autoCompactThreshold":967000,"isAutoCompactEnabled":true,
        "mcpTools":[{"name":"mcp__claude_ai_Docs__read","serverName":"claude_ai_Docs","tokens":120,"isLoaded":false},
            {"name":"mcp__git__log","serverName":"git","tokens":80,"isLoaded":true},
            {"name":"mcp__claude_ai_Docs__create","serverName":"claude_ai_Docs","tokens":300,"isLoaded":false}],
        "skills":{"totalSkills":1,"skillFrontmatter":[{"name":"pdf","tokens":77,"path":"C:/private"}]}});
    let report = parse(&reply).unwrap();
    assert_eq!((report.used, report.window, report.compact_at), (63000, 1_000_000, Some(967_000)));
    assert_eq!(report.parts.iter().map(|p| (p.id.as_str(), p.tokens)).collect::<Vec<_>>(), [("system_prompt", 3000), ("messages", 60000)]);
    assert_eq!(report.deferred.iter().map(|p| (p.id.as_str(), p.tokens)).collect::<Vec<_>>(), [("system_tools_deferred", 16000)]);
    let lists: Vec<_> = report.lists.iter().map(|l| (l.id.as_str(), l.items.iter().map(|i| (i.name.as_str(), i.tokens)).collect::<Vec<_>>())).collect();
    assert_eq!(lists, [
        ("mcp_tools_deferred", vec![("create · claude ai Docs", 300), ("read · claude ai Docs", 120)]),
        ("mcp_tools", vec![("log · git", 80)]),
        ("skills", vec![("pdf", 77)]),
    ]);
    reply["isAutoCompactEnabled"] = json!(false);
    assert_eq!(parse(&reply).unwrap().compact_at, None);
    // Старый CLI без `kind`: лучше честно сказать «не сообщает», чем принять свободное место за занятое.
    reply["categories"] = json!([{"name":"Free space","tokens":904000}]);
    assert!(parse(&reply).is_none());
}
