use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::get};
use mecode_core::{Hub, hub::ConcurrencyStatus, preferences::Preferences};

use crate::ApiResult;

pub fn routes() -> Router<Arc<Hub>> {
    Router::new()
        .route("/api/settings", get(settings).put(set_settings).patch(patch_settings))
        .route("/api/settings/concurrency", get(concurrency))
        .route("/api/settings/environment", axum::routing::put(set_environment))
}

async fn settings(State(hub): State<Arc<Hub>>) -> Json<Preferences> {
    Json(redacted(hub.preferences()))
}

async fn set_settings(
    State(hub): State<Arc<Hub>>,
    Json(preferences): Json<Preferences>,
) -> ApiResult<Preferences> {
    Ok(Json(redacted(hub.replace_preferences_keep_environment(preferences)?)))
}

async fn patch_settings(
    State(hub): State<Arc<Hub>>,
    Json(patch): Json<serde_json::Value>,
) -> ApiResult<Preferences> {
    let mut patch = patch;
    if let Some(object) = patch.as_object_mut() {
        object.remove("environment");
    }
    Ok(Json(redacted(hub.patch_preferences(patch)?)))
}

#[derive(serde::Deserialize)]
struct EnvChange {
    #[serde(default)]
    project: Option<String>,
    name: String,
    #[serde(default)]
    value: Option<String>,
}

async fn set_environment(State(hub): State<Arc<Hub>>, Json(change): Json<EnvChange>) -> ApiResult<Preferences> {
    hub.set_env_var(change.project.as_deref(), &change.name, change.value)?;
    Ok(Json(redacted(hub.preferences())))
}

/// Значения переменных среды наружу не отдаём: клиент видит только имена.
fn redacted(mut preferences: Preferences) -> Preferences {
    for value in preferences.environment.global.values_mut() {
        value.clear();
    }
    for vars in preferences.environment.projects.values_mut() {
        for value in vars.values_mut() {
            value.clear();
        }
    }
    preferences
}

async fn concurrency(State(hub): State<Arc<Hub>>) -> Json<ConcurrencyStatus> {
    Json(hub.concurrency())
}
