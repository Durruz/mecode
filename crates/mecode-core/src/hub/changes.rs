//! Что изменилось в папке за один запуск режима: в итог «С проверкой» и «Автопилота» попадает только сделанное за него.
use super::*;

/// Состояние папки до начала работы.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Baseline {
    head: Option<String>,
    dirty: HashMap<String, Stamp>,
    /// Все файлы папки без Git. Агент часто пишет их командой, и по его действиям правок не видно.
    #[serde(default)]
    files: Option<HashMap<String, Stamp>>,
}

const MAX_FILES: usize = 20_000;
/// Скачанное и собранное: сделанным за запуск не считаем.
const GENERATED: [&str; 10] = [".git", "node_modules", ".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache", ".next", ".gradle", "target"];

type Stamp = Option<(u64, std::time::SystemTime)>;

fn git(workspace: &Path, args: &[&str]) -> Option<String> {
    let output = crate::process::quiet(std::process::Command::new("git").arg("-C").arg(workspace)
        .args(["--no-optional-locks", "-c", "core.quotepath=off"]).args(args)).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn dirty(workspace: &Path) -> Option<HashMap<String, Stamp>> {
    let root = PathBuf::from(git(workspace, &["rev-parse", "--show-toplevel"])?.trim());
    let list = git(workspace, &["status", "--porcelain=v1", "-z", "--no-renames", "-uall"])?;
    Some(list.split('\0').filter_map(|row| row.get(3..)).map(|path| {
        let stamp = root.join(path).metadata().ok().and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
        (path.to_owned(), stamp)
    }).collect())
}

/// `None` — файлов слишком много, чтобы перебирать их дважды.
fn listing(workspace: &Path) -> Option<HashMap<String, Stamp>> {
    let (mut found, mut queue) = (HashMap::new(), vec![workspace.to_path_buf()]);
    while let Some(folder) = queue.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            // Ссылка может вести куда угодно, в том числе по кругу.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() && !kind.is_symlink() {
                if !GENERATED.contains(&entry.file_name().to_string_lossy().as_ref()) { queue.push(entry.path()); }
            } else if kind.is_file() {
                if found.len() == MAX_FILES { return None; }
                let stamp = entry.metadata().ok().and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
                found.insert(relative(workspace, &entry.path().to_string_lossy()), stamp);
            }
        }
    }
    Some(found)
}

pub(super) fn baseline(workspace: &Path) -> Baseline {
    let dirty = dirty(workspace);
    Baseline {
        head: git(workspace, &["rev-parse", "HEAD"]).map(|head| head.trim().to_owned()),
        files: if dirty.is_none() { listing(workspace) } else { None },
        dirty: dirty.unwrap_or_default(),
    }
}

/// `None` — узнать нельзя: остаётся список со слов агента.
pub(super) fn since(workspace: &Path, before: &Baseline) -> Option<Vec<String>> {
    let (now, old) = match &before.files {
        Some(old) => (listing(workspace)?, old),
        None => (dirty(workspace)?, &before.dirty),
    };
    let mut files: Vec<String> = now.iter().filter(|(path, stamp)| old.get(*path) != Some(*stamp)).map(|(path, _)| path.clone()).collect();
    if before.files.is_some() { files.extend(old.keys().filter(|path| !now.contains_key(*path)).cloned()); }
    if let Some(head) = &before.head
        && let Some(committed) = git(workspace, &["diff", "--name-only", "-z", "--no-renames", head, "HEAD"])
    {
        files.extend(committed.split('\0').filter(|path| !path.is_empty()).map(String::from));
    }
    files.sort();
    files.dedup();
    files.truncate(200);
    Some(files)
}

/// Файлы, о правке которых агент сообщил после сообщения `since`.
pub(super) fn reported(st: &RoomState, agent: AgentId, since: u64) -> Vec<String> {
    let mut files = Vec::new();
    for message in st.messages.iter().filter(|m| m.seq > since && m.kind == MessageKind::Activity && m.author == agent.into()) {
        let line = message.text.lines().next().unwrap_or_default().trim_start_matches(agents::claude::HELPER);
        let named: Vec<&str> = if let Some(list) = line.strip_prefix("файлы: ") {
            list.split(", ").map(|part| part.split_once(' ').map_or(part, |(_, path)| path)).collect()
        } else {
            ["Edit: ", "Write: ", "MultiEdit: ", "NotebookEdit: "].iter().find_map(|tool| line.strip_prefix(tool)).into_iter().collect()
        };
        for path in named {
            let short = relative(&st.room.workspace, path);
            if !short.is_empty() && !files.contains(&short) { files.push(short); }
        }
    }
    files
}

fn relative(workspace: &Path, path: &str) -> String {
    let plain = |text: &str| text.trim().trim_start_matches(r"\\?\").replace('\\', "/");
    let (root, path) = (plain(&workspace.to_string_lossy()), plain(path));
    match path.get(..root.len()) {
        Some(start) if start.eq_ignore_ascii_case(&root) => path[root.len()..].trim_start_matches('/').to_owned(),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_git_shows_files_written_by_commands() {
        // Временная папка не должна оказаться внутри чужого репозитория.
        let dir = std::env::temp_dir().join(format!("mecode-changes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        for name in ["same.txt", "old.txt", "src/a.js"] { std::fs::write(dir.join(name), "1").unwrap(); }
        let before = baseline(&dir);
        let before: Baseline = serde_json::from_slice(&serde_json::to_vec(&before).unwrap()).unwrap();
        assert_eq!(since(&dir, &before).unwrap(), Vec::<String>::new());
        std::fs::write(dir.join("src/a.js"), "22").unwrap();
        std::fs::write(dir.join("src/b.js"), "new").unwrap();
        std::fs::write(dir.join("node_modules/x.js"), "new").unwrap();
        std::fs::remove_file(dir.join("old.txt")).unwrap();
        assert_eq!(since(&dir, &before).unwrap(), ["old.txt", "src/a.js", "src/b.js"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
