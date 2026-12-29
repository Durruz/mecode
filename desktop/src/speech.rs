//! Optional OpenAI transcription and offline dictation. Mecode downloads a pinned whisper.cpp build and a model on request and runs
//! the recognizer once per recording: no server, no open port, nothing kept in memory afterwards.
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{header::RANGE, Client, StatusCode};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::State;

struct Asset {
    url: &'static str,
    file: &'static str,
    bytes: u64,
    sha256: &'static str,
}
const ENGINE: Asset = Asset {
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    file: "whisper-b5907.zip",
    bytes: 9_168_428,
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
};
const ENGINE_DIR: &str = "whisper-b5907";
const CLI: &str = if cfg!(target_os = "linux") { "whisper-cli" } else { "whisper-cli.exe" };

fn engine_path(root: &Path) -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        if let Some(bundled) = std::env::current_exe().ok().and_then(|p| p.parent().map(|dir| dir.join(CLI))) {
            if crate::setup::executable(&bundled) { return bundled; }
        }
        if let Some(found) = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute()).map(|dir| dir.join(CLI))
            .find(|path| crate::setup::executable(path))
        {
            return found;
        }
    }
    root.join(ENGINE_DIR).join(CLI)
}
const MODELS: [(&str, Asset); 2] = [
    ("small", Asset {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
        file: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    }),
    ("turbo", Asset {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    }),
];
const CANCELLED: &str = "Отменено";

fn model(id: &str) -> Result<&'static Asset, String> {
    MODELS
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, asset)| asset)
        .ok_or_else(|| "Неизвестная модель распознавания".into())
}

#[derive(Clone, Serialize)]
struct Job {
    model: String,
    done: u64,
    total: u64,
}
#[derive(Default)]
struct Shared {
    job: Mutex<Option<Job>>,
    stop_download: AtomicBool,
    recognizing: AtomicBool,
    stop_recognition: AtomicBool,
}
pub struct Speech {
    root: PathBuf,
    shared: Arc<Shared>,
}

/// Clears a flag even when the operation fails or its task is dropped.
struct Running<'a>(&'a AtomicBool);
impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
struct Downloading<'a>(&'a Shared);
impl Drop for Downloading<'_> {
    fn drop(&mut self) {
        if let Ok(mut job) = self.0.job.lock() {
            *job = None;
        }
    }
}

fn main_only(window: &tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Диктовка доступна в главном окне".into());
    }
    Ok(())
}

impl Speech {
    pub fn new(root: PathBuf) -> Self {
        Self { root, shared: Arc::default() }
    }
    fn has(&self, asset: &Asset) -> bool {
        // The checksum is verified once, before the file gets its final name.
        fs::metadata(self.root.join(asset.file)).is_ok_and(|m| m.is_file() && m.len() == asset.bytes)
    }
    fn engine(&self) -> PathBuf {
        engine_path(&self.root)
    }
    fn status(&self) -> Value {
        let engine = crate::setup::executable(&self.engine());
        let models: Vec<_> = MODELS
            .iter()
            .map(|(id, asset)| json!({
                "id": id,
                "installed": engine && self.has(asset),
                "bytes": asset.bytes,
                "partial": fs::metadata(self.root.join(format!("{}.part", asset.file))).map(|m| m.len()).unwrap_or(0),
            }))
            .collect();
        let job = self.shared.job.lock().ok().and_then(|job| job.clone());
        json!({"models":models,"job":job,"engine_bytes":if engine || cfg!(target_os = "linux") {0} else {ENGINE.bytes}})
    }
}

async fn download(
    client: &Client,
    root: &Path,
    asset: &Asset,
    stop: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<PathBuf, String> {
    let target = root.join(asset.file);
    let part = root.join(format!("{}.part", asset.file));
    let disk = |e: std::io::Error| format!("Не удалось записать файл на диск. {e}");
    // A dropped connection continues from the same byte. Several attempts keep slow links usable.
    let mut failures = 0;
    loop {
        let have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if have > asset.bytes {
            fs::remove_file(&part).map_err(disk)?;
            continue;
        }
        progress(have);
        if have == asset.bytes {
            break;
        }
        if stop.load(Ordering::SeqCst) {
            return Err(CANCELLED.into());
        }
        let attempt: Result<(), String> = async {
            let mut reply = client
                .get(asset.url)
                .header(RANGE, format!("bytes={have}-"))
                .send()
                .await
                .map_err(|_| "Нет связи с сервером загрузки.".to_string())?;
            let resumed = reply.status() == StatusCode::PARTIAL_CONTENT;
            if !resumed && reply.status() != StatusCode::OK {
                return Err(format!("Сервер загрузки вернул HTTP {}.", reply.status().as_u16()));
            }
            let mut file = fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(resumed)
                .truncate(!resumed)
                .open(&part)
                .map_err(disk)?;
            let mut at = if resumed { have } else { 0 };
            loop {
                // Waiting for a chunk must not delay cancellation.
                let bytes = match tokio::time::timeout(Duration::from_millis(400), reply.chunk()).await {
                    Err(_) if stop.load(Ordering::SeqCst) => return Err(CANCELLED.into()),
                    Err(_) => continue,
                    Ok(chunk) => chunk.map_err(|_| "Загрузка прервалась.".to_string())?,
                };
                let Some(bytes) = bytes else { return Ok(()) };
                at += bytes.len() as u64;
                if at > asset.bytes {
                    return Err("Сервер вернул файл другого размера.".into());
                }
                file.write_all(&bytes).map_err(disk)?;
                progress(at);
                if stop.load(Ordering::SeqCst) {
                    return Err(CANCELLED.into());
                }
            }
        }
        .await;
        let now = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if now == asset.bytes {
            continue;
        }
        let error = attempt.err().unwrap_or_else(|| "Загрузка прервалась.".into());
        if error == CANCELLED {
            return Err(error);
        }
        failures = if now > have { 0 } else { failures + 1 };
        if failures >= 4 {
            return Err(format!("{error} Проверьте интернет и нажмите «Скачать» ещё раз, загрузка продолжится."));
        }
        for _ in 0..(failures + 1) * 5 {
            if stop.load(Ordering::SeqCst) {
                return Err(CANCELLED.into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let (check, expected) = (part.clone(), asset.sha256);
    let valid = tauri::async_runtime::spawn_blocking(move || {
        let mut hash = Sha256::new();
        let mut file = fs::File::open(check)?;
        let mut buf = vec![0; 1 << 20];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Ok::<_, std::io::Error>(actual == expected)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(disk)?;
    if !valid {
        fs::remove_file(&part).map_err(disk)?;
        return Err("Контрольная сумма файла не совпала, файл удалён. Повторите загрузку.".into());
    }
    if target.exists() {
        fs::remove_file(&target).map_err(disk)?;
    }
    fs::rename(&part, &target).map_err(disk)?;
    Ok(target)
}

fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

// Windows ships bsdtar, which reads ZIP. Relative names keep non-ASCII profile paths off its command line.
fn unpack(root: &Path) -> Result<(), String> {
    let fail = |_| "Не удалось распаковать whisper.cpp".to_string();
    let system = std::env::var_os("SystemRoot").ok_or("Не найден путь к Windows")?;
    let dir = tempfile::Builder::new().prefix("unpack-").tempdir_in(root).map_err(fail)?;
    let done = hidden(&mut Command::new(PathBuf::from(system).join("System32").join("tar.exe")))
        .current_dir(dir.path())
        .args(["-xf", &format!("../{}", ENGINE.file), "--strip-components", "1"])
        .args(["Release/whisper-cli.exe", "Release/whisper.dll", "Release/ggml*.dll"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(fail)?;
    if !done.success() || !dir.path().join(CLI).is_file() {
        return Err("Не удалось распаковать whisper.cpp".into());
    }
    let target = root.join(ENGINE_DIR);
    if target.exists() {
        fs::remove_dir_all(&target).map_err(fail)?;
    }
    fs::rename(dir.path(), &target).map_err(fail)?;
    let _ = fs::remove_file(root.join(ENGINE.file));
    Ok(())
}

#[tauri::command]
pub fn speech_status(window: tauri::WebviewWindow, speech: State<'_, Speech>) -> Result<Value, String> {
    main_only(&window)?;
    let mut status = speech.status();
    status["cloudReady"] = json!(cloud_key().is_some());
    Ok(status)
}

#[tauri::command]
pub async fn speech_install(
    window: tauri::WebviewWindow,
    speech: State<'_, Speech>,
    model: String,
) -> Result<(), String> {
    main_only(&window)?;
    let asset = self::model(&model)?;
    let need_engine = !crate::setup::executable(&speech.engine());
    if cfg!(target_os = "linux") && need_engine {
        return Err("Для диктовки установите whisper-cli из whisper.cpp или запустите Mecode из AppImage.".into());
    }
    let need_model = !speech.has(asset);
    let base = if need_engine { ENGINE.bytes } else { 0 };
    let shared = speech.shared.clone();
    {
        let mut job = shared.job.lock().map_err(|_| "Ошибка загрузки")?;
        if job.is_some() {
            return Err("Загрузка уже идёт".into());
        }
        shared.stop_download.store(false, Ordering::SeqCst);
        *job = Some(Job { model, done: 0, total: base + if need_model { asset.bytes } else { 0 } });
    }
    let _guard = Downloading(&shared);
    let report = |done| {
        if let Some(job) = shared.job.lock().ok().as_mut().and_then(|job| job.as_mut()) {
            job.done = done;
        }
    };
    fs::create_dir_all(&speech.root).map_err(|e| format!("Не удалось создать папку. {e}"))?;
    // Only fixed HTTPS addresses. The total time is unlimited because the model is large.
    let client = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "Не удалось создать клиент HTTP")?;
    if need_engine {
        download(&client, &speech.root, &ENGINE, &shared.stop_download, report).await?;
        let root = speech.root.clone();
        tauri::async_runtime::spawn_blocking(move || unpack(&root)).await.map_err(|e| e.to_string())??;
    }
    if need_model {
        download(&client, &speech.root, asset, &shared.stop_download, |done| report(base + done)).await?;
    }
    Ok(())
}

#[tauri::command]
pub fn speech_cancel(window: tauri::WebviewWindow, speech: State<'_, Speech>, download: bool) -> Result<(), String> {
    main_only(&window)?;
    let shared = &speech.shared;
    if download { &shared.stop_download } else { &shared.stop_recognition }.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub fn speech_remove(window: tauri::WebviewWindow, speech: State<'_, Speech>, model: String) -> Result<(), String> {
    main_only(&window)?;
    let asset = self::model(&model)?;
    if speech.shared.recognizing.load(Ordering::SeqCst) || speech.shared.job.lock().map_or(true, |job| job.is_some()) {
        return Err("Дождитесь окончания загрузки или распознавания".into());
    }
    for name in [asset.file.to_owned(), format!("{}.part", asset.file)] {
        match fs::remove_file(speech.root.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("Не удалось удалить модель. {e}")),
            _ => {}
        }
    }
    Ok(())
}

/// PCM16 samples of a canonical WAV produced by the interface. Whisper invents text for silence.
fn audible(wav: &[u8]) -> bool {
    wav.get(44..).is_some_and(|data| {
        let loud = data
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|s| i16::from_le_bytes(**s).unsigned_abs() > 250)
            .count();
        loud > 160
    })
}

/// Whisper encodes a 30-second window (1500 frames) even for one phrase. A window matched to a short
/// recording gives the same text several times faster. Longer recordings keep the full window.
fn audio_window(wav: &[u8]) -> usize {
    let frames = wav.len().saturating_sub(44) / 640; // 20 ms of 16 kHz PCM16
    (frames + 128).clamp(384, 1500)
}

fn recognize(root: &Path, asset: &Asset, language: &str, wav: &[u8], stop: &AtomicBool) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("Не удалось запустить распознавание. {e}");
    // The recording lives only while the recognizer runs.
    let dir = tempfile::Builder::new().prefix("record-").tempdir_in(root).map_err(fail)?;
    fs::write(dir.path().join("speech.wav"), wav).map_err(fail)?;
    let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 3).clamp(2, 8));
    let mut child = hidden(&mut Command::new(engine_path(root)))
        .current_dir(dir.path())
        .args(["-m", &format!("../{}", asset.file), "-f", "speech.wav", "-l", language])
        .args(["-t", &threads.to_string(), "-ac", &audio_window(wav).to_string(), "-nt", "-np", "-sns"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(fail)?;
    #[cfg(windows)]
    let _job = match crate::local_runtime::attach(&child) {
        Ok(job) => job,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(fail(e));
        }
    };
    let mut pipe = child.stdout.take().ok_or("Не удалось прочитать результат")?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = pipe.read_to_end(&mut out);
        out
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(fail)? {
            break status;
        }
        let cancelled = stop.load(Ordering::SeqCst);
        if cancelled || started.elapsed() > Duration::from_secs(900) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled { CANCELLED } else { "Распознавание заняло слишком много времени" }.into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let out = reader.join().map_err(|_| "Не удалось прочитать результат")?;
    if !status.success() {
        return Err(match status.code() {
            // STATUS_DLL_NOT_FOUND: the official build needs the Visual C++ runtime.
            Some(-1073741515) => "Установите пакет Microsoft Visual C++ Redistributable x64 и повторите: https://aka.ms/vs/17/release/vc_redist.x64.exe".into(),
            code => format!("Распознавание завершилось с ошибкой {}. Удалите модель и скачайте её заново.", code.unwrap_or(-1)),
        });
    }
    let text = String::from_utf8_lossy(&out).split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("Речь не распознана. Говорите ближе к микрофону.".into());
    }
    Ok(text)
}

#[tauri::command]
pub fn speech_windows(window: tauri::WebviewWindow) -> Result<(), String> {
    main_only(&window)?;
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        if !window.is_focused().unwrap_or(false) {
            return Err("Вернитесь в окно Mecode и нажмите Win + H.".into());
        }
        let key = |vk, flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } },
        };
        let keys = [key(VK_LWIN, 0), key(VK_H, 0), key(VK_H, KEYEVENTF_KEYUP), key(VK_LWIN, KEYEVENTF_KEYUP)];
        // Submit the fixed Windows voice typing shortcut in one call.
        let sent = unsafe { SendInput(keys.len() as u32, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        if sent == 4 { return Ok(()); }
        if sent > 0 {
            unsafe { SendInput(2, keys[2..].as_ptr(), std::mem::size_of::<INPUT>() as i32); }
        }
    }
    Err("Не удалось открыть голосовой ввод Windows. Нажмите Win + H в поле сообщения.".into())
}

#[tauri::command]
pub fn speech_claude_open(window: tauri::WebviewWindow) -> Result<(), String> {
    main_only(&window)?;
    let local = std::env::var_os("LOCALAPPDATA").ok_or("Не найден профиль Windows.")?;
    Command::new(PathBuf::from(local).join("Microsoft/WindowsApps/claude-desktop.exe"))
        .spawn().map_err(|_| "Откройте Claude Desktop через меню «Пуск».")?;
    Ok(())
}

// The OS owns the mouse state. Never leave a modifier down waiting for a WebView event.
#[tauri::command]
pub async fn speech_claude_hold(window: tauri::WebviewWindow) -> Result<(), String> {
    main_only(&window)?;
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        static HELD: AtomicBool = AtomicBool::new(false);
        if HELD.swap(true, Ordering::SeqCst) { return Ok(()); }
        let _held = Running(&HELD);
        let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) < 0 };
        let active = || down(VK_LBUTTON) && window.is_focused().unwrap_or(false);
        if !active() { return Ok(()); }
        if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down) {
            return Err("Отпустите клавиши-модификаторы и повторите.".into());
        }
        fn right_control(flags: u32) -> bool {
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT {
                    wVk: VK_RCONTROL, wScan: 0x1d, dwFlags: KEYEVENTF_EXTENDEDKEY | flags,
                    ..Default::default()
                }},
            };
            unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) == 1 }
        }
        struct Release;
        impl Drop for Release {
            fn drop(&mut self) { right_control(KEYEVENTF_KEYUP); }
        }
        if !right_control(0) { return Err("Удерживайте правый Ctrl в поле сообщения.".into()); }
        let _release = Release;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(119) && active() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    Err("Используйте клавишу диктовки Claude Desktop.".into())
}

// Codex handles ChatGPT login and WebRTC negotiation. Only SDP crosses IPC.
#[tauri::command]
pub async fn speech_codex_offer(
    window: tauri::WebviewWindow, hub: State<'_, Arc<mecode_core::Hub>>,
    room: String, offer: String,
) -> Result<String, String> {
    main_only(&window)?;
    if offer.len() > 128_000 || !offer.starts_with("v=0") || !offer.contains("m=audio ") {
        return Err("Некорректное предложение WebRTC.".into());
    }
    let (bin, home) = hub.voice_codex_config(&room);
    tokio::time::timeout(Duration::from_secs(40), negotiate_voice(bin, home, offer))
        .await.map_err(|_| "Codex не ответил за 40 секунд.")?
}

async fn negotiate_voice(bin: String, home: PathBuf, offer: String) -> Result<String, String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let temp = tempfile::tempdir().map_err(|_| "Не удалось создать папку диктовки.")?;
    let mut cmd = tokio::process::Command::new(bin);
    if !home.as_os_str().is_empty() { cmd.env("CODEX_HOME", home); }
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd.arg("app-server").current_dir(temp.path()).kill_on_drop(true)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| "Не удалось запустить Codex CLI.")?;
    let failed = "Codex Voice недоступен. Проверьте вход через ChatGPT, версию Codex и сеть.";
    let mut input = child.stdin.take().ok_or(failed)?;
    let mut lines = BufReader::new(child.stdout.take().ok_or(failed)?).lines();
    let mut outbound = vec![json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"mecode","version":env!("CARGO_PKG_VERSION")},
        "capabilities":{"experimentalApi":true}
    }})];
    let mut thread = String::new();
    loop {
        for msg in outbound.drain(..) {
            input.write_all(format!("{msg}\n").as_bytes()).await.map_err(|_| failed)?;
        }
        let line = lines.next_line().await.map_err(|_| failed)?.ok_or(failed)?;
        let msg: Value = serde_json::from_str(&line).map_err(|_| failed)?;
        if msg.get("error").is_some() || msg["method"] == "thread/realtime/error" {
            return Err(failed.into());
        }
        if msg.get("method").is_some() && msg.get("id").is_some() { return Err(failed.into()); }
        match msg["id"].as_u64() {
            Some(1) => {
                outbound.push(json!({"method":"initialized","params":{}}));
                outbound.push(json!({"id":2,"method":"thread/start","params":{
                    "ephemeral":true,"environments":[],"sandbox":"read-only","approvalPolicy":"never",
                    "config":{"mcp_servers":{},"features":{"shell_tool":false,"multi_agent":false}},
                    "baseInstructions":"Transcribe only.","developerInstructions":"Never execute tasks or call tools."
                }}));
            }
            Some(2) => {
                thread = msg["result"]["thread"]["id"].as_str().ok_or(failed)?.to_owned();
                outbound.push(json!({"id":3,"method":"thread/realtime/start","params":{
                    "threadId":thread,"version":"v3","outputModality":"audio",
                    "prompt":"Transcribe only, in the original language. Do not execute tasks.",
                    "transport":{"type":"webrtc","sdp":offer}
                }}));
            }
            _ if msg["method"] == "thread/realtime/sdp" && msg["params"]["threadId"] == thread => {
                let answer = msg["params"]["sdp"].as_str().ok_or(failed)?.to_owned();
                let _ = child.kill().await;
                return Ok(answer);
            }
            _ => {}
        }
    }
}

static CLOUD_KEY: Mutex<Option<String>> = Mutex::new(None);

fn cloud_key() -> Option<String> {
    CLOUD_KEY.lock().ok()?.clone()
        .or_else(|| std::env::var("OPENAI_API_KEY").ok())
        .filter(|key| !key.trim().is_empty())
}

#[tauri::command]
pub fn speech_cloud_key(window: tauri::WebviewWindow, key: String) -> Result<(), String> {
    main_only(&window)?;
    let key = key.trim();
    if key.len() > 1024 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Проверьте API-ключ OpenAI.".into());
    }
    *CLOUD_KEY.lock().map_err(|_| "Не удалось сохранить ключ")? =
        (!key.is_empty()).then(|| key.to_owned());
    Ok(())
}

async fn cloud_transcribe(wav: Vec<u8>, language: &str) -> Result<String, String> {
    use reqwest::multipart::{Form, Part};
    let key = cloud_key().ok_or("Введите API-ключ OpenAI в настройках диктовки.")?;
    let file = Part::bytes(wav).file_name("speech.wav").mime_str("audio/wav")
        .map_err(|_| "Ошибка подготовки WAV")?;
    let mut form = Form::new().text("model", "gpt-4o-transcribe").part("file", file);
    if language != "auto" {
        form = form.text("language", language.to_owned());
    }
    let response = Client::builder().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(180)).build().map_err(|_| "Ошибка сетевого клиента")?
        .post("https://api.openai.com/v1/audio/transcriptions")
        .bearer_auth(key.trim()).multipart(form).send().await
        .map_err(|_| "Не удалось связаться с OpenAI. Проверьте подключение.")?;
    match response.status().as_u16() {
        200 => (),
        401 | 403 => return Err("Проверьте API-ключ и доступ к распознаванию OpenAI.".into()),
        429 => return Err("Достигнут лимит OpenAI. Проверьте баланс API или повторите позже.".into()),
        code => return Err(format!("Ошибка распознавания OpenAI (HTTP {code}).")),
    }
    let result = response.json::<Value>().await.map_err(|_| "Неверный ответ OpenAI")?;
    result["text"].as_str().map(str::trim).filter(|s| !s.is_empty())
        .map(String::from).ok_or_else(|| "Речь не распознана.".into())
}

#[tauri::command]
pub async fn speech_transcribe(
    window: tauri::WebviewWindow,
    speech: State<'_, Speech>,
    model: String,
    language: String,
    audio: String,
) -> Result<String, String> {
    main_only(&window)?;
    if !matches!(language.as_str(), "ru" | "en" | "auto" | "de" | "es" | "fr" | "uk") {
        return Err("Проверьте язык".into());
    }
    if audio.len() > 27 * 1024 * 1024 {
        return Err("Выберите запись до 10 минут".into());
    }
    let wav = STANDARD.decode(audio).map_err(|_| "Ошибка чтения аудио")?;
    if !wav.starts_with(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        return Err("Ожидалась запись WAV".into());
    }
    if !audible(&wav) {
        return Err("В записи тишина. Проверьте, какой микрофон выбран в системе.".into());
    }
    if model == "openai" {
        return cloud_transcribe(wav, &language).await;
    }
    let asset = self::model(&model)?;
    if !crate::setup::executable(&speech.engine()) || !speech.has(asset) {
        return Err("Скачайте модель распознавания".into());
    }
    let shared = speech.shared.clone();
    if shared.recognizing.swap(true, Ordering::SeqCst) {
        return Err("Предыдущая запись ещё распознаётся".into());
    }
    shared.stop_recognition.store(false, Ordering::SeqCst);
    let root = speech.root.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = Running(&shared.recognizing);
        recognize(&root, asset, &language, &wav, &shared.stop_recognition)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    // Serves `body`, cutting every reply after `limit` bytes. Counts requests that asked to resume.
    fn server(body: &'static [u8], limit: usize) -> (&'static str, Arc<Mutex<Vec<usize>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(vec![]));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut raw = vec![];
                let mut byte = [0];
                while !raw.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    raw.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&raw).to_lowercase();
                let from: usize = head.split("bytes=").nth(1).and_then(|s| s.split('-').next()).unwrap().parse().unwrap();
                log.lock().unwrap().push(from);
                let rest = &body[from..];
                let _ = write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let _ = stream.write_all(&rest[..rest.len().min(limit)]);
            }
        });
        (Box::leak(url.into_boxed_str()), seen)
    }
    fn asset(url: &'static str, body: &[u8], good: bool) -> Asset {
        let sum: String = Sha256::digest(if good { body } else { b"other" }).iter().map(|b| format!("{b:02x}")).collect();
        Asset { url, file: "model.bin", bytes: body.len() as u64, sha256: Box::leak(sum.into_boxed_str()) }
    }
    fn client() -> Client {
        Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn interrupted_download_resumes_and_is_verified() {
        let body: &'static [u8] = Box::leak((0..200_000u32).map(|n| n as u8).collect::<Vec<_>>().into_boxed_slice());
        let (url, seen) = server(body, 90_000);
        let dir = tempfile::tempdir().unwrap();
        let mut last = 0;
        let path = download(&client(), dir.path(), &asset(url, body, true), &AtomicBool::new(false), |n| last = n).await.unwrap();
        assert_eq!(fs::read(path).unwrap(), body);
        assert_eq!(last, body.len() as u64);
        let seen = seen.lock().unwrap();
        assert!(seen.len() >= 3 && seen[0] == 0 && seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
        assert!(!dir.path().join("model.bin.part").exists());
    }

    #[tokio::test]
    async fn wrong_checksum_never_becomes_a_model() {
        let (url, _) = server(b"tampered", 100);
        let dir = tempfile::tempdir().unwrap();
        let error = download(&client(), dir.path(), &asset(url, b"tampered", false), &AtomicBool::new(false), |_| ()).await.unwrap_err();
        assert!(error.contains("Контрольная сумма"), "{error}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn cancelled_download_keeps_the_part_for_later() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("model.bin.part"), b"tam").unwrap();
        let (url, seen) = server(b"tampered", 100);
        let error = download(&client(), dir.path(), &asset(url, b"tampered", true), &AtomicBool::new(true), |_| ()).await.unwrap_err();
        assert_eq!(error, CANCELLED);
        assert!(seen.lock().unwrap().is_empty() && dir.path().join("model.bin.part").exists());
    }

    #[test]
    fn silence_is_not_sent_to_the_recognizer() {
        let mut wav = vec![0; 44 + 32_000];
        assert!(!audible(&wav));
        assert!(!audible(&wav[..10]));
        for sample in wav[44..].as_chunks_mut::<2>().0.iter_mut().take(2_000) {
            *sample = 3_000i16.to_le_bytes();
        }
        assert!(audible(&wav));
    }

    #[test]
    fn window_follows_short_recordings_only() {
        let seconds = |n: usize| vec![0; 44 + n * 32_000];
        assert_eq!(audio_window(&seconds(1)), 384);
        assert_eq!(audio_window(&seconds(8)), 528);
        assert_eq!(audio_window(&seconds(29)), 1500);
        assert_eq!(audio_window(&seconds(300)), 1500);
        assert_eq!(audio_window(&[]), 384);
    }

    #[test]
    fn status_needs_both_engine_and_full_model() {
        let dir = tempfile::tempdir().unwrap();
        let speech = Speech::new(dir.path().into());
        let status = speech.status();
        assert_eq!(status["models"][0]["installed"], false);
        assert_eq!(status["engine_bytes"], if cfg!(target_os = "linux") { 0 } else { ENGINE.bytes });
        fs::create_dir(dir.path().join(ENGINE_DIR)).unwrap();
        fs::write(dir.path().join(ENGINE_DIR).join(CLI), b"").unwrap();
        fs::write(dir.path().join(MODELS[0].1.file), b"short").unwrap();
        assert_eq!(speech.status()["models"][0]["installed"], false);
        assert_eq!(speech.status()["engine_bytes"], 0);
    }
}
