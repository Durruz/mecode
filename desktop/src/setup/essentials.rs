//! Programs that Mecode features rely on: which copy runs, whether it is new enough, and installing it in one click.
use super::{catalogue, command, manager, version_for, winget_problem, Tool, TOOLS};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::mpsc,
    time::{Duration, Instant},
};

const WEBVIEW: Tool = Tool {
    key: "webview2",
    package: "Microsoft.EdgeWebView2Runtime",
    binary: "msedgewebview2.exe",
};

/// Key and the oldest version that works.
/// Node.js: Context Mode needs 24.15. Python: FreeHand needs 3.10. WebView2: see tauri.conf.json.
#[cfg(target_os = "linux")]
const ESSENTIALS: [(&str, &str); 4] = [
    ("git", ""), ("node", "24.15"), ("python", "3.10"), ("uv", ""),
];
#[cfg(not(target_os = "linux"))]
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
    #[cfg(target_os = "linux")]
    npm: bool,
    #[cfg(target_os = "linux")]
    packages: BTreeMap<&'static str, &'static str>,
    items: Vec<Essential>,
}
/// `Missing` with a version: Git works, but there is no Git Bash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

/// What will start, and what has to change in PATH for that. None: Windows finds this copy by itself.
type Choice = (Essential, Option<Detour>);

/// `folder` has to come before the folder of the copy that Windows would start. None: Windows finds nothing at all.
#[derive(Debug, PartialEq, Eq)]
struct Detour {
    folder: PathBuf,
    before: Option<PathBuf>,
}

fn essential(key: &str) -> Option<(&'static str, &'static str, &'static Tool)> {
    let (key, minimum) = *ESSENTIALS.iter().find(|(name, _)| *name == key)?;
    let tool = std::iter::once(&WEBVIEW).chain(TOOLS).find(|tool| tool.key == key)?;
    Some((key, minimum, tool))
}

/// A quick look at the programs themselves. WinGet takes seconds to answer and is not needed here.
/// `chosen`: programs that the user has installed from this window before.
#[tauri::command]
pub async fn setup_essentials(chosen: Vec<String>) -> Result<Essentials, String> {
    tauri::async_runtime::spawn_blocking(move || {
        refresh_path();
        find_agents();
        let choices = std::thread::scope(|scope| {
            ESSENTIALS
                .map(|(key, _)| {
                    let chosen = chosen.iter().any(|name| name == key);
                    scope.spawn(move || inspect(key, chosen))
                })
                .into_iter()
                .filter_map(|thread| thread.join().map_err(|_| "Проверка программ прервалась".to_owned()).transpose())
                .collect::<Result<Vec<_>, _>>()
        })?;
        let (items, detours): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        detours.into_iter().flatten().for_each(take);
        Ok(Essentials {
            winget: manager().is_some(),
            #[cfg(target_os = "linux")]
            npm: super::linux::npm().is_some(),
            #[cfg(target_os = "linux")]
            packages: ESSENTIALS.iter().filter_map(|(key, _)| Some((*key, super::linux::plan(key)?.package))).collect(),
            items
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Newer versions in WinGet, by key. The window asks for it after setup_essentials and does not wait for it.
#[tauri::command]
pub async fn setup_updates() -> Result<BTreeMap<&'static str, String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let Some(path) = manager() else { return Ok(BTreeMap::new()) };
        Ok(updates_in(&catalogue(path, Duration::from_secs(180))?))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn updates_in(catalogue: &str) -> BTreeMap<&'static str, String> {
    ESSENTIALS
        .iter()
        .filter_map(|(key, _)| {
            let (key, _, tool) = essential(key)?;
            Some((key, version_for(catalogue, tool.package)?.1?))
        })
        .collect()
}

/// Installs one program and reports what Mecode can actually start afterwards.
/// `upgrade`: the program already works, so the point is whether it became newer.
#[tauri::command]
pub async fn setup_essential(key: String, upgrade: bool) -> Result<Essential, String> {
    let (key, _, tool) = essential(&key).ok_or("Неизвестный инструмент")?;
    tauri::async_runtime::spawn_blocking(move || {
        let before = inspect(key, true).and_then(|(found, _)| found.version);
        // Without --no-upgrade the install command also replaces a version that is too old.
        #[cfg(target_os = "linux")]
        let code = super::linux::install(tool.key)?;
        #[cfg(not(target_os = "linux"))]
        let code = super::winget(&[if upgrade { "upgrade" } else { "install" }, "--id", tool.package])?;
        let found = settle(key).ok_or("Неизвестный инструмент")?;
        outcome(code, upgrade, before, found)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn outcome(code: u32, upgrade: bool, before: Option<String>, found: Essential) -> Result<Essential, String> {
    match (code, upgrade, &found.version) {
        (0, true, Some(version)) if before.as_ref() == Some(version) => Err(format!(
            "WinGet обновил другую копию, а Mecode запускает версию {version}. Обновите её так же, как ставили."
        )),
        (0, true, _) => Ok(found),
        (_, true, _) => Err(winget_problem(code)),
        // Some installers ask for a restart although the program already works.
        _ if found.state == State::Ready => Ok(found),
        // The last two mean that WinGet sees the program and has nothing to install.
        (0 | 0x8A15_002B | 0x8A15_0061, _, Some(version)) => Err(format!(
            "WinGet считает программу установленной, но Mecode находит только версию {version}. Перезагрузите компьютер. Если не поможет, удалите старую версию."
        )),
        (0 | 0x8A15_002B | 0x8A15_0061, _, None) => {
            Err("WinGet считает программу установленной, но она не запускается. Перезагрузите компьютер. Если не поможет, переустановите её.".into())
        }
        _ => Err(winget_problem(code)),
    }
}

/// After an installer: shows the new folders to Mecode and returns what will start now.
pub(super) fn settle(key: &str) -> Option<Essential> {
    refresh_path();
    let (found, detour) = inspect(key, true)?;
    detour.into_iter().for_each(take);
    Some(found)
}

fn inspect(key: &str, chosen: bool) -> Option<Choice> {
    let (key, minimum, tool) = essential(key)?;
    if key == WEBVIEW.key {
        let version = tauri::webview_version().ok();
        let state = if version.is_some() { State::Ready } else { State::Missing };
        let found = Essential { key, state, version: version.as_deref().and_then(version_in), minimum };
        return Some((judged(found), None));
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let nothing = Essential { key, state: State::Missing, version: None, minimum };
    let programs = std::env::split_paths(&path).filter(|p| p.is_absolute()).map(|p| p.join(tool.program()));
    if cfg!(target_os = "linux") {
        // Inspect exactly what the agent will run. Never reorder PATH on a GTK worker.
        let found = programs.into_iter().find(|p| super::executable(p))
            .and_then(|p| asked_version(&p).ok())
            .map(|version| judged(Essential { state: State::Ready, version, ..nothing.clone() }));
        return Some((found.unwrap_or(nothing), None));
    }
    let on_path = programs.collect();
    Some(choose(nothing, chosen, copies(on_path, usual_places(tool)), |program| {
        let version = asked_version(program)?;
        Ok((version, key != "git" || git_bash(program)))
    }))
}

/// Every copy on the computer in the order of preference. `true` marks the one Windows starts by itself.
/// The usual places matter for installers that leave PATH alone: Python without "Add to PATH", Git "from Git Bash only".
fn copies(on_path: Vec<PathBuf>, usual: Vec<PathBuf>) -> Vec<(PathBuf, bool)> {
    let there = |file: &PathBuf| file.is_absolute() && file.is_file();
    let first = on_path.iter().find(|file| there(file)).cloned();
    let mut seen = HashSet::new();
    on_path
        .into_iter()
        .chain(usual)
        .filter(|file| there(file) && seen.insert(file.to_string_lossy().to_lowercase()))
        .map(|file| {
            let default = first.as_ref() == Some(&file);
            (file, default)
        })
        .collect()
}

/// The first copy that runs decides, even an old one: it may stand first on purpose, for example through nvm.
/// `chosen`: the user asked Mecode for this program, so a copy that is new enough wins.
/// `ask` returns the version and whether the copy is complete. Err: it does not start, like the shortcut to the Store.
fn choose(
    nothing: Essential,
    chosen: bool,
    copies: Vec<(PathBuf, bool)>,
    ask: impl Fn(&Path) -> Result<(Option<String>, bool), String>,
) -> Choice {
    let folder = |program: &Path| program.parent().map(Path::to_owned);
    let before = copies.iter().find(|(_, default)| *default).and_then(|(program, _)| folder(program));
    let mut spare = None;
    let mut incomplete = nothing.clone();
    for (program, default) in copies {
        let Ok((version, complete)) = ask(&program) else { continue };
        if !complete {
            incomplete.version = incomplete.version.or(version);
            continue;
        }
        let found = judged(Essential { state: State::Ready, version, ..nothing.clone() });
        let detour = if default { None } else { folder(&program).map(|folder| Detour { folder, before: before.clone() }) };
        if found.state == State::Ready || !chosen {
            return (found, detour);
        }
        spare.get_or_insert((found, detour));
    }
    spare.unwrap_or((incomplete, None))
}

fn judged(mut found: Essential) -> Essential {
    if found.version.as_ref().is_some_and(|version| numbers(version) < numbers(found.minimum)) {
        found.state = State::Old;
    }
    found
}

fn numbers(version: &str) -> Vec<u32> {
    version.split('.').map_while(|part| part.parse().ok()).collect()
}

/// "git version 2.56.0.windows.3", "v26.13.0" and "uv 0.13.6 (329bf9448 …)" all name one version.
/// WinGet calls that Git 2.56.0.3.
fn version_in(output: &str) -> Option<String> {
    output.replace(".windows.", ".").split_whitespace().find_map(|word| {
        let parts = numbers(word.trim_start_matches('v'));
        (parts.len() > 1).then(|| parts.iter().map(u32::to_string).collect::<Vec<_>>().join("."))
    })
}

/// Err: the program does not start. Ok(None): it is there but slow to answer, for example under an antivirus scan.
pub(super) fn asked_version(program: &Path) -> Result<Option<String>, String> {
    asked_version_within(program, Duration::from_secs(8))
}

fn asked_version_within(program: &Path, limit: Duration) -> Result<Option<String>, String> {
    let mut child = command(program.to_owned())
        .arg("--version")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = child.stdout.take().ok_or("Нет вывода программы")?;
    let (sender, answer) = mpsc::channel();
    // The pipe can outlive the program when it leaves a child behind, so reading must not hold the check.
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = pipe.read_to_end(&mut text);
        let _ = sender.send(String::from_utf8_lossy(&text).into_owned());
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err(status.to_string());
            }
            let text = answer.recv_timeout(limit.saturating_sub(start.elapsed())).unwrap_or_default();
            return Ok(version_in(&text));
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn under(variable: &str, tail: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(|root| PathBuf::from(root).join(tail))
}

/// The same places as `bash()` in freehand/runtime/windows.py. System32\\bash.exe belongs to WSL.
fn git_bash(git: &Path) -> bool {
    let beside = git.parent().and_then(Path::parent).map(|root| root.join(r"bin\bash.exe"));
    let known = ["ProgramW6432", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .flat_map(|root| [under(root, r"Git\bin\bash.exe"), under(root, r"Programs\Git\bin\bash.exe")]);
    known.chain([beside]).flatten().any(|file| file.is_file())
}

fn usual_places(tool: &Tool) -> Vec<PathBuf> {
    let folders = match tool.key {
        "git" => vec![under("ProgramFiles", r"Git\cmd"), under("LOCALAPPDATA", r"Programs\Git\cmd")],
        "node" => vec![under("ProgramFiles", "nodejs")],
        "uv" => vec![under("USERPROFILE", r".local\bin"), under("LOCALAPPDATA", r"Microsoft\WinGet\Links")],
        "python" => [under("LOCALAPPDATA", r"Programs\Python"), under("ProgramFiles", "")]
            .into_iter()
            .flatten()
            .flat_map(|root| pythons(&root))
            .map(Some)
            .collect(),
        _ => Vec::new(),
    };
    folders.into_iter().flatten().map(|folder| folder.join(tool.binary)).collect()
}

/// python.org names the folders Python39, Python312 and so on. The newest goes first.
fn pythons(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<(u32, PathBuf)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.file_name().to_str()?.strip_prefix("Python3")?.parse().ok()?, entry.path())))
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, folder)| folder).collect()
}

/// Mecode keeps the PATH it was started with, so a program installed later stays invisible to it and to the agents.
/// New folders go to the end: the order may be set on purpose, for example by a virtual environment.
pub(super) fn refresh_path() {
    if !cfg!(windows) { return; }
    set_path(|current| joined(current, saved_path()));
}

/// Claude Code and Codex may be installed outside PATH. The Codex app brings its own CLI: it signs in and answers
/// like a separate one. Such a folder goes to the end of PATH, so a copy chosen by the user always wins.
pub(super) fn find_agents() {
    if !cfg!(windows) { return; }
    let on_path = |name: &str| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .any(|folder| ["exe", "cmd"].iter().any(|kind| folder.join(name).with_extension(kind).is_file()))
    };
    let links = || under("LOCALAPPDATA", r"Microsoft\WinGet\Links\");
    let npm = || under("APPDATA", "npm");
    let places = [
        ("claude", vec![under("USERPROFILE", r".local\bin"), links(), npm()]),
        ("codex", vec![links(), npm(), codex_app()]),
    ];
    for (name, folders) in places.into_iter().filter(|(name, _)| !on_path(name)) {
        let found = folders.into_iter().flatten().find(|folder| {
            // npm leaves a script instead of a program: there is nothing to start directly.
            folder.join(name).with_extension("cmd").is_file() || asked_version(&folder.join(name).with_extension("exe")).is_ok()
        });
        if let Some(folder) = found {
            set_path(|current| joined(current, vec![folder]));
        }
    }
}

/// The folder with codex.exe inside the Codex app from the Microsoft Store.
fn codex_app() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        let packages = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages")
            .ok()?;
        let newest = packages
            .enum_keys()
            .flatten()
            .filter(|name| name.starts_with("OpenAI.Codex_"))
            .max_by_key(|name| numbers(name.split('_').nth(1).unwrap_or_default()))?;
        let root: String = packages.open_subkey(newest).ok()?.get_value("PackageRootFolder").ok()?;
        Some(PathBuf::from(root).join(r"app\resources"))
    }
    #[cfg(not(windows))]
    None
}

fn take(detour: Detour) {
    set_path(|current| rerouted(current, detour));
}

/// Moves one folder. Everything else keeps its order: the user or a virtual environment may rely on it.
fn rerouted(mut path: Vec<PathBuf>, Detour { folder, before }: Detour) -> Vec<PathBuf> {
    path.retain(|known| !same(known, &folder));
    let place = before.and_then(|before| path.iter().position(|known| same(known, &before))).unwrap_or(path.len());
    path.insert(place, folder);
    path
}

fn same(one: &Path, other: &Path) -> bool {
    let name = |path: &Path| path.to_string_lossy().trim_end_matches('\\').to_lowercase();
    name(one) == name(other)
}

/// Only for Mecode and what it starts. PATH of Windows stays as it is.
fn set_path(change: impl FnOnce(Vec<PathBuf>) -> Vec<PathBuf>) {
    let before = std::env::var_os("PATH").unwrap_or_default();
    let current: Vec<PathBuf> = std::env::split_paths(&before).collect();
    let after = change(current.clone());
    if after != current {
        if let Ok(path) = std::env::join_paths(after) {
            std::env::set_var("PATH", path);
        }
    }
}

fn joined(first: Vec<PathBuf>, second: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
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
#[cfg(any(windows, test))]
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

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_essentials_use_native_executables() {
        use std::os::unix::fs::PermissionsExt;
        assert!(essential("webview2").is_none());
        assert_eq!(essential("python").unwrap().2.program(), "python3");
        assert_eq!(essential("git").unwrap().2.program(), "git");
        assert!(manager().is_none());
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(!super::super::executable(file.path()));
        std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(super::super::executable(file.path()));
    }

    fn found(state: State, version: Option<&str>) -> Essential {
        Essential { key: "node", state, version: version.map(str::to_owned), minimum: "24.15" }
    }

    #[test]
    fn versions_are_read_from_real_answers_and_compared_by_number() {
        for (answer, version) in [
            ("git version 2.56.0.windows.3", "2.56.0.3"),
            ("v26.13.0\r\n", "26.13.0"),
            ("Python 3.12.10", "3.12.10"),
            ("uv 0.13.6 (329bf9448 2026-10-26 x86_64-pc-windows-msvc)", "0.13.6"),
            ("159.0.4402.72", "159.0.4402.72"),
        ] {
            assert_eq!(version_in(answer).as_deref(), Some(version));
        }
        assert_eq!(version_in("Python was not found; run without arguments"), None);
        let state = |minimum, version| judged(Essential { minimum, ..found(State::Ready, version) }).state;
        assert_eq!(state("24.15", Some("24.9.0")), State::Old);
        assert_eq!(state("24.15", Some("24.15.0")), State::Ready);
        assert_eq!(state("3.10", Some("3.9.13")), State::Old);
        assert_eq!(state("", Some("0.1.0")), State::Ready);
        assert_eq!(state("24.15", None), State::Ready, "медленный ответ не значит, что программы нет");
    }

    /// Copies are "folder=answer". The first one is what Windows starts by itself.
    fn pick(chosen: bool, copies: &[&str]) -> (State, Option<String>, Option<Detour>) {
        let answers: BTreeMap<PathBuf, &str> =
            copies.iter().map(|copy| copy.split_once('=').unwrap()).map(|(folder, answer)| (Path::new(folder).join("node.exe"), answer)).collect();
        let order = copies.iter().enumerate().map(|(index, copy)| (Path::new(copy.split_once('=').unwrap().0).join("node.exe"), index == 0));
        let (found, detour) = choose(found(State::Missing, None), chosen, order.collect(), |program| match answers[program] {
            "broken" => Err("код 9009".into()),
            "slow" => Ok((None, true)),
            answer => Ok((version_in(answer), !answer.ends_with("without bash"))),
        });
        (found.state, found.version, detour)
    }

    #[test]
    fn the_copy_windows_starts_is_respected_unless_it_is_broken_or_the_user_asked_for_a_newer_one() {
        let version = |text: &str| Some(text.to_owned());
        let first = |folder: &str, before: &str| Some(Detour { folder: folder.into(), before: Some(before.into()) });
        assert_eq!(pick(false, &["system=26.1.0", "nvm=22.0.0"]), (State::Ready, version("26.1.0"), None));
        // An old version chosen through nvm stays old until the user asks for a newer one.
        assert_eq!(pick(false, &["nvm=22.0.0", "system=26.1.0"]), (State::Old, version("22.0.0"), None));
        assert_eq!(pick(true, &["nvm=22.0.0", "system=26.1.0"]), (State::Ready, version("26.1.0"), first("system", "nvm")));
        assert_eq!(pick(true, &["nvm=22.0.0", "other=20.0.0"]), (State::Old, version("22.0.0"), None));
        // The shortcut to Microsoft Store comes first but does not start.
        assert_eq!(pick(false, &["store=broken", "python=26.0.0"]), (State::Ready, version("26.0.0"), first("python", "store")));
        assert_eq!(pick(false, &["store=broken"]), (State::Missing, None, None));
        assert_eq!(pick(false, &["busy=slow"]), (State::Ready, None, None));
        assert_eq!(pick(false, &["scoop=2.50.0 without bash"]), (State::Missing, version("2.50.0"), None));
        assert_eq!(pick(false, &["scoop=2.50.0 without bash", "git=26.0.0"]), (State::Ready, version("26.0.0"), first("git", "scoop")));
        assert_eq!(pick(false, &[]), (State::Missing, None, None));
    }

    #[test]
    fn copies_follow_path_and_then_the_usual_places() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let place = |name: &str| dir.path().join(name).join("tool.exe");
        for name in ["second", "usual"] {
            std::fs::create_dir_all(dir.path().join(name))?;
            std::fs::write(place(name), "")?;
        }
        let shouted = PathBuf::from(place("second").to_string_lossy().to_uppercase());
        let on_path = vec![place("absent"), PathBuf::from("relative/tool.exe"), place("second"), shouted];
        assert_eq!(copies(on_path, vec![place("usual"), place("second")]), [(place("second"), true), (place("usual"), false)]);
        assert_eq!(copies(Vec::new(), vec![place("usual")]), [(place("usual"), false)], "вне PATH Windows его не найдёт");

        for name in ["Python39", "Python312", "Python313-32", "Python310", "Other"] {
            std::fs::create_dir_all(dir.path().join(name))?;
        }
        let names = pythons(dir.path()).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names, ["Python312", "Python310", "Python39"]);
        Ok(())
    }

    #[test]
    fn the_answer_after_an_installer_says_what_really_happened() {
        let ready = found(State::Ready, Some("26.15.1"));
        let result = |code, upgrade, before: &str, after: &Essential| outcome(code, upgrade, Some(before.into()), after.clone());
        assert_eq!(result(0, false, "22.0.0", &ready), Ok(ready.clone()));
        assert_eq!(result(0x8A15_0109, false, "22.0.0", &ready), Ok(ready.clone()), "работает и без перезагрузки");
        assert_eq!(result(0, true, "26.13.0", &ready), Ok(ready.clone()));
        let text = |code, upgrade, after: &Essential| result(code, upgrade, "26.15.1", after).unwrap_err();
        assert!(text(0, true, &ready).contains("другую копию"));
        assert!(text(0x8A15_002B, true, &ready).contains("так же, как ставили"));
        assert!(text(0x8A15_0111, true, &ready).contains("Закройте её"));
        let old = found(State::Old, Some("22.0.0"));
        assert!(text(0x8A15_002B, false, &old).contains("только версию 22.0.0"));
        assert!(text(0x8A15_002B, false, &found(State::Missing, None)).contains("не запускается"));
        assert!(text(0x8A15_0107, false, &old).contains("интернет"));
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
        assert_eq!(joined(current, saved), list(&[r"C:\venv", r"C:\Old\", r"C:\New"]));
        // A working Python goes right before the shortcut to the Store, everything else stays where it was.
        let path = list(&[r"C:\venv", r"C:\WindowsApps\", r"C:\nvm", r"C:\Python312"]);
        let detour = |before: Option<&str>| Detour { folder: r"C:\python312\".into(), before: before.map(PathBuf::from) };
        assert_eq!(rerouted(path.clone(), detour(Some(r"c:\windowsapps"))), list(&[r"C:\venv", r"C:\python312\", r"C:\WindowsApps\", r"C:\nvm"]));
        assert_eq!(rerouted(list(&[r"C:\venv"]), detour(None)), list(&[r"C:\venv", r"C:\python312\"]));
        let windows = std::env::var("SystemRoot").unwrap_or_default();
        if !windows.is_empty() {
            assert_eq!(expanded(r"%SystemRoot%\system32;100%;%NO_SUCH_NAME%\x"), format!(r"{windows}\system32;100%;%NO_SUCH_NAME%\x"));
        }
    }

    #[test]
    fn every_essential_has_a_fixed_package() {
        for (key, _) in ESSENTIALS {
            assert!(essential(key).is_some_and(|(_, _, tool)| tool.package.contains('.')), "{key}");
        }
        assert!(tauri::async_runtime::block_on(setup_essential("Evil.Package".into(), false)).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_program_is_asked_for_its_version_without_hanging() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let script = |name: &str, body: &str| {
            let file = dir.path().join(name);
            std::fs::write(&file, body).map(|_| file)
        };
        assert_eq!(asked_version(&script("good.cmd", "@echo v24.15.0")?), Ok(Some("24.15.0".into())));
        assert!(asked_version(&script("broken.cmd", "@exit /b 9009")?).is_err());
        assert!(asked_version(&dir.path().join("absent.exe")).is_err());
        // The program ends at once, but its child keeps the output open for four more seconds.
        let start = Instant::now();
        let shim = script("shim.cmd", "@start /b ping -n 5 127.0.0.1")?;
        assert_eq!(asked_version_within(&shim, Duration::from_secs(1)), Ok(None));
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
        Ok(())
    }
}
