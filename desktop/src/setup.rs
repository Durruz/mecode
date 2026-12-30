//! Only fixed WinGet IDs. No command strings, URLs or package IDs from the webview.
use serde::Serialize;
use std::{
    path::PathBuf,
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
        key: "claude",
        package: "Anthropic.ClaudeCode",
        binary: "claude.exe",
    },
    Tool {
        key: "codex",
        package: "OpenAI.Codex",
        binary: "codex.exe",
    },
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
        key: "cloudflared",
        package: "Cloudflare.cloudflared",
        binary: "cloudflared.exe",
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
    installable: bool,
    version: Option<String>,
    update: Option<String>,
}

impl Tool {
    fn program(&self) -> &'static str {
        if cfg!(target_os = "linux") {
            match self.key {
                "python" => "python3",
                _ => self.binary.trim_end_matches(".exe"),
            }
        } else {
            self.binary
        }
    }
}

#[cfg(target_os = "linux")]
pub fn linux_path() {
    // AppRun gives the window its own WebKit libraries. The loader has already read the variable:
    // agents, git and other programs must start with the libraries of the system.
    if let Some(before) = std::env::var_os("MECODE_USER_LIBRARY_PATH") {
        std::env::remove_var("MECODE_USER_LIBRARY_PATH");
        if before.is_empty() { std::env::remove_var("LD_LIBRARY_PATH") } else { std::env::set_var("LD_LIBRARY_PATH", before) }
    }
    // Run once before starting Tauri or any threads. Keep PATH precedence and case.
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()) else { return };
    let mut dirs: Vec<_> = std::env::var_os("PATH").iter().flat_map(std::env::split_paths).collect();
    for suffix in [".local/bin", ".cargo/bin", ".npm-global/bin", ".volta/bin", ".bun/bin", ".lmstudio/bin", "bin"] {
        let path = home.join(suffix);
        if (suffix == ".local/bin" || path.is_dir()) && !dirs.contains(&path) {
            dirs.push(path);
        }
    }
    if !dirs.is_empty() {
        if let Ok(path) = std::env::join_paths(dirs) {
            std::env::set_var("PATH", path);
        }
    }
}

pub(crate) fn executable(path: &std::path::Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(target_os = "linux"))]
    path.is_file()
}

#[cfg(target_os = "linux")]
mod linux;

fn manager() -> Option<PathBuf> {
    if !cfg!(windows) { return None; }
    let path =
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\winget.exe");
    path.exists().then_some(path)
}

fn detected(tool: &Tool) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|p| {
        let file = p.join(tool.program());
        if cfg!(target_os = "linux") {
            return p.is_absolute() && executable(&file);
        }
        p.is_absolute()
            && file.is_file()
            && (tool.key != "dotnet" || p.join("sdk").is_dir())
            // WindowsApps holds both a real Python and the shortcut that only opens the Store. The shortcut does not run.
            && (!p.ends_with("WindowsApps") || essentials::asked_version(&file).is_ok())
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

/// Installed programs and their new versions. WinGet first refreshes its own catalogue: usually seconds,
/// up to two minutes on a bad connection. If it is stopped halfway, next time it starts over.
fn catalogue(path: PathBuf, limit: Duration) -> Result<String, String> {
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
            match status.code().unwrap_or(-1) as u32 {
                0 => {}
                // Nothing from the catalogue is installed yet.
                0x8A15_0014 => return Ok(String::new()),
                code => return Err(format!("WinGet 0x{code:08X}: каталог программ не открылся. Проверьте интернет и повторите.")),
            }
            let data = reader
                .join()
                .map_err(|_| "Нет ответа WinGet")?
                .map_err(|e| e.to_string())?;
            return Ok(String::from_utf8_lossy(&data).into_owned());
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err("WinGet не ответил вовремя. Проверьте интернет и повторите.".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[tauri::command]
pub async fn setup_inventory() -> Result<Inventory, String> {
    tauri::async_runtime::spawn_blocking(|| {
        essentials::refresh_path();
        let path = manager();
        let winget = path.is_some();
        // Someone is waiting for this list. Without WinGet it still shows what is in PATH.
        let data = path.map_or_else(|| Ok(String::new()), |path| catalogue(path, Duration::from_secs(40)));
        let tools = TOOLS
            .iter()
            .filter(|t| !cfg!(target_os = "linux") || !matches!(t.key, "terminal" | "pwsh"))
            .map(|t| {
                let found = data.as_ref().ok().and_then(|s| version_for(s, t.package));
                let installed = found.is_some() || detected(t);
                let (version, update) = found.map(|(v, u)| (Some(v), u)).unwrap_or_default();
                #[cfg(target_os = "linux")]
                let (package, installable) = linux::plan(t.key).map(|p| (p.package, true)).unwrap_or((t.program(), false));
                #[cfg(not(target_os = "linux"))]
                let (package, installable) = (t.package, winget);
                Entry {
                    key: t.key,
                    package,
                    installable,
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

pub mod essentials;

static INSTALLING: AtomicBool = AtomicBool::new(false);

/// Runs one fixed WinGet command. The exit code is a WinGet HRESULT.
#[cfg(not(target_os = "linux"))]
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
    #[cfg(target_os = "linux")]
    let _ = upgrade;
    let tool = TOOLS
        .iter()
        .find(|t| t.key == key)
        .ok_or("Неизвестный инструмент")?;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        let code = linux::install(tool.key)?;
        #[cfg(not(target_os = "linux"))]
        let code = if upgrade {
            winget(&["upgrade", "--id", tool.package])?
        } else {
            winget(&["install", "--id", tool.package, "--no-upgrade"])?
        };
        essentials::settle(tool.key);
        essentials::find_agents();
        if code == 0 {
            Ok(())
        } else {
            Err(winget_problem(code))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// https://github.com/microsoft/winget-cli/blob/master/doc/windows/package-manager/winget/returnCodes.md
fn winget_problem(code: u32) -> String {
    let reason = match code {
        0x8A15_0008 | 0x8A15_0107 => "нет связи с сервером загрузки. Проверьте интернет и повторите",
        0x8A15_0010 | 0x8A15_0113 => "для этого компьютера нет подходящего установщика",
        0x8A15_0011 => "скачанный файл не прошёл проверку. Повторите позже",
        0x8A15_002B | 0x8A15_004F | 0x8A15_0061 | 0x8A15_010D | 0x8A15_010E => {
            "программа уже установлена другим способом. Обновите её так же, как ставили"
        }
        0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111 => "программа сейчас работает. Закройте её и повторите",
        0x8A15_0102 => "Windows уже ставит другую программу. Дождитесь её и повторите",
        0x8A15_0105 => "на диске не хватает места",
        0x8A15_0109..=0x8A15_010B => "чтобы закончить, перезагрузите компьютер",
        0x8A15_010C => "установка отменена",
        0x8A15_010F => "установку запрещает политика этого компьютера",
        _ => "установщик не справился. Подтвердите запрос Windows на установку, проверьте интернет и повторите",
    };
    format!("WinGet 0x{code:08X}: {reason}.")
}
