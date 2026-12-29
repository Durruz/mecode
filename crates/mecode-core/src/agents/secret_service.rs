//! Linux Secret Service. Keys travel through pipes only, never argv, logs or profile files.
use crate::AgentId;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::process::{Command, Stdio};

const UNAVAILABLE: &str =
    "Установите secret-tool (libsecret) и разблокируйте системную связку ключей.";

fn command(action: &str, provider: &str, id: AgentId, endpoint: &str) -> Command {
    // Never let an executable from a workspace receive credentials.
    let mut cmd = Command::new("/usr/bin/secret-tool");
    cmd.arg(action);
    if action == "store" {
        cmd.arg("--label=Mecode");
    }
    let app = if cfg!(test) { "dev.mecode.test" } else { "dev.mecode.desktop" };
    cmd.args(["application", app, "provider", provider, "profile", &id.name(), "endpoint"])
        .arg(format!("{:x}", Sha256::digest(endpoint.as_bytes())))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

pub(super) fn store(provider: &str, id: AgentId, base: &str, key: &str) -> Result<()> {
    ensure!(!key.is_empty() && !key.contains(['\n', '\r', '\0']), "Проверьте API-ключ");
    let mut child = command("store", provider, id, base)
        .stdin(Stdio::piped()).spawn().context(UNAVAILABLE)?;
    let sent = child.stdin.take().context(UNAVAILABLE)?.write_all(key.as_bytes());
    let status = child.wait().context(UNAVAILABLE)?;
    ensure!(sent.is_ok() && status.success(), UNAVAILABLE);
    Ok(())
}

pub(super) fn load(provider: &str, id: AgentId, base: &str) -> Result<String> {
    let out = command("lookup", provider, id, base)
        .stdout(Stdio::piped()).output().context(UNAVAILABLE)?;
    ensure!(out.status.success() && !out.stdout.is_empty(), UNAVAILABLE);
    let value = String::from_utf8(out.stdout).map_err(|_| anyhow::anyhow!(UNAVAILABLE))?;
    let key = value.trim_end_matches(['\n', '\r']);
    ensure!(!key.is_empty(), UNAVAILABLE);
    Ok(key.to_owned())
}

pub(super) fn forget(provider: &str, id: AgentId, base: &str) {
    let _ = command("clear", provider, id, base).status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an isolated unlocked Secret Service session"]
    fn linux_secret_round_trip() {
        let endpoint = format!("https://{}.invalid", uuid::Uuid::new_v4());
        let id = AgentId::Codex;
        store("chat", id, &endpoint, "test-only").unwrap();
        let read = load("chat", id, &endpoint);
        forget("chat", id, &endpoint);
        assert_eq!(read.unwrap(), "test-only");
        assert!(load("chat", id, &endpoint).is_err());
    }

    #[test]
    fn linux_secret_is_scoped_to_type_profile_and_endpoint() {
        let args = |kind, id, url| command("lookup", kind, id, url)
            .get_args().map(|s| s.to_owned()).collect::<Vec<_>>();
        let first = args("chat", AgentId::Codex, "https://one.test");
        assert_ne!(first, args("chat", AgentId::Claude, "https://one.test"));
        assert_ne!(first, args("chat", AgentId::Codex, "https://two.test"));
        assert_ne!(first, args("claude", AgentId::Codex, "https://one.test"));
        assert!(!format!("{first:?}").contains("one.test"));
    }
}
