//! Список моделей и лимиты подписок.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::{claude, codex};
use crate::config::AgentConfig;
use crate::model::Limits;

#[derive(Clone, Debug, Serialize)]
pub struct ModelInfo {
    /// Передаётся в CLI; "" = по умолчанию.
    pub id: String,
    pub name: String,
    pub description: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub is_default: bool,
    /// Поддерживает быстрый режим (`AgentSettings.fast`).
    pub fast: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast_speed: Option<String>,
    /// Persistent is a separate choice, never a step on the ordinary slider.
    pub persistent: bool,
}

const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub(super) const PREVIOUS: &str = "Предыдущее поколение";

/// Запасной список: порядок и новые модели сообщает сам Claude Code, см. `claude_catalog`.
/// ID сверены с каталогом CLI 2.1.356 27 декабря 2026 года.
pub fn claude_models() -> Vec<ModelInfo> {
    const CREDITS: &str = "На Pro нужны дополнительные кредиты";
    [
        ("", "По умолчанию", "Модель из настроек Claude Code"),
        ("claude-opus-5-6", "Opus 5.6", "Сложные задачи и большой код"),
        ("claude-sonnet-5-6", "Sonnet 5.6", "Баланс скорости и качества"),
        ("claude-fable-5-2", "Fable 5.2", CREDITS),
        ("claude-haiku-5-5", "Haiku 5.5", "Быстрая и экономная"),
        ("claude-opus-5-5", "Opus 5.5", PREVIOUS),
        ("claude-sonnet-5-5", "Sonnet 5.5", PREVIOUS),
        ("claude-fable-5-1", "Fable 5.1", CREDITS),
        ("claude-haiku-4-5", "Haiku 4.5", PREVIOUS),
        ("claude-sonnet-5", "Sonnet 5", PREVIOUS),
        ("claude-opus-5", "Opus 5", PREVIOUS),
        ("claude-fable-5", "Fable 5", CREDITS),
    ]
    .iter()
    .map(|(id, name, desc)| ModelInfo {
        id: (*id).into(),
        name: (*name).into(),
        description: (*desc).into(),
        efforts: CLAUDE_EFFORTS.iter().map(|s| s.to_string()).collect(),
        default_effort: None,
        is_default: id.is_empty(),
        // A static ID is not a capability signal.
        fast: false,
        fast_speed: None,
        persistent: false,
    })
    .collect()
}

fn hidden(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let _ = cmd;
}

/// Один запрос к `codex app-server` (JSON-RPC по stdio).
async fn codex_rpc(cfg: &AgentConfig, method: &str, params: Value) -> anyhow::Result<Value> {
    let bin = &cfg.bin;
    let mut cmd = Command::new(bin);
    super::apply_account(&mut cmd, crate::AgentId::Codex, cfg.account_home.as_deref());
    cmd.arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    hidden(&mut cmd);
    let mut child = cmd.spawn().with_context(|| format!("не удалось запустить `{bin} app-server`"))?;
    let mut stdin = child.stdin.take().context("нет stdin")?;
    let mut lines = BufReader::new(child.stdout.take().context("нет stdout")?).lines();

    let msgs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"mecode","version":env!("CARGO_PKG_VERSION")}}}),
        json!({"jsonrpc":"2.0","method":"initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}),
    ];
    for m in msgs {
        stdin.write_all(format!("{m}\n").as_bytes()).await?;
    }
    stdin.flush().await?;

    let read = async {
        while let Some(line) = lines.next_line().await? {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["id"] == 2 {
                if let Some(e) = v.get("error") {
                    bail!("codex app-server: {e}");
                }
                return Ok(v["result"].clone());
            }
        }
        bail!("codex app-server закрылся без ответа")
    };
    let res = tokio::time::timeout(Duration::from_secs(30), read).await.context("codex app-server не ответил за 30 с")?;
    let _ = child.kill().await;
    res
}

pub async fn codex_models(cfg: &AgentConfig) -> anyhow::Result<Vec<ModelInfo>> {
    let r = codex_rpc(cfg, "model/list", json!({})).await?;
    // The catalog default can differ from the actual configured model.
    let configured = if r["data"].as_array().is_some_and(|rows| rows.iter().any(|m| m["isDefault"]==true)) {
        codex_rpc(cfg, "config/read", json!({"includeLayers":false})).await.ok()
    } else {None};
    let config = configured.as_ref().and_then(|v|v.get("config")).filter(|v|v.is_object());
    Ok(parse_codex_catalog(&r,config))
}

fn parse_codex_catalog(r:&Value,config:Option<&Value>)->Vec<ModelInfo> {
    let mut out = vec![ModelInfo {
        id: String::new(),
        name: "По умолчанию".into(),
        description: "Модель из настроек Codex".into(),
        efforts: Vec::new(),
        default_effort: None,
        is_default: true,
        fast: false,
        fast_speed: None,
        persistent: false,
    }];
    for m in r["data"].as_array().into_iter().flatten().filter(|m| m["hidden"] != true) {
        let Some(id) = m["id"].as_str().filter(|id|!id.is_empty()) else {continue};
        let mut efforts: Vec<String> = m["supportedReasoningEfforts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["reasoningEffort"].as_str().map(String::from))
            .collect();
        let persistent = id == "gpt-6.3-astra" && efforts.iter().any(|v|v=="persistent");
        efforts.retain(|v|v!="persistent");
        let tiers=m["serviceTiers"].as_array();
        let priority=tiers.and_then(|rows|rows.iter().find(|t|t["id"]=="priority"));
        let fast=priority.is_some() || (tiers.is_none() && m["additionalSpeedTiers"]
            .as_array().is_some_and(|list|list.iter().any(|t|t=="fast")));
        let fast_speed=priority.and_then(|t|t["description"].as_str())
            .and_then(|s|s.split_once(['x','×'])).map(|(n,_)|n.trim())
            .filter(|n|n.len()<=5 && n.parse::<f32>().is_ok_and(|v|v>1.0 && v.is_finite()))
            .map(|n|format!("{}×",n.replace('.',",")));
        out.push(ModelInfo {
            id: id.into(),
            name: m["displayName"].as_str().or(m["id"].as_str()).unwrap_or_default().into(),
            description: m["description"].as_str().unwrap_or_default().into(),
            efforts,
            default_effort: m["defaultReasoningEffort"].as_str().map(String::from),
            is_default: false,
            fast, fast_speed, persistent,
        });
    }
    let default=r["data"].as_array().into_iter().flatten().find(|m|m["isDefault"]==true)
        .and_then(|m|m["id"].as_str());
    let id=config.and_then(|c|c["model"].as_str()).or(default);
    if let Some(src)=out.iter().skip(1).find(|m| Some(m.id.as_str())==id).cloned() {
        out[0].efforts=src.efforts;
        out[0].default_effort=src.default_effort;
        if config.is_some() {
            out[0].description=format!("Модель из настроек Codex · {}",src.name);
            out[0].fast=src.fast;
            out[0].fast_speed=src.fast_speed;
            out[0].persistent=src.persistent;
        }
    }
    out
}

#[cfg(test)]
#[test]
fn codex_without_account_is_signed_out_unless_provider_is_custom() {
    let signed = |reply: serde_json::Value| codex_signed_in(&reply);
    assert_eq!(signed(serde_json::json!({"account":null,"requiresOpenaiAuth":true})), Some(false));
    assert_eq!(signed(serde_json::json!({"account":null,"requiresOpenaiAuth":false})), Some(true));
    assert_eq!(signed(serde_json::json!({"account":{"type":"apiKey"},"requiresOpenaiAuth":true})), Some(true));
    assert_eq!(signed(serde_json::Value::Null), None);
}

#[cfg(test)]
#[test]
fn codex_catalog_only_offers_confirmed_controls() {
    let result = json!({"data":[
        {"id":"gpt-6.3-astra","isDefault":true,
         "supportedReasoningEfforts":[{"reasoningEffort":"ultra"},{"reasoningEffort":"persistent"}],
         "serviceTiers":[{"id":"priority","description":"1.5x speed"}]},
        {"id":"gpt-6.2-astra","supportedReasoningEfforts":[{"reasoningEffort":"persistent"}],
         "serviceTiers":[],"additionalSpeedTiers":["fast"]},
        {"id":"hidden","hidden":true,"serviceTiers":[{"id":"priority"}]},
        {"id":"legacy","additionalSpeedTiers":["fast"]}
    ]});
    let rows = parse_codex_catalog(&result,None);
    assert_eq!(rows.len(),4);
    assert!(!rows[0].fast && !rows[0].persistent);
    assert!(rows[1].fast && rows[1].persistent);
    assert_eq!(rows[1].fast_speed.as_deref(),Some("1,5×"));
    assert_eq!(rows[1].efforts,["ultra"]);
    assert!(!rows[2].fast && !rows[2].persistent);
    assert!(rows[3].fast);
    let rows=parse_codex_catalog(&result,Some(&json!({"model":"gpt-6.2-astra"})));
    assert!(!rows[0].persistent && !rows[0].fast);
    let rows=parse_codex_catalog(&result,Some(&json!({})));
    assert!(rows[0].persistent && rows[0].fast);
}

/// Лимиты Codex: бесплатный запрос к app-server.
pub async fn codex_limits(cfg: &AgentConfig) -> anyhow::Result<Limits> {
    let r = codex_rpc(cfg, "account/rateLimits/read", Value::Null).await?;
    codex::parse_rate_limits(&r["rateLimits"], "usedPercent", "resetsAt", "planType").context("Codex не вернул лимиты")
}

/// Почта аккаунта Codex (`account/read`). Бесплатно.
pub async fn codex_account(cfg: &AgentConfig) -> Option<String> {
    let r = codex_rpc(cfg, "account/read", serde_json::json!({})).await.ok()?;
    r["account"]["email"].as_str().map(String::from)
}

/// Тариф (`pro`, `max`…) и почта Claude из `claude auth status --json`. Бесплатно, без запроса к модели.
pub async fn claude_auth(cfg: &AgentConfig) -> Option<(Option<String>, Option<String>)> {
    let mut cmd = Command::new(&cfg.bin);
    super::apply_account(&mut cmd, crate::AgentId::Claude, cfg.account_home.as_deref());
    cmd.args(["auth", "status", "--json"]).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    hidden(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await.ok()?.ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    let plan = v["subscriptionType"].as_str().or(v["planTier"].as_str()).map(String::from);
    let email = v["email"].as_str().map(String::from);
    Some((plan, email))
}

/// Установлен ли агент и выполнен ли вход. Модель не вызывается.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Readiness {
    /// `None` — программа не найдена.
    pub version: Option<String>,
    /// `None` — CLI не ответил или не сообщает о входе.
    pub signed_in: Option<bool>,
}

pub async fn readiness(agent: crate::AgentId, cfg: &AgentConfig) -> Readiness {
    let mut cmd = Command::new(&cfg.bin);
    cmd.arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    hidden(&mut cmd);
    let version = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await.ok().and_then(Result::ok)
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
    if version.is_none() {
        return Readiness::default();
    }
    let signed_in = if agent == crate::AgentId::Codex {
        let reply = tokio::time::timeout(Duration::from_secs(20), codex_rpc(cfg, "account/read", serde_json::json!({}))).await;
        reply.ok().and_then(Result::ok).and_then(|reply| codex_signed_in(&reply))
    } else {
        claude_signed_in(cfg).await
    };
    Readiness { version, signed_in }
}

/// Свой провайдер моделей может работать без входа в ChatGPT.
fn codex_signed_in(reply: &Value) -> Option<bool> {
    reply.as_object()?;
    Some(!reply["account"].is_null() || reply["requiresOpenaiAuth"] == false)
}

async fn claude_signed_in(cfg: &AgentConfig) -> Option<bool> {
    let mut cmd = Command::new(&cfg.bin);
    super::apply_account(&mut cmd, crate::AgentId::Claude, cfg.account_home.as_deref());
    cmd.args(["auth", "status", "--json"]).stdin(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    hidden(&mut cmd);
    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await.ok()?.ok()?;
    serde_json::from_slice::<Value>(&out.stdout).ok()?["loggedIn"].as_bool()
}

/// Лимиты Claude без обращения к модели: Claude Code спрашивает их у сервиса сам. Старые версии этого запроса не знают.
pub async fn claude_usage(cfg: &AgentConfig, cwd: &Path) -> anyhow::Result<Limits> {
    let mut cmd = Command::new(&cfg.bin);
    super::apply_account(&mut cmd, crate::AgentId::Claude, cfg.account_home.as_deref());
    cmd.current_dir(cwd).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
        "--no-session-persistence", "--tools", "", "--strict-mcp-config"]);
    let ask = [
        ("mecode-usage-start", json!({"subtype":"initialize","hooks":{}})),
        ("mecode-usage", json!({"subtype":"get_usage","skip_behaviors":true})),
    ];
    let reply = tokio::time::timeout(Duration::from_secs(30), super::claude_catalog::control(cmd, &ask)).await
        .context("Claude Code не вернул лимиты за 30 с")??;
    claude::parse_usage(&reply).context("Claude не вернул лимиты")
}

/// Запасной способ для старых версий Claude Code: лимиты приходят вместе с ответом модели, поэтому делаем минимальный запрос
/// на Haiku без инструментов и без сохранения сессии. Тратит крошечную часть лимита.
pub async fn claude_limits_probe(cfg: &AgentConfig, cwd: &Path) -> anyhow::Result<Limits> {
    let bin = &cfg.bin;
    let mut cmd = Command::new(bin);
    super::apply_account(&mut cmd, crate::AgentId::Claude, cfg.account_home.as_deref());
    cmd.current_dir(cwd)
        .args(["-p", "--output-format", "stream-json", "--verbose", "--model", "haiku"])
        // Промпт идёт через stdin: `--tools` принимает несколько значений и съел бы позиционный аргумент.
        .args(["--no-session-persistence", "--tools", ""])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    hidden(&mut cmd);
    let mut child = cmd.spawn().with_context(|| format!("не удалось запустить `{bin}`"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(b"Reply with: ok").await?;
        stdin.shutdown().await?;
    }
    let out = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output())
        .await
        .context("Claude не ответил за 60 с")??;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["type"] == "rate_limit_event")
        .filter_map(|v| claude::parse_limits(&v["rate_limit_info"]))
        .next_back()
        .context("Claude не вернул лимиты")
}
