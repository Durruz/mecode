//! HTTP API «Автопилота»: запуск, статус, пауза и остановка работы в комнате.
//! Сам порядок шагов, пределы и паузы ведёт ядро (`mecode_core::hub::persistent`).

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use mecode_core::{
    Hub,
    persistent::{PersistentRun, PersistentStart},
};

use crate::ApiResult;

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/rooms/{id}/persistent", get(status).post(start))
        .route("/api/rooms/{id}/persistent/stop", post(stop))
        .route("/api/rooms/{id}/persistent/pause", post(pause))
        .route("/api/rooms/{id}/persistent/resume", post(resume))
        .route("/api/rooms/{id}/persistent/extend", post(extend))
}

async fn status(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
) -> ApiResult<Option<PersistentRun>> {
    Ok(Json(hub.persistent_status(&id)?))
}

async fn start(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(body): Json<PersistentStart>,
) -> ApiResult<PersistentRun> {
    Ok(Json(hub.start_autopilot(&id, body).await?))
}

async fn pause(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<PersistentRun> {
    Ok(Json(hub.change_persistent(&id, false, false)?))
}

async fn resume(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<PersistentRun> {
    Ok(Json(hub.change_persistent(&id, true, false)?))
}

/// Продолжить, когда кончились время, шаги или бюджет: добавляет столько же, сколько было при запуске.
async fn extend(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<PersistentRun> {
    Ok(Json(hub.change_persistent(&id, true, true)?))
}

async fn stop(State(hub): State<Arc<Hub>>, Path(id): Path<String>) -> ApiResult<PersistentRun> {
    Ok(Json(hub.stop_persistent(&id)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode, header};
    use mecode_core::Config;
    use tower::ServiceExt;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("mecode-{name}-{}", uuid::Uuid::new_v4()))
    }

    fn keys() -> crate::ApiKeys {
        crate::ApiKeys { api: "test-key".into(), files: "test-files".into() }
    }

    async fn call(
        app: &Router,
        method: Method,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "127.0.0.1")
            .header("x-mecode-token", keys().api);
        let body = match body {
            Some(value) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(value.to_string())
            }
            None => Body::empty(),
        };
        let response = app.clone().oneshot(builder.body(body).unwrap()).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null))
    }

    fn error_text(value: &serde_json::Value) -> String {
        value["error"].as_str().unwrap_or_default().to_string()
    }

    #[tokio::test]
    async fn persistent_routes_validate_and_report_missing_run() -> anyhow::Result<()> {
        let dir = temp_dir("http-persistent-off");
        let hub = Hub::new(Config::default(), &dir)?;
        let room = hub.create_room("Режим", &dir.to_string_lossy())?;
        let app = crate::router(hub.clone(), keys());
        let base = format!("/api/rooms/{}/persistent", room.id);

        let (status, run) = call(&app, Method::GET, &base, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(run.is_null(), "без запуска статус пустой: {run}");

        let (status, error) = call(
            &app,
            Method::POST,
            &base,
            Some(serde_json::json!({"objective": "   ", "agent": "claude"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(error_text(&error).contains("цель"), "{error}");

        let (status, error) = call(&app, Method::POST, &format!("{base}/stop"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(error_text(&error).contains("непрерывного запуска нет"), "{error}");

        let (status, _) = call(&app, Method::GET, "/api/rooms/нет-такой-комнаты/persistent", None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        drop(app);
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[tokio::test]
    async fn persistent_start_and_stop_roundtrip_through_http() -> anyhow::Result<()> {
        let dir = temp_dir("http-persistent-on");
        // Локальный сервер принимает запрос и не отвечает: ход ждёт ответа и не тратит квоту.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let hub = Hub::new(Config::default(), &dir)?;
        let profile = mecode_core::AgentId::AcpProfile(uuid::Uuid::new_v4());
        let room = hub.create_room("Режим", &dir.to_string_lossy())?;
        let app = crate::router(hub.clone(), keys());
        let base = format!("/api/rooms/{}/persistent", room.id);

        let (status, settings) = call(
            &app,
            Method::PATCH,
            "/api/settings",
            Some(serde_json::json!({
                "max_concurrent_agents": 1,
                "acp_profiles": {"entries": {profile.name(): {
                    "name": "Тест", "alias": "test", "launch": {"bin": "", "args": []},
                    "chat_api": {"base_url": format!("http://127.0.0.1:{port}/v1"), "models": ["demo"], "keyed": false}
                }}}
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{settings}");
        // Модели через API сначала открывают файлы проекта: с одним текстом работать не над чем.
        let wanted = serde_json::json!({"objective": "Довести тесты до зелёного", "agent": profile.name()});
        let (status, error) = call(&app, Method::POST, &base, Some(wanted.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(error_text(&error).contains("Только текст"), "{error}");
        hub.set_agent_access(&room.id, profile, mecode_core::AgentSettings { permission: mecode_core::Permission::Edits, ..Default::default() }, true)?;

        // Без лимитов в теле действуют значения по умолчанию: 50 раундов и 120 минут.
        // Свободный слот сразу запускает первый раунд, поэтому rounds уже равен 1.
        let (status, run) = call(
            &app,
            Method::POST,
            &base,
            Some(wanted),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{run}");
        assert_eq!(run["objective"], "Довести тесты до зелёного");
        assert_eq!(run["agent"], profile.name());
        assert_eq!(run["status"], "active");
        assert_eq!(run["rounds"], 1);
        assert_eq!(run["max_rounds"], 50);
        assert_eq!(run["max_minutes"], 120);
        assert!(run["started_at"].is_string(), "{run}");
        let id = run["id"].as_str().expect("id запуска").to_string();

        // Повторный запуск при активном цикле отклоняется.
        let (status, error) = call(
            &app,
            Method::POST,
            &base,
            Some(serde_json::json!({"objective": "Ещё раз", "agent": profile.name()})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(error_text(&error).contains("уже работает"), "{error}");

        let (status, current) = call(&app, Method::GET, &base, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(current["id"], id.as_str());
        assert_eq!(current["rounds"], 1);

        let (status, stopped) = call(&app, Method::POST, &format!("{base}/stop"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(stopped["status"], "stopped");
        assert_eq!(stopped["reason"], "Остановлено пользователем");

        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        drop(app);
        drop(hub);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
