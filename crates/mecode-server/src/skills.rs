//! Список навыков агентов: папки с `SKILL.md` у пользователя, Codex и в проекте.
//! Только чтение названия и описания из заголовка файла.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{Json, Router, extract::{Query, State}, routing::get};
use mecode_core::Hub;
use serde::{Deserialize, Serialize};

use crate::ApiResult;

const MAX_SKILLS: usize = 300;
const MAX_HEADER_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// Откуда навык: `claude`, `codex` или `project`.
    pub source: &'static str,
}

#[derive(Deserialize)]
struct SkillsQuery {
    room: Option<String>,
}

pub fn routes() -> Router<Arc<Hub>> {
    Router::new().route("/api/skills", get(skills))
}

async fn skills(State(hub): State<Arc<Hub>>, Query(query): Query<SkillsQuery>) -> ApiResult<Vec<Skill>> {
    let workspace = query.room.as_deref().and_then(|id| hub.room(id).ok()).map(|view| view.room.workspace);
    let found = tokio::task::spawn_blocking(move || scan(dirs::home_dir().as_deref(), workspace.as_deref()))
        .await
        .map_err(|error| anyhow::anyhow!("не удалось прочитать навыки: {error}"))?;
    Ok(Json(found))
}

/// Ищет навыки в `~/.claude/skills`, `~/.codex/skills` и `<проект>/.claude/skills`.
pub fn scan(home: Option<&Path>, workspace: Option<&Path>) -> Vec<Skill> {
    let mut roots: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(workspace) = workspace {
        roots.push((workspace.join(".claude").join("skills"), "project"));
    }
    if let Some(home) = home {
        roots.push((home.join(".claude").join("skills"), "claude"));
        roots.push((home.join(".codex").join("skills"), "codex"));
    }
    let mut found: Vec<Skill> = Vec::new();
    for (root, source) in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for entry in entries.flatten() {
            if found.len() >= MAX_SKILLS {
                break;
            }
            let dir = entry.path();
            // Символические ссылки не раскрываем: навык должен лежать внутри своей папки.
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Some(skill) = read_skill(&dir.join("SKILL.md"), &dir, source) else { continue };
            if !found.iter().any(|known| known.name == skill.name) {
                found.push(skill);
            }
        }
    }
    found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    found
}

fn read_skill(file: &Path, dir: &Path, source: &'static str) -> Option<Skill> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(file).ok()?.take(MAX_HEADER_BYTES).read_to_string(&mut text).ok()?;
    let (name, description) = parse_header(&text);
    let fallback = dir.file_name()?.to_string_lossy().into_owned();
    let name = name.filter(|name| valid_name(name)).unwrap_or(fallback);
    valid_name(&name).then(|| Skill { name, description: description.unwrap_or_default(), source })
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | ' '))
}

/// Читает `name` и `description` из YAML-заголовка между `---`. Многострочные значения обрезаются до первой строки.
pub fn parse_header(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut description) = (None, None);
    for line in lines {
        let line = line.trim_end();
        if line.trim() == "---" {
            break;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
        match key.trim() {
            "name" if !value.is_empty() => name = Some(value),
            "description" if !value.is_empty() && description.is_none() => {
                description = Some(value.chars().take(300).collect());
            }
            _ => {}
        }
    }
    (name, description)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_front_matter() {
        let text = "---\nname: pdf\ndescription: \"Работа с PDF\"\nother: 1\n---\n# Тело";
        assert_eq!(parse_header(text), (Some("pdf".into()), Some("Работа с PDF".into())));
        assert_eq!(parse_header("без заголовка"), (None, None));
    }

    #[test]
    fn scans_user_codex_and_project_skills_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("mecode-skills-{}", std::process::id()));
        let make = |root: &str, folder: &str, body: &str| {
            let path = dir.join(root).join(folder);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("SKILL.md"), body).unwrap();
        };
        make("home/.claude/skills", "pdf", "---\nname: pdf\ndescription: PDF\n---\n");
        make("home/.codex/skills", "pdf", "---\nname: pdf\ndescription: дубль\n---\n");
        make("home/.codex/skills", "deploy", "---\ndescription: Выкладка\n---\n");
        make("work/.claude/skills", "review", "---\nname: review\ndescription: Ревью\n---\n");
        make("home/.claude/skills", "bad", "---\nname: \"x/../y\"\n---\n");
        let found = scan(Some(&dir.join("home")), Some(&dir.join("work")));
        let names: Vec<_> = found.iter().map(|skill| (skill.name.as_str(), skill.source)).collect();
        assert_eq!(names, [("bad", "claude"), ("deploy", "codex"), ("pdf", "claude"), ("review", "project")]);
        assert_eq!(found.iter().find(|skill| skill.name == "pdf").unwrap().description, "PDF");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
