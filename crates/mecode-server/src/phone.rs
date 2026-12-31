//! Mecode на телефоне: то же окно и тот же API, но только для привязанного телефона.
//!
//! Слушает 127.0.0.1, наружу его выводит туннель Cloudflare. Заголовкам посредников не верим: каждый запрос проверяется
//! по ключу устройства. Телефон получает его один раз, в обмен на код с экрана компьютера. Файлы окна даёт приложение:
//! это те же файлы, что показывает WebView, команды окна телефон просит у приложения по короткому списку.

use std::collections::HashMap;
use std::future::Future;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Extension, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mecode_core::Hub;
use mecode_core::words::say;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cloudflare::Cloudflare;
use crate::devices::{Access, Devices};
use crate::remote::PublicOrigin;
use crate::telegram::Telegram;

/// Файл окна по имени: содержимое и тип.
pub type Files = Arc<dyn Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync>;
/// Команда окна. Приложение само решает, какие из них доступны с телефона.
pub type Commands = Arc<dyn Fn(String, Value) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send>> + Send + Sync>;

const COOKIE: &str = "__Host-mecode_phone";
/// Постоянный порт для своего адреса: его указывают в настройках туннеля Cloudflare.
pub const PORT: u16 = 8460;
/// Больше неверных кодов подряд — вход закрыт, а выданные коды сгорают.
const TRIES: usize = 8;
const PAUSE: Duration = Duration::from_secs(300);
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob: https:; media-src 'self' blob:; \
connect-src 'self'; frame-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";
/// Ключи серверов и привязка других устройств остаются за компьютером.
const CLOSED: [&str; 4] = ["/api/devices", "/api/mcp", "/api/settings/environment", "/api/computer/mcp"];

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    on: bool,
    /// Свой адрес вместо выданного Cloudflare.
    address: String,
}

struct Page {
    body: Vec<u8>,
    kind: String,
    tag: String,
}

pub struct Phone {
    hub: Arc<Hub>,
    devices: Arc<Devices>,
    files: Files,
    commands: Commands,
    tunnel: Arc<Cloudflare>,
    telegram: Arc<Telegram>,
    file: PathBuf,
    address: RwLock<Option<PublicOrigin>>,
    pages: Mutex<HashMap<String, Arc<Page>>>,
    failures: Mutex<Vec<Instant>>,
    error: Mutex<Option<String>>,
    server: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Phone {
    pub fn new(hub: Arc<Hub>, devices: Arc<Devices>, files: Files, commands: Commands) -> Arc<Self> {
        let folder = hub.data_dir().join("phone");
        Arc::new(Self {
            tunnel: Cloudflare::new(folder.clone()), telegram: Telegram::new(hub.clone(), commands.clone(), folder.clone()),
            file: folder.join("phone.json"), hub, devices, files, commands,
            address: RwLock::default(), pages: Mutex::default(), failures: Mutex::default(), error: Mutex::default(), server: Default::default(),
        })
    }

    fn saved(&self) -> Saved {
        std::fs::read(&self.file).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        std::fs::create_dir_all(self.file.parent().context("нет папки данных")?)?;
        std::fs::write(&self.file, serde_json::to_vec_pretty(saved)?).context("Не удалось сохранить настройки телефона")
    }

    /// После запуска Mecode вход с телефона остаётся таким, каким его оставили.
    pub async fn restore(self: &Arc<Self>) {
        if self.saved().on && let Err(error) = self.start().await { *self.error.lock().unwrap() = Some(format!("{error:#}")); }
    }

    pub fn status(&self) -> Value {
        let saved = self.saved();
        let own = !saved.address.is_empty();
        let url = self.address.read().unwrap().as_ref().map(|origin| origin.as_str().to_owned());
        let tunnel = self.tunnel.status();
        let stage = if !saved.on { json!("off") } else if own { json!(if url.is_some() { "on" } else { "failed" }) } else { tunnel["stage"].clone() };
        json!({
            "on": saved.on, "stage": stage, "url": url, "own": saved.address, "port": PORT,
            "error": self.error.lock().unwrap().clone().map_or(tunnel["error"].clone(), Value::String),
            "telegram": self.telegram.status(),
        })
    }

    /// Бот в Telegram, который открывает это же окно.
    pub async fn telegram(&self, action: &str, token: &str) -> Result<()> {
        match action {
            "connect" => {
                self.telegram.connect(token).await?;
                self.telegram.offer(self.address.read().unwrap().as_ref().map(PublicOrigin::as_str));
            }
            "invite" => self.telegram.invite(),
            "notify" | "quiet" => self.telegram.notify(action == "notify"),
            "disconnect" => for device in self.telegram.disconnect().await { let _ = self.devices.revoke(&device).await; },
            _ => anyhow::bail!("Неизвестное действие"),
        }
        Ok(())
    }

    pub async fn switch(self: &Arc<Self>, on: bool) -> Result<Value> {
        let mut saved = self.saved();
        self.stop().await;
        saved.on = on;
        self.save(&saved)?;
        if on && let Err(error) = self.start().await {
            saved.on = false;
            self.save(&saved)?;
            return Err(error);
        }
        Ok(self.status())
    }

    /// Свой адрес: туннель с постоянным именем, у которого Cloudflare сам спрашивает код с почты. Пусто — адрес выдаст Cloudflare.
    pub async fn set_address(self: &Arc<Self>, address: &str) -> Result<Value> {
        let address = if address.trim().is_empty() { String::new() } else { PublicOrigin::parse(address.trim())?.as_str().to_owned() };
        let mut saved = self.saved();
        saved.address = address;
        self.save(&saved)?;
        if saved.on { self.switch(true).await } else { Ok(self.status()) }
    }

    /// Одноразовый код и ссылка с ним. Код стоит после `#`: на сервер и в журналы он не уходит.
    pub async fn code(&self) -> Result<Value> {
        let url = self.address.read().unwrap().as_ref().map(|origin| origin.as_str().to_owned())
            .context(say("Адрес ещё не готов. Подождите несколько секунд.", "The address is not ready yet. Wait a few seconds."))?;
        let code = self.devices.issue(Access::Full).await?;
        Ok(json!({ "code": code, "url": format!("{url}/#{code}") }))
    }

    async fn start(self: &Arc<Self>) -> Result<()> {
        *self.error.lock().unwrap() = None;
        let own = self.saved().address;
        let listener = match tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).await {
            Ok(listener) => listener,
            Err(_) if own.is_empty() => tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?,
            Err(error) => return Err(error).with_context(|| format!("Порт {PORT} занят другой программой")),
        };
        let port = listener.local_addr()?.port();
        let app = self.clone().router();
        *self.server.lock().await = Some(tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await { tracing::error!("вход с телефона: {error}"); }
        }));
        if own.is_empty() {
            let this = Arc::downgrade(self);
            self.tunnel.start(port, move |url| {
                let Some(this) = this.upgrade() else { return };
                *this.address.write().unwrap() = url.and_then(|url| PublicOrigin::parse(url).ok());
                this.telegram.offer(url);
            }).await;
        } else {
            *self.address.write().unwrap() = Some(PublicOrigin::parse(&own)?);
        }
        self.telegram.restore().await;
        self.telegram.offer(self.address.read().unwrap().as_ref().map(PublicOrigin::as_str));
        Ok(())
    }

    async fn stop(&self) {
        self.telegram.pause().await;
        self.tunnel.stop().await;
        if let Some(task) = self.server.lock().await.take() {
            task.abort();
            let _ = task.await;
        }
        *self.address.write().unwrap() = None;
        *self.error.lock().unwrap() = None;
    }

    fn router(self: Arc<Self>) -> Router {
        let api = crate::api_routes().route("/api/events", get(events)).with_state(self.hub.clone());
        Router::new()
            .route("/", get(index))
            .route("/{*path}", get(file))
            .route("/api/devices/pair", post(pair).layer(axum::extract::DefaultBodyLimit::max(1024)))
            .route("/api/devices/telegram", post(from_telegram).layer(axum::extract::DefaultBodyLimit::max(8 * 1024)))
            .route("/api/app/command", post(command).layer(axum::extract::DefaultBodyLimit::max(48 * 1024 * 1024)))
            .with_state(self.clone())
            .merge(api)
            .layer(Extension(self.devices.clone()))
            .layer(middleware::from_fn_with_state(self, guard))
    }

    /// Файл окна, сжатый один раз. Через туннель идут мегабайты, а исходящий канал дома узкий.
    fn page(&self, path: &str) -> Option<Arc<Page>> {
        if let Some(page) = self.pages.lock().unwrap().get(path) { return Some(page.clone()); }
        let (mut body, kind) = (self.files)(path)?;
        if path == "index.html" { body = for_phone(&String::from_utf8_lossy(&body)).into_bytes(); }
        let page = Arc::new(Page { tag: format!("\"{:08x}{:x}\"", crc(&body), body.len()), body: gzip(&body), kind });
        self.pages.lock().unwrap().insert(path.to_owned(), page.clone());
        Some(page)
    }

    fn serve(&self, path: &str, headers: &HeaderMap, cache: &'static str) -> Response {
        let Some(page) = self.page(path) else { return StatusCode::NOT_FOUND.into_response() };
        let known = headers.get(header::IF_NONE_MATCH).and_then(|tag| tag.to_str().ok()).is_some_and(|tag| tag.trim_start_matches("W/") == page.tag);
        let mut reply = if known { StatusCode::NOT_MODIFIED.into_response() } else {
            ([(header::CONTENT_TYPE, page.kind.clone()), (header::CONTENT_ENCODING, "gzip".into())], page.body.clone()).into_response()
        };
        let head = reply.headers_mut();
        head.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
        if let Ok(tag) = HeaderValue::from_str(&page.tag) { head.insert(header::ETAG, tag); }
        reply
    }

    /// Подбор кода: после нескольких промахов вход закрывается для всех, пока не пройдёт время.
    fn locked(&self) -> bool {
        let mut failures = self.failures.lock().unwrap();
        failures.retain(|at| at.elapsed() < PAUSE);
        failures.len() >= TRIES
    }
}

/// Окно в телефоне отличается одним скриптом: он подставляет адрес и команды вместо Tauri.
fn for_phone(page: &str) -> String {
    let head = "<head>\n  <link rel=\"manifest\" href=\"phone.webmanifest\">\n  <link rel=\"apple-touch-icon\" href=\"mecode-mark.png\">\n  \
        <meta name=\"apple-mobile-web-app-capable\" content=\"yes\">\n  <meta name=\"apple-mobile-web-app-title\" content=\"Mecode\">\n  \
        <script src=\"phone-shim.js\"></script>";
    let page = page.replacen("<head>", head, 1).replacen("</head>", "  <link rel=\"stylesheet\" href=\"phone.css\">\n</head>", 1);
    let Some(at) = page.find("name=\"viewport\"") else { return page };
    let Some((from, to)) = page[at..].find("content=\"").and_then(|from| Some((at + from + 9, at + from + 9 + page[at + from + 9..].find('"')?))) else { return page };
    format!("{}width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-content{}", &page[..from], &page[to..])
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |mut sum, byte| {
        sum ^= u32::from(*byte);
        for _ in 0..8 { sum = if sum & 1 == 1 { (sum >> 1) ^ 0xEDB8_8320 } else { sum >> 1 }; }
        sum
    })
}

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend(miniz_oxide::deflate::compress_to_vec(body, 6));
    out.extend(crc(body).to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out
}

fn token(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies.split(';').find_map(|part| part.trim().split_once('=').filter(|(name, _)| *name == COOKIE).map(|(_, value)| value.to_owned()))
}

/// Ключ телефона, который прошёл проверку.
#[derive(Clone)]
struct Known(Option<String>);

async fn guard(State(phone): State<Arc<Phone>>, mut request: Request, next: Next) -> Response {
    let origin = phone.address.read().unwrap().clone();
    let host = request.headers().get(header::HOST).and_then(|host| host.to_str().ok()).unwrap_or_default();
    let path = request.uri().path().to_owned();
    if !origin.is_some_and(|origin| origin.accepts_device(host, request.method(), request.headers(), &path)) {
        return crate::refuse(request, StatusCode::FORBIDDEN).await;
    }
    let known = match token(request.headers()) {
        Some(token) if phone.devices.authorized_access(&token).await == Some(Access::Full) => Some(token),
        _ => None,
    };
    let api = path.starts_with("/api/");
    if api && !matches!(path.as_str(), "/api/devices/pair" | "/api/devices/telegram") {
        let refusal = |status, text: &str| (status, Json(json!({ "error": text })));
        if known.is_none() { return crate::refuse(request, refusal(StatusCode::UNAUTHORIZED, "Телефон не привязан")).await; }
        if CLOSED.iter().any(|closed| path.starts_with(closed)) {
            return crate::refuse(request, refusal(StatusCode::FORBIDDEN, "Это действие доступно на компьютере")).await;
        }
    }
    request.extensions_mut().insert(Known(known));
    let mut response = next.run(request).await;
    let head = response.headers_mut();
    if api { head.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store")); }
    head.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    head.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    head.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    head.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    response
}

/// Непривязанный телефон видит только поле для кода.
async fn index(State(phone): State<Arc<Phone>>, Extension(Known(known)): Extension<Known>, headers: HeaderMap) -> Response {
    phone.serve(if known.is_some() { "index.html" } else { "phone-pair.html" }, &headers, "no-cache")
}

async fn file(State(phone): State<Arc<Phone>>, Path(path): Path<String>, headers: HeaderMap) -> Response {
    // Окно открывается только с главной страницы: там проверяется вход.
    if path == "index.html" { return StatusCode::NOT_FOUND.into_response(); }
    phone.serve(&path, &headers, "private, max-age=600")
}

#[derive(Deserialize)]
struct Pair {
    code: String,
    #[serde(default)]
    name: String,
}

async fn pair(State(phone): State<Arc<Phone>>, Json(request): Json<Pair>) -> Response {
    let refusal = |status, text: &str| (status, Json(json!({ "error": text }))).into_response();
    if phone.locked() { return refusal(StatusCode::TOO_MANY_REQUESTS, "Слишком много неверных кодов. Подождите пять минут и создайте новый код."); }
    let paired = phone.devices.pair(&request.code.trim().to_ascii_uppercase(), &request.name).await;
    let token = match paired {
        Ok(paired) if phone.devices.authorized_access(&paired.token).await == Some(Access::Full) => paired.token,
        _ => {
            phone.failures.lock().unwrap().push(Instant::now());
            if phone.locked() { phone.devices.burn_codes().await; }
            return refusal(StatusCode::BAD_REQUEST, "Код не подошёл или устарел. Создайте новый на компьютере.");
        }
    };
    phone.failures.lock().unwrap().clear();
    admit(&token)
}

/// Год: телефон привязывают один раз, отозвать доступ можно на компьютере.
fn admit(token: &str) -> Response {
    let cookie = format!("{COOKIE}={token}; Path=/; Max-Age=31536000; Secure; HttpOnly; SameSite=Strict");
    ([(header::SET_COOKIE, cookie)], Json(json!({ "ok": true }))).into_response()
}

#[derive(Deserialize)]
struct Visit {
    data: String,
}

/// Мини-приложение в боте: кода не нужно, хозяина подтверждает подпись Telegram.
async fn from_telegram(State(phone): State<Arc<Phone>>, Json(visit): Json<Visit>) -> Response {
    let refusal = |text: String| (StatusCode::FORBIDDEN, Json(json!({ "error": text }))).into_response();
    let known = match phone.telegram.vouch(&visit.data) { Ok(known) => known, Err(error) => return refusal(error.to_string()) };
    if phone.devices.revoked(&known).await {
        return refusal("Доступ из Telegram отвязан на компьютере. Подключите бота заново: Настройки → Телефон.".into());
    }
    let paired = match phone.devices.issue(Access::Full).await { Ok(code) => phone.devices.pair(&code, "Telegram").await, Err(error) => Err(error) };
    let paired = match paired { Ok(paired) => paired, Err(error) => return refusal(error.to_string()) };
    if let Some(old) = phone.telegram.seat(paired.id.clone()) { let _ = phone.devices.revoke(&old).await; }
    admit(&paired.token)
}

#[derive(Deserialize)]
struct Command {
    cmd: String,
    #[serde(default)]
    args: Value,
}

async fn command(State(phone): State<Arc<Phone>>, Json(Command { cmd, args }): Json<Command>) -> Response {
    match (phone.commands)(cmd, args).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, Json(json!({ "error": error }))).into_response(),
    }
}

/// Лента событий. Отозванный телефон теряет её сразу, а не при следующем запросе.
async fn events(State(hub): State<Arc<Hub>>, Extension(phone): Extension<Arc<Devices>>, Extension(Known(known)): Extension<Known>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| async move {
        let mut revoked = phone.revoke_signal.subscribe();
        let cancelled = async {
            while revoked.changed().await.is_ok() {
                if !phone.authorize(known.as_deref().unwrap_or_default()).await { break; }
            }
        };
        tokio::select! { biased; () = cancelled => {}, () = crate::stream_events(hub, socket) => {} }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    const HOST: &str = "two-words.trycloudflare.com";

    struct Bench {
        phone: Arc<Phone>,
        app: Router,
        dir: PathBuf,
    }

    impl Bench {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("mecode-phone-{}", uuid::Uuid::new_v4()));
            let hub = Hub::new(mecode_core::Config::default(), &dir).unwrap();
            let devices = Devices::open(&dir).unwrap();
            let files: Files = Arc::new(|path| match path {
                "index.html" => Some((b"<html><head><meta name=\"viewport\" content=\"width=device-width\"></head><body>window</body></html>".to_vec(), "text/html".into())),
                "phone-pair.html" => Some((b"code please".to_vec(), "text/html".into())),
                "app.js" => Some((b"const x = 1;".repeat(200), "text/javascript".into())),
                _ => None,
            });
            let commands: Commands = Arc::new(|cmd, args| Box::pin(async move {
                if cmd == "echo" { Ok(args) } else { Err("Это действие доступно на компьютере".into()) }
            }));
            let phone = Phone::new(hub, devices, files, commands);
            *phone.address.write().unwrap() = Some(PublicOrigin::parse(&format!("https://{HOST}")).unwrap());
            Self { app: phone.clone().router(), phone, dir }
        }

        async fn send(&self, method: &str, path: &str, cookie: Option<&str>, body: Option<Value>, more: &[(&str, &str)]) -> (StatusCode, HeaderMap, Vec<u8>) {
            let mut request = axum::http::Request::builder().method(method).uri(path);
            if !more.iter().any(|(name, _)| *name == "host") { request = request.header("host", HOST); }
            if method != "GET" && !more.iter().any(|(name, _)| *name == "origin") { request = request.header("origin", format!("https://{HOST}")); }
            if let Some(cookie) = cookie { request = request.header("cookie", format!("other=1; {COOKIE}={cookie}")); }
            for (name, value) in more { request = request.header(*name, *value); }
            let body = body.map_or(Body::empty(), |body| Body::from(body.to_string()));
            let reply = self.app.clone().oneshot(request.header("content-type", "application/json").body(body).unwrap()).await.unwrap();
            let (parts, body) = reply.into_parts();
            (parts.status, parts.headers, to_bytes(body, 1 << 24).await.unwrap().to_vec())
        }

        async fn pair(&self) -> String {
            let code = self.phone.code().await.unwrap();
            assert_eq!(code["url"], format!("https://{HOST}/#{}", code["code"].as_str().unwrap()));
            let (status, headers, _) = self.send("POST", "/api/devices/pair", None, Some(json!({ "code": code["code"], "name": "iPhone" })), &[]).await;
            assert_eq!(status, StatusCode::OK);
            let cookie = headers["set-cookie"].to_str().unwrap();
            assert!(cookie.contains("Secure; HttpOnly; SameSite=Strict"));
            cookie.split(';').next().unwrap().split_once('=').unwrap().1.to_owned()
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn plain(body: &[u8]) -> String {
        assert_eq!(&body[..3], [0x1f, 0x8b, 8]);
        String::from_utf8(miniz_oxide::inflate::decompress_to_vec(&body[10..body.len() - 8]).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_stranger_sees_only_the_code_field() {
        let bench = Bench::new();
        let (status, headers, body) = bench.send("GET", "/", None, None, &[]).await;
        assert_eq!((status, plain(&body).as_str()), (StatusCode::OK, "code please"));
        assert!(headers["content-security-policy"].to_str().unwrap().contains("frame-ancestors 'none'"));
        for (method, path) in [("GET", "/api/rooms"), ("GET", "/api/settings"), ("POST", "/api/rooms"), ("POST", "/api/app/command")] {
            // Заголовок посредника подделать может кто угодно: он ничего не открывает.
            let more = [("x-mecode-authenticated", "owner"), ("x-mecode-token", "x")];
            assert_eq!(bench.send(method, path, Some(&"a".repeat(64)), Some(json!({})), &more).await.0, StatusCode::UNAUTHORIZED, "{path}");
        }
        assert_eq!(bench.send("GET", "/index.html", None, None, &[]).await.0, StatusCode::NOT_FOUND);
        assert_eq!(bench.send("GET", "/", None, None, &[("host", "evil.example")]).await.0, StatusCode::FORBIDDEN);
        assert_eq!(bench.send("GET", "/", None, None, &[("host", "127.0.0.1:8460")]).await.0, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn a_paired_phone_gets_the_whole_window_until_it_is_revoked() {
        let bench = Bench::new();
        let key = bench.pair().await;
        let page = plain(&bench.send("GET", "/", Some(&key), None, &[]).await.2);
        assert!(page.contains("window") && page.contains("phone-shim.js") && page.contains("phone.css") && page.contains("viewport-fit=cover"), "{page}");
        assert_eq!(bench.send("GET", "/api/rooms", Some(&key), None, &[]).await.0, StatusCode::OK);
        let (status, _, body) = bench.send("POST", "/api/app/command", Some(&key), Some(json!({ "cmd": "echo", "args": { "a": 1 } })), &[]).await;
        assert_eq!((status, serde_json::from_slice::<Value>(&body).unwrap()), (StatusCode::OK, json!({ "a": 1 })));
        assert_eq!(bench.send("POST", "/api/app/command", Some(&key), Some(json!({ "cmd": "terminal_open" })), &[]).await.0, StatusCode::BAD_REQUEST);
        // Чужая страница не может писать от имени телефона, ключи и привязка остаются за компьютером.
        assert_eq!(bench.send("POST", "/api/rooms", Some(&key), Some(json!({})), &[("origin", "https://evil.example")]).await.0, StatusCode::FORBIDDEN);
        for path in ["/api/devices", "/api/mcp/servers"] {
            assert_eq!(bench.send("GET", path, Some(&key), None, &[]).await.0, StatusCode::FORBIDDEN, "{path}");
        }
        // Файл не скачивается второй раз.
        let (_, headers, body) = bench.send("GET", "/app.js", Some(&key), None, &[]).await;
        assert!(body.len() < 200 && plain(&body).len() == 2400);
        let tag = headers["etag"].to_str().unwrap().to_owned();
        assert_eq!(bench.send("GET", "/app.js", Some(&key), None, &[("if-none-match", &tag)]).await.0, StatusCode::NOT_MODIFIED);

        let id = bench.phone.devices.list().await[0].id.clone();
        bench.phone.devices.revoke(&id).await.unwrap();
        assert_eq!(bench.send("GET", "/api/rooms", Some(&key), None, &[]).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(plain(&bench.send("GET", "/", Some(&key), None, &[]).await.2), "code please");
    }

    #[tokio::test]
    async fn codes_cannot_be_guessed() {
        let bench = Bench::new();
        let code = bench.phone.code().await.unwrap()["code"].clone();
        let home = bench.phone.devices.issue(Access::Chat).await.unwrap();
        let try_code = async |code: Value| bench.send("POST", "/api/devices/pair", None, Some(json!({ "code": code })), &[]).await.0;
        assert_eq!(try_code(json!(home)).await, StatusCode::BAD_REQUEST, "код для домашней сети сюда не подходит");
        for _ in 1..TRIES { assert_eq!(try_code(json!("ABCDEFGHJ")).await, StatusCode::BAD_REQUEST); }
        assert_eq!(try_code(code.clone()).await, StatusCode::TOO_MANY_REQUESTS);
        bench.phone.failures.lock().unwrap().clear();
        assert_eq!(try_code(code).await, StatusCode::BAD_REQUEST, "выданный код сгорел вместе с попытками");
    }
}
