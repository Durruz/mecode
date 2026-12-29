//! Один снимок данных для проверки запуска. За планом не нужно загружать
//! отдельную страницу истории в окно.
use super::{run_review_get, ReviewRecord, ReviewStore};
use crate::workspace::{workspace_git_status, GitStatus};
use mecode_core::{runs::RunRecord, Hub};
use serde::Serialize;
use std::sync::Arc;
use tauri::State;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewContext {
    run: Option<RunRecord>,
    record: ReviewRecord,
    git: Option<GitStatus>,
    steps: Vec<Step>,
    has_plan: bool,
    plan_version: String,
    diff_version: String,
}

#[derive(Serialize)]
struct Step {
    text: String,
    verification: bool,
}

// Совместимо с адресами замечаний, сохранёнными окном до переноса на Rust:
// длина и FNV-1a считаются по кодовым единицам UTF-16.
fn version(text: &str) -> String {
    let mut hash = 2166136261_u32;
    let mut len = 0;
    for ch in text.encode_utf16() {
        hash = (hash ^ u32::from(ch)).wrapping_mul(16777619);
        len += 1;
    }
    format!("{len}-{hash:x}")
}

fn bullet(line: &str) -> Option<String> {
    let line = line.trim_start();
    let (marker, rest) = line.split_once(char::is_whitespace)?;
    let numbered = marker
        .strip_suffix(['.', ')'])
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    if !numbered && !matches!(marker, "-" | "*" | "•") || rest.trim().is_empty() {
        return None;
    }
    Some(rest.replace("**", "").trim().to_owned())
}

fn plan_steps(text: &str) -> Vec<Step> {
    let mut lines: Vec<_> = text.lines().filter_map(bullet).take(20).collect();
    if lines.is_empty() {
        let mut paragraph = String::new();
        for line in text.lines().chain([""]) {
            if line.trim().is_empty() {
                if !paragraph.is_empty() {
                    lines.push(paragraph.trim().to_owned());
                    paragraph.clear();
                    if lines.len() == 12 {
                        break;
                    }
                }
            } else {
                if !paragraph.is_empty() {
                    paragraph.push('\n');
                }
                paragraph.push_str(line);
            }
        }
    }
    lines
        .into_iter()
        .map(|text| {
            let lower = text.to_lowercase();
            let verification = [
                "провер", // i18n: основа слова в тексте плана
                "тест",
                "test",
                "build",
                "сборк", // i18n: основа слова в тексте плана
                "lint",
                "typecheck",
            ]
            .iter()
            .any(|needle| lower.contains(needle));
            Step { text, verification }
        })
        .collect()
}

#[tauri::command]
pub async fn run_review_context(
    hub: State<'_, Arc<Hub>>,
    store: State<'_, ReviewStore>,
    room_id: String,
) -> Result<ReviewContext, String> {
    let run = hub.runs(Some(&room_id), 1).pop();
    let run_id = run.as_ref().map(|r| r.id.clone());
    let mut record = run_review_get(store, room_id.clone(), run_id.clone())?;
    let plan = hub.review_plan(&room_id);
    let steps = plan
        .as_ref()
        .map(|(_, text)| plan_steps(text))
        .unwrap_or_default();
    let plan_version = match &plan {
        Some((seq, text)) if !steps.is_empty() => version(&format!("{seq}:{text}")),
        _ => "no-plan".into(),
    };
    let git = workspace_git_status(hub, room_id).await.ok();
    let changes = git
        .iter()
        .flat_map(GitStatus::review_paths)
        .map(|(path, status)| format!("{path}:{status}"))
        .collect::<Vec<_>>()
        .join("|");
    let diff_version = version(&format!(
        "{}:{changes}",
        run_id.as_deref().unwrap_or("no-run")
    ));
    // Версии внутри уже сохранённых замечаний не меняются.
    if let Some(id) = run_id {
        record.run_id = id;
    }
    record.plan_version = plan_version.clone();
    record.diff_version = diff_version.clone();
    Ok(ReviewContext {
        run,
        record,
        git,
        steps,
        has_plan: plan.is_some(),
        plan_version,
        diff_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compatible_with_existing_note_versions() {
        assert_eq!(version("🚀Я"), "3-778f6235");
        assert_eq!(version("no-run:"), "7-d8fa16e0");
    }
    #[test]
    fn steps_handle_lists_and_plain_paragraphs() {
        let steps = plan_steps("План\r\n  1. **Код**\r\n2) Проверить\r\n• BUILD\n- Тесты\n* lint");
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].text, "Код");
        assert!(!steps[0].verification);
        assert!(steps[1..].iter().all(|s| s.verification));
        assert_eq!(plan_steps("a\nb\n \nc")[0].text, "a\nb");
        assert_eq!(plan_steps(&"- x\n".repeat(25)).len(), 20);
        assert_eq!(plan_steps(&"x\n\n".repeat(25)).len(), 12);
        assert!(plan_steps("  \r\n").is_empty());
    }
}
