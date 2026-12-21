//! Claude Code SDK handshake only. No user messages, model calls or tools.
use super::info::{ModelInfo, claude_models};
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
    cmd.current_dir(std::env::temp_dir())
        .args([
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
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd.spawn()?;
    let init = json!({"type":"control_request","request_id":"mecode-models","request":{"subtype":"initialize","hooks":{}}});
    {
        let mut input = child.stdin.take().context("Нет входа Claude Code")?;
        input.write_all(format!("{init}\n").as_bytes()).await?;
        input.shutdown().await?;
    }
    let mut lines = BufReader::new(child.stdout.take().context("Нет ответа Claude Code")?).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if value["type"] != "control_response" || value["response"]["request_id"] != "mecode-models"
        {
            continue;
        }
        let reply = &value["response"]["response"];
        let rows = reply["models"]
            .as_array()
            .context("Нет каталога Claude Code")?;
        // sdk_opt_in_required explicitly permits --settings {"fastMode":true}.
        // Never treat a plan, organization or other block as a supported tier.
        let enabled = matches!(reply["fast_mode_state"].as_str(), Some("off" | "on"))
            && (reply["fast_mode_disabled_reason"].is_null()
                || reply["fast_mode_disabled_reason"] == "sdk_opt_in_required");
        let mut models = claude_models();
        for row in rows {
            let Some(alias) = row["value"].as_str() else {
                continue;
            };
            let id = row["resolvedModel"].as_str().unwrap_or(alias);
            let default = alias == "default";
            let key = if default { "" } else { id };
            if !default && !models.iter().any(|m| m.id == id) {
                if !id.starts_with("claude-")
                    || id.len() > 100
                    || !id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._:-[]/".contains(c))
                {
                    continue;
                }
                models.push(ModelInfo {
                    id: id.into(),
                    name: row["displayName"].as_str().unwrap_or(id).into(),
                    description: id.into(),
                    efforts: vec![],
                    default_effort: None,
                    is_default: false,
                    fast: false,
                    fast_speed: None,
                    persistent: false,
                });
            }
            if let Some(model) = models.iter_mut().find(|m| m.id == key) {
                model.fast = enabled && row["supportsFastMode"] == true;
                if default && id != "default" {
                    model.description = format!("Модель из настроек Claude Code · {id}");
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
        let _ = child.wait().await;
        return Ok(models);
    }
    bail!("Claude Code не прислал список моделей")
}
