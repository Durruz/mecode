//! Bounded, local project overview. Never run project code or follow directory links.
use mecode_core::{
    model::{select_notes, ProjectContext},
    Hub,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::State;

fn reparse(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}
fn manifest(path: &Path, deps: &mut BTreeSet<String>) {
    let mut text = String::new();
    let Ok(file) = std::fs::File::open(path) else {
        return;
    };
    if file.take(128 * 1024).read_to_string(&mut text).is_err() {
        return;
    }
    let mut add = |s: &str| {
        if !s.is_empty()
            && s.len() <= 56
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "@./_-".contains(c))
            && deps.len() < 80
        {
            deps.insert(s.to_owned());
        }
    };
    if path.ends_with("package.json") {
        if let Ok(pkg) = serde_json::from_str::<Value>(&text) {
            for k in ["dependencies", "devDependencies"] {
                if let Some(obj) = pkg[k].as_object() {
                    for name in obj.keys() {
                        add(name);
                    }
                }
            }
        }
    } else if path.ends_with("Cargo.toml") {
        let mut section = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                section = matches!(line, "[dependencies]" | "[workspace.dependencies]");
            }
            if section {
                if let Some((key, _)) = line.split_once('=') {
                    add(key.trim());
                }
            }
        }
    } else if path.ends_with("requirements.txt") {
        for line in text.lines().map(str::trim) {
            if !line.starts_with(['-', '#']) && !line.contains(['/', ':', '@']) {
                add(line
                    .split(['=', '<', '>', '[', ';', ' ', '~', '!'])
                    .next()
                    .unwrap_or(""));
            }
        }
    }
}
fn overview(root: &Path) -> Result<Value, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut pending = VecDeque::from([(PathBuf::new(), 0)]);
    let mut langs = BTreeMap::<&str, usize>::new();
    let mut files = 0;
    let mut seen = 0;
    let mut truncated = false;
    let mut dirs = BTreeSet::new();
    let mut manifests = BTreeSet::new();
    let mut deps = BTreeSet::new();
    'scan: while let Some((rel, depth)) = pending.pop_front() {
        let Ok(entries) = std::fs::read_dir(root.join(&rel)) else {
            if depth == 0 {
                return Err("Папка проекта недоступна".into());
            }
            truncated = true;
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > 5000 {
                truncated = true;
                break 'scan;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.')
                || name.chars().any(char::is_control)
                || matches!(
                    name.to_lowercase().as_str(),
                    "vendor"
                        | "target"
                        | "node_modules"
                        | "dist"
                        | "build"
                        | "bin"
                        | "obj"
                        | "out"
                        | "venv"
                        | "__pycache__"
                        | "coverage"
                        | "secrets"
                        | "credentials"
                        | "env"
                        | "cache"
                )
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if reparse(&meta) {
                continue;
            }
            let path = rel.join(&name);
            if meta.is_dir() {
                if depth == 0 && name.len() < 90 {
                    dirs.insert(name);
                }
                if depth < 4 && pending.len() < 220 {
                    pending.push_back((path, depth + 1));
                } else {
                    truncated = true;
                }
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            files += 1;
            if matches!(
                name.as_str(),
                "Cargo.toml"
                    | "package.json"
                    | "go.mod"
                    | "pyproject.toml"
                    | "requirements.txt"
                    | "pom.xml"
                    | "CMakeLists.txt"
                    | "build.gradle"
                    | "tauri.conf.json"
                    | "composer.json"
                    | "Dockerfile"
            ) && manifests.len() < 24
            {
                manifests.insert(path.to_string_lossy().replace('\\', "/"));
                if meta.len() <= 128 * 1024 {
                    manifest(&entry.path(), &mut deps);
                }
            }
            let lang = match path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
            {
                "rs" => "Rust",
                "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
                "ts" | "tsx" => "TypeScript",
                "vue" => "Vue",
                "py" => "Python",
                "go" => "Go",
                "cs" => "C#",
                "cpp" | "c" | "h" => "C/C++",
                "java" => "Java",
                "kt" => "Kotlin",
                "php" => "PHP",
                "swift" => "Swift",
                "rb" => "Ruby",
                "css" | "scss" => "CSS",
                "html" => "HTML",
                _ => continue,
            };
            *langs.entry(lang).or_default() += 1;
        }
    }
    let mut ranked: Vec<_> = langs.into_iter().collect();
    ranked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let mut lines = vec![format!(
        "Карта проекта · файлов: {files}{}",
        if truncated {
            " (частичный обзор)"
        } else {
            ""
        }
    )];
    for (label, values) in [
        (
            "Языки",
            ranked
                .iter()
                .map(|(k, n)| format!("{k} ({n})"))
                .collect::<Vec<_>>(),
        ),
        ("Папки", dirs.into_iter().take(16).collect()),
        ("Манифесты", manifests.into_iter().take(10).collect()),
        ("Зависимости", deps.into_iter().take(22).collect()),
    ] {
        if !values.is_empty() {
            lines.push(format!(
                "{label}: {}",
                values.join(", ").chars().take(320).collect::<String>()
            ));
        }
    }
    Ok(json!({"text":lines.join("\n"),"files":files,"partial":truncated}))
}

#[tauri::command]
pub async fn project_map(hub: State<'_, Arc<Hub>>, room_id: String) -> Result<Value, String> {
    let root = hub
        .room(&room_id)
        .map_err(|e| e.to_string())?
        .room
        .workspace;
    tauri::async_runtime::spawn_blocking(move || overview(&root))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn project_memory(
    hub: State<'_, Arc<Hub>>,
    room_id: String,
    query: String,
) -> Result<Value, String> {
    let workspace = hub
        .room(&room_id)
        .map_err(|e| e.to_string())?
        .room
        .workspace;
    let prefs = hub.preferences();
    let scope = hub.memory_scope(&workspace);
    let local = prefs
        .project_context
        .get(&scope)
        .cloned()
        .unwrap_or_default();
    let project = ProjectContext::merged_for(&prefs.project_context, &workspace);
    let budget = if prefs.memory_budget_chars == 0 {
        2000
    } else {
        prefs.memory_budget_chars
    };
    let notes = select_notes(&project.memory, &query, budget);
    let used: usize = notes
        .iter()
        .map(|note| note.text.trim().chars().count() + 3)
        .sum();
    Ok(
        json!({"scope":scope,"notes":local.memory,"all":project.memory,"selected":notes,"budget":budget,"used":used}),
    )
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteChange {
    room_id: String,
    scope: String,
    id: String,
    text: Option<String>,
    pinned: bool,
    source: Option<u64>,
    expected: Option<String>,
}

#[tauri::command]
pub fn update_project_note(
    hub: State<'_, Arc<Hub>>,
    change: NoteChange,
) -> Result<(), String> {
    let NoteChange { room_id, scope, id, text, pinned, source, expected } = change;
    hub.update_project_note(&room_id, scope, id, text, pinned, source, expected)
        .map_err(|e| e.to_string())
}
