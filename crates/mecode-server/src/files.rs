//! Выдача файлов чата для панели просмотра: фото, видео, звук, PDF, HTML, текст.
//! Отдаёт только файлы внутри папки чата, папки данных чата и дополнительных папок проекта.
//! Файлы, похожие на секреты, не отдаются. Диапазоны байтов поддерживаются (перемотка видео).

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    extract::{Path as UrlPath, Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use mecode_core::Hub;
use serde::Deserialize;
use tower::ServiceExt;
use tower_http::services::ServeFile;

#[derive(Deserialize)]
struct FileQuery {
    path: String,
    view: Option<u64>,
}

pub fn routes() -> Router<Arc<Hub>> {
    Router::new().route("/api/rooms/{id}/file", get(serve))
}

/// Части пути, указывающие на секреты: такие файлы не показываем.
fn sensitive_component(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".git" | ".ssh" | ".aws" | ".gnupg" | ".kube" | ".npmrc" | ".netrc" | ".pypirc" | "id_rsa" | "id_ed25519" | "passwd" | "shadow"
    ) || lower.starts_with(".env")
        || ["secret", "credential", "password", "token"]
            .iter()
            .any(|part| lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == *part || word.strip_suffix('s') == Some(*part)))
}

fn on_network(path: &Path) -> bool {
    use std::path::Prefix;
    matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_)))
}

/// Приводит запрошенный путь к настоящему файлу внутри одного из разрешённых корней.
pub fn resolve(roots: &[PathBuf], workspace: &Path, requested: &str) -> Result<PathBuf, &'static str> {
    let text = requested.trim();
    if text.is_empty() || text.len() > 2000 || text.contains('\0') {
        return Err("Некорректный путь");
    }
    // file:///D:/папка/файл и ссылки с лишним начальным слэшем перед буквой диска.
    let text = text.strip_prefix("file:///").or_else(|| text.strip_prefix("file://")).unwrap_or(text);
    let text = match text.as_bytes() {
        [b'/', letter, b':', ..] if letter.is_ascii_alphabetic() => &text[1..],
        _ => text,
    };
    let path = PathBuf::from(text);
    let full = if path.is_absolute() { path } else { workspace.join(path) };
    // Даже проверка сетевого пути обращается к чужому компьютеру и передаёт ему имя пользователя Windows.
    if on_network(&full) && !roots.iter().any(|root| full.starts_with(root)) {
        return Err("Файл вне папок этого чата");
    }
    let canonical = full.canonicalize().map_err(|_| "Файл не найден")?;
    if !canonical.is_file() {
        return Err("Это не файл");
    }
    let root = roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .find(|root| canonical.starts_with(root))
        .ok_or("Файл вне папок этого чата")?;
    let inside = canonical.strip_prefix(&root).map_err(|_| "Файл вне папок этого чата")?;
    let blocked = inside.components().any(|part| match part {
        Component::Normal(name) => sensitive_component(&name.to_string_lossy()),
        _ => false,
    });
    if blocked {
        return Err("Файл похож на секрет и не показывается");
    }
    Ok(canonical)
}

fn roots_for(hub: &Hub, room_id: &str) -> Result<(Vec<PathBuf>, PathBuf), &'static str> {
    let room = hub.room(room_id).map_err(|_| "Чат не найден")?.room;
    let mut roots = vec![room.workspace.clone()];
    if let Ok(storage) = hub.room_storage_path(room_id) {
        roots.push(storage);
    }
    let context = mecode_core::model::ProjectContext::merged_for(&hub.preferences().project_context, &room.workspace);
    roots.extend(context.folders.iter().map(PathBuf::from));
    Ok((roots, room.workspace))
}

/// Файл, который можно показать в этом чате: из его папки, хранилища или папок проекта. Секреты не отдаём.
pub fn room_file(hub: &Hub, room_id: &str, requested: &str) -> Result<PathBuf, &'static str> {
    let (roots, workspace) = roots_for(hub, room_id)?;
    resolve(&roots, &workspace, requested)
}

async fn serve(
    State(hub): State<Arc<Hub>>,
    UrlPath(id): UrlPath<String>,
    Query(query): Query<FileQuery>,
    request: Request,
) -> Response {
    let preview = query.view.is_some();
    let found = tokio::task::spawn_blocking(move || {
        room_file(&hub, &id, &query.path)
    })
    .await;
    let path = match found {
        Ok(Ok(path)) => path,
        Ok(Err(message)) => {
            let status = if message == "Файл не найден" || message == "Чат не найден" { StatusCode::NOT_FOUND } else { StatusCode::FORBIDDEN };
            return (status, message).into_response();
        }
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let mut response = match ServeFile::new(&path).oneshot(request).await {
        Ok(response) => response.map(Body::new),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let headers = response.headers_mut();
    // У просмотра свой адрес для каждого открытия. В ленте сохраняем повторное
    // использование изображений, иначе пересоздание сообщений сдвигает прокрутку.
    if preview {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    let active = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.contains("html") || kind.contains("svg") || kind.contains("xml"));
    // Страницы открываются во фрейме с адреса сервера и не должны получить доступ к API: без скриптов.
    // Остальные типы (PDF, видео) песочница сломала бы, а скриптов в них нет.
    if active {
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    }
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_inside_roots_and_hides_secrets() {
        let base = std::env::temp_dir().join(format!("mecode-files-{}", std::process::id()));
        let work = base.join("work");
        let outside = base.join("outside");
        std::fs::create_dir_all(work.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(work.join("sub").join("pic.png"), b"x").unwrap();
        std::fs::write(work.join(".env"), b"K=1").unwrap();
        std::fs::write(work.join("api-token.txt"), b"x").unwrap();
        std::fs::write(outside.join("other.txt"), b"x").unwrap();
        let roots = vec![work.clone()];

        let ok = resolve(&roots, &work, "sub/pic.png").unwrap();
        assert!(ok.ends_with("pic.png"));
        assert!(resolve(&roots, &work, &work.join("sub").join("pic.png").to_string_lossy()).is_ok(), "абсолютный путь внутри корня");
        assert!(resolve(&roots, &work, "sub/../../outside/other.txt").is_err(), "выход через ..");
        assert!(resolve(&roots, &work, &outside.join("other.txt").to_string_lossy()).is_err(), "файл вне корня");
        assert!(resolve(&roots, &work, ".env").is_err());
        assert!(resolve(&roots, &work, "api-token.txt").is_err());
        assert!(resolve(&roots, &work, "sub").is_err(), "папка не файл");
        assert!(resolve(&roots, &work, "нет.png").is_err());
        #[cfg(windows)]
        for remote in [r"\\192.0.2.1\share\pic.png", "//192.0.2.1/share/pic.png", r"\\?\UNC\192.0.2.1\share\pic.png"] {
            assert_eq!(resolve(&roots, &work, remote), Err("Файл вне папок этого чата"), "к чужому компьютеру не обращаемся: {remote}");
        }
        let url = format!("file:///{}", work.join("sub").join("pic.png").to_string_lossy().replace('\\', "/"));
        assert!(resolve(&roots, &work, &url).is_ok(), "ссылка file:///");
        std::fs::remove_dir_all(base).unwrap();
    }
}
