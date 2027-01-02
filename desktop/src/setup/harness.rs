use super::{command, essentials, executable};
use mecode_core::{AgentId, Hub};
use serde::Serialize;
use std::{path::{Path, PathBuf}, process::Stdio, sync::{Arc, Mutex}};

static UPDATING: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Upgrade {
    Checked,
    Store,
}

#[tauri::command]
pub async fn setup_update_harness(hub: tauri::State<'_, Arc<Hub>>, key: String) -> Result<Upgrade, String> {
    let agent = match key.as_str() {
        "claude" => AgentId::Claude,
        "codex" => AgentId::Codex,
        _ => return Err("Неизвестный агент".into()),
    };
    let app = Arc::clone(&hub);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _updating = UPDATING.try_lock().map_err(|_| "Дождитесь окончания обновления агента")?;
        essentials::refresh_path();
        essentials::find_agents();
        let bin = resolve(Path::new(&app.config().agent(agent).bin)).ok_or("Программа агента не найдена")?;
        app.release_idle_cli(agent)?;
        upgrade(agent, bin)
    }).await.map_err(|error| error.to_string())??;
    hub.forget_models().await;
    Ok(result)
}

fn resolve(bin: &Path) -> Option<PathBuf> {
    if bin.is_absolute() { return executable(bin).then(|| bin.to_owned()); }
    if bin.components().count() != 1 { return None; }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            let path = dir.join(bin);
            if cfg!(windows) && path.extension().is_none() {
                [path.with_extension("exe"), path.with_extension("cmd")].into_iter().find(|path| executable(path))
            } else {
                executable(&path).then_some(path)
            }
        })
}

fn standard_location(bin: &Path, root: &Path) -> bool {
    let mut parts = bin.components();
    root.components().all(|wanted| parts.next().is_some_and(|part| {
        if cfg!(windows) { part.as_os_str().eq_ignore_ascii_case(wanted.as_os_str()) }
        else { part == wanted }
    }))
}

#[cfg(windows)]
fn store_codex(bin: &Path) -> bool {
    bin.components().any(|part| part.as_os_str().eq_ignore_ascii_case("WindowsApps"))
        && bin.components().any(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase().starts_with("openai.codex_"))
}

fn npm_installation(bin: &Path, package: &str) -> Option<(PathBuf, &'static str)> {
    let dir = bin.parent()?;
    let (prefix, tree) = if cfg!(windows) { (dir, "node_modules") } else { (dir.parent()?, "lib/node_modules") };
    let manifest = std::fs::read(prefix.join(tree).join(package).join("package.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&manifest).ok()?;
    (value["name"] == package).then_some(())?;
    let version = value["version"].as_str()?;
    let channel = match version.split_once('-').map(|(_, label)| label.split('.').next().unwrap_or(label)) {
        Some("alpha") => "alpha",
        Some("beta") => "beta",
        Some(_) => return None,
        None => "latest",
    };
    Some((prefix.to_path_buf(), channel))
}

fn upgrade(agent: AgentId, bin: PathBuf) -> Result<Upgrade, String> {
    #[cfg(windows)]
    {
        if agent == AgentId::Codex && store_codex(&bin) {
            crate::settings::open_associated(std::ffi::OsStr::new("ms-windows-store://downloadsandupdates"))
                .map_err(|_| "Не удалось открыть Microsoft Store")?;
            return Ok(Upgrade::Store);
        }
        let package = if agent == AgentId::Claude { "Anthropic.ClaudeCode" } else { "OpenAI.Codex" };
        let winget = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p| p.join("Microsoft/WinGet"));
        if winget.is_some_and(|dir| standard_location(&bin, &dir)) {
            let code = super::winget(&["upgrade", "--id", package])?;
            return match code {
                0 | 0x8A15_002B => Ok(Upgrade::Checked),
                _ => Err(super::winget_problem(code)),
            };
        }
    }
    let package = if agent == AgentId::Claude { "@anthropic-ai/claude-code" } else { "@openai/codex" };
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let mut update = if let Some((prefix, channel)) = npm_installation(&bin, package) {
        let mut cmd = command(resolve(Path::new(npm)).ok_or("Не найден npm для обновления агента")?);
        cmd.args(["install", "--global", "--prefix"]).arg(prefix)
            .args(["--no-audit", "--no-fund", "--registry=https://registry.npmjs.org/"])
            .arg(format!("{package}@{channel}"));
        cmd
    } else if agent == AgentId::Claude && std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .is_some_and(|home| standard_location(&bin, &PathBuf::from(home).join(".local").join("bin")))
    {
        let mut cmd = command(bin);
        cmd.arg("update");
        cmd
    } else {
        return Err("Источник установки агента не определён. Обновите эту копию тем способом, которым она установлена.".into());
    };
    let status = update.current_dir(std::env::temp_dir()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().map_err(|error| error.to_string())?;
    if !status.success() { return Err("Обновление не завершилось. Проверьте подключение и закройте другие процессы этого агента.".into()); }
    essentials::find_agents();
    Ok(Upgrade::Checked)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_installations_keep_their_source() {
        assert!(standard_location(Path::new(r"C:\User\Microsoft\WinGet\Links\claude.exe"), Path::new("c:/user/Microsoft/WinGet")));
        assert!(!standard_location(Path::new(r"C:\User\Microsoft\WinGetBackup\claude.exe"), Path::new("C:/User/Microsoft/WinGet")));
        assert!(store_codex(Path::new(r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218_x64__sample\app\resources\codex.exe")));
        assert!(!store_codex(Path::new(r"C:\User\npm\codex.cmd")));
    }

    #[test]
    fn npm_global_update_keeps_the_prefix_and_preview_channel() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let owned = dir.path().join("node_modules/@openai/codex");
        std::fs::create_dir_all(&owned)?;
        std::fs::write(owned.join("package.json"), r#"{"name":"@openai/codex","version":"0.180.0-alpha.5.1"}"#)?;
        assert_eq!(npm_installation(&dir.path().join("codex.cmd"), "@openai/codex"), Some((dir.path().to_path_buf(), "alpha")));
        assert!(npm_installation(&dir.path().join("claude.cmd"), "@anthropic-ai/claude-code").is_none());
        Ok(())
    }
}
