//! Only fixed WinGet IDs. No command strings, URLs or package IDs from the webview.
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

struct Tool {
    key: &'static str,
    package: &'static str,
    binary: &'static str,
}
const TOOLS: &[Tool] = &[
    Tool {
        key: "git",
        package: "Git.Git",
        binary: "git.exe",
    },
    Tool {
        key: "gh",
        package: "GitHub.cli",
        binary: "gh.exe",
    },
    Tool {
        key: "pwsh",
        package: "Microsoft.PowerShell",
        binary: "pwsh.exe",
    },
    Tool {
        key: "terminal",
        package: "Microsoft.WindowsTerminal",
        binary: "wt.exe",
    },
    Tool {
        key: "rg",
        package: "BurntSushi.ripgrep.MSVC",
        binary: "rg.exe",
    },
    Tool {
        key: "zip",
        package: "7zip.7zip",
        binary: "7z.exe",
    },
    Tool {
        key: "uv",
        package: "astral-sh.uv",
        binary: "uv.exe",
    },
    Tool {
        key: "python",
        package: "Python.Python.3.12",
        binary: "python.exe",
    },
    Tool {
        key: "node",
        package: "OpenJS.NodeJS.LTS",
        binary: "node.exe",
    },
    Tool {
        key: "rust",
        package: "Rustlang.Rustup",
        binary: "rustup.exe",
    },
    Tool {
        key: "go",
        package: "GoLang.Go",
        binary: "go.exe",
    },
    Tool {
        key: "java",
        package: "EclipseAdoptium.Temurin.21.JDK",
        binary: "javac.exe",
    },
    Tool {
        key: "dotnet",
        package: "Microsoft.DotNet.SDK.10",
        binary: "dotnet.exe",
    },
];

#[derive(Serialize)]
pub struct Inventory {
    winget: bool,
    error: Option<String>,
    tools: Vec<Entry>,
}
#[derive(Serialize)]
struct Entry {
    key: &'static str,
    package: &'static str,
    installed: bool,
    version: Option<String>,
    update: Option<String>,
}

fn manager() -> Option<PathBuf> {
    let path =
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\winget.exe");
    path.exists().then_some(path)
}

fn located(tool: &Tool) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).find_map(|p| {
        // Do not mistake Microsoft's Store shortcut for an installed interpreter.
        if !p.is_absolute() || (tool.key == "python" && p.ends_with("WindowsApps")) {
            return None;
        }
        let file = p.join(tool.binary);
        (file.is_file() && (tool.key != "dotnet" || p.join("sdk").is_dir())).then_some(file)
    })
}

fn version_for(output: &str, package: &str) -> Option<(String, Option<String>)> {
    for row in output.lines() {
        let mut words = row.split_whitespace();
        if !words.any(|word| word.eq_ignore_ascii_case(package)) {
            continue;
        }
        let Some(mut version) = words.next() else {
            continue;
        };
        if matches!(version, "<" | ">") {
            version = words.next()?;
        }
        let update = words
            .next()
            .filter(|v| v.chars().any(|c| c.is_ascii_digit()) && *v != version);
        return Some((version.to_owned(), update.map(String::from)));
    }
    None
}

fn command(path: PathBuf) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

fn catalogue(path: PathBuf) -> Result<String, String> {
    let mut child = command(path)
        .args(["list", "--source", "winget", "--disable-interactivity"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = child.stdout.take().ok_or("Нет вывода WinGet")?;
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut data = Vec::new();
        pipe.read_to_end(&mut data).map(|_| data)
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err("WinGet не смог проверить обновления. Проверьте сеть и выполните winget list в терминале.".into());
            }
            let data = reader
                .join()
                .map_err(|_| "Нет ответа WinGet")?
                .map_err(|e| e.to_string())?;
            return Ok(String::from_utf8_lossy(&data).into_owned());
        }
        if start.elapsed() > Duration::from_secs(40) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Истекло время проверки WinGet. Показаны программы из PATH.".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[tauri::command]
pub async fn setup_inventory() -> Result<Inventory, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let path = manager();
        let winget = path.is_some();
        let data = path.map(catalogue).unwrap_or_else(|| Ok(String::new()));
        let tools = TOOLS
            .iter()
            .map(|t| {
                let found = data.as_ref().ok().and_then(|s| version_for(s, t.package));
                let installed = found.is_some() || located(t).is_some();
                let (version, update) = found.map(|(v, u)| (Some(v), u)).unwrap_or_default();
                Entry {
                    key: t.key,
                    package: t.package,
                    installed,
                    version,
                    update,
                }
            })
            .collect();
        Inventory {
            winget,
            error: data.err(),
            tools,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

static INSTALLING: AtomicBool = AtomicBool::new(false);

/// Runs one fixed WinGet command. The exit code is a WinGet HRESULT.
fn winget(args: &[&str]) -> Result<u32, String> {
    let path = manager().ok_or("Не найден WinGet. Установите App Installer.")?;
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err("Дождитесь завершения установки".into());
    }
    let status = command(path)
        .args(args)
        .args([
            "--exact",
            "--source",
            "winget",
            "--disable-interactivity",
            "--accept-source-agreements",
            "--accept-package-agreements",
        ])
        .stdout(Stdio::null())
        .status();
    INSTALLING.store(false, Ordering::Release);
    status
        .map(|status| status.code().unwrap_or(-1) as u32)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn setup_tool(key: String, upgrade: bool) -> Result<(), String> {
    let tool = TOOLS
        .iter()
        .find(|t| t.key == key)
        .ok_or("Неизвестный инструмент")?;
    tauri::async_runtime::spawn_blocking(move || {
        let code = if upgrade {
            winget(&["upgrade", "--id", tool.package])?
        } else {
            winget(&["install", "--id", tool.package, "--no-upgrade"])?
        };
        refresh_path(true);
        if code == 0 {
            Ok(())
        } else {
            Err(winget_problem(code))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

const WEBVIEW: Tool = Tool {
    key: "webview2",
    package: "Microsoft.EdgeWebView2Runtime",
    binary: "msedgewebview2.exe",
};

/// Programs that Mecode features rely on, with the oldest version that works.
/// Node.js: Context Mode needs 24.15. Python: FreeHand needs 3.10. WebView2: see tauri.conf.json.
const ESSENTIALS: [(&str, &str); 5] = [
    ("webview2", "111"),
    ("git", ""),
    ("node", "24.15"),
    ("python", "3.10"),
    ("uv", ""),
];

#[derive(Serialize)]
pub struct Essentials {
    winget: bool,
    items: Vec<Essential>,
}
#[derive(Debug, Serialize)]
pub struct Essential {
    key: &'static str,
    state: State,
    version: Option<String>,
    minimum: &'static str,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Ready,
    Old,
    Missing,
}

fn essential_tool(key: &str) -> Option<&'static Tool> {
    std::iter::once(&WEBVIEW)
        .chain(TOOLS)
        .find(|tool| tool.key == key)
}

fn numbers(version: &str) -> Vec<u32> {
    version.split('.').map_while(|part| part.parse().ok()).collect()
}

/// "git version 2.56.0.windows.3", "v26.13.0" and "uv 0.13.6 (329bf9448 …)" all name one version.
fn version_in(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|word| {
        let parts = numbers(word.trim_start_matches('v'));
        (parts.len() > 1).then(|| parts.iter().map(u32::to_string).collect::<Vec<_>>().join("."))
    })
}

fn judged(key: &'static str, minimum: &'static str, version: Option<String>) -> Essential {
    let old = version.as_ref().is_some_and(|v| numbers(v) < numbers(minimum));
    Essential { key, state: if old { State::Old } else { State::Ready }, version, minimum }
}

/// Err: the program does not start. Ok(None): it is there but slow to answer, for example under an antivirus scan.
fn asked_version(program: &Path) -> Result<Option<String>, String> {
    let mut child = command(program.to_owned())
        .arg("--version")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            use std::io::Read;
            let mut text = String::new();
            if let Some(mut pipe) = child.stdout.take() {
                let _ = pipe.read_to_string(&mut text);
            }
            return if status.success() { Ok(version_in(&text)) } else { Err(status.to_string()) };
        }
        if start.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// The same places as `bash()` in freehand/runtime/windows.py. System32\\bash.exe belongs to WSL.
fn git_bash(git: &Path) -> bool {
    let beside = git.parent().and_then(Path::parent).map(|root| root.join(r"bin\bash.exe"));
    let known = ["ProgramW6432", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .flat_map(|root| [r"Git\bin\bash.exe", r"Programs\Git\bin\bash.exe"].map(|tail| PathBuf::from(&root).join(tail)));
    beside.into_iter().chain(known).any(|file| file.is_file())
}

fn inspect(key: &'static str, minimum: &'static str) -> Essential {
    let missing = Essential { key, state: State::Missing, version: None, minimum };
    if key == WEBVIEW.key {
        return match tauri::webview_version() {
            Ok(version) => judged(key, minimum, version_in(&version)),
            Err(_) => missing,
        };
    }
    let Some(program) = essential_tool(key).and_then(located) else { return missing };
    if key == "git" && !git_bash(&program) {
        return missing;
    }
    match asked_version(&program) {
        Ok(version) => judged(key, minimum, version),
        Err(_) => missing,
    }
}

/// A quick look at the programs themselves. WinGet takes seconds to answer and is not needed here.
#[tauri::command]
pub async fn setup_essentials() -> Result<Essentials, String> {
    tauri::async_runtime::spawn_blocking(|| {
        refresh_path(false);
        let items = std::thread::scope(|scope| {
            ESSENTIALS
                .map(|(key, minimum)| scope.spawn(move || inspect(key, minimum)))
                .into_iter()
                .map(|thread| thread.join().map_err(|_| "Проверка программ прервалась".to_owned()))
                .collect::<Result<Vec<_>, _>>()
        })?;
        Ok(Essentials { winget: manager().is_some(), items })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Newer versions in WinGet, by key. Takes seconds, so the window asks for it after setup_essentials.
#[tauri::command]
pub async fn setup_updates() -> Result<BTreeMap<&'static str, String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let Some(path) = manager() else { return Ok(BTreeMap::new()) };
        Ok(updates_in(&catalogue(path)?))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn updates_in(catalogue: &str) -> BTreeMap<&'static str, String> {
    ESSENTIALS
        .iter()
        .filter_map(|(key, _)| {
            let (_, update) = version_for(catalogue, essential_tool(key)?.package)?;
            Some((*key, update?))
        })
        .collect()
}

/// Installs one program and reports what Mecode can actually start afterwards.
/// `upgrade`: the program already works, so only the answer of WinGet tells whether it became newer.
#[tauri::command]
pub async fn setup_essential(key: String, upgrade: bool) -> Result<Essential, String> {
    let (key, minimum) = *ESSENTIALS
        .iter()
        .find(|(name, _)| *name == key)
        .ok_or("Неизвестный инструмент")?;
    let tool = essential_tool(key).ok_or("Неизвестный инструмент")?;
    tauri::async_runtime::spawn_blocking(move || {
        // Without --no-upgrade the install command also replaces a version that is too old.
        let code = winget(&[if upgrade { "upgrade" } else { "install" }, "--id", tool.package])?;
        refresh_path(true);
        let found = inspect(key, minimum);
        if upgrade && !matches!(code, 0 | ALREADY_NEWEST) {
            return Err(winget_problem(code));
        }
        if found.state == State::Ready {
            return Ok(found);
        }
        Err(match (code, found.version) {
            (0, Some(version)) => format!("Установка прошла, но Windows по-прежнему запускает версию {version}. Удалите её или перезагрузите компьютер."),
            (0, None) => "Установка прошла, но программа пока не запускается. Перезагрузите компьютер и проверьте заново.".into(),
            _ => winget_problem(code),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

const ALREADY_NEWEST: u32 = 0x8A15_002B;

/// https://github.com/microsoft/winget-cli/blob/master/doc/windows/package-manager/winget/returnCodes.md
fn winget_problem(code: u32) -> String {
    let reason = match code {
        0x8A15_0008 | 0x8A15_0107 => "нет связи с сервером загрузки. Проверьте интернет",
        0x8A15_0102 => "Windows уже ставит другую программу. Дождитесь её и повторите",
        0x8A15_0105 => "на диске не хватает места",
        0x8A15_0109..=0x8A15_010B => "нужна перезагрузка компьютера",
        0x8A15_010C => "установка отменена",
        0x8A15_010F => "установку запрещает политика этого компьютера",
        _ => "проверьте сеть и подтвердите запрос Windows на установку",
    };
    format!("WinGet 0x{code:08X}: {reason}.")
}

/// Mecode keeps the PATH it was started with, so a program installed later stays invisible to it and to the agents.
/// `installed` puts the saved PATH first, because a new version may stand before the old one there.
fn refresh_path(installed: bool) {
    let current: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    let saved = saved_path();
    let merged = if installed { joined(saved, current.clone()) } else { joined(current.clone(), saved) };
    if merged != current {
        if let Ok(path) = std::env::join_paths(merged) {
            std::env::set_var("PATH", path);
        }
    }
}

fn joined(first: Vec<PathBuf>, second: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    first
        .into_iter()
        .chain(second)
        .filter(|path| {
            let name = path.to_string_lossy().trim_end_matches('\\').to_lowercase();
            !name.is_empty() && !name.contains('"') && seen.insert(name)
        })
        .collect()
}

/// PATH from the registry in the order Windows uses: the computer, then the user.
fn saved_path() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::{
            enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
            RegKey,
        };
        [
            (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
            (HKEY_CURRENT_USER, "Environment"),
        ]
        .into_iter()
        .filter_map(|(root, key)| RegKey::predef(root).open_subkey(key).ok()?.get_value::<String, _>("Path").ok())
        .flat_map(|value| std::env::split_paths(&expanded(&value)).collect::<Vec<_>>())
        .collect()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// Registry values keep %USERPROFILE% and similar names as they are.
fn expanded(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        match tail.find('%').and_then(|end| Some((std::env::var(&tail[..end]).ok()?, end))) {
            Some((found, end)) => {
                out.push_str(&found);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('%');
                rest = tail;
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_real_answers_and_compared_by_number() {
        for (answer, version) in [
            ("git version 2.56.0.windows.3", "2.56.0"),
            ("v26.13.0\r\n", "26.13.0"),
            ("Python 3.12.10", "3.12.10"),
            ("uv 0.13.6 (329bf9448 2026-10-26 x86_64-pc-windows-msvc)", "0.13.6"),
            ("159.0.4402.72", "159.0.4402.72"),
        ] {
            assert_eq!(version_in(answer).as_deref(), Some(version));
        }
        assert_eq!(version_in("Python was not found; run without arguments"), None);
        let state = |minimum, version: &str| judged("node", minimum, Some(version.into())).state;
        assert_eq!(state("24.15", "24.9.0"), State::Old);
        assert_eq!(state("24.15", "24.15.0"), State::Ready);
        assert_eq!(state("3.10", "3.9.13"), State::Old);
        assert_eq!(state("", "0.1.0"), State::Ready);
        assert_eq!(judged("node", "24.15", None).state, State::Ready, "медленный ответ не значит, что программы нет");
    }

    #[test]
    fn updates_come_from_the_winget_table() {
        let table = "Name                 Id                            Version        Available\n\
            ------------------------------------------------------------------------------\n\
            Git                  Git.Git                       2.56.0.3       2.56.1.2\n\
            Node.js              OpenJS.NodeJS.LTS             26.13.0        26.15.1\n\
            WebView2 Runtime     Microsoft.EdgeWebView2Runtime 159.0.4402.72\n\
            Go                   GoLang.Go                     1.20           1.30\n";
        let expected = [("git", "2.56.1.2".to_owned()), ("node", "26.15.1".to_owned())];
        assert_eq!(updates_in(table), expected.into_iter().collect());
        assert!(updates_in("").is_empty());
    }

    #[test]
    fn saved_path_adds_new_programs_without_losing_or_repeating_folders() {
        let list = |items: &[&str]| items.iter().map(PathBuf::from).collect::<Vec<_>>();
        let current = list(&[r"C:\venv", r"C:\Old\"]);
        let saved = list(&[r"C:\New", r"c:\old", "", "\"C:\\bad\""]);
        assert_eq!(joined(current.clone(), saved.clone()), list(&[r"C:\venv", r"C:\Old\", r"C:\New"]));
        assert_eq!(joined(saved, current), list(&[r"C:\New", r"c:\old", r"C:\venv"]));
        let windows = std::env::var("SystemRoot").unwrap_or_default();
        if !windows.is_empty() {
            assert_eq!(expanded(r"%SystemRoot%\system32;100%;%NO_SUCH_NAME%\x"), format!(r"{windows}\system32;100%;%NO_SUCH_NAME%\x"));
        }
    }

    #[test]
    fn every_essential_has_a_fixed_package() {
        for (key, _) in ESSENTIALS {
            assert!(essential_tool(key).is_some_and(|tool| tool.package.contains('.')), "{key}");
        }
        assert!(tauri::async_runtime::block_on(setup_essential("Evil.Package".into(), false)).is_err());
        assert!(winget_problem(0x8A15_0107).contains("интернет"));
    }

    #[test]
    fn a_program_that_does_not_start_counts_as_missing() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let script = |name: &str, body: &str| {
            let file = dir.path().join(name);
            std::fs::write(&file, body).map(|_| file)
        };
        assert_eq!(asked_version(&script("good.cmd", "@echo v24.15.0")?), Ok(Some("24.15.0".into())));
        assert!(asked_version(&script("broken.cmd", "@exit /b 9009")?).is_err());
        assert!(asked_version(&dir.path().join("absent.exe")).is_err());
        Ok(())
    }
}
