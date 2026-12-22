//! Team snapshots use an alternate index. The project's index and checkout are
//! never written until the user accepts a particular reviewed diff.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

fn git(dir: &Path, index: Option<&Path>, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut command = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(key);
    }
    if let Some(path) = index {
        command.env("GIT_INDEX_FILE", path);
    }
    let mut child = command
        .current_dir(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotePath=false",
            "-c",
            "user.name=Mecode",
            "-c",
            "user.email=team@localhost",
        ])
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Git: {e}"))?;
    let result = input.map(|data| child.stdin.take().unwrap().write_all(data));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "Git {}: {}",
            args[0],
            String::from_utf8_lossy(&out.stderr)
                .chars()
                .take(900)
                .collect::<String>()
        ));
    }
    if let Some(Err(e)) = result {
        return Err(e.to_string());
    }
    Ok(out.stdout)
}
fn value(dir: &Path, index: Option<&Path>, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&git(dir, index, args, None)?)
        .trim()
        .to_owned())
}
fn oid(hash: &str) -> Result<&str> {
    if !matches!(hash.len(), 40 | 64) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Некорректный снимок Git".into());
    }
    Ok(hash)
}
pub(super) fn clean_base(dir: &Path) -> Result<String> {
    if !value(dir, None, &["rev-parse", "--show-prefix"])?.is_empty() {
        return Err("Для изоляции откройте корень Git-проекта".into());
    }
    if !value(
        dir,
        None,
        &["status", "--porcelain", "--untracked-files=normal"],
    )?
    .is_empty()
    {
        return Err("Есть несохранённые в Git изменения. Сначала сохраните их в отдельном коммите или отложите.".into());
    }
    let head = value(dir, None, &["rev-parse", "--verify", "HEAD"])?;
    oid(&head)?;
    Ok(head)
}
pub(super) fn checkout(dir: &Path, root: &Path, base: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    if root
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(dir.canonicalize().map_err(|e| e.to_string())?)
    {
        return Err("Каталог данных Mecode должен быть вне проекта".into());
    }
    let path = root.join(Uuid::new_v4().simple().to_string());
    git(
        dir,
        None,
        &[
            "worktree",
            "add",
            "--detach",
            "--",
            path.to_str().ok_or("Недопустимый путь")?,
            oid(base)?,
        ],
        None,
    )?;
    Ok(path)
}
struct Index(PathBuf);
impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn index(dir: &Path, root: &Path, base: &str) -> Result<Index> {
    let file = Index(root.join(format!("{}.index", Uuid::new_v4())));
    git(dir, Some(&file.0), &["read-tree", oid(base)?], None)?;
    Ok(file)
}
fn commit(dir: &Path, file: &Index, parent: &str) -> Result<String> {
    let tree = value(dir, Some(&file.0), &["write-tree"])?;
    let id = value(
        dir,
        None,
        &[
            "commit-tree",
            oid(&tree)?,
            "-p",
            oid(parent)?,
            "-m",
            "Mecode team snapshot",
        ],
    )?;
    git(
        dir,
        None,
        &[
            "update-ref",
            &format!("refs/mecode/team/{}", oid(&id)?),
            &id,
        ],
        None,
    )?;
    Ok(id)
}
pub(super) fn live_files(dir: &Path, root: &Path) -> Result<Vec<String>> {
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if dir.parent() != Some(&root) || !dir.join(".git").is_file() {
        return Err("Рабочая копия недоступна".into());
    }
    let bytes = git(&dir, None, &["--no-optional-locks", "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"], None)?;
    Ok(bytes.split(|b| *b == 0).filter_map(|row| row.get(3..))
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .filter(|name| !crate::workspace::is_sensitive_path(Path::new(name)))
        .take(65).collect())
}

pub(super) fn snapshot(dir: &Path, root: &Path, base: &str) -> Result<String> {
    let file = index(dir, root, base)?;
    git(dir, Some(&file.0), &["add", "-A", "--", "."], None)?;
    commit(dir, &file, base)
}
pub(super) fn files(dir: &Path, base: &str, end: &str) -> Result<Vec<String>> {
    let bytes = git(
        dir,
        None,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            oid(base)?,
            oid(end)?,
            "--",
        ],
        None,
    )?;
    let paths = String::from_utf8(bytes).map_err(|_| "Имя файла не в UTF-8")?;
    Ok(paths.split_terminator('\0').map(str::to_owned).collect())
}
pub(super) fn patch(dir: &Path, base: &str, end: &str) -> Result<Vec<u8>> {
    let bytes = git(
        dir,
        None,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--binary",
            "--full-index",
            oid(base)?,
            oid(end)?,
            "--",
        ],
        None,
    )?;
    if bytes.len() > 2_000_000 {
        return Err("Изменения больше 2 МБ. Проверьте рабочую папку вручную.".into());
    }
    Ok(bytes)
}
/// Use the same disclosure rules as the Git inspector for team changes.
/// Never allow blind application of a patch the renderer could not show.
pub(super) fn reviewable(dir: &Path, base: &str, end: &str) -> Result<Vec<u8>> {
    let diff = patch(dir, base, end)?;
    let names = files(dir, base, end)?;
    if names
        .iter()
        .any(|name| crate::workspace::is_sensitive_path(Path::new(name)))
        || crate::workspace::looks_sensitive(&String::from_utf8_lossy(&diff))
    {
        return Err("Возможны секреты в изменениях. Просмотр и перенос отключены. Проверьте рабочую копию вручную.".into());
    }
    if diff
        .windows(b"GIT binary patch".len())
        .any(|part| part == b"GIT binary patch")
        || std::str::from_utf8(&diff).is_err()
    {
        return Err(
            "Есть двоичные данные. Проверьте и перенесите их из рабочей копии вручную.".into(),
        );
    }
    Ok(diff)
}
pub(super) fn combine(
    dir: &Path,
    root: &Path,
    current: &str,
    base: &str,
    end: &str,
) -> Result<String> {
    let diff = patch(dir, base, end)?;
    if diff.is_empty() {
        return Ok(current.to_owned());
    }
    if current == base {
        return Ok(end.to_owned());
    }
    let file = index(dir, root, current)?;
    git(
        dir,
        Some(&file.0),
        &["apply", "--cached", "--whitespace=nowarn", "-"],
        Some(&diff),
    )?;
    commit(dir, &file, current)
}
pub(super) fn apply(dir: &Path, base: &str, end: &str) -> Result<()> {
    if clean_base(dir)? != base {
        return Err("HEAD изменился. Автоматический перенос запрещён.".into());
    }
    let diff = reviewable(dir, base, end)?;
    if diff.is_empty() {
        return Err("Нет изменений".into());
    }
    git(
        dir,
        None,
        &["apply", "--check", "--whitespace=nowarn", "-"],
        Some(&diff),
    )?;
    git(
        dir,
        None,
        &["apply", "--whitespace=nowarn", "-"],
        Some(&diff),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn isolated_parallel_snapshots_preview_and_guarded_apply() {
        let root = std::env::temp_dir().join(format!("mecode-team-{}", Uuid::new_v4()));
        let repo = root.join("Проект с пробелами");
        let trees = root.join("copies");
        fs::create_dir_all(&repo).unwrap();
        git(&repo, None, &["init", "-q"], None).unwrap();
        fs::write(repo.join("a.txt"), "old\n").unwrap();
        git(&repo, None, &["add", "."], None).unwrap();
        git(
            &repo,
            None,
            &["-c", "commit.gpgSign=false", "commit", "-qm", "init"],
            None,
        )
        .unwrap();
        let base = clean_base(&repo).unwrap();
        let first = checkout(&repo, &trees, &base).unwrap();
        let second = checkout(&repo, &trees, &base).unwrap();
        fs::write(first.join("a.txt"), "new\n").unwrap();
        fs::write(second.join("b.txt"), "second\n").unwrap();
        assert_eq!(live_files(&first, &trees).unwrap(), ["a.txt"]);
        assert_eq!(live_files(&second, &trees).unwrap(), ["b.txt"]);
        assert!(live_files(&repo, &trees).is_err());
        let a = snapshot(&first, &trees, &base).unwrap();
        let b = snapshot(&second, &trees, &base).unwrap();
        assert_eq!(files(&repo, &base, &a).unwrap(), ["a.txt"]);
        let end = combine(&repo, &trees, &a, &base, &b).unwrap();
        assert_eq!(files(&repo, &base, &end).unwrap(), ["a.txt", "b.txt"]);
        let next = checkout(&repo, &trees, &end).unwrap();
        fs::write(next.join("config.txt"), "PASSWORD=synthetic-value").unwrap();
        let hidden = snapshot(&next, &trees, &end).unwrap();
        assert!(reviewable(&repo, &end, &hidden).is_err());
        assert!(apply(&repo, &base, &hidden).is_err());
        assert!(fs::read_to_string(next.join("a.txt"))
            .unwrap()
            .starts_with("new"));
        assert!(next.join("b.txt").exists());
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "old\n");
        assert!(!repo.join("b.txt").exists());
        assert_eq!(clean_base(&repo).unwrap(), base);
        fs::write(repo.join("user.txt"), "preserve").unwrap();
        assert!(apply(&repo, &base, &end).is_err());
        assert_eq!(
            fs::read_to_string(repo.join("user.txt")).unwrap(),
            "preserve"
        );
        fs::remove_file(repo.join("user.txt")).unwrap();
        apply(&repo, &base, &end).unwrap();
        assert!(fs::read_to_string(repo.join("a.txt"))
            .unwrap()
            .starts_with("new"));
        assert!(repo.join("b.txt").is_file());
        assert!(value(&repo, None, &["diff", "--cached", "--name-only"])
            .unwrap()
            .is_empty());
        assert!(apply(&repo, &base, &end).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
