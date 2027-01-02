//! Управление компьютером: состояние и ответы для окна, а для агентов — вход по MCP и посредник к нему.

use std::io::{BufRead, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mecode_core::Hub;
use mecode_core::computer::{KEY_HEADER, PATH, PLACE};
use mecode_core::hub::{ComputerAnswer, ComputerView};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ApiResult;

pub(crate) fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/computer", get(async |State(hub): State<Arc<Hub>>| Json(hub.computer_view())))
        .route("/api/computer/answer", post(answer))
        .route("/api/computer/stop", post(stop))
        .route("/api/rooms/{id}/computer", put(switch))
        .route(PATH, post(call))
        .route(mecode_core::code_mode::MCP_PATH, post(code_call).layer::<_, std::convert::Infallible>(axum::extract::DefaultBodyLimit::max(128 * 1024)))
}

#[derive(Deserialize)]
struct Reply {
    id: String,
    answer: ComputerAnswer,
}

async fn answer(State(hub): State<Arc<Hub>>, Json(reply): Json<Reply>) -> ApiResult<ComputerView> {
    hub.answer_computer(&reply.id, reply.answer)?;
    Ok(Json(hub.computer_view()))
}

async fn stop(State(hub): State<Arc<Hub>>) -> ApiResult<ComputerView> {
    hub.stop_computer()?;
    Ok(Json(hub.computer_view()))
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

async fn switch(State(hub): State<Arc<Hub>>, Path(id): Path<String>, Json(body): Json<Switch>) -> ApiResult<Value> {
    hub.set_computer(&id, body.on)?;
    Ok(Json(json!({ "ok": true })))
}

/// Вход для агентов. Ключ API сюда не нужен: у агента свой, и он открывает только эти инструменты.
async fn call(State(hub): State<Arc<Hub>>, headers: HeaderMap, Json(request): Json<Value>) -> Response {
    let key = headers.get(KEY_HEADER).and_then(|key| key.to_str().ok()).unwrap_or_default();
    match hub.computer_rpc(key, &request).await {
        Ok(Some(reply)) => Json(reply).into_response(),
        Ok(None) => StatusCode::ACCEPTED.into_response(),
        Err(error) => (StatusCode::FORBIDDEN, Json(json!({ "error": error.to_string() }))).into_response(),
    }
}

async fn code_call(State(hub): State<Arc<Hub>>, headers: HeaderMap, Json(request): Json<Value>) -> Response {
    let key = headers.get(KEY_HEADER).and_then(|key| key.to_str().ok()).unwrap_or_default();
    match hub.code_tool_rpc(key, &request).await {
        Ok(Some(reply)) => Json(reply).into_response(),
        Ok(None) => StatusCode::ACCEPTED.into_response(),
        Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}

/// Агент запускает `mecode --mcp-computer` как обычный MCP-сервер. Он ничего не решает и не хранит:
/// пересылает каждую строку ядру и печатает ответ. Работает, пока агент держит его ввод открытым.
pub fn computer_bridge() -> i32 {
    let place = std::env::var(PLACE).unwrap_or_default();
    let Some((address, key)) = place.split_once('/').map(|(address, key)| (address.to_owned(), key.to_owned())) else {
        eprintln!("Эту команду запускает сам Mecode."); // i18n: слова ядра
        return 2;
    };
    let waiting = Arc::new(AtomicUsize::new(0));
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() { continue; }
        let (address, key, waiting) = (address.clone(), key.clone(), waiting.clone());
        waiting.fetch_add(1, Ordering::SeqCst);
        // Пока человек думает над вопросом, агент может спросить что-то ещё.
        std::thread::spawn(move || {
            if let Some(reply) = forward(&address, &key, &line) {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "{reply}").and_then(|()| out.flush());
            }
            waiting.fetch_sub(1, Ordering::SeqCst);
        });
    }
    for _ in 0..40 {
        if waiting.load(Ordering::SeqCst) == 0 { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    0
}

fn forward(address: &str, key: &str, body: &str) -> Option<String> {
    let send = || -> std::io::Result<(String, String)> {
        let mut stream = std::net::TcpStream::connect(address)?;
        let path = if key.starts_with("code-") { mecode_core::code_mode::MCP_PATH }
            else if key.starts_with("hq-") { "/api/shtab/mcp" } else { PATH };
        write!(stream, "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n{KEY_HEADER}: {key}\r\n\
            Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply)?;
        let reply = String::from_utf8_lossy(&reply);
        let (head, body) = reply.split_once("\r\n\r\n").ok_or(std::io::ErrorKind::InvalidData)?;
        Ok((head.split(' ').nth(1).unwrap_or_default().to_owned(), body.to_owned()))
    };
    match send() {
        Ok((status, body)) if status == "200" => Some(body),
        Ok((status, _)) if status == "202" => None,
        _ => {
            let request: Value = serde_json::from_str(body).unwrap_or_default();
            let id = request.get("id").filter(|id| !id.is_null())?;
            Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "Mecode is closed or this tool is unavailable." } }).to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ApiKeys;
    use axum::body::Body;
    use axum::http::Request;
    use mecode_core::Config;
    use tower::ServiceExt;

    #[tokio::test]
    async fn agents_need_their_own_key_and_reach_nothing_else() {
        let dir = std::env::temp_dir().join(format!("mecode-computer-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let keys = ApiKeys::random();
        let api = keys.api.clone();
        let app = crate::router(hub, keys);
        let send = |uri: &str, header: &'static str, key: String, body: Value| {
            let request = Request::post(uri).header("host", "127.0.0.1:7878").header("content-type", "application/json").header(header, key);
            let (app, request) = (app.clone(), request.body(Body::from(body.to_string())).unwrap());
            async move { app.oneshot(request).await.unwrap().status() }
        };
        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        assert_eq!(send(PATH, KEY_HEADER, "чужой".escape_unicode().to_string(), list.clone()).await, StatusCode::FORBIDDEN);
        assert_eq!(send(PATH, "x-mecode-token", api, list).await, StatusCode::FORBIDDEN, "ключ окна сюда не подходит");
        assert_eq!(send(mecode_core::code_mode::MCP_PATH, KEY_HEADER, "нет".into(), json!({"id": 1, "method": "tools/list"})).await, StatusCode::FORBIDDEN);
        // Ответить за человека агент не может: для этого нужен ключ окна.
        let yes = json!({ "id": "x", "answer": "yes" });
        assert_eq!(send("/api/computer/answer", KEY_HEADER, "k".into(), yes).await, StatusCode::UNAUTHORIZED);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn bridge_forwards_lines_and_answers_when_mecode_is_gone() {
        let dir = std::env::temp_dir().join(format!("mecode-bridge-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let (address, _server) = crate::serve(hub, 0, ApiKeys::random()).await.unwrap();
        let ask = |address: String, body: &'static str| tokio::task::spawn_blocking(move || forward(&address, "нет", body));
        let reply = ask(address.to_string(), r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#).await.unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&reply).unwrap()["id"], 7);
        // Уведомление остаётся без ответа, даже если ядро закрыто.
        assert!(ask("127.0.0.1:9".into(), r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).await.unwrap().is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
