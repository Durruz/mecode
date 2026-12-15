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

fn detected(tool: &Tool) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|p| {
        // Do not mistake Microsoft's Store shortcut for an installed interpreter.
        if !p.is_absolute() || (tool.key == "python" && p.ends_with("WindowsApps")) {
            return false;
        }
        p.join(tool.binary).is_file() && (tool.key != "dotnet" || p.join("sdk").is_dir())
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
                let installed = found.is_some() || detected(t);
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
#[tauri::command]
pub async fn setup_tool(key: String, upgrade: bool) -> Result<(), String> {
    let tool = TOOLS
        .iter()
        .find(|t| t.key == key)
        .ok_or("Неизвестный инструмент")?;
    let path = manager().ok_or("Не найден WinGet. Установите App Installer.")?;
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err("Дождитесь завершения установки".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = command(path);
        cmd.args([
            if upgrade { "upgrade" } else { "install" },
            "--id",
            tool.package,
            "--exact",
            "--source",
            "winget",
            "--disable-interactivity",
            "--accept-source-agreements",
            "--accept-package-agreements",
        ]);
        if !upgrade {
            cmd.arg("--no-upgrade");
        }
        let status = cmd.stdout(Stdio::null()).status();
        INSTALLING.store(false, Ordering::Release);
        let status = status.map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!(
                "WinGet: 0x{:08X}. Проверьте сеть и права установки.",
                status.code().unwrap_or(-1) as u32
            ))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn setup_release() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let curl = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Только для Windows")?)
            .join(r"System32\curl.exe");
        let response = command(curl).args([
            "-q", "--fail", "--silent", "--max-time", "12", "--max-filesize", "1048576",
            "https://api.github.com/repos/Durruz/mecode/releases/latest",
        ]).output().map_err(|e|e.to_string())?;
        let failed="GitHub не вернул данные о релизе. Проверьте подключение или откройте страницу релизов.";
        if !response.status.success() {return Err(failed.into());}
        let value:serde_json::Value=serde_json::from_slice(&response.stdout).map_err(|_|failed)?;
        let tag=value["tag_name"].as_str().ok_or(failed)?.trim_start_matches('v');
        if tag.split('.').count()!=3 || !tag.split('.').all(|v|v.parse::<u32>().is_ok()){return Err(failed.into());}
        Ok(tag.to_owned())
    }).await.map_err(|e|e.to_string())?
}
