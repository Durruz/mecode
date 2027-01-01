use mecode_core::{
    agents::{chat_api::{self, ChatApi}, tuning::{Tuning, Tunings}},
    AgentId, Hub,
};
use std::sync::Arc;
use tauri::State;

fn saved(hub: &Hub, id: AgentId, base: &str) -> Result<ChatApi, String> {
    let api = hub
        .preferences()
        .acp_profiles
        .get(id)
        .and_then(|p| p.chat_api.clone())
        .ok_or("Профиль моделей не найден")?;
    if api.base_url != base {
        return Err("Для другого адреса создайте новый профиль".into());
    }
    Ok(api)
}

fn resolve(
    hub: &Hub,
    id: Option<AgentId>,
    base: &str,
    key: Option<String>,
) -> Result<Option<String>, String> {
    let previous = id
        .map(|id| saved(hub, id, base).map(|api| (api, id)))
        .transpose()?;
    match (key, previous) {
        (Some(k), _) => Ok(Some(k)),
        (None, Some((api, id))) => api.key(id).map_err(|e| e.to_string()),
        _ => Ok(None),
    }
}

#[tauri::command]
pub async fn chat_catalog(
    hub: State<'_, Arc<Hub>>,
    id: Option<AgentId>,
    base_url: String,
    key: Option<String>,
) -> Result<chat_api::Catalog, String> {
    let base = chat_api::endpoint(&base_url).map_err(|e| e.to_string())?;
    let key = resolve(&hub, id, &base, key)?;
    let mut list = chat_api::catalog(&base, key.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    if let Some(k) = key {
        list.models.retain(|name| !name.contains(&k));
        list.abilities.retain(|name, _| !name.contains(&k));
    }
    Ok(list)
}

/// Какие поля настройки модель не приняла: имя поля и ответ сервиса. Пусто — приняла всё.
#[tauri::command]
pub async fn chat_check(
    hub: State<'_, Arc<Hub>>,
    id: Option<AgentId>,
    base_url: String,
    key: Option<String>,
    model: String,
    tuning: Tuning,
) -> Result<Vec<(String, String)>, String> {
    let base = chat_api::endpoint(&base_url).map_err(|e| e.to_string())?;
    let key = resolve(&hub, id, &base, key)?;
    chat_api::check(&base, key.as_deref(), &model, &tuning).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn chat_probe(
    hub: State<'_, Arc<Hub>>,
    id: Option<AgentId>,
    base_url: String,
    key: Option<String>,
    model: String,
) -> Result<String, String> {
    let base = chat_api::endpoint(&base_url).map_err(|e| e.to_string())?;
    let key = resolve(&hub, id, &base, key)?;
    chat_api::probe(&base, key.as_deref(), &model)
        .await
        .map_err(|e| e.to_string())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    id: Option<AgentId>,
    base_url: String,
    models: Vec<String>,
    model_efforts: Option<Vec<(String, Vec<String>)>>,
    name: String,
    alias: String,
    key: Option<String>,
    #[serde(default)]
    remove_key: bool,
    /// Настройка моделей: общая под пустым именем и своя у каждой. Не прислали — остаётся прежняя.
    tuning: Option<Tunings>,
}

#[tauri::command]
pub fn chat_save(hub: State<'_, Arc<Hub>>, connection: Connection) -> Result<String, String> {
    let Connection {
        id,
        base_url,
        models,
        model_efforts,
        name,
        alias,
        key,
        remove_key,
        tuning,
    } = connection;
    let base_url = chat_api::endpoint(&base_url).map_err(|e| e.to_string())?;
    let old = id.map(|id| saved(&hub, id, &base_url)).transpose()?;
    let id = id.unwrap_or_else(|| AgentId::AcpProfile(uuid::Uuid::new_v4()));
    let keyed = old.as_ref().is_some_and(|api| api.keyed);
    if remove_key && key.is_some() {
        return Err("Выберите удаление или замену ключа".into());
    }
    let mut model_efforts = model_efforts.unwrap_or_else(|| old.as_ref().map(|api| api.model_efforts.clone()).unwrap_or_default());
    model_efforts.retain(|(id, _)| models.contains(id));
    let api = ChatApi {
        model_efforts,
        base_url,
        models,
        generation: None,
        keyed: !remove_key && (keyed || key.is_some()),
    };
    api.validate().map_err(|e| e.to_string())?;
    let name = name.trim();
    let alias = alias.trim();
    let previous = if let Some(k) = &key {
        if k.len() >= 6
            && (name.contains(k)
                || alias.contains(k)
                || api.base_url.contains(k)
                || api.models.iter().any(|m| m.contains(k)))
        {
            return Err("Ключ должен быть только в поле ключа".into());
        }
        let previous = old.as_ref().and_then(|a| a.key(id).ok().flatten());
        api.save_key(id, k).map_err(|e| e.to_string())?;
        previous
    } else {
        None
    };
    let patch = serde_json::json!({"acp_profiles":{"entries":{id.name():{
        "name":name,"alias":alias,"launch":{"bin":"","args":[]},"chat_api":api
    }}}});
    if let Err(e) = hub.patch_preferences(patch) {
        if let Some(k) = previous {
            api.save_key(id, &k)
                .map_err(|_| "Не удалось восстановить ключ. Введите его снова.")?;
        } else if key.is_some() {
            api.forget_key(id);
        }
        return Err(e.to_string());
    }
    if let Some(tuning) = tuning {
        hub.tune_connection(id, tuning).map_err(|e| e.to_string())?;
    }
    if remove_key && keyed {
        api.forget_key(id);
    }
    Ok(id.name())
}
