//! Запуск `agent-desktop`: одна команда — один короткий процесс, ответ приходит одной строкой JSON.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use super::{ComputerSettings, guard};
use crate::process::ProcessTree;

#[derive(Clone)]
pub(crate) struct Driver {
    program: PathBuf,
    first: Vec<PathBuf>,
    /// Здесь драйвер хранит то, что видел. Папка живёт до конца хода.
    pub(crate) home: PathBuf,
}

/// Почему команда не выполнена.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fault {
    pub(crate) code: String,
    text: String,
    /// До программы ничего не дошло: повторить безопасно.
    pub(crate) unsent: bool,
}

impl Fault {
    fn new(code: &str, text: impl Into<String>) -> Self {
        Self { code: code.into(), text: text.into(), unsent: true }
    }

    /// В фоне это сделать нельзя: нужны мышь или клавиатура.
    pub(crate) fn needs_hands(&self) -> bool {
        self.unsent && (self.code == "POLICY_DENIED" || (self.code == "ACTION_FAILED" && self.text.contains("background process")))
    }

    /// Ответ агенту. Имена команд драйвера он не знает, поэтому их здесь нет.
    pub(crate) fn text(&self) -> String {
        let what = match self.code.as_str() {
            "STALE_REF" | "SNAPSHOT_NOT_FOUND" | "ELEMENT_NOT_FOUND" => "This element is gone. Look at the window again.",
            "AMBIGUOUS_TARGET" => "Several identical elements match, so nothing was clicked. Look again and pick another one nearby.",
            "WINDOW_NOT_FOUND" => "This window is closed.",
            "APP_NOT_FOUND" => "There is no such program.",
            "PERM_DENIED" => guard::Ban::Admin.text(),
            "APP_UNRESPONSIVE" => "The program does not respond.",
            "ACTION_NOT_SUPPORTED" => "This element does not support the action.",
            "POLICY_DENIED" => "This cannot be done in the background, and the person did not allow using the mouse and keyboard.",
            _ => return format!("It did not work: {}", self.text.chars().take(400).collect::<String>()),
        };
        what.to_owned()
    }
}

/// Окно, открытое на компьютере.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Window {
    pub(crate) id: String,
    pub(crate) title: String,
    /// Файл программы, как его назвал драйвер: `notepad.exe`.
    pub(crate) file: String,
    pub(crate) pid: u32,
    pub(crate) focused: bool,
    pub(crate) minimized: bool,
}

impl Window {
    /// По чему Mecode помнит разрешение. Приложения из магазина открывает одна общая программа, их различает название.
    pub(crate) fn key(&self) -> String {
        let stem = guard::stem(&self.file);
        if stem == "applicationframehost" { format!("{stem}:{}", self.human().to_lowercase()) } else { stem }
    }

    /// Название программы для человека: последняя часть заголовка, «Безымянный – Блокнот».
    pub(crate) fn human(&self) -> String {
        let last = self.title.rsplit([" - ", " – ", " — "].as_slice().iter().copied().find(|dash| self.title.contains(dash)).unwrap_or(" - "))
            .next().unwrap_or_default().trim();
        if !last.is_empty() && last.chars().count() <= 40 { return last.to_owned(); }
        let stem = guard::stem(&self.file);
        let mut letters = stem.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
    }
}

impl Driver {
    /// `None` — драйвер не установлен.
    pub(crate) fn find(settings: &ComputerSettings, data_dir: &Path) -> Option<Self> {
        let own = settings.driver.trim();
        let program = if own.is_empty() { super::driver_path(data_dir) } else { PathBuf::from(own) };
        if !program.is_file() { return None; }
        let home = std::path::absolute(data_dir.join("computer").join("state")).ok()?;
        Some(if program.extension().is_some_and(|ext| ext == "py") {
            Self { program: if cfg!(windows) { "python" } else { "python3" }.into(), first: vec!["-X".into(), "utf8".into(), "-I".into(), program], home }
        } else {
            Self { program, first: Vec::new(), home }
        })
    }

    pub(crate) async fn call(&self, args: &[&str], text: Option<&str>, limit: Duration) -> Result<Value, Fault> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.first).args(args)
            .env("AGENT_DESKTOP_HOME", &self.home)
            .env("AGENT_DESKTOP_SNAPSHOT_TTL_SECS", "1800")
            .env_remove("AGENT_DESKTOP_SESSION").env_remove("AGENT_DESKTOP_AGENT_ID").env_remove("RUST_LOG")
            .stdin(if text.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
        let broken = |error: std::io::Error| Fault::new("DRIVER", format!("the screen reader did not start: {error}"));
        let (mut child, tree) = ProcessTree::spawn_async(&mut cmd).map_err(broken)?;
        let work = async {
            if let (Some(text), Some(mut stdin)) = (text, child.stdin.take()) {
                stdin.write_all(text.as_bytes()).await?;
                stdin.shutdown().await?;
            }
            child.wait_with_output().await
        };
        let output = tokio::time::timeout(limit, work).await
            .map_err(|_| Fault { code: "TIMEOUT".into(), text: "no answer in time".into(), unsent: false })?.map_err(broken)?;
        // Программа, которую открыл драйвер, остаётся работать.
        tree.release();
        let line = String::from_utf8_lossy(&output.stdout);
        let reply: Value = serde_json::from_str(line.trim()).map_err(|_| Fault::new("DRIVER", "unreadable answer"))?;
        if reply["ok"] == true { return Ok(reply["data"].clone()); }
        let error = &reply["error"];
        Err(Fault {
            code: error["code"].as_str().unwrap_or("DRIVER").to_owned(),
            text: format!("{} {}", error["message"].as_str().unwrap_or_default(), error["platform_detail"].as_str().unwrap_or_default()).trim().to_owned(),
            unsent: error["disposition"]["delivery"] == "not_delivered",
        })
    }

    pub(crate) async fn windows(&self) -> Result<Vec<Window>, Fault> {
        let list = self.call(&["list-windows"], None, Duration::from_secs(15)).await?;
        Ok(list.as_array().into_iter().flatten().filter_map(|window| {
            let minimized = window["minimized"] == true;
            if window["visible"] == false && !minimized { return None; }
            Some(Window {
                id: window["id"].as_str()?.to_owned(),
                title: window["title"].as_str().unwrap_or_default().trim().to_owned(),
                file: window["app_name"].as_str()?.to_owned(),
                pid: window["pid"].as_u64().unwrap_or_default() as u32,
                focused: window["is_focused"] == true,
                minimized,
            })
        }).filter(|window| !window.title.is_empty() || window.focused).collect())
    }

    /// Содержимое окна или открытого в нём меню. Второе значение — прочитано ли всё.
    pub(crate) async fn read(&self, window: &str, menu: bool) -> Result<(Value, bool), Fault> {
        let mut args = vec!["snapshot", "--window-id", window, "--compact", "--max-depth", "60", "--timeout-ms", "12000"];
        if menu { args.extend(["--surface", "menu"]); }
        let limit = Duration::from_secs(25);
        let data = match self.call(&args, None, limit).await {
            // Огромное окно: хватит того, на что можно нажать.
            Err(fault) if fault.code == "TREE_TOO_LARGE" => {
                args[5] = "25";
                args.push("-i");
                self.call(&args, None, limit).await?
            }
            other => other?,
        };
        let whole = data["complete"] != false;
        Ok((data["tree"].clone(), whole))
    }

    /// Снимок одного окна в base64.
    pub(crate) async fn picture(&self, window: &str) -> Result<String, Fault> {
        let data = self.call(&["screenshot", "--window-id", window], None, Duration::from_secs(20)).await?;
        data["data"].as_str().map(str::to_owned).ok_or_else(|| Fault::new("DRIVER", "no picture"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(file: &str, title: &str) -> Window {
        Window { id: "w".into(), title: title.into(), file: file.into(), pid: 1, focused: false, minimized: false }
    }

    #[test]
    fn programs_are_named_for_the_person() {
        assert_eq!(window("notepad.exe", "Безымянный – Блокнот").human(), "Блокнот");
        assert_eq!(window("chrome.exe", "Почта - Входящие - Google Chrome").human(), "Google Chrome");
        assert_eq!(window("Telegram.exe", "Telegram").human(), "Telegram");
        assert_eq!(window("tool.exe", &"длинный заголовок ".repeat(5)).human(), "Tool");
        assert_eq!(window("NOTEPAD.EXE", "x").key(), "notepad");
        assert_eq!(window("ApplicationFrameHost.exe", "Калькулятор").key(), "applicationframehost:калькулятор");
    }

    #[test]
    fn only_unsent_actions_are_repeated_with_the_mouse() {
        let fault = |code: &str, unsent| Fault { code: code.into(), text: "SendInput cannot deliver to a background process".into(), unsent };
        assert!(fault("POLICY_DENIED", true).needs_hands() && fault("ACTION_FAILED", true).needs_hands());
        assert!(!fault("POLICY_DENIED", false).needs_hands() && !fault("STALE_REF", true).needs_hands());
    }
}
