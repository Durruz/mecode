//! Команды десктопа для чтения внешних данных: сейчас — задачи GitHub.

use std::path::Path;
use std::sync::Arc;

use mecode_core::github::{open_issues, GithubIssue};
use mecode_core::model::ProjectContext;
use mecode_core::Hub;
use tauri::State;

/// Открытые задачи GitHub проекта. Чтение включается только явно в настройках
/// проекта; запись и доступ к закрытым репозиториям не выполняются.
#[tauri::command]
pub async fn github_issues(
    hub: State<'_, Arc<Hub>>,
    workspace: String,
) -> Result<Vec<GithubIssue>, String> {
    let preferences = hub.preferences();
    let project = ProjectContext::merged_for(&preferences.project_context, Path::new(&workspace));
    if !project.github_read {
        return Err("Доступ к задачам GitHub не выдан — включите чтение в настройках проекта".into());
    }
    let remote = git_remote(&workspace)?;
    open_issues(&remote, 20).await.map_err(|error| error.to_string())
}

fn git_remote(workspace: &str) -> Result<String, String> {
    let output = mecode_core::process::quiet(&mut std::process::Command::new("git"))
        .arg("-C")
        .arg(workspace)
        .args(["remote", "get-url", "origin"])
        .output()
        .map_err(|error| format!("git недоступен: {error}"))?;
    if !output.status.success() {
        return Err("В папке проекта нет origin — добавьте GitHub-репозиторий".into());
    }
    let remote = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if remote.is_empty() {
        return Err("origin пуст".into());
    }
    Ok(remote)
}
