//! Ключи локального API. Любая программа на компьютере может открыть порт на 127.0.0.1,
//! а через API агенты выполняют команды, поэтому одного адреса мало.

use axum::extract::Request;
use axum::http::{Method, header::HeaderName};
use serde::Serialize;

pub(crate) const TOKEN_HEADER: HeaderName = HeaderName::from_static("x-mecode-token");

/// Новые при каждом запуске, на диск не пишутся.
#[derive(Clone, Serialize)]
pub struct ApiKeys {
    pub(crate) api: String,
    /// Только чтение файлов чата: попадает в адреса картинок и страниц, которые видят их содержимое.
    pub(crate) files: String,
}

impl ApiKeys {
    pub fn random() -> Self {
        let key = || format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        Self { api: key(), files: key() }
    }

    /// Адрес, по которому браузер получает ключ. Часть после `#` не уходит на сервер и в журналы.
    pub fn link(&self, address: std::net::SocketAddr) -> String {
        format!("http://{address}/#token={}", self.api)
    }

    /// Проверяет запрос на адрес 127.0.0.1.
    pub(crate) fn allow(&self, request: &Request) -> bool {
        let path = request.uri().path();
        if is_shell(path) {
            return true;
        }
        if request.headers().get(TOKEN_HEADER).is_some_and(|given| same(given.as_bytes(), &self.api)) {
            return true;
        }
        // WebSocket, картинки и видео не умеют передавать заголовки: ключ стоит в адресе.
        let expected = match path {
            "/api/events" => &self.api,
            _ if is_file(path) && matches!(*request.method(), Method::GET | Method::HEAD) => &self.files,
            _ => return false,
        };
        let query = request.uri().query().unwrap_or_default();
        query.split('&').find_map(|part| part.strip_prefix("token=")).is_some_and(|given| same(given.as_bytes(), expected))
    }
}

/// Оболочка интерфейса без данных о чатах.
fn is_shell(path: &str) -> bool {
    path == "/plugin-sandbox.html" || (path != "/api/devices/pair" && crate::is_public_interface(path))
}

fn is_file(path: &str) -> bool {
    path.strip_prefix("/api/rooms/").and_then(|rest| rest.split_once('/')).is_some_and(|(_, tail)| tail == "file")
}

/// Время сравнения не зависит от того, сколько символов совпало.
fn same(given: &[u8], expected: &str) -> bool {
    given.len() == expected.len() && given.iter().zip(expected.bytes()).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::http::StatusCode;
    use mecode_core::{Config, Hub};
    use tower::ServiceExt;

    async fn status(app: &Router, method: &str, uri: &str, headers: &[(&str, &str)]) -> StatusCode {
        let mut request = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7878");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap().status()
    }

    #[tokio::test]
    async fn loopback_requests_need_the_key_of_this_launch() {
        let dir = std::env::temp_dir().join(format!("mecode-keys-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let keys = ApiKeys::random();
        let app = crate::router(hub, keys.clone());
        let (api, files) = (keys.api.as_str(), keys.files.as_str());
        let previous = ApiKeys::random().api;

        for path in ["/", "/mecode.png", "/plugin-sandbox.html"] {
            assert_eq!(status(&app, "GET", path, &[]).await, StatusCode::OK, "{path}");
        }
        // Так настройки меняла любая локальная программа: без Origin и без ключа.
        let agent = "/api/rooms/x/agents/claude";
        for (method, path) in [("GET", "/api/rooms"), ("PUT", agent), ("GET", "/api/events"), ("POST", "/api/devices/pair")] {
            assert_eq!(status(&app, method, path, &[]).await, StatusCode::UNAUTHORIZED, "{path}");
            let old = [("x-mecode-token", previous.as_str())];
            assert_eq!(status(&app, method, path, &old).await, StatusCode::UNAUTHORIZED, "{path}");
        }
        assert_eq!(status(&app, "GET", "/api/rooms", &[("x-mecode-token", api)]).await, StatusCode::OK);
        let foreign = [("x-mecode-token", api), ("origin", "https://example.com")];
        assert_eq!(status(&app, "GET", "/api/rooms", &foreign).await, StatusCode::FORBIDDEN);

        // Ключ в адресе действует только там, где заголовок передать нельзя.
        let query = |path: &str, key: &str| format!("{path}?path=a.png&token={key}");
        assert_eq!(status(&app, "GET", &query("/api/rooms", api), &[]).await, StatusCode::UNAUTHORIZED);
        assert_ne!(status(&app, "GET", &query("/api/events", api), &[]).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(&app, "GET", &query("/api/rooms/x/file", files), &[]).await, StatusCode::NOT_FOUND);

        // Ключ файлов виден открытой странице и не даёт ничего, кроме чтения файлов чата.
        assert_eq!(status(&app, "GET", &query("/api/events", files), &[]).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(&app, "GET", "/api/rooms", &[("x-mecode-token", files)]).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(&app, "GET", &query("/api/rooms/x/checkpoints/file", files), &[]).await, StatusCode::UNAUTHORIZED);

        // Окно Mecode спрашивает разрешение на заголовок до самого запроса, ещё без ключа.
        let preflight = Request::builder().method("OPTIONS").uri("/api/rooms").header("host", "127.0.0.1:7878")
            .header("origin", "http://tauri.localhost")
            .header("access-control-request-method", "GET")
            .header("access-control-request-headers", "x-mecode-token");
        let reply = app.clone().oneshot(preflight.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let allowed = reply.headers()["access-control-allow-headers"].to_str().unwrap();
        assert!(allowed.contains("x-mecode-token"), "{allowed}");
        drop(app);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Тело запроса приходит позже заголовков, а то и вовсе не приходит. Причину отказа программа узнаёт всё равно.
    #[tokio::test]
    async fn a_refusal_reaches_a_client_that_is_still_sending() {
        use std::time::{Duration, Instant};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = std::env::temp_dir().join(format!("mecode-refuse-{}", uuid::Uuid::new_v4()));
        let hub = Hub::new(Config::default(), &dir).unwrap();
        let (address, server) = crate::serve(hub, 0, ApiKeys::random()).await.unwrap();
        for body in [Some("{\"permission\":\"full\"}"), None] {
            let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
            let head = format!("PUT /api/rooms/x/agents/claude HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: 21\r\nConnection: close\r\n\r\n");
            stream.write_all(head.as_bytes()).await.unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Some(body) = body {
                stream.write_all(body.as_bytes()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let (start, mut reply) = (Instant::now(), String::new());
            stream.read_to_string(&mut reply).await.unwrap_or_else(|error| panic!("обрыв вместо ответа, тело {body:?}: {error}"));
            assert!(reply.starts_with("HTTP/1.1 401") && reply.contains("Нужен ключ доступа"), "{reply}");
            assert!(start.elapsed() < Duration::from_secs(10), "отказ не ждёт бесконечно");
        }
        server.abort();
        let _ = std::fs::remove_dir_all(dir);
    }
}
