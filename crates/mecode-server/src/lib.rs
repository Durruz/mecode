//! HTTP + WebSocket API Mecode. Используется и отдельным бинарником `mecode`, и Tauri-оболочкой.
//!
//! Основной сервер слушает только 127.0.0.1. Отдельный LAN-вход требует TLS и привязку. Агенты выполняют команды
//! на машине, поэтому любая веб-страница не должна уметь писать в чат.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mecode_core::{AgentId, AgentSettings, Hub, Target};
use serde::Deserialize;
use serde_json::json;
use tower_http::cors::CorsLayer;

mod cloudflare;
mod computer;
mod devices;
mod lan;
pub use lan::{Lan, LanStatus, serve_desktop};
mod files;
pub use files::room_file;
mod keys;
mod mcp_api;
mod persistent;
mod phone;
mod preferences;
mod previews;
mod push;
mod remote;
mod skills;
mod shtab;
mod events;
mod shtab_mcp;
mod telegram;

pub use computer::computer_bridge;
pub use keys::ApiKeys;
pub use phone::{Commands, Files, Phone};
pub use remote::PublicOrigin;
pub use push::WebPush;

/// Источники, которым разрешено обращаться к API (кроме самого сервера).
const TAURI_ORIGINS: [&str; 3] = ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

/// Папка данных: `%APPDATA%\mecode` на Windows, `~/.config/mecode` на Linux.
pub fn default_data_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("mecode")
}

pub fn router(hub: Arc<Hub>, keys: ApiKeys) -> Router {
    router_with_origin(hub, keys, None, None, None)
}

fn router_with_origin(
    hub: Arc<Hub>,
    keys: ApiKeys,
    remote: Option<PublicOrigin>,
    push: Option<Arc<WebPush>>,
    devices: Option<Arc<devices::Devices>>,
) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(TAURI_ORIGINS.map(HeaderValue::from_static))
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE])
        .allow_headers([header::CONTENT_TYPE, keys::TOKEN_HEADER])
        // Заголовок с ключом есть в каждом запросе: не спрашиваем разрешение заново.
        .max_age(std::time::Duration::from_secs(7200));
    let keys = Arc::new(keys);

    let router = Router::new()
        .route("/", get(index))
        .route("/plugin-sandbox.html", get(plugin_sandbox))
        .route("/notifications.js", get(notification_worker))
        .route("/mecode.webmanifest", get(web_manifest))
        .route("/mecode.png", get(web_icon))
        .route("/api/events", get(events))
        .route("/api/shtab/mcp",post(shtab_mcp::local)
            .layer::<_, std::convert::Infallible>(axum::extract::DefaultBodyLimit::max(1<<20)).layer(axum::Extension(shtab_mcp::Gate::default())))
        .merge(api_routes());
    let router = match push {
        Some(push) => router.merge(push.routes()),
        None => router,
    };
    let router = match &devices {
        Some(devices) => router.merge(devices::routes(devices.clone())),
        None => router,
    };
    router
        .layer(middleware::from_fn(move |request, next| {
            guard(request, next, keys.clone(), remote.clone(), devices.clone())
        }))
        .layer(cors)
        .with_state(hub)
}

/// Всё, что умеет окно. Кому это доступно, решает охрана на входе: своя у окна и своя у телефона.
fn api_routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/agents/ready", get(agents_ready))
        .route("/api/search/messages", get(search_messages))
        .route("/api/rooms", get(list_rooms).post(create_room))
        .route("/api/rooms/{id}", get(get_room).patch(rename_room).delete(delete_room))
        .route("/api/rooms/{id}/history", get(history_page))
        .route("/api/rooms/{id}/messages", get(messages).post(send))
        .route("/api/rooms/{id}/stop", post(stop))
        .route("/api/rooms/{id}/archive", put(set_archived))
        .route("/api/rooms/{id}/clear-context", post(clear_context))
        .route("/api/rooms/{id}/context", get(claude_context))
        .route("/api/rooms/{id}/compact-preview", get(compact_preview))
        .route("/api/rooms/{id}/compact", post(compact))
        .route("/api/rooms/{id}/compact-sessions", post(compact_sessions))
        .route("/api/rooms/{id}/aside", post(aside))
        .route("/api/rooms/{id}/agents/{agent}/reset", post(reset_agent))
        .route("/api/rooms/{id}/code", post(run_code))
        .route("/api/rooms/{id}/code/cancel", post(cancel_code))
        .route("/api/rooms/{id}/code-runs", get(code_runs))
        .route("/api/rooms/{id}/runs", get(room_runs))
        .route("/api/rooms/{id}/artifacts", get(list_artifacts).post(create_artifact))
        .route("/api/rooms/{id}/artifacts/{artifact}/versions", post(add_artifact_version))
        .route("/api/rooms/{id}/artifacts/{artifact}/versions/{version}", get(artifact_version))
        .route("/api/rooms/{id}/artifacts/{artifact}/export", post(export_artifact))
        .route("/api/rooms/{id}/checkpoints", get(list_checkpoints).post(create_checkpoint))
        .route("/api/rooms/{id}/checkpoints/{checkpoint}/restore", post(restore_checkpoint))
        .route("/api/rooms/{id}/checkpoints/{checkpoint}/preview", get(preview_checkpoint))
        .route("/api/rooms/{id}/branch", post(branch))
        .route("/api/runs/{id}/retry", post(retry_run))
        .route("/api/runs/{id}/repeat", post(repeat_run))
        .route("/api/replays", get(replays))
        .route("/api/canvas", get(canvas))
        .route("/api/canvas/arrange", post(arrange_board))
        // В заметках бывает много текста.
        .route("/api/canvas/{board}", put(save_board).layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)))
        .route("/api/rooms/{id}/pair", post(start_pair))
        .route("/api/automations", get(list_automations).put(save_automation))
        .route("/api/automations/{id}", axum::routing::delete(delete_automation))
        .route("/api/automations/{id}/run", post(run_automation))
        .route("/api/research/search", post(research_search))
        .route("/api/research/fetch", post(research_fetch))
        .route("/api/research/message", post(research_message))
        .route("/api/rooms/{id}/target", put(set_target))
        .route("/api/rooms/{id}/mode", put(set_mode))
        .route("/api/rooms/{id}/resume", put(set_resume))
        .route("/api/rooms/{id}/cycle/{action}", post(cycle_action))
        .route("/api/rooms/{id}/agents/{agent}/raise", post(raise_model))
        .route("/api/rooms/{id}/changes/{seq}", get(change_diff).put(undo_changes))
        .route("/api/rooms/{id}/parent", put(set_parent))
        .route("/api/rooms/{id}/agents/{agent}", put(set_agent))
        .route("/api/rooms/{id}/agents/{agent}/stop", post(stop_agent))
        .route(
            "/api/rooms/{id}/attachments",
            post(upload).get(upload_status).layer(axum::extract::DefaultBodyLimit::max(mecode_core::model::MAX_ATTACHMENT_BYTES)),
        )
        .route("/api/rooms/{id}/handoff", post(handoff))
        .route("/api/prompts", get(list_prompts).post(save_prompt))
        .route("/api/prompts/history", get(prompt_history))
        .route("/api/prompts/{id}", axum::routing::delete(delete_prompt))
        .route("/api/models", get(models))
        .route("/api/providers", get(providers))
        .route("/api/acp-profiles", get(acp_profiles))
        .route("/api/limits", get(limits))
        .route("/api/limits/refresh", post(refresh_limits))
        .route("/api/tokens", get(tokens))
        .route("/api/tokens/daily", post(daily_tokens))
        .route("/api/tokens/summary", post(token_summary))
        .route("/api/tokens/expenses", post(token_expenses))
        .merge(preferences::routes())
        .merge(persistent::routes())
        .merge(skills::routes())
        .merge(files::routes())
        .merge(mcp_api::routes())
        .merge(computer::routes())
        .merge(shtab::routes())
        .route("/api/shtab/hook", post(shtab::hook).layer(axum::extract::DefaultBodyLimit::max(4096)))
}

/// Запускает сервер на 127.0.0.1:<port>. Возвращает фактический адрес (port 0 = любой свободный).
pub async fn serve(hub: Arc<Hub>, port: u16, keys: ApiKeys) -> anyhow::Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    serve_with_origin(hub, port, keys, None).await
}

pub async fn serve_with_origin(hub: Arc<Hub>, port: u16, keys: ApiKeys, public_origin: Option<PublicOrigin>) -> anyhow::Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    serve_web(hub, port, keys, public_origin, None).await
}

pub async fn serve_web(hub: Arc<Hub>, port: u16, keys: ApiKeys, public_origin: Option<PublicOrigin>, push: Option<WebPush>) -> anyhow::Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let events = hub.subscribe();
    let push = push.map(Arc::new);
    let devices = devices::Devices::open(hub.data_dir())?;
    hub.computer_address(addr);
    let app = router_with_origin(hub, keys, public_origin, push.clone(), Some(devices));
    let handle = tokio::spawn(async move {
        let server = async {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!("сервер остановился: {e}");
            }
        };
        if let Some(push) = push {
            tokio::select! {
                _ = server => {},
                _ = push.deliver_replies(events) => {},
            }
        } else {
            server.await;
        }
    });
    Ok((addr, handle))
}

/// Извлекает токен сессии устройства из заголовка Cookie.
fn device_token(headers: &axum::http::HeaderMap) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies.split(';').find_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        (name == "mecode_device").then(|| value.to_string())
    })
}

/// Оболочка интерфейса и обмен кода привязки доступны без входа: данных о чатах они не содержат.
fn is_public_interface(path: &str) -> bool {
    matches!(
        path,
        "/" | "/notifications.js" | "/mecode.webmanifest" | "/mecode.png" | "/api/devices/pair"
    )
}

/// Отказ в доступе. Если ответить, пока клиент ещё шлёт тело, соединение рвётся и причину он не увидит.
/// Поэтому короткое тело дочитываем. Долго ждать чужую программу или принимать от неё много не будем.
async fn refuse(req: Request, reply: impl IntoResponse) -> Response {
    let body = axum::body::to_bytes(req.into_body(), 64 * 1024);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), body).await;
    reply.into_response()
}

/// Защита от DNS rebinding, запросов с чужих страниц и других программ на этом компьютере.
async fn guard(
    req: Request,
    next: Next,
    keys: Arc<ApiKeys>,
    remote: Option<PublicOrigin>,
    devices: Option<Arc<devices::Devices>>,
) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let host_name = host.rsplit_once(':').map_or(host, |(h, _)| h);
    if !matches!(host_name, "127.0.0.1" | "localhost" | "[::1]") {
        let method = req.method().clone();
        let path = req.uri().path().to_string();
        let owner = remote.as_ref().is_some_and(|origin| {
            origin.accepts(host, &method, req.headers(), &path)
        });
        let device = match (remote.as_ref(), devices.as_ref()) {
            (Some(origin), Some(devices)) => {
                let token = device_token(req.headers());
                // Устройство не управляет списком устройств: выдача кодов и отзыв — только владелец.
                !path.starts_with("/api/devices")
                    && origin.accepts_device(host, &method, req.headers(), &path)
                    && match token {
                        Some(token) => devices.authorized_access(&token).await == Some(devices::Access::Legacy),
                        None => false,
                    }
            }
            _ => false,
        };
        let anonymous = remote.as_ref().is_some_and(|origin| {
            is_public_interface(&path) && origin.accepts_device(host, &method, req.headers(), &path)
        });
        if owner || device || anonymous {
            let mut response = next.run(req).await;
            let headers = response.headers_mut();
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
            headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
            return response;
        }
        return refuse(req, (StatusCode::FORBIDDEN, "bad host")).await;
    }
    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok()) {
        let same = origin == format!("http://{host}");
        if !same && !TAURI_ORIGINS.contains(&origin) {
            return refuse(req, (StatusCode::FORBIDDEN, "bad origin")).await;
        }
    }
    // Агенты приходят со своим ключом, его проверяет сам вход.
    let agent = matches!(req.uri().path(),mecode_core::computer::PATH | mecode_core::code_mode::MCP_PATH | "/api/shtab/hook" | "/api/shtab/mcp") && req.method() == Method::POST;
    if !agent && !keys.allow(&req) {
        let error = "Нужен ключ доступа. Откройте Mecode по ссылке из окна сервера: ключ меняется при каждом запуске.";
        return refuse(req, (StatusCode::UNAUTHORIZED, Json(json!({ "error": error })))).await;
    }
    next.run(req).await
}

struct ApiError(anyhow::Error);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": format!("{:#}", self.0) }))).into_response()
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError(e.into())
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

// A separate opaque-origin frame, not a Tauri asset. Never enable eval in the main window.
async fn plugin_sandbox() -> impl IntoResponse {
    let policy = "sandbox allow-scripts; frame-ancestors http://tauri.localhost https://tauri.localhost tauri://localhost; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src data:; connect-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'";
    ([(header::CONTENT_SECURITY_POLICY, policy), (header::REFERRER_POLICY, "no-referrer")],
        Html(include_str!("../web/plugin-sandbox.html")))
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../web/index.html"))
}

async fn web_manifest() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/manifest+json")],
        include_str!("../web/mecode.webmanifest"),
    )
}

async fn web_icon() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/png")],
        include_bytes!("../../../desktop/ui/mecode-mark.png").as_slice(),
    )
}

async fn notification_worker() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../web/notifications.js"),
    )
}

/// Проверяет, что CLI агентов установлены.
async fn health(State(hub): State<Arc<Hub>>) -> Json<serde_json::Value> {
    async fn version(bin: &str) -> Option<String> {
        let mut cmd = tokio::process::Command::new(bin);
        cmd.arg("--version").kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let out = tokio::time::timeout(std::time::Duration::from_secs(8), cmd.output()).await.ok()?.ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
    let cfg = hub.config();
    let (claude, codex) = tokio::join!(version(&cfg.claude.bin), version(&cfg.codex.bin));
    Json(json!({ "ok": true, "claude": claude, "codex": codex }))
}

/// Заодно забывает список моделей: сюда приходят после установки и входа.
async fn agents_ready(State(hub): State<Arc<Hub>>) -> impl axum::response::IntoResponse {
    hub.forget_models().await;
    Json(hub.agents_ready().await)
}

async fn list_rooms(State(hub): State<Arc<Hub>>) -> Json<Vec<mecode_core::hub::RoomView>> {
    Json(hub.list_rooms())
}

#[derive(Deserialize)]
struct CreateRoom {
    #[serde(default)]
    title: String,
    #[serde(default)]
    workspace: String,
    #[serde(default)]
    quick: bool,
    reuse_empty: Option<String>,
}

async fn create_room(State(hub): State<Arc<Hub>>, Json(body): Json<CreateRoom>) -> ApiResult<mecode_core::Room> {
    if body.quick {
        Ok(Json(hub.create_quick_room(&body.workspace, body.reuse_empty.as_deref())?))
    } else {
        Ok(Json(hub.create_room(&body.title, &body.workspace)?))
    }
}

async fn get_room(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<mecode_core::hub::RoomView> {
    Ok(Json(hub.room(&id)?))
}

#[derive(Deserialize)]
struct ParentRoom {
    parent_id: Option<String>,
}

async fn set_parent(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<ParentRoom>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.set_room_parent(&id, body.parent_id)?))
}

#[derive(Deserialize)]
struct Rename {
    title: String,
}

async fn rename_room(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<Rename>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.rename(&id, &body.title)?))
}

#[derive(Deserialize)]
struct Archive {
    archived: bool,
}

async fn set_archived(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<Archive>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.set_archived(&id, body.archived)?))
}

async fn clear_context(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.clear_context(&id)?))
}

#[derive(Deserialize)]
struct CompactBody {
    summary: String,
    #[serde(default)]
    up_to: Option<u64>,
}

/// Черновик сводки для сжатия: интерфейс показывает его для проверки перед `compact`.
async fn claude_context(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<mecode_core::model::ContextReport> {
    Ok(Json(hub.claude_context(&id).await?))
}

async fn compact_preview(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    let (summary, up_to) = hub.preview_summary_at(&id)?;
    Ok(Json(json!({ "summary": summary, "up_to": up_to })))
}

#[derive(Deserialize)]
struct CompactSessions {
    #[serde(default)]
    agent: Option<AgentId>,
    #[serde(default)]
    wish: String,
}

/// Claude Code и Codex сжимают собственные сессии. Ответ приходит сразу, итог — сообщением в чате.
async fn compact_sessions(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(body): Json<CompactSessions>,
) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.compact_sessions(&id, body.agent, &body.wish)?))
}

async fn reset_agent(State(hub): State<Arc<Hub>>, Path((id, agent)): Path<(String, AgentId)>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.reset_agent(&id, agent)?))
}

#[derive(Deserialize)]
struct Aside {
    agent: AgentId,
    question: String,
    #[serde(default)]
    stream: bool,
}

/// Вопрос в сторону: ответ не попадает в чат. Разрыв соединения останавливает агента.
async fn aside(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<Aside>) -> Result<Response, ApiError> {
    if !body.stream {
        return Ok(Json(json!({ "answer": hub.aside(&id, body.agent, &body.question).await? })).into_response());
    }
    // Жизненный цикл запроса ограничен телом ответа. Медленному читателю достаточно последнего снимка.
    let (tx, rx) = tokio::sync::watch::channel(String::new());
    let work = Box::pin(async move { hub.aside_with_preview(&id, body.agent, &body.question, Some(tx)).await });
    let lines = futures_util::stream::unfold(Some((work, rx)), |state| async move {
        let (mut work, mut rx) = state?;
        let (line, next) = tokio::select! {
            biased;
            result = &mut work => (match result {
                Ok(answer) => json!({ "answer": answer }),
                Err(error) => json!({ "error": format!("{error:#}") }),
            }, None),
            Ok(()) = rx.changed() => {
                let line = json!({ "preview": &*rx.borrow_and_update() });
                (line, Some((work, rx)))
            }
        };
        Some((Ok::<_, std::convert::Infallible>(format!("{line}\n")), next))
    });
    Ok(([(header::CONTENT_TYPE, "application/x-ndjson"), (header::CACHE_CONTROL, "no-store")],
        axum::body::Body::from_stream(lines)).into_response())
}

async fn compact(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(body): Json<CompactBody>,
) -> ApiResult<mecode_core::Room> {
    let room = match body.up_to {
        Some(up_to) => hub.compact_at(&id, &body.summary, up_to)?,
        None => hub.compact(&id, &body.summary)?,
    };
    Ok(Json(room))
}

#[derive(Deserialize)]
struct CodeBody {
    program: String,
    #[serde(default)]
    ops: Vec<String>,
    #[serde(default)]
    limits: Option<mecode_core::code_mode::CodeLimits>,
}

/// Запуск программы Code Mode в изоляции ОС. Подтверждение «без песочницы» через API
/// не выдаётся: интерфейс не может доказать, что пользователь понимает риск.
async fn run_code(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(body): Json<CodeBody>,
) -> ApiResult<mecode_core::code_mode::CodeRunRecord> {
    let limits = body.limits.unwrap_or_default();
    limits.validate()?;
    let run = mecode_core::code_mode::CodeRun {
        workspace: PathBuf::new(),
        program: body.program,
        ops: body.ops,
        allow_unsandboxed: false,
    };
    Ok(Json(hub.run_code(&id, run, limits).await?))
}

#[derive(Deserialize)]
struct BranchBody {
    seq: u64,
    #[serde(default)]
    before: bool,
    #[serde(default)]
    title: Option<String>,
}

/// Ветка от сообщения: новый чат с копией истории до `seq`.
async fn branch(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(body): Json<BranchBody>,
) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.branch_at(&id, body.seq, body.title, body.before)?))
}

/// Доска чатов: окна, провода и последние слова чатов.
async fn canvas(State(hub): State<Arc<Hub>>) -> Json<mecode_core::hub::CanvasView> {
    Json(hub.canvas())
}

/// Новые места окон для раскладки. Доску это не меняет: её сохраняет окно, и раскладку можно отменить.
async fn arrange_board(Json(ask): Json<mecode_core::canvas_layout::Request>) -> ApiResult<mecode_core::canvas_layout::Layout> {
    Ok(Json(mecode_core::canvas_layout::arrange(&ask)?))
}

async fn save_board(
    State(hub): State<Arc<Hub>>,
    Path(board): Path<String>,
    Json(draft): Json<mecode_core::hub::BoardDraft>,
) -> ApiResult<serde_json::Value> {
    Ok(Json(json!({ "revision": hub.save_board(&board, draft)? })))
}

/// Повтор сбойного запуска: агент заново обрабатывает те же сообщения.
async fn retry_run(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.retry_run(&id)?))
}

/// «Повторить отсюда» из записи прогона.
async fn repeat_run(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.repeat_run(&id)?))
}

/// Записи прогонов доски: кто когда работал, что кому передал и сколько потратил.
async fn replays(State(hub): State<Arc<Hub>>) -> Json<Vec<mecode_core::hub::Replay>> {
    Json(hub.replays())
}

/// Журнал запусков чата: состояние, длительность и причина сбоя каждого хода.
async fn room_runs(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Query(query): Query<CodeRunsQuery>,
) -> Json<Vec<mecode_core::runs::RunRecord>> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    Json(hub.runs(Some(&id), limit))
}

async fn cancel_code(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> Json<serde_json::Value> {
    Json(json!({ "canceled": hub.cancel_code_run(&id) }))
}

#[derive(Deserialize)]
struct NewArtifact {
    title: String,
    kind: String,
    text: String,
}

#[derive(Deserialize)]
struct ArtifactText {
    text: String,
}

#[derive(Deserialize)]
struct ArtifactExport {
    version: Option<u32>,
    #[serde(default)]
    replace: bool,
}

#[derive(Deserialize)]
struct RestorePaths {
    paths: Vec<String>,
}

async fn list_checkpoints(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
) -> ApiResult<Vec<mecode_core::checkpoints::Checkpoint>> {
    Ok(Json(hub.checkpoints(&id)?))
}

async fn create_checkpoint(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
) -> ApiResult<mecode_core::checkpoints::Checkpoint> {
    Ok(Json(hub.create_checkpoint(&id)?))
}

#[derive(Deserialize)]
struct PreviewQuery {
    path: String,
}

async fn preview_checkpoint(
    State(hub): State<Arc<Hub>>,
    Path((id, checkpoint)): Path<(String, String)>,
    Query(query): Query<PreviewQuery>,
) -> ApiResult<mecode_core::checkpoints::CheckpointPreview> {
    Ok(Json(hub.preview_checkpoint(&id, &checkpoint, &query.path)?))
}

async fn restore_checkpoint(
    State(hub): State<Arc<Hub>>,
    Path((id, checkpoint)): Path<(String, String)>,
    Json(body): Json<RestorePaths>,
) -> ApiResult<mecode_core::checkpoints::RestoreResult> {
    Ok(Json(hub.restore_checkpoint(&id, &checkpoint, &body.paths)?))
}

async fn list_artifacts(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
) -> ApiResult<Vec<mecode_core::artifacts::Artifact>> {
    Ok(Json(hub.artifacts(&id)?))
}

async fn create_artifact(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(body): Json<NewArtifact>,
) -> ApiResult<mecode_core::artifacts::Artifact> {
    Ok(Json(hub.create_artifact(&id, &body.title, &body.kind, &body.text)?))
}

async fn add_artifact_version(
    State(hub): State<Arc<Hub>>,
    Path((id, artifact)): Path<(String, String)>,
    Json(body): Json<ArtifactText>,
) -> ApiResult<mecode_core::artifacts::Artifact> {
    Ok(Json(hub.add_artifact_version(&id, &artifact, &body.text)?))
}

async fn artifact_version(
    State(hub): State<Arc<Hub>>,
    Path((id, artifact, version)): Path<(String, String, u32)>,
) -> ApiResult<serde_json::Value> {
    let text = hub.artifact_version_text(&id, &artifact, version)?;
    Ok(Json(json!({ "version": version, "text": text })))
}

async fn export_artifact(
    State(hub): State<Arc<Hub>>,
    Path((id, artifact)): Path<(String, String)>,
    Json(body): Json<ArtifactExport>,
) -> ApiResult<serde_json::Value> {
    let path = hub.export_artifact_with(&id, &artifact, body.version, body.replace)?;
    Ok(Json(json!({ "path": path })))
}


#[derive(Deserialize)]
struct CodeRunsQuery {
    limit: Option<usize>,
}

async fn code_runs(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Query(query): Query<CodeRunsQuery>,
) -> Json<Vec<mecode_core::code_mode::CodeRunRecord>> {
    let limit = query.limit.unwrap_or(20).clamp(1, 200);
    Json(hub.code_runs(Some(&id), limit))
}

async fn delete_room(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    hub.delete(&id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn history_page(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Query(query): Query<mecode_core::hub::history::HistoryQuery>,
) -> ApiResult<mecode_core::hub::history::HistoryPage> {
    Ok(Json(hub.history_page_with_options(&id, query)?))
}

async fn messages(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<Vec<mecode_core::Message>> {
    Ok(Json(hub.messages(&id)?))
}

#[derive(Deserialize)]
struct SearchMessages {
    q: String,
}

async fn prompt_history(State(hub): State<Arc<Hub>>) -> Json<Vec<mecode_core::hub::RecentPrompt>> {
    Json(hub.recent_user_prompts(40))
}

async fn search_messages(
    State(hub): State<Arc<Hub>>,
    Query(search): Query<SearchMessages>,
) -> ApiResult<Vec<mecode_core::hub::MessageMatch>> {
    Ok(Json(hub.search_messages(&search.q)?))
}

#[derive(Deserialize)]
struct Send {
    #[serde(default)]
    text: String,
    #[serde(flatten)]
    opts: mecode_core::hub::SendOptions,
}

async fn start_pair(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<mecode_core::pair::PairStart>) -> ApiResult<mecode_core::pair::PairRun> {
    Ok(Json(hub.start_pair(&id, body).await?))
}

async fn send(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<Send>) -> ApiResult<mecode_core::Message> {
    Ok(Json(hub.send(&id, &body.text, body.opts)?))
}

#[derive(Deserialize)]
struct UploadQuery {
    name: String,
    key: Option<String>,
}

#[derive(Deserialize)]
struct UploadStatusQuery {
    key: String,
}

async fn upload_status(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<UploadStatusQuery>,
) -> ApiResult<Option<String>> {
    Ok(Json(hub.pending_upload_id(&id, q.key.parse()?)?))
}

/// Тело запроса — сырые байты файла, имя — в `?name=`.
async fn upload(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<UploadQuery>,
    body: axum::body::Bytes,
) -> ApiResult<mecode_core::Attachment> {
    Ok(Json(hub.upload_attachment(&id, &q.name, &body, q.key.map(|k| k.parse()).transpose()?)?))
}

#[derive(Deserialize, Default)]
struct Handoff {
    #[serde(default)]
    title: String,
    model: Option<mecode_core::hub::HandoffModel>,
    brief: Option<String>,
}

async fn handoff(State(hub): State<Arc<Hub>>, Path(id): Path<String>, body: Option<Json<Handoff>>) -> ApiResult<mecode_core::Room> {
    let body = body.map(|Json(body)| body).unwrap_or_default();
    Ok(Json(hub.handoff_with_brief(&id, &body.title, body.model, body.brief.as_deref())?))
}

async fn list_prompts(State(hub): State<Arc<Hub>>) -> Json<Vec<mecode_core::SavedPrompt>> {
    Json(hub.prompts())
}

#[derive(Deserialize)]
struct PromptBody {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    text: String,
}

async fn save_prompt(State(hub): State<Arc<Hub>>, Json(b): Json<PromptBody>) -> ApiResult<mecode_core::SavedPrompt> {
    Ok(Json(hub.save_prompt(mecode_core::SavedPrompt { id: b.id, title: b.title, text: b.text })?))
}

async fn delete_prompt(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    hub.delete_prompt(&id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn stop(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    hub.stop(&id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn stop_agent(
    State(hub): State<Arc<Hub>>,
    Path((id, agent)): Path<(String, AgentId)>,
) -> ApiResult<serde_json::Value> {
    hub.stop_agent(&id, agent)?;
    Ok(Json(json!({"ok": true})))
}

async fn acp_profiles(State(hub): State<Arc<Hub>>) -> Json<serde_json::Value> {
    let preferences = hub.preferences();
    let disabled = hub.disabled_agents(&preferences);
    let profiles: Vec<_> = preferences.acp_profiles.iter().map(|(id, profile)| {
        json!({"id": id, "name": profile.name, "alias": profile.alias, "enabled": !disabled.contains(&id)})
    }).collect();
    Json(json!({"profiles": profiles, "disabled_agents": disabled}))
}

#[derive(Deserialize)]
struct SetTarget {
    target: Target,
    /// Чат переходит от агента, у которого кончился лимит.
    #[serde(default)]
    from: Option<AgentId>,
}

async fn set_target(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<SetTarget>) -> ApiResult<serde_json::Value> {
    hub.move_target(&id, body.target, body.from)?;
    Ok(Json(json!({ "ok": true })))
}

/// `null` возвращает обычный чат.
async fn set_mode(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(mode): Json<Option<mecode_core::chat_mode::ChatMode>>) -> ApiResult<serde_json::Value> {
    hub.set_mode(&id, mode)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ChangeFile {
    #[serde(default)]
    part: usize,
    path: String,
}

async fn change_diff(State(hub): State<Arc<Hub>>, Path((id, seq)): Path<(String, u64)>, Query(file): Query<ChangeFile>) -> ApiResult<serde_json::Value> {
    let diff = tokio::task::spawn_blocking(move || hub.change_diff(&id, seq, file.part, &file.path)).await.map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "diff": diff })))
}

#[derive(Deserialize)]
struct ChangeUndo {
    undo: bool,
}

/// `undo: false` возвращает отменённые правки.
async fn undo_changes(State(hub): State<Arc<Hub>>, Path((id, seq)): Path<(String, u64)>, Json(body): Json<ChangeUndo>) -> ApiResult<serde_json::Value> {
    tokio::task::spawn_blocking(move || hub.undo_changes(&id, seq, body.undo)).await.map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ResumeUpdate {
    agent: AgentId,
    wait: bool,
}

/// Продолжить, когда обновится лимит. `wait: false` отменяет ожидание.
async fn set_resume(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<ResumeUpdate>) -> ApiResult<serde_json::Value> {
    hub.set_resume(&id, body.agent, body.wait)?;
    Ok(Json(json!({ "ok": true })))
}

/// Круг на доске: `resume` продолжает остановленный, `stop` останавливает оба чата.
async fn cycle_action(State(hub): State<Arc<Hub>>, Path((id, action)): Path<(String, String)>) -> ApiResult<serde_json::Value> {
    match action.as_str() {
        "resume" => hub.resume_cycle(&id)?,
        "stop" => hub.stop_cycle(&id)?,
        _ => return Err(anyhow::anyhow!("неизвестное действие").into()),
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct RaiseAnswer {
    accept: bool,
}

/// Взять модель сильнее подобранной или убрать предложение.
async fn raise_model(State(hub): State<Arc<Hub>>, Path((id, agent)): Path<(String, AgentId)>, Json(body): Json<RaiseAnswer>) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.raise_model(&id, agent, body.accept).await?))
}

#[derive(Deserialize)]
struct AgentUpdate {
    #[serde(flatten)]
    settings: AgentSettings,
    #[serde(default)]
    enable_files: bool,
}

async fn set_agent(
    State(hub): State<Arc<Hub>>,
    Path((id, agent)): Path<(String, AgentId)>,
    Json(body): Json<AgentUpdate>,
) -> ApiResult<mecode_core::Room> {
    Ok(Json(hub.set_agent_access(&id, agent, body.settings, body.enable_files)?))
}

async fn models(State(hub): State<Arc<Hub>>) -> Json<mecode_core::hub::Models> {
    Json(hub.models().await)
}

async fn providers(State(hub): State<Arc<Hub>>) -> Json<Vec<mecode_core::hub::ProviderInfo>> {
    Json(hub.providers())
}

async fn limits(State(hub): State<Arc<Hub>>) -> Json<mecode_core::hub::AllLimits> {
    Json(hub.limits())
}

#[derive(Deserialize)]
struct RefreshQuery {
    /// `?claude=false` — не трогать Claude (его проверка тратит квоту).
    #[serde(default = "yes")]
    claude: bool,
    /// `?codex=false` — не трогать Codex.
    #[serde(default = "yes")]
    codex: bool,
    /// `?profile=acp-...` — обновить карточку конкретного API-профиля.
    #[serde(default)]
    profile: Option<String>,
}

fn yes() -> bool {
    true
}

async fn refresh_limits(
    State(hub): State<Arc<Hub>>,
    axum::extract::Query(q): axum::extract::Query<RefreshQuery>,
) -> Json<mecode_core::hub::LimitsRefresh> {
    let profile = q
        .profile
        .and_then(|id| <mecode_core::model::AgentId as TryFrom<String>>::try_from(id).ok());
    Json(hub.refresh_limits_sel(q.claude, q.codex, profile).await)
}

#[derive(Deserialize)]
struct TokenQuery {
    room_id: Option<String>,
    limit: Option<usize>,
}

/// Журнал расхода токенов и сравнение до/после сжатия. Позволяет сравнивать
/// одинаковые задачи: оценка запроса на ход, ответ и измерение провайдера.
async fn daily_tokens(
    State(hub): State<Arc<Hub>>,
    Json(edges): Json<Vec<i64>>,
) -> ApiResult<Vec<mecode_core::usage_chart::Day>> {
    let path = hub.data_dir().join("tokens.jsonl");
    let days = tokio::task::spawn_blocking(move || mecode_core::usage_chart::daily(&path, &edges)).await??;
    Ok(Json(days))
}

async fn token_summary(
    State(hub): State<Arc<Hub>>,
    Json(query): Json<mecode_core::usage_chart::ReportRequest>,
) -> ApiResult<mecode_core::usage_chart::Report> {
    let path = hub.data_dir().join("tokens.jsonl");
    Ok(Json(tokio::task::spawn_blocking(move || query.read(&path)).await??))
}

async fn token_expenses(
    State(hub): State<Arc<Hub>>,
    Json(query): Json<mecode_core::usage_chart::ExpenseRequest>,
) -> ApiResult<mecode_core::usage_chart::Expenses> {
    let path = hub.data_dir().join("tokens.jsonl");
    Ok(Json(tokio::task::spawn_blocking(move || query.read(&path)).await??))
}

async fn tokens(State(hub): State<Arc<Hub>>, Query(query): Query<TokenQuery>) -> Json<serde_json::Value> {
    let room_id = query.room_id.as_deref();
    let limit = query.limit.unwrap_or(100).clamp(1, 100_000);
    let (entries, comparison) = hub.token_report(room_id, limit);
    Json(json!({
        "entries": entries,
        "comparison": {
            "before": totals(&comparison.before),
            "after": totals(&comparison.after),
        },
    }))
}

fn totals(value: &mecode_core::tokens::TokenTotals) -> serde_json::Value {
    json!({
        "turns": value.turns,
        "prompt_tokens": value.prompt_tokens,
        "response_tokens": value.response_tokens,
        "average_prompt_tokens": value.average_prompt_tokens(),
    })
}

#[derive(Deserialize)]
struct ResearchSearch {
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

async fn research_search(
    State(hub): State<Arc<Hub>>,
    Json(body): Json<ResearchSearch>,
) -> ApiResult<Vec<mecode_core::research::Source>> {
    Ok(Json(hub.web_search(&body.query, body.limit.unwrap_or(5)).await?))
}

#[derive(Deserialize)]
struct ResearchFetch {
    url: String,
}

async fn research_fetch(
    State(hub): State<Arc<Hub>>,
    Json(body): Json<ResearchFetch>,
) -> ApiResult<mecode_core::research::SourcePage> {
    Ok(Json(hub.web_fetch(&body.url).await?))
}

#[derive(Deserialize)]
struct ResearchMessage {
    question: String,
    urls: Vec<String>,
}

/// Готовое сообщение с выдержками источников: его отправляют в чат как обычный текст.
async fn research_message(
    State(hub): State<Arc<Hub>>,
    Json(body): Json<ResearchMessage>,
) -> ApiResult<serde_json::Value> {
    let text = hub.research_message(&body.question, &body.urls).await?;
    Ok(Json(json!({ "text": text })))
}

/// Расписания: ядро хранит их и запускает, пока работает процесс Mecode.
async fn list_automations(State(hub): State<Arc<Hub>>) -> ApiResult<Vec<mecode_core::automations::Automation>> {
    Ok(Json(hub.automations()?))
}

async fn save_automation(
    State(hub): State<Arc<Hub>>,
    Json(draft): Json<mecode_core::automations::AutomationDraft>,
) -> ApiResult<mecode_core::automations::Automation> {
    Ok(Json(hub.save_automation(draft)?))
}

async fn delete_automation(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<serde_json::Value> {
    hub.delete_automation(&id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn run_automation(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
) -> ApiResult<mecode_core::automations::Automation> {
    Ok(Json(hub.run_automation_now(&id)?))
}

async fn events(State(hub): State<Arc<Hub>>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| stream_events(hub, socket))
}

async fn stream_events(hub: Arc<Hub>, mut socket: WebSocket) {
    let mut rx = hub.subscribe();
    let mut previews = previews::Previews::default();
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(ev) => {
                    let Some(text) = previews.encode(ev) else { continue };
                    if socket.send(WsMessage::Text(text.into())).await.is_err() { break; }
                }
                // Клиент отстал: просим его перечитать состояние через REST.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    previews.reset();
                    let resync = json!({ "type": "resync" }).to_string();
                    if socket.send(WsMessage::Text(resync.into())).await.is_err() { break; }
                }
                Err(_) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(WsMessage::Text(input))) => {
                    if let Some(text) = previews.request(&hub, &input)
                        && socket.send(WsMessage::Text(text.into())).await.is_err() { break; }
                }
                _ => {}
            }
        }
    }
}
