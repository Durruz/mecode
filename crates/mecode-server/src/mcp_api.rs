//! REST API для управления MCP-серверами (реестр инструментов).
//! GET    /api/mcp/servers       — список всех серверов (с признаком disabled)
//! PUT    /api/mcp/servers/{id}  — добавить/обновить сервер
//! DELETE /api/mcp/servers/{id}  — удалить сервер

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, put},
};
use mecode_core::{Hub, mcp::{McpServer, McpServerView}};

use crate::ApiResult;

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/mcp/servers", get(list))
        .route("/api/mcp/servers/{id}", put(upsert).delete(remove))
}

async fn list(State(hub): State<Arc<Hub>>) -> ApiResult<Vec<McpServerView>> {
    let prefs = hub.preferences();
    Ok(Json(prefs.mcp_servers.list_views()))
}

async fn upsert(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
    Json(server): Json<McpServer>,
) -> ApiResult<Vec<McpServerView>> {
    let mut prefs = hub.preferences();
    prefs.mcp_servers.register(id, server);
    let saved = hub.replace_preferences_keep_environment(prefs)?;
    Ok(Json(saved.mcp_servers.list_views()))
}

async fn remove(
    State(hub): State<Arc<Hub>>,
    Path(id): Path<String>,
) -> ApiResult<Vec<McpServerView>> {
    let mut prefs = hub.preferences();
    prefs.mcp_servers.remove(&id);
    let saved = hub.replace_preferences_keep_environment(prefs)?;
    Ok(Json(saved.mcp_servers.list_views()))
}
