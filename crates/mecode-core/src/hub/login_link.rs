//! Browser sign-in belongs only to the requesting desktop window. Never put
//! the authorization URL (or raw CLI output) into room events or diagnostics.
use crate::AgentId;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

pub type Receiver<'a> = &'a (dyn Fn(&str, bool) -> bool + Sync);

fn valid_link(agent: AgentId, raw: &str) -> bool {
    if raw.len() > 8192 || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_none()
    {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    let allowed = match agent {
        AgentId::Codex => matches!(host, "auth.openai.com" | "chatgpt.com" | "auth0.openai.com"),
        AgentId::Claude => matches!(
            host,
            "claude.ai"
                | "console.anthropic.com"
                | "platform.claude.com"
                | "platform.anthropic.com"
        ),
        _ => false,
    };
    allowed
        && matches!(
            url.path().trim_end_matches('/'),
            "/oauth/authorize" | "/authorize" | "/auth/authorize" | "/api/auth/authorize"
        )
}

pub(super) async fn sign_in(
    agent: AgentId,
    command: impl Fn() -> Command,
    link: Option<Receiver<'_>>,
) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(300), async {
        if agent == AgentId::Codex
            && let Some(deliver) = link
            && codex_browser(command(), deliver).await?
        {
            return Ok(());
        }
        cli_browser(agent, command(), link).await
    })
    .await
    .context("Время входа истекло.")?
}

fn pipes(cmd: &mut Command) {
    cmd.kill_on_drop(true).stdout(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
}

// The regular Codex CLI opens the browser itself. The app-server instead
// provides the exact authorization URL and owns the loopback callback.
async fn codex_browser(mut cmd: Command, link: Receiver<'_>) -> Result<bool> {
    pipes(&mut cmd);
    let mut child = cmd
        .arg("app-server")
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Не удалось запустить Codex.")?;
    let mut input = child.stdin.take().context("Нет канала ввода Codex.")?;
    let mut output = BufReader::new(child.stdout.take().context("Нет ответа Codex.")?).lines();
    for message in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"mecode","version":env!("CARGO_PKG_VERSION")}}}),
        json!({"jsonrpc":"2.0","method":"initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"account/login/start","params":{"type":"chatgpt"}}),
    ] {
        if input
            .write_all(format!("{message}\n").as_bytes())
            .await
            .is_err()
        {
            return Ok(false);
        }
    }
    input
        .flush()
        .await
        .context("Не удалось начать вход Codex.")?;
    let mut login = None::<String>;
    while let Some(line) = output
        .next_line()
        .await
        .context("Не удалось получить ответ Codex.")?
    {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["id"] == 2 && login.is_none() {
            if message["error"]["code"] == -32601 {
                return Ok(false);
            }
            ensure!(
                message.get("error").is_none(),
                "Codex не смог начать вход. Повторите попытку."
            );
            let data = &message["result"];
            let Some(url) = data["authUrl"].as_str() else {
                return Ok(false);
            };
            ensure!(
                valid_link(AgentId::Codex, url),
                "Codex вернул неподходящую ссылку для входа."
            );
            let id = data["loginId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .context("Нет идентификатора входа Codex.")?;
            ensure!(link(url, true), "Не удалось передать ссылку в окно Mecode.");
            login = Some(id.to_owned());
        } else if message["method"] == "account/login/completed"
            && login.is_some()
            && message["params"]["loginId"].as_str() == login.as_deref()
        {
            ensure!(
                message["params"]["success"] == true,
                "CLI не подтвердил вход. Повторите попытку."
            );
            return Ok(true);
        }
    }
    if login.is_some() {
        bail!("Codex закрылся до завершения входа.");
    }
    Ok(false)
}

// Claude and older Codex builds open the default browser automatically.
// Only forward a recognized authorization URL, once, from either pipe.
fn visible_url(agent: AgentId, line: &str) -> Option<&str> {
    line.split(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>'))
        .find_map(|s| {
            let url = s
                .get(s.find("https://")?..)?
                .trim_end_matches([')', ',', '.']);
            valid_link(agent, url).then_some(url)
        })
}

async fn cli_browser(
    agent: AgentId,
    mut cmd: Command,
    mut link: Option<Receiver<'_>>,
) -> Result<()> {
    pipes(&mut cmd);
    if agent == AgentId::Claude {
        cmd.arg("auth");
    }
    let mut child = cmd
        .arg("login")
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Не удалось запустить CLI.")?;
    let mut stdout = BufReader::new(child.stdout.take().context("Нет вывода CLI.")?).lines();
    let mut stderr = BufReader::new(child.stderr.take().context("Нет канала CLI.")?).lines();
    let (mut out, mut err) = (true, true);
    let status = loop {
        let next = tokio::select! {
            biased;
            line=stdout.next_line(), if out => {out=matches!(line,Ok(Some(_)));line},
            line=stderr.next_line(), if err => {err=matches!(line,Ok(Some(_)));line},
            status=child.wait()=>break status.context("Не удалось завершить вход.")?,
        };
        if let Ok(Some(line)) = next
            && let Some(send) = link
            && let Some(url) = visible_url(agent, &line)
        {
            send(url, false);
            link = None;
        }
    };
    ensure!(
        status.success(),
        "CLI не подтвердил вход. Повторите попытку."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codex_login_links_only() {
        let url = "https://auth.openai.com/oauth/authorize?state=demo&redirect_uri=http%3A%2F%2Flocalhost%3A1455";
        assert!(valid_link(AgentId::Codex, url));
        assert_eq!(
            visible_url(AgentId::Codex, &format!("Open \x1b[34m{url}\x1b[0m")),
            Some(url)
        );
        for unsafe_value in [
            "http://auth.openai.com/oauth/authorize?state=x",
            "https://auth.openai.com.attacker.invalid/oauth/authorize?state=x",
            "https://auth.openai.com@localhost/oauth/authorize?state=x",
            "https://auth.openai.com/auth/callback?code=private",
            "https://auth.openai.com:8080/oauth/authorize?state=x",
            "https://auth.openai.com/oauth/authorize?state=x\n",
            "https://localhost:1455/auth/callback?code=private",
        ] {
            assert!(!valid_link(AgentId::Codex, unsafe_value));
        }
    }
}
