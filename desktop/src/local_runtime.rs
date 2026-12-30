//! Installed local runtimes. Discovery never executes files. Only a user action starts a process.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

#[cfg(windows)]
mod platform;

/// Ties a child to Mecode: Windows ends it when the returned handle closes.
#[cfg(windows)]
pub(crate) fn attach(child: &Child) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    platform::attach(child)
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Llama,
    Ollama,
    Lmstudio,
    Vllm,
    Comfy,
    Whisper,
}
use Kind::*;
const KINDS: [Kind; 6] = [Llama, Ollama, Lmstudio, Vllm, Comfy, Whisper];
impl Kind {
    fn binary(self) -> &'static str {
        if cfg!(target_os = "linux") {
            return match self {
                Llama => "llama-server",
                Ollama => "ollama",
                Lmstudio => "lms",
                Vllm => "vllm",
                Comfy => "python3",
                Whisper => "whisper-server",
            };
        }
        match self {
            Llama => "llama-server.exe",
            Ollama => "ollama.exe",
            Lmstudio => "lms.exe",
            Vllm => "vllm.exe",
            Comfy => "python.exe",
            Whisper => "whisper-server.exe",
        }
    }
}
fn is_local(path: &Path) -> bool {
    let s = path.to_string_lossy();
    path.is_absolute() && !s.starts_with(r"\\") && !s.starts_with("//")
}
fn allowed(path: &Path, kind: Kind) -> bool {
    is_local(path)
        && path
            .file_name()
            .is_some_and(|s| {
                if cfg!(target_os = "linux") {
                    s == kind.binary() || (kind == Comfy && s == "python")
                } else {
                    s.eq_ignore_ascii_case(kind.binary())
                }
            })
        && crate::setup::executable(path)
}

#[derive(Default, Serialize)]
struct Inventory {
    programs: BTreeMap<Kind, BTreeSet<PathBuf>>,
    models: BTreeMap<PathBuf, u64>,
    scripts: BTreeSet<PathBuf>,
}
fn directory(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_dir() && !meta.is_symlink()
}
impl Inventory {
    fn find(&mut self, root: &Path, depth: u8, left: &mut usize) {
        if *left == 0 || !is_local(root) || !fs::symlink_metadata(root).is_ok_and(|m| directory(&m))
        {
            return;
        }
        let Ok(entries) = fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            if *left == 0 {
                return;
            }
            *left -= 1;
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if directory(&meta) {
                if depth > 0
                    && !matches!(
                        entry.file_name().to_str(),
                        Some(
                            ".git"
                                | ".cache"
                                | "node_modules"
                                | "lib"
                                | "Lib"
                                | "site-packages"
                                | "custom_nodes"
                                | "output"
                                | "input"
                                | "temp"
                        )
                    )
                {
                    self.find(&path, depth - 1, left);
                }
                continue;
            }
            if !meta.is_file() && !(cfg!(target_os = "linux") && meta.is_symlink() && path.is_file()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name == "main.py" && root.join("comfy").is_dir() {
                self.scripts.insert(path);
                continue;
            }
            if let Some(&kind) = KINDS.iter().find(|&&k| allowed(&path, k)) {
                if kind != Comfy
                    || root.file_name().is_some_and(|s| {
                        s.eq_ignore_ascii_case("python_embeded")
                            || s.eq_ignore_ascii_case("Scripts")
                            || (cfg!(target_os = "linux") && s == "bin")
                    })
                {
                    self.programs.entry(kind).or_default().insert(path);
                }
            } else if self.models.len() < 512
                && ((name.ends_with(".gguf")
                    && !name.starts_with("mmproj")
                    && !name.starts_with("mtp-"))
                    || name.ends_with(".safetensors")
                    || (name.starts_with("ggml") && name.ends_with(".bin"))
                    || name == "config.json" && root.join("tokenizer.json").exists())
            {
                self.models.insert(path, meta.len());
            }
        }
    }
}

fn inventory() -> Inventory {
    let mut list = Inventory::default();
    let mut roots = vec![];
    for var in [
        if cfg!(target_os = "linux") { "HOME" } else { "USERPROFILE" },
        "LOCALAPPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ] {
        if let Some(dir) = env::var_os(var).map(PathBuf::from) {
            for sub in [
                ".lmstudio/bin",
                ".lmstudio/models",
                ".cache/lm-studio/models",
                ".cache/huggingface/hub",
                "Programs/Ollama",
                "Programs/LM Studio",
                "Programs/ComfyUI",
                "Documents/ComfyUI",
                "Desktop/ComfyUI_windows_portable",
                "Downloads/ComfyUI_windows_portable",
                "AppData/Local/Programs/Python",
            ] {
                roots.push(dir.join(sub));
            }
            for sub in [
                "llama-cpp",
                "llama.cpp",
                "Ollama",
                "whisper.cpp",
                "whisper-cpp",
                "whisper",
                "ComfyUI",
                "ComfyUI_windows_portable",
                "vllm",
                "LLM",
                "models",
            ] {
                roots.push(dir.join(sub));
            }
        }
    }
    #[cfg(windows)]
    for base in [r"C:\", r"D:\"] {
        for sub in [
            "llama-cpp",
            "llama.cpp",
            "LLM",
            "models",
            "vllm",
            "whisper.cpp",
            "whisper-cpp",
            "whisper",
            "ComfyUI",
            "ComfyUI_windows_portable",
            "AI/ComfyUI",
            "AI/ComfyUI_windows_portable",
        ] {
            roots.push(Path::new(base).join(sub));
        }
    }
    let mut budget = 30000;
    for root in roots {
        let mut left = budget.min(4500);
        let start = left;
        list.find(&root, 4, &mut left);
        budget -= start - left;
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths).take(150) {
            for kind in KINDS {
                let path = dir.join(kind.binary());
                if kind != Comfy && allowed(&path, kind) {
                    list.programs.entry(kind).or_default().insert(path);
                }
            }
        }
    }
    list
}

fn services_only(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "services" {
        return Err("Откройте окно локальных сервисов".into());
    }
    Ok(())
}
#[tauri::command]
pub async fn runtime_inventory(window: tauri::WebviewWindow) -> Result<Value, String> {
    services_only(&window)?;
    tauri::async_runtime::spawn_blocking(|| json!(inventory()))
        .await
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn runtime_pick(
    window: tauri::WebviewWindow,
    field: String,
) -> Result<Option<PathBuf>, String> {
    services_only(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = window.dialog().file();
        let file = match field.as_str() {
            "program" if cfg!(target_os = "linux") => dialog,
            "program" => dialog.add_filter(mecode_core::words::say("Программа", "Program"), &["exe"]),
            "script" => dialog.add_filter("ComfyUI", &["py"]),
            "model" => dialog.add_filter(mecode_core::words::say("Модель", "Model"), &["gguf", "bin", "json", "safetensors"]),
            _ => return Err("Неизвестный тип файла".to_owned()),
        }
        .blocking_pick_file();
        file.map(|p| {
            p.into_path()
                .map_err(|_| "Выберите файл на этом компьютере".to_owned())
        })
        .transpose()
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    kind: Kind,
    program: PathBuf,
    port: u16,
    model: PathBuf,
    script: PathBuf,
    context: u32,
    layers: u16,
    threads: u8,
    gpu: u8,
}

fn validate_model(path: &Path, kind: Kind) -> Result<(), String> {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if is_local(path)
        && path.is_file()
        && match kind {
            Llama => ext == "gguf" && !name.starts_with("mmproj"),
            Whisper => ext == "bin",
            Vllm => name == "config.json" || ext == "gguf",
            _ => false,
        }
    {
        Ok(())
    } else {
        Err("Укажите существующую локальную модель нужного формата".into())
    }
}
fn command(spec: &Spec) -> Result<Command, String> {
    let kind = spec.kind;
    if !allowed(&spec.program, kind) {
        return Err(format!("Выберите установленный {}", kind.binary()));
    }
    if spec.port < 1024
        || !(512..=262144).contains(&spec.context)
        || spec.layers > 999
        || !(1..=64).contains(&spec.threads)
        || !(10..=95).contains(&spec.gpu)
    {
        return Err("Проверьте порт, размер контекста и параметры GPU".into());
    }
    let mut cmd = Command::new(&spec.program);
    cmd.current_dir(spec.program.parent().ok_or("Недопустимый путь")?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_remove("NODE_OPTIONS")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONHOME");
    for key in [
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "MECODE_FREEHAND_API_KEY",
        "HF_TOKEN",
    ] {
        cmd.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let port = spec.port.to_string();
    let host = "127.0.0.1";
    match kind {
        Llama => {
            validate_model(&spec.model, kind)?;
            cmd.arg("-m").arg(&spec.model).args([
                "--host",
                host,
                "--port",
                &port,
                "-c",
                &spec.context.to_string(),
                "-ngl",
                &spec.layers.to_string(),
                "-t",
                &spec.threads.to_string(),
                "-tb",
                &spec.threads.to_string(),
                "-np",
                "1",
            ]);
        }
        Ollama => {
            cmd.arg("serve")
                .env("OLLAMA_HOST", format!("{host}:{port}"))
                .env("OLLAMA_CONTEXT_LENGTH", spec.context.to_string())
                .env("OLLAMA_NUM_PARALLEL", "1")
                .env("OLLAMA_NO_CLOUD", "1");
        }
        Lmstudio => {
            cmd.args(["server", "start", "--port", &port, "--bind", host]);
        }
        Vllm => {
            validate_model(&spec.model, kind)?;
            let path = if spec
                .model
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                spec.model.parent().ok_or("Проверьте модель")?
            } else {
                &spec.model
            };
            cmd.env("HF_HUB_OFFLINE", "1")
                .env("TRANSFORMERS_OFFLINE", "1")
                .arg("serve")
                .arg(path)
                .args([
                    "--host",
                    host,
                    "--port",
                    &port,
                    "--max-model-len",
                    &spec.context.to_string(),
                    "--gpu-memory-utilization",
                    &(spec.gpu as f64 / 100.0).to_string(),
                ]);
        }
        Comfy => {
            let root = spec.script.parent().ok_or("Выберите main.py")?;
            if !is_local(&spec.script)
                || spec.script.file_name().is_none_or(|s| s != "main.py")
                || !spec.script.is_file()
                || !root.join("comfy").is_dir()
            {
                return Err("Нужен main.py из папки ComfyUI".into());
            }
            cmd.current_dir(root)
                .env("HF_HUB_OFFLINE", "1")
                .arg("-s")
                .arg(&spec.script)
                .args(["--listen", host, "--port", &port, "--disable-auto-launch"]);
        }
        Whisper => {
            validate_model(&spec.model, kind)?;
            cmd.arg("-m").arg(&spec.model).args([
                "--host",
                host,
                "--port",
                &port,
                "-t",
                &spec.threads.to_string(),
            ]);
            if spec.layers == 0 {
                cmd.arg("--no-gpu");
            }
        }
    }
    Ok(cmd)
}

struct Managed {
    spec: Spec,
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(target_os = "linux")]
    tree: Option<mecode_core::process::ProcessTree>,
    log: Arc<Mutex<String>>,
}
impl Managed {
    fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
    fn stop(&mut self) -> Result<(), String> {
        if let Some(child) = &mut self.child {
            #[cfg(windows)]
            drop(self.job.take());
            #[cfg(target_os = "linux")]
            drop(self.tree.take());
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            child.wait().map_err(|e| e.to_string())?;
        } else if self.spec.kind == Lmstudio {
            let status = lms_status(&self.spec)?;
            if status == Some(self.spec.port) {
                lms_call(&self.spec, &["server", "stop"])?;
            }
        }
        Ok(())
    }
}

// LM Studio's CLI controls its own daemon. Never terminate the GUI or an unrelated listener.
fn lms_call(spec: &Spec, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new(&spec.program);
    cmd.env_remove("NODE_OPTIONS")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    for _ in 0..200 {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return child
                    .wait_with_output()
                    .map(|o| o.stdout)
                    .map_err(|e| e.to_string());
            }
            return Err("lms не выполнил команду. Проверьте запуск LM Studio и версию CLI.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("Тайм-аут lms".into())
}
fn lms_status(spec: &Spec) -> Result<Option<u16>, String> {
    let data = lms_call(spec, &["server", "status", "--json"])?;
    let val: Value = serde_json::from_slice(&data).map_err(|_| "lms не вернул статус JSON")?;
    if val["running"] == false || val["status"] == "stopped" {
        return Ok(None);
    }
    val["port"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .map(Some)
        .ok_or_else(|| "Неизвестный статус lms".into())
}

fn start(spec: Spec, mut cmd: Command) -> Result<Managed, String> {
    use std::io::Read;
    let lock = TcpListener::bind((Ipv4Addr::LOCALHOST, spec.port))
        .map_err(|_| "Порт занят или недоступен. Выберите другой порт.")?;
    let log = Arc::new(Mutex::new(String::new()));
    let mut entry = Managed {
        spec,
        child: None,
        #[cfg(windows)]
        job: None,
        #[cfg(target_os = "linux")]
        tree: None,
        log: log.clone(),
    };
    drop(lock);
    if entry.spec.kind == Lmstudio {
        if lms_status(&entry.spec)?.is_some() {
            return Err("Сервер LM Studio уже включён вне Mecode".into());
        }
        let args: Vec<_> = cmd
            .get_args()
            .map(|s| s.to_string_lossy().to_string())
            .collect();
        lms_call(
            &entry.spec,
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
        )?;
        return Ok(entry);
    }
    cmd.stderr(Stdio::piped());
    #[cfg(target_os = "linux")]
    let mut child = {
        let (child, tree) = mecode_core::process::ProcessTree::spawn(&mut cmd)
            .map_err(|e| format!("Ошибка запуска: {e}"))?;
        entry.tree = Some(tree);
        child
    };
    #[cfg(not(target_os = "linux"))]
    let mut child = cmd.spawn()
        .map_err(|e| format!("Ошибка запуска: {e}"))?;
    #[cfg(windows)]
    {
        match platform::attach(&child) {
            Ok(job) => entry.job = Some(job),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Не удалось изолировать процесс: {e}"));
            }
        }
    }
    if let Some(mut pipe) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut buf = [0; 2048];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut tail) = log.lock() {
                    tail.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if tail.len() > 4096 {
                        let i = tail
                            .char_indices()
                            .find(|(i, _)| *i >= tail.len() - 2048)
                            .map(|p| p.0)
                            .unwrap_or(0);
                        tail.drain(..i);
                    }
                }
            }
        });
    }
    entry.child = Some(child);
    Ok(entry)
}

#[derive(Default)]
struct Pool {
    live: BTreeMap<Kind, Managed>,
    errors: BTreeMap<Kind, String>,
    closed: bool,
}
impl Pool {
    fn reap(&mut self) {
        self.live.retain(|kind, m| {
            if let Some(status) = m.child.as_mut().and_then(|c| c.try_wait().ok().flatten()) {
                let tail = m.log.lock().map(|s| s.clone()).unwrap_or_default();
                self.errors
                    .insert(*kind, format!("Процесс завершился ({status}). {tail}"));
                return false;
            }
            true
        });
    }
    fn manage(&mut self, action: &str, spec: Spec) -> Result<(), String> {
        self.reap();
        let kind = spec.kind;
        if self.closed {
            return Err("Mecode закрывается".into());
        }
        let cmd = match action {
            "start" | "restart" => Some(command(&spec)?),
            "stop" => None,
            _ => return Err("Неизвестное действие".into()),
        };
        if action == "start" && self.live.contains_key(&kind) {
            return Err("Сервис уже запущен через Mecode".into());
        }
        if action != "start" {
            let current = self
                .live
                .get_mut(&kind)
                .ok_or("Mecode не запускал этот процесс")?;
            if action == "restart" && current.spec.port != spec.port {
                TcpListener::bind((Ipv4Addr::LOCALHOST, spec.port))
                    .map_err(|_| "Новый порт недоступен")?;
            }
            current.stop()?;
            self.live.remove(&kind);
        }
        if let Some(cmd) = cmd {
            self.live.insert(kind, start(spec, cmd)?);
        }
        self.errors.remove(&kind);
        Ok(())
    }
}
#[derive(Default)]
pub struct Servers(Arc<Mutex<Pool>>);
impl Servers {
    pub(crate) fn update_guard(&self) -> Result<impl Drop + '_, String> {
        let mut pool = self.0.try_lock().map_err(|_| "Локальные сервисы заняты")?;
        pool.reap();
        if pool.live.values().any(|entry| entry.child.is_some()) {
            return Err("Остановите локальные сервисы, запущенные в Mecode".into());
        }
        Ok(pool)
    }

    pub fn shutdown(&self) {
        if let Ok(mut p) = self.0.lock() {
            p.closed = true;
            for m in p.live.values_mut() {
                if m.child.is_some() {
                    let _ = m.stop();
                }
            }
            p.live.clear();
        }
    }
}

#[tauri::command]
pub async fn runtime_manage(
    window: tauri::WebviewWindow,
    servers: State<'_, Servers>,
    action: String,
    spec: Spec,
) -> Result<(), String> {
    services_only(&window)?;
    let state = servers.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        state
            .lock()
            .map_err(|_| "Ошибка диспетчера")?
            .manage(&action, spec)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(target_os = "linux")]
fn linux_video_memory() -> BTreeMap<u32, u64> {
    let mut used = BTreeMap::new();
    if let Ok(result) = Command::new("/usr/bin/nvidia-smi")
        .args(["--query-compute-apps=pid,used_memory", "--format=csv,noheader,nounits"])
        .output()
    {
        for line in String::from_utf8_lossy(&result.stdout).lines() {
            if let Some((pid, mb)) = line.split_once(',') {
                if let (Ok(pid), Ok(mb)) = (pid.trim().parse::<u32>(), mb.trim().parse::<u64>()) {
                    *used.entry(pid).or_default() += mb * 1024 * 1024;
                }
            }
        }
    }
    used
}

fn inspect_servers(state: Arc<Mutex<Pool>>, ports: BTreeMap<Kind, u16>) -> Result<Value, String> {
    let mut entries = BTreeMap::new();
    {
        let mut p = state.lock().map_err(|_| "Ошибка диспетчера")?;
        p.reap();
        for (kind, port) in ports {
            let m = p.live.get(&kind);
            let actual = m.map(|m| m.spec.port).unwrap_or(port);
            entries.insert(kind,json!({"spec":m.map(|m|&m.spec),"pid":m.and_then(Managed::pid),"port":actual,"error":p.errors.get(&kind)}));
        }
    }
    #[cfg(windows)]
    let used = if entries.values().any(|e| e["pid"].is_number()) {
        platform::video_memory()
    } else {
        BTreeMap::new()
    };
    #[cfg(target_os = "linux")]
    let used = if entries.values().any(|e| e["pid"].is_number()) {
        linux_video_memory()
    } else {
        BTreeMap::new()
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let used = BTreeMap::<u32, u64>::new();
    for entry in entries.values_mut() {
        let port = entry["port"].as_u64().unwrap_or(0) as u16;
        entry["listening"] = json!(
            port >= 1024
                && TcpStream::connect_timeout(
                    &(Ipv4Addr::LOCALHOST, port).into(),
                    Duration::from_millis(70)
                )
                .is_ok()
        );
        if let Some(pid) = entry["pid"].as_u64() {
            entry["vram"] = json!(used.get(&(pid as u32)));
        }
    }
    Ok::<_, String>(json!(entries))
}

// The main window receives names only. Process details remain in Services.
#[tauri::command]
pub async fn runtime_overview(
    window: tauri::WebviewWindow,
    servers: State<'_, Servers>,
    ports: BTreeMap<Kind, u16>,
) -> Result<Vec<Kind>, String> {
    if window.label() != "main" {
        return Err("Только для главного окна".into());
    }
    let state = servers.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let status = inspect_servers(state, ports)?;
        Ok(KINDS.into_iter().filter(|kind| {
            serde_json::to_value(kind).ok().and_then(|key| {
                status.get(key.as_str()?)?.get("listening")?.as_bool()
            }) == Some(true)
        }).collect())
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn runtime_status(
    window: tauri::WebviewWindow,
    servers: State<'_, Servers>,
    ports: BTreeMap<Kind, u16>,
) -> Result<Value, String> {
    services_only(&window)?;
    let state = servers.0.clone();
    let mut result = tauri::async_runtime::spawn_blocking(move || inspect_servers(state, ports))
        .await
        .map_err(|e| e.to_string())??;
    if result["ollama"]["listening"] == true {
        use crate::local_services::{client, response};
        let url = format!("http://127.0.0.1:{}/api", result["ollama"]["port"]);
        let http = client(2)?;
        if let Ok(tags) = response(http.get(format!("{url}/tags"))).await {
            if let Some(models) = tags["models"].as_array() {
                let loaded = response(http.get(format!("{url}/ps")))
                    .await
                    .unwrap_or_default();
                result["ollama"]["models"]=Value::Array(models.iter().take(512).map(|item|{
 let active=loaded["models"].as_array().and_then(|a|a.iter().find(|v|v["name"]==item["name"]));
 json!({"name":item["name"],"size":item["size"],"vram":active.map(|v|&v["size_vram"])})
 }).collect());
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(kind: Kind) -> Spec {
        Spec {
            kind,
            program: env::temp_dir().join(kind.binary()),
            port: 8123,
            model: PathBuf::new(),
            script: PathBuf::new(),
            context: 4096,
            layers: 12,
            threads: 2,
            gpu: 75,
        }
    }
    #[test]
    fn never_control_unowned_servers() {
        let mut p = Pool::default();
        for k in KINDS {
            assert!(p.manage("stop", sample(k)).is_err());
            assert!(p.manage("unknown", sample(k)).is_err());
        }
    }
    #[test]
    fn discovery_is_bounded_and_commands_are_typed() {
        let dir = env::temp_dir().join(format!("mecode-runtime-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let files = [
            Llama.binary(),
            "model 1.gguf",
            "mmproj-image.gguf",
            "mtp-test.gguf",
            "ggml-small.bin",
            Whisper.binary(),
            Ollama.binary(),
            Lmstudio.binary(),
            Vllm.binary(),
            "bad.cmd",
        ];
        for f in files {
            fs::write(dir.join(f), b"fixture").unwrap();
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dir.join(f), fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut inventory = Inventory::default();
        let mut cap = 20;
        inventory.find(&dir, 0, &mut cap);
        assert_eq!(inventory.models.len(), 2);
        assert_eq!(inventory.programs.len(), 5);
        let mut s = sample(Llama);
        s.program = dir.join(Llama.binary());
        s.model = dir.join("model 1.gguf");
        let cmd = command(&s).unwrap();
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args[1], s.model.as_os_str());
        assert_eq!(args[3], "127.0.0.1");
        assert!(args.contains(&std::ffi::OsStr::new("4096")));
        s.port = 1;
        assert!(command(&s).is_err());
        s.port = 9000;
        s.program = dir.join("bad.cmd");
        assert!(command(&s).is_err());
        for kind in [Ollama, Lmstudio, Vllm, Whisper] {
            s.kind = kind;
            s.program = dir.join(kind.binary());
            if kind == Whisper {
                s.model = dir.join("ggml-small.bin");
            }
            assert!(command(&s).is_ok());
        }
        for f in files {
            fs::remove_file(dir.join(f)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
}
