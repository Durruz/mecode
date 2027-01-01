//! Маршруты «Штаба»: снимок, номер версии и сохранение задач или открытия сайта.
//! Логика и хранилище живут в ядре (`mecode_core::shtab`, `hub::shtab`).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use mecode_core::Hub;
use mecode_core::shtab::{Draft, SaveError, Snapshot};
use serde_json::{Value, json};

use crate::ApiError;

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/shtab/action", axum::routing::post(action))
        .route("/api/shtab", get(snapshot).put(save))
        .route("/api/shtab/revision", get(revision))
}

pub(crate) async fn hook(State(hub):State<Arc<Hub>>, headers:axum::http::HeaderMap,Json(v):Json<Value>)->StatusCode {
    let key=headers.get("x-shtab-hook").and_then(|v|v.to_str().ok()).unwrap_or_default();
    if hub.desk_hook(key,v).is_ok(){StatusCode::NO_CONTENT}else{StatusCode::FORBIDDEN}
}

async fn action(State(hub): State<Arc<Hub>>, Json(command): Json<Value>) -> Response {
    let change=match command["op"].as_str(){
        Some("dispatch")=>hub.dispatch_desk(&command),
        Some("answer_chat")=>hub.answer_desk_chat(&command).map(|_|Value::Null),
        Some(op @ ("say"|"direct"|"talk_move"))=>{
            let asked=if op=="talk_move" {hub.talk_move(&command)} else {hub.talk_say(&command)};
            asked.map(|(id,agents)|{crate::events::notify(&hub,&id,agents);json!({"id":id})})
        }
        Some("approve")=>hub.start_desk_chat(command["id"].as_str().unwrap_or_default(),command["room"].as_str().unwrap_or_default()).map(|_|Value::Null),
        _=>hub.desk_action(command)
    };
    match change {
        Ok(result) => Json(json!({"result":result,"snapshot":hub.shtab()})).into_response(),
        Err(error) => ApiError(error).into_response()
    }
}

async fn snapshot(State(hub): State<Arc<Hub>>) -> Json<Snapshot> {
    Json(hub.shtab())
}

async fn revision(State(hub): State<Arc<Hub>>) -> Json<Value> {
    Json(json!({ "revision": hub.shtab_revision() }))
}

/// Устаревшая `revision` даёт 409 со свежим снимком и ничего не перезаписывает.
async fn save(State(hub): State<Arc<Hub>>, Json(draft): Json<Draft>) -> Response {
    match hub.save_shtab(draft) {
        Ok(snapshot) => Json(snapshot).into_response(),
        Err(SaveError::Stale) => (StatusCode::CONFLICT, Json(hub.shtab())).into_response(),
        Err(SaveError::Invalid(error)) => ApiError(error).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use mecode_core::Config;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use crate::ApiKeys;

    struct Bench {
        hub: Arc<Hub>,
        app: Router,
        dir: PathBuf,
        api: String,
        files: String,
    }

    impl Bench {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("mecode-shtab-http-{}", uuid::Uuid::new_v4()));
            let mut config = Config::default();
            config.claude.bin = dir.join("not-an-agent").to_string_lossy().into_owned();
            config.codex.bin = config.claude.bin.clone();
            let hub = Hub::new(config, &dir).unwrap();
            let keys = ApiKeys::random();
            let (api, files) = (keys.api.clone(), keys.files.clone());
            Self { app: crate::router(hub.clone(), keys), hub, dir, api, files }
        }

        async fn call(&self, method: &str, path: &str, body: Option<Value>, headers: &[(&str, &str)]) -> (StatusCode, Value) {
            let mut request = Request::builder().method(method).uri(path).header("host", "127.0.0.1:7878");
            let has = |name: &str| headers.iter().any(|(key, _)| *key == name);
            if !has("x-mecode-token") {
                request = request.header("x-mecode-token", &self.api);
            }
            if body.is_some() {
                request = request.header("content-type", "application/json");
            }
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let body = body.map_or(Body::empty(), |value| Body::from(value.to_string()));
            let reply = self.app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
            let (parts, body) = reply.into_parts();
            let bytes = to_bytes(body, 1 << 22).await.unwrap();
            let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (parts.status, value)
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[tokio::test]
    async fn shtab_direct_messages_only_reach_their_owner() -> anyhow::Result<()> {
        use mecode_core::hub::talk::{Listener, lifetime};
        use std::time::Duration;
        let b = Bench::new();
        let (url, seen) = crate::events::tests::service().await;
        let subscribe = |agent: &str| -> anyhow::Result<String> {
            b.hub.desk_action(json!({"op":"permission", "id":agent, "mode":"write"}))?;
            let key = b.hub.desk_action(json!({"op":"rotate","id":agent}))?["key"].as_str().unwrap().to_owned();
            b.hub.listen(agent, &key, b.hub.subscription_version(), Listener {
                url: url.clone(), secret: "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw".into(), expires: lifetime(None),
            })?;
            Ok(key)
        };
        let dot = subscribe("dot")?;
        let duet = subscribe("duet")?;
        let path = "/api/shtab/action";
        let invalid = json!({"op":"direct","to":["dot","duet"],"text":"two"});
        assert!(b.call("POST", path, Some(invalid), &[]).await.0.is_client_error());
        let (status, data) = b.call("POST", path, Some(json!({"op":"direct","to":["dot"],"text":"private"})), &[]).await;
        assert_eq!(status, StatusCode::OK);
        let id = data["result"]["id"].as_str().unwrap();
        assert_eq!(data["snapshot"]["shared"]["talk"], json!([]));
        assert_eq!(data["snapshot"]["shared"]["direct"]["dot"][0]["id"], id);
        assert!(b.hub.talk_notification(id, "duet").is_none());
        tokio::time::timeout(Duration::from_secs(3), async {
            while !b.hub.shtab().shared.direct["dot"][0]["to"][0]["told_at"].is_string() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await?;
        {
            let deliveries = seen.lock().unwrap();
            assert_eq!(deliveries.len(), 1);
            assert_eq!(deliveries[0].0["x-mcp-subscription-id"], "sub_dot");
            let event: Value = serde_json::from_str(&deliveries[0].1)?;
            assert_eq!(event["data"], json!({"message":id,"text":"private","direct":true}));
        }
        let (group, _) = b.hub.talk_say(&json!({"to":["dot","duet"],"text":"public"}))?;
        let messages = |key: &str, args: Value| b.hub.hq_call(key, false, "messages", &args);
        assert_eq!(messages(&duet, json!({"message":id}))?, json!({"messages":[]}));
        assert!(!messages(&duet, json!({}))?.to_string().contains("private"));
        assert!(!b.hub.hq_call(&duet, false, "hq", &json!({}))?.to_string().contains("private"));
        let answer = json!({"message":id,"text":"personal answer"});
        assert!(b.hub.hq_call(&duet, false, "reply", &answer).is_err());
        let public = messages(&dot, json!({"message":group}))?;
        assert_eq!(public["messages"][0]["text"], "public");
        assert!(!public.to_string().contains("private"));
        let private = messages(&dot, json!({}))?;
        assert_eq!(private["direct"], true);
        assert_eq!(private["messages"][0]["text"], "private");
        assert!(!private.to_string().contains("public"));
        for _ in 0..2 {
            assert_eq!(b.hub.hq_call(&dot, false, "reply", &answer)?["ok"], true);
        }
        let s = b.hub.shtab().shared;
        assert_eq!(s.direct["dot"].len(), 2);
        assert_eq!(s.direct["dot"][1]["re"], id);
        assert_eq!(s.direct["dot"][0]["to"][0]["state"], "done");
        assert!(!messages(&dot, json!({}))?.to_string().contains("personal answer"));
        assert_eq!(s.talk.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn shtab_snapshot_contract_has_all_fields_and_fixed_agents() -> anyhow::Result<()> {
        let bench = Bench::new();
        let (status, snapshot) = bench.call("GET", "/api/shtab", None, &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(snapshot["version"], 1);
        assert!(snapshot["revision"].as_u64().is_some(), "revision целое: {snapshot}");
        assert!(snapshot["agents"].is_array() && snapshot["tasks"].is_array() && snapshot["events"].is_array());
        for (id, kind) in [("dot", "dot"), ("duet", "duet")] {
            let agent = snapshot["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == id).unwrap();
            assert_eq!(agent["kind"], kind);
            assert_eq!(agent["status"], "disconnected");
            assert!(agent["last_opened_at"].is_null());
            for field in ["id", "kind", "name", "status", "room_id", "project", "line", "question", "error", "last_opened_at", "updated_at", "run_id"] {
                assert!(agent.get(field).is_some(), "у агента есть поле {field}: {agent}");
            }
            assert!(agent["room_id"].is_null() && agent["question"].is_null() && agent["error"].is_null());
        }
        let (status, revision) = bench.call("GET", "/api/shtab/revision", None, &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(revision, json!({ "revision": snapshot["revision"] }));

        // Новый чат сам появляется в «Штабе» и поднимает версию живого снимка.
        let room = bench.hub.create_room("Кольца", &bench.dir.to_string_lossy())?;
        let (_, after) = bench.call("GET", "/api/shtab", None, &[]).await;
        assert!(after["revision"].as_u64().unwrap() > snapshot["revision"].as_u64().unwrap(), "живое изменение видно по revision");
        let chat = after["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == room.id).expect("чат в снимке");
        assert_eq!(chat["kind"], "chat");
        assert_eq!(chat["room_id"], room.id);
        assert_eq!(chat["status"], "idle");
        assert!(chat["line"].is_null() && chat["question"].is_null() && chat["error"].is_null());
        Ok(())
    }

    #[tokio::test]
    async fn shtab_save_returns_fresh_snapshot_and_conflict_does_not_overwrite() -> anyhow::Result<()> {
        let bench = Bench::new();
        let (_, snapshot) = bench.call("GET", "/api/shtab", None, &[]).await;
        let revision = snapshot["revision"].as_u64().unwrap();
        let tasks = json!([
            { "id": "t1", "title": "Собрать кольца", "status": "queued", "agent_id": null },
            { "id": "t2", "title": "Проверить камеру", "status": "review", "agent_id": "dot" }
        ]);
        let (status, saved) = bench.call("PUT", "/api/shtab", Some(json!({ "revision": revision, "tasks": tasks })), &[]).await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        assert_eq!(saved["revision"], revision + 1);
        assert_eq!(saved["tasks"][0]["id"], "t1");
        assert_eq!(saved["tasks"][0]["title"], "Собрать кольца");
        assert_eq!(saved["tasks"][1]["agent_id"], "dot");
        assert!(saved["tasks"][0]["updated_at"].is_string(), "время задачи заполнено сервером");
        assert!(saved["tasks"][0].get("agent_id").is_some(), "необязательное поле выходит как null");

        // Старая версия получает 409 со свежим снимком, а сохранённые задачи остаются на месте.
        let (status, conflict) = bench.call(
            "PUT",
            "/api/shtab",
            Some(json!({ "revision": revision, "tasks": [{ "id": "t1", "title": "Затёрто", "status": "done" }] })),
            &[],
        ).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(conflict["revision"], revision + 1);
        assert_eq!(conflict["tasks"][0]["title"], "Собрать кольца");
        assert_eq!(conflict["tasks"].as_array().unwrap().len(), 2, "чужая правка не затёрта");

        // Открытие сайта фиксирует время на сервере.
        let (status, opened) = bench.call("PUT", "/api/shtab", Some(json!({ "revision": revision + 1, "opened": "dot" })), &[]).await;
        assert_eq!(status, StatusCode::OK, "{opened}");
        assert_eq!(opened["revision"], revision + 2);
        let dot = opened["agents"].as_array().unwrap().iter().find(|agent| agent["id"] == "dot").unwrap();
        assert!(dot["last_opened_at"].is_string());
        assert_eq!(dot["status"], "disconnected");
        assert_eq!(dot["updated_at"], dot["last_opened_at"]);

        // Некорректные тела отклоняются и версию не двигают.
        for body in [
            json!({ "revision": revision + 2, "opened": "claude" }),
            json!({ "revision": revision + 2 }),
            json!({ "revision": revision + 2, "opened": "duet", "tasks": [] }),
            json!({ "revision": revision + 2, "tasks": [{ "id": "t1", "title": "", "status": "queued" }] }),
        ] {
            let (status, _) = bench.call("PUT", "/api/shtab", Some(body), &[]).await;
            assert!(status.is_client_error(), "{status}");
        }
        let (_, after) = bench.call("GET", "/api/shtab/revision", None, &[]).await;
        assert_eq!(after["revision"], revision + 2);
        Ok(())
    }

    #[tokio::test]
    async fn shtab_routes_keep_api_protection() {
        let bench = Bench::new();
        for (method, path, body) in [
            ("GET", "/api/shtab", None),
            ("GET", "/api/shtab/revision", None),
            ("PUT", "/api/shtab", Some(json!({"revision": 0, "opened": "dot"}))),
        ] {
            // Без ключа — 401.
            let (status, _) = bench.call(method, path, body.clone(), &[("x-mecode-token", "")]).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
            // Чужой ключ и ключ файлов не подходят.
            let wrong = "чужой-ключ";
            let (status, _) = bench.call(method, path, body.clone(), &[("x-mecode-token", wrong)]).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
            let (status, _) = bench.call(method, path, body.clone(), &[("x-mecode-token", &bench.files)]).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
            // Чужая страница не может писать от имени окна.
            let (status, _) = bench.call(method, path, body, &[("origin", "https://evil.example")]).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        }
        let (status, _) = bench.call("GET", "/api/shtab", None, &[]).await;
        assert_eq!(status, StatusCode::OK);
    }
}
