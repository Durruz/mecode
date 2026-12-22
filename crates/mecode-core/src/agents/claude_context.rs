//! Чем занято окно Claude: тот же подсчёт, что показывает `/context` в Claude Code.
//! Сообщений пользователя нет, поэтому модель не вызывается, а сессия не меняется.
use super::{TurnSpec, claude, claude_catalog};
use crate::config::AgentConfig;
use crate::model::{ContextPart, ContextReport};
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

/// Отложенные инструменты и запас для автосжатия места не занимают, поэтому в разбивку не входят.
fn parse(reply: &Value) -> Option<ContextReport> {
    let parts = reply["categories"]
        .as_array()?
        .iter()
        .filter(|row| row["kind"] == "used")
        .map(|row| {
            Some(ContextPart {
                id: row["id"].as_str()?.into(),
                name: row["name"].as_str()?.into(),
                tokens: row["tokens"].as_u64()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!parts.is_empty()).then_some(())?;
    Some(ContextReport {
        used: reply["totalTokens"].as_u64()?,
        window: reply["rawMaxTokens"].as_u64().filter(|&n| n > 0)?,
        compact_at: reply["autoCompactThreshold"].as_u64().filter(|_| reply["isAutoCompactEnabled"] == true),
        parts: parts.into_iter().filter(|part| part.tokens > 0).collect(),
    })
}

#[cfg(test)]
#[test]
fn context_report_counts_only_occupied_space() {
    let row = |id: &str, tokens: u64, kind: &str| json!({"id":id,"name":id,"tokens":tokens,"kind":kind});
    let mut reply = json!({
        "categories":[row("system_prompt",3000,"used"),row("messages",60000,"used"),row("skills",0,"used"),
            row("system_tools_deferred",16000,"deferred"),row("autocompact_buffer",33000,"buffer"),row("free_space",904000,"free")],
        "totalTokens":63000,"rawMaxTokens":1000000,"autoCompactThreshold":967000,"isAutoCompactEnabled":true});
    let report = parse(&reply).unwrap();
    assert_eq!((report.used, report.window, report.compact_at), (63000, 1_000_000, Some(967_000)));
    assert_eq!(report.parts.iter().map(|p| (p.id.as_str(), p.tokens)).collect::<Vec<_>>(), [("system_prompt", 3000), ("messages", 60000)]);
    reply["isAutoCompactEnabled"] = json!(false);
    assert_eq!(parse(&reply).unwrap().compact_at, None);
    // Старый CLI без `kind`: лучше честно сказать «не сообщает», чем принять свободное место за занятое.
    reply["categories"] = json!([{"name":"Free space","tokens":904000}]);
    assert!(parse(&reply).is_none());
}
