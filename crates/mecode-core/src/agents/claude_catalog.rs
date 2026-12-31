//! Claude Code control requests only. No user messages, model calls or tools.
use super::info::{ModelInfo, PREVIOUS, claude_models};
use crate::config::AgentConfig;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

pub(super) async fn models(cfg: &AgentConfig) -> Result<Vec<ModelInfo>> {
    tokio::time::timeout(Duration::from_secs(8), read_models(cfg))
        .await
        .context("Claude Code не вернул каталог моделей")?
}

async fn read_models(cfg: &AgentConfig) -> Result<Vec<ModelInfo>> {
    let mut cmd = Command::new(&cfg.bin);
    super::apply_account(
        &mut cmd,
        crate::AgentId::Claude,
        cfg.account_home.as_deref(),
    );
    cmd.current_dir(std::env::temp_dir()).args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--no-session-persistence",
        "--tools",
        "",
        "--strict-mcp-config",
    ]);
    let reply = control(
        cmd,
        &[("mecode-models", json!({"subtype":"initialize","hooks":{}}))],
    )
    .await?;
    catalog(&reply)
}

/// Sends control requests and returns the reply to the last one. Without a user message
/// the CLI never calls a model.
pub(super) async fn control(mut cmd: Command, requests: &[(&str, Value)]) -> Result<Value> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // A user's plugins or MCP servers must not outlive the answer.
    let (mut child, _tree) = crate::process::ProcessTree::spawn_async(&mut cmd)?;
    {
        let mut input = child.stdin.take().context("Нет входа Claude Code")?;
        for (id, request) in requests {
            let line = json!({"type":"control_request","request_id":id,"request":request});
            input.write_all(format!("{line}\n").as_bytes()).await?;
        }
        input.shutdown().await?;
    }
    let last = requests.last().map(|(id, _)| *id);
    let mut lines = BufReader::new(child.stdout.take().context("Нет ответа Claude Code")?).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let reply = &value["response"];
        if value["type"] != "control_response" || reply["request_id"].as_str() != last {
            continue;
        }
        if reply["subtype"] == "error" {
            bail!(
                "Claude Code: {}",
                reply["error"].as_str().unwrap_or("запрос отклонён")
            );
        }
        let reply = reply["response"].clone();
        // The answer is complete. Give the CLI a moment to close, then drop its process tree.
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        return Ok(reply);
    }
    bail!("Claude Code закрылся без ответа")
}

fn catalog(reply: &Value) -> Result<Vec<ModelInfo>> {
    let rows = reply["models"]
        .as_array()
        .context("Нет каталога Claude Code")?;
    // sdk_opt_in_required explicitly permits --settings {"fastMode":true}.
    // Never treat a plan, organization or other block as a supported tier.
    let enabled = matches!(reply["fast_mode_state"].as_str(), Some("off" | "on"))
        && (reply["fast_mode_disabled_reason"].is_null()
            || reply["fast_mode_disabled_reason"] == "sdk_opt_in_required");
    let known = claude_models();
    let mut models: Vec<ModelInfo> = known.iter().filter(|m| m.is_default).cloned().collect();
    for row in rows {
        let Some(alias) = row["value"].as_str() else {
            continue;
        };
        let id = row["resolvedModel"].as_str().unwrap_or(alias);
        let default = alias == "default";
        let key = if default { "" } else { undated(id) };
        // Порядок задаёт CLI: сначала нынешние модели, потом прежние.
        if !models.iter().any(|m| m.id == key) {
            if let Some(model) = known.iter().find(|m| m.id == key) {
                models.push(model.clone());
            } else if id.starts_with("claude-")
                && id.len() <= 100
                && id.chars().all(|c| c.is_ascii_alphanumeric() || "._:-[]/".contains(c))
            {
                models.push(ModelInfo {
                    id: key.into(),
                    name: row["displayName"].as_str().unwrap_or(id).into(),
                    description: family(&known, key).map_or(id, |m| &m.description).into(),
                    efforts: vec![],
                    default_effort: None,
                    is_default: false,
                    fast: false,
                    fast_speed: None,
                    persistent: false,
                });
            }
        }
        if let Some(model) = models.iter_mut().find(|m| m.id == key) {
            model.fast = enabled && row["supportsFastMode"] == true;
            if default && id != "default" {
                model.description = format!("Модель из настроек Claude Code · {id}");
            }
            // Вышла модель новее: прежняя больше не «для сложных задач».
            if row["overflow"] == true && !model.id.contains("fable") {
                model.description = PREVIOUS.into();
            }
            if row["supportsEffort"] == false {
                model.efforts.clear();
            } else if let Some(levels) = row["supportedEffortLevels"].as_array() {
                model.efforts = levels
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|s| *s != "persistent")
                    .map(String::from)
                    .collect();
            }
        }
    }
    // Старый CLI называет не все модели. Остальные встают на свои места из запасного списка, а не в конец.
    for (index, model) in known.iter().enumerate().skip(1) {
        if !models.iter().any(|m| m.id == model.id) {
            let before = models.iter().position(|m| m.id == known[index - 1].id).unwrap_or(0);
            models.insert(before + 1, model.clone());
        }
    }
    Ok(models)
}

/// `claude-haiku-4-5-20251001` и `claude-haiku-4-5` — одна модель.
fn undated(id: &str) -> &str {
    match id.rsplit_once('-') {
        Some((name, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => id,
    }
}

/// Нынешняя модель того же семейства: её описание подходит и более новой.
fn family<'a>(known: &'a [ModelInfo], id: &str) -> Option<&'a ModelInfo> {
    let name = id.split('-').nth(1)?;
    known.iter().find(|m| m.id.split('-').nth(1) == Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(value: &str, id: &str, name: &str, overflow: bool) -> Value {
        json!({"value":value,"resolvedModel":id,"displayName":name,"overflow":overflow,"supportedEffortLevels":["low","high"]})
    }
    fn names(rows: Vec<Value>) -> Vec<String> {
        catalog(&json!({"models":rows})).unwrap().into_iter().map(|m| m.name).collect()
    }

    #[test]
    fn models_follow_the_order_of_claude_code() {
        // Каталог Claude Code 2.1.356.
        let rows = vec![
            row("default", "claude-opus-5-6", "Default (recommended)", false),
            row("opus", "claude-opus-5-6", "Opus 5.6", false),
            row("sonnet", "claude-sonnet-5-6", "Sonnet 5.6", false),
            row("fable", "claude-fable-5-2", "Fable 5.2", false),
            row("haiku", "claude-haiku-5-5", "Haiku 5.5", false),
            row("claude-opus-5-5", "claude-opus-5-5", "Opus 5.5", true),
            row("claude-sonnet-5-5", "claude-sonnet-5-5", "Sonnet 5.5", true),
            row("claude-fable-5-1", "claude-fable-5-1", "Fable 5.1", true),
            row("claude-haiku-4-5-20251001", "claude-haiku-4-5-20251001", "Haiku 4.5", true),
            row("claude-sonnet-5", "claude-sonnet-5", "Sonnet 5", true),
            row("claude-opus-5", "claude-opus-5", "Opus 5", true),
            row("claude-fable-5", "claude-fable-5", "Fable 5", true),
            row("claude-opus-4-8", "claude-opus-4-8", "Opus 4.8", true),
        ];
        assert_eq!(names(rows.clone()), ["По умолчанию", "Opus 5.6", "Sonnet 5.6", "Fable 5.2", "Haiku 5.5", "Opus 5.5", "Sonnet 5.5",
            "Fable 5.1", "Haiku 4.5", "Sonnet 5", "Opus 5", "Fable 5", "Opus 4.8"], "Haiku 4.5 не повторяется");
        let models = catalog(&json!({"models":rows})).unwrap();
        let about = |id: &str| models.iter().find(|m| m.id == id).unwrap().description.as_str();
        assert_eq!((about("claude-opus-5-6"), about("claude-opus-5-5"), about("claude-opus-4-8")), ("Сложные задачи и большой код", PREVIOUS, PREVIOUS));
    }

    #[test]
    fn a_newer_model_stands_first_without_code_changes() {
        let rows = vec![row("opus", "claude-opus-6", "Opus 6", false), row("sonnet", "claude-sonnet-5-6", "Sonnet 5.6", false),
            row("claude-opus-5-6", "claude-opus-5-6", "Opus 5.6", true), row("bad", "claude-x y", "Плохой ID", false)];
        assert_eq!(names(rows.clone())[..4], ["По умолчанию", "Opus 6", "Sonnet 5.6", "Fable 5.2"]);
        let models = catalog(&json!({"models":rows})).unwrap();
        assert_eq!(models[1].description, "Сложные задачи и большой код");
        assert_eq!(models.iter().find(|m| m.id == "claude-opus-5-6").unwrap().description, PREVIOUS);
        assert!(models.iter().all(|m| m.name != "Плохой ID"));
    }

    #[test]
    fn missing_models_keep_their_places() {
        let expected: Vec<_> = claude_models().into_iter().map(|m| m.name).collect();
        assert_eq!(names(vec![]), expected);
        assert_eq!(names(vec![row("haiku", "claude-haiku-5-5", "Haiku 5.5", false)]), expected, "новые модели не уходят в конец");
    }
}
