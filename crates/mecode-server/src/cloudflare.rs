//! Адрес для телефона через Cloudflare.
//!
//! Учётная запись не требуется: адрес вида `слова.trycloudflare.com` выдаёт сама служба. Ключ туннеля хранится вместе
//! с другими ключами, поэтому после перезапуска Mecode адрес остаётся прежним. Тексты проходят через серверы
//! Cloudflare, об этом сказано в настройках.
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow, ensure};
use mecode_core::process::ProcessTree;
use mecode_core::{say_format, secrets, words::say};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::time::Instant;

const SERVICE: &str = "Cloudflare";
const ISSUE: &str = "https://api.trycloudflare.com/tunnel";
const NAMES: &str = "https://cloudflare-dns.com/dns-query";
/// За это время туннель должен соединиться, иначе начинаем заново.
const PATIENCE: Duration = Duration::from_secs(45);
/// Имя нового адреса появляется в интернете не сразу, бывает и через четверть часа. Кто спросит раньше, запомнит, что
/// такого нет. Поэтому сначала ждём сами, а потом показываем адрес человеку.
const ASK_EVERY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });
/// Столько раз подряд узнать не вышло: спрашивать нечем, показываем адрес как есть.
const BLIND: u32 = 6;

/// Выданный адрес и ключ к нему.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Ticket {
    id: String,
    hostname: String,
    account_tag: String,
    secret: String,
    /// Имя уже появилось в интернете.
    #[serde(default)]
    published: bool,
}

#[derive(Clone)]
struct State {
    stage: &'static str,
    url: Option<String>,
    error: Option<String>,
}

const OFF: State = State { stage: "off", url: None, error: None };

pub struct Cloudflare {
    program: Option<PathBuf>,
    issue: String,
    /// Где спрашивать об имени. Пусто — подставной адрес, ждать нечего.
    names: String,
    data: PathBuf,
    state: Mutex<State>,
    task: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// Сначала программа, которую поставил Mecode, потом установленная в системе.
fn find(own: &std::path::Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" };
    #[cfg(unix)]
    let ready = |file: &PathBuf| std::os::unix::fs::PermissionsExt::mode(&match file.metadata() { Ok(meta) if meta.is_file() => meta.permissions(), _ => return false }) & 0o111 != 0;
    #[cfg(not(unix))]
    let ready = |file: &PathBuf| file.is_file();
    let fixed = [("ProgramFiles(x86)", "cloudflared"), ("ProgramFiles", "cloudflared"), ("LOCALAPPDATA", "Microsoft/WinGet/Links")]
        .into_iter().filter_map(|(root, folder)| Some(PathBuf::from(std::env::var_os(root)?).join(folder)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::iter::once(own.to_owned()).chain(fixed).chain(std::env::split_paths(&path)).filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name)).find(ready)
}

impl Cloudflare {
    pub fn new(data: PathBuf) -> Arc<Self> {
        // Подставные программа и служба для сценариев окна.
        let issue = std::env::var("MECODE_TEST_CLOUDFLARE_API").ok().filter(|url| url.starts_with("http://127.0.0.1:"));
        let names = if issue.is_some() { String::new() } else { NAMES.into() };
        Self::with(std::env::var_os("MECODE_TEST_CLOUDFLARE").map(PathBuf::from), issue.unwrap_or_else(|| ISSUE.into()), names, data)
    }

    fn with(program: Option<PathBuf>, issue: String, names: String, data: PathBuf) -> Arc<Self> {
        Arc::new(Self { program, issue, names, data, state: Mutex::new(OFF), task: Default::default() })
    }

    pub fn status(&self) -> Value {
        let state = self.state.lock().unwrap();
        json!({ "stage": state.stage, "url": state.url, "error": state.error })
    }

    pub fn url(&self) -> Option<String> {
        self.state.lock().unwrap().url.clone()
    }

    fn set(&self, stage: &'static str, error: Option<String>) {
        *self.state.lock().unwrap() = State { stage, error, ..OFF };
    }

    /// Держит адрес, пока его не выключат. `tell` узнаёт адрес, когда он появился или пропал.
    pub async fn start(self: &Arc<Self>, port: u16, tell: impl Fn(Option<&str>) + Send + Sync + 'static) {
        self.stop().await;
        self.set("starting", None);
        let this = self.clone();
        let task = tokio::spawn(async move {
            loop {
                let pause = this.attempt(port, &tell).await;
                tell(None);
                tokio::time::sleep(Duration::from_secs(pause)).await;
            }
        });
        *self.task.lock().await = Some(task);
    }

    pub async fn stop(&self) {
        if let Some(task) = self.task.lock().await.take() {
            task.abort();
            let _ = task.await;
        }
        self.set("off", None);
    }

    /// Прежний адрес больше не нужен: следующий будет другим.
    pub fn forget(&self) {
        secrets::forget(SERVICE, &self.data);
    }

    async fn ticket(&self) -> Result<Ticket> {
        if let Some(kept) = secrets::load(SERVICE, &self.data).and_then(|raw| serde_json::from_str(&raw).ok()) { return Ok(kept); }
        let refused = || anyhow!(say("Cloudflare не выдал адрес. Проверьте интернет и прокси, Mecode попробует ещё раз.",
            "Cloudflare did not give an address. Check the internet connection and the proxy; Mecode will try again."));
        let client = reqwest::Client::builder().timeout(Duration::from_secs(25));
        let client = if self.issue == ISSUE { client } else { client.no_proxy() };
        let reply = client.build()?.post(&self.issue).header("content-type", "application/json").send().await.map_err(|_| refused())?;
        let raw = reply.bytes().await.map_err(|_| refused())?;
        let mut value: Value = serde_json::from_slice(&raw).map_err(|_| refused())?;
        let ticket: Ticket = serde_json::from_value(value["result"].take()).map_err(|_| refused())?;
        ensure!(ticket.hostname.ends_with(".trycloudflare.com") && ticket.hostname.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.'), refused());
        self.keep(&ticket);
        Ok(ticket)
    }

    /// Не сохранился — в следующий раз адрес будет другим, и только.
    fn keep(&self, ticket: &Ticket) {
        if let Ok(raw) = serde_json::to_string(ticket) { let _ = secrets::save(SERVICE, &self.data, &raw); }
    }

    /// Появилось ли имя в интернете. Спрашиваем по HTTPS, мимо памяти этого компьютера. `None` — узнать не вышло.
    async fn published(&self, host: &str) -> Option<bool> {
        if self.names.is_empty() { return Some(true); }
        let client = reqwest::Client::builder().timeout(Duration::from_secs(8));
        let client = if self.names == NAMES { client } else { client.no_proxy() };
        let reply = client.build().ok()?.get(format!("{}?name={host}&type=A", self.names)).header("accept", "application/dns-json").send().await.ok()?;
        let answer: Value = serde_json::from_slice(&reply.bytes().await.ok()?).ok()?;
        answer["Status"].as_i64().map(|status| status == 0 && answer["Answer"].as_array().is_some_and(|rows| !rows.is_empty()))
    }

    fn open(&self, url: &str, tell: &(impl Fn(Option<&str>) + Send + Sync)) {
        *self.state.lock().unwrap() = State { stage: "on", url: Some(url.to_owned()), error: None };
        tell(Some(url));
    }

    /// Возвращает, через сколько секунд повторить.
    async fn attempt(&self, port: u16, tell: &(impl Fn(Option<&str>) + Send + Sync)) -> u64 {
        let Some(program) = self.program.clone().or_else(|| find(&self.data)) else {
            self.set("missing", None);
            return 4;
        };
        let mut ticket = match self.ticket().await {
            Ok(ticket) => ticket,
            Err(error) => { self.set("failed", Some(format!("{error:#}"))); return 15; }
        };
        // Свой файл настроек: правила из `~/.cloudflared`, если он есть, увели бы адрес не туда.
        let config = self.data.join("cloudflared.yml");
        let _ = std::fs::write(&config, "no-autoupdate: true\n");
        let mut command = tokio::process::Command::new(program);
        command.args(["tunnel", "--config"]).arg(&config).args(["--no-autoupdate", "--protocol", "http2", "--url"])
            .arg(format!("http://127.0.0.1:{port}")).args(["run", &ticket.id])
            // Через окружение: в списке процессов ключа не видно.
            .env("TUNNEL_CRED_CONTENTS", json!({ "AccountTag": ticket.account_tag, "TunnelSecret": ticket.secret, "TunnelID": ticket.id }).to_string())
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
        let Ok((mut child, _tree)) = ProcessTree::spawn_async(&mut command) else {
            self.set("failed", Some(say("Не удалось запустить cloudflared.", "Could not start cloudflared.").into()));
            return 15;
        };
        let Some(out) = child.stderr.take() else { return 15 };
        let (mut lines, url, deadline) = (BufReader::new(out).lines(), format!("https://{}", ticket.hostname), Instant::now() + PATIENCE);
        let (mut said, mut gone, mut connected, mut blind) = (String::new(), false, false, 0);
        let mut ask = tokio::time::interval(ASK_EVERY.max(Duration::from_millis(20)));
        while !gone {
            let line = tokio::select! {
                line = lines.next_line() => line,
                () = tokio::time::sleep_until(deadline), if !connected => break,
                _ = ask.tick(), if connected && self.url().is_none() => {
                    let seen = self.published(&ticket.hostname).await;
                    blind = if seen.is_none() { blind + 1 } else { 0 };
                    if seen == Some(true) {
                        ticket.published = true;
                        self.keep(&ticket);
                    }
                    if seen == Some(true) || blind >= BLIND { self.open(&url, tell); }
                    continue;
                }
            };
            let Ok(Some(line)) = line else { break };
            if line.contains("Registered tunnel connection") {
                connected = true;
                if ticket.published && self.url().is_none() { self.open(&url, tell); } else if self.url().is_none() { self.set("publishing", None); }
            } else if let Some((_, error)) = line.split_once(" ERR ") {
                said = error.trim().chars().take(300).collect();
                // Cloudflare забыл этот туннель, например после долгого простоя. Нужен новый адрес.
                gone = ["Unauthorized", "not found", "Invalid tunnel secret"].iter().any(|word| error.contains(word));
            }
        }
        if gone {
            self.forget();
            self.set("starting", None);
            return 1;
        }
        if connected {
            self.set("starting", None);
            return 2;
        }
        let why = if said.is_empty() { say("Cloudflare не отвечает.", "Cloudflare does not respond.").to_owned() } else { say_format!("Cloudflare не отвечает: {said}", "Cloudflare does not respond: {said}") };
        self.set("failed", Some(why));
        10
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::post};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Подставные служба выдачи и программа. Файл `gone` — Cloudflare забыл туннель, `dead` — не соединяется.
    #[tokio::test]
    async fn the_address_survives_a_restart_and_changes_when_it_is_lost() {
        let dir = std::env::temp_dir().join(format!("mecode-cloudflare-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("cloudflared.cmd");
        std::fs::write(&program, "@echo off\r\necho %* > \"%~dp0args.txt\"\r\necho %TUNNEL_CRED_CONTENTS% > \"%~dp0key.txt\"\r\n\
            if exist \"%~dp0gone\" (del \"%~dp0gone\" & echo 2026 ERR Register tunnel error from server side error=\"Unauthorized: Tunnel not found\" 1>&2)\r\n\
            if exist \"%~dp0dead\" (echo 2026 ERR Unable to establish connection 1>&2 & exit /b 1)\r\n\
            echo 2026 INF Registered tunnel connection connIndex=0 1>&2\r\n:wait\r\nping -n 2 127.0.0.1 >nul\r\ngoto wait\r\n").unwrap();
        let given = Arc::new(AtomicUsize::new(0));
        let count = given.clone();
        // Имя появляется с третьего вопроса, и спрашивают о нём только один раз за жизнь адреса.
        let asked = Arc::new(AtomicUsize::new(0));
        let questions = asked.clone();
        let app = Router::new().route("/tunnel", post(move || async move {
            let n = count.fetch_add(1, Ordering::Relaxed);
            Json(json!({ "success": true, "result": { "id": format!("id-{n}"), "hostname": format!("word-{n}.trycloudflare.com"), "account_tag": "tag", "secret": "c2VjcmV0", "name": "x" } }))
        })).route("/names", axum::routing::get(move || async move {
            Json(if questions.fetch_add(1, Ordering::Relaxed) < 2 { json!({ "Status": 3 }) } else { json!({ "Status": 0, "Answer": [{ "type": 1, "data": "192.0.2.1" }] }) })
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let told = Arc::new(Mutex::new(Vec::new()));
        let cloudflare = Cloudflare::with(Some(program), format!("{base}/tunnel"), format!("{base}/names"), dir.clone());
        let run = async || {
            let told = told.clone();
            let tell = move |url: Option<&str>| told.lock().unwrap().push(url.map(str::to_owned));
            tokio::time::timeout(Duration::from_secs(2), cloudflare.attempt(9, &tell)).await
        };
        assert!(run().await.is_err(), "адрес держится, пока идёт процесс");
        assert_eq!(cloudflare.url().as_deref(), Some("https://word-0.trycloudflare.com"));
        assert_eq!(*told.lock().unwrap(), [Some("https://word-0.trycloudflare.com".to_owned())], "адрес назван, только когда имя появилось");
        assert_eq!(asked.load(Ordering::Relaxed), 3);
        assert!(!std::fs::read_to_string(dir.join("args.txt")).unwrap().contains("c2VjcmV0"), "ключ не виден в списке процессов");
        assert!(std::fs::read_to_string(dir.join("key.txt")).unwrap().contains("c2VjcmV0"));

        cloudflare.set("starting", None);
        assert!(run().await.is_err());
        assert_eq!((given.load(Ordering::Relaxed), cloudflare.url().as_deref()), (1, Some("https://word-0.trycloudflare.com")), "после перезапуска адрес прежний");
        assert_eq!(asked.load(Ordering::Relaxed), 3, "об опубликованном имени больше не спрашиваем");

        cloudflare.set("starting", None);
        std::fs::write(dir.join("gone"), "").unwrap();
        assert_eq!(run().await.unwrap(), 1);
        assert!(run().await.is_err());
        assert_eq!(cloudflare.url().as_deref(), Some("https://word-1.trycloudflare.com"), "забытый туннель заменяется новым");

        cloudflare.set("starting", None);
        std::fs::write(dir.join("dead"), "").unwrap();
        assert_eq!(run().await.unwrap(), 10);
        assert!(cloudflare.status()["error"].as_str().unwrap().contains("Unable to establish"));
        cloudflare.forget();
        std::fs::write(dir.join("cloudflared.exe"), "").unwrap();
        assert_eq!(find(&dir), Some(dir.join("cloudflared.exe")), "программа, которую поставил Mecode");
        let _ = std::fs::remove_dir_all(dir);
    }
}
