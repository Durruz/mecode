//! Копии проекта, в которых работает команда. Каждый участник меняет свою копию, снимки собираются
//! через отдельный индекс. В саму папку проекта ничего не пишется, пока человек не согласится.
use mecode_core::words::say;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

const MAX_PATCH: usize = 32 * 1024 * 1024;
const MAX_PREVIEW: usize = 400_000;
/// Папка без Git копируется целиком, поэтому случайно открытый диск сюда попасть не должен.
const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Скачанное и собранное: в копии оно появится заново, а в правках только мешает.
const GENERATED: [&str; 9] = ["node_modules", ".venv", "venv", "__pycache__", ".pytest_cache", ".mypy_cache", ".next", ".gradle", ".git"];

/// Папка проекта и место снимков. Проект с Git хранит их у себя. Для папки без Git, без первого
/// коммита или внутри чужого репозитория Mecode держит отдельное хранилище в своих данных.
#[derive(Clone, Debug)]
pub(super) struct Repo {
    dir: PathBuf,
    store: Option<PathBuf>,
}

/// Что увидит человек перед переносом.
#[derive(Debug, Default)]
pub(super) struct Preview {
    pub text: String,
    /// Часть строк похожа на пароли и ключи и скрыта.
    pub hidden: bool,
    /// Показано только начало.
    pub cut: bool,
}

/// Два участника изменили одно место: повторять шаг нужно поверх чужой правки.
#[derive(Debug)]
pub(super) enum Merge {
    Done(String),
    Conflict(String),
}

fn oid(hash: &str) -> Result<&str> {
    if !matches!(hash.len(), 40 | 64) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Некорректный снимок Git".into());
    }
    Ok(hash)
}

fn generated(path: &str) -> bool {
    path.split('/').any(|part| GENERATED.contains(&part))
}

/// Файлы с ключами в снимок не берём: снимок остаётся в хранилище Git.
fn secret_file(path: &str) -> bool {
    path.split('/').any(|part| {
        let name = part.to_ascii_lowercase();
        let example = [".example", ".sample", ".template"].iter().any(|end| name.ends_with(end));
        matches!(name.as_str(), ".ssh" | ".aws" | ".gnupg" | ".azure" | ".netrc" | ".npmrc" | "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "credentials.json")
            || ((name == ".env" || name.starts_with(".env.")) && !example)
            || [".pem", ".key", ".pfx", ".p12"].iter().any(|end| name.ends_with(end))
    })
}

struct Index(PathBuf);
impl Drop for Index {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Repo {
    /// `store` из сохранённого запуска: выбор, сделанный при запуске, больше не меняется.
    pub(super) fn saved(dir: &Path, store: &Path) -> Self {
        Self { dir: dir.into(), store: (!store.as_os_str().is_empty()).then(|| store.into()) }
    }

    pub(super) fn open(dir: &Path, stores: &Path) -> Result<Self> {
        let own = Self { dir: dir.into(), store: None };
        if own.value(None, &["rev-parse", "--show-prefix"]).is_ok_and(|prefix| prefix.is_empty())
            && own.value(None, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok()
        {
            return Ok(own);
        }
        use std::hash::{DefaultHasher, Hash, Hasher};
        let path = dir.canonicalize().map_err(|e| e.to_string())?;
        let mut key = DefaultHasher::new();
        path.to_string_lossy().to_lowercase().hash(&mut key);
        let store = stores.join(format!("{:016x}.git", key.finish()));
        if !store.join("HEAD").is_file() {
            std::fs::create_dir_all(&store).map_err(|e| e.to_string())?;
            Self { dir: store.clone(), store: None }.git(None, &["init", "--bare", "--quiet", "."], None)?;
        }
        let repo = Self { dir: dir.into(), store: Some(store) };
        // Байты файлов важнее привычек Git: переводы строк остаются как в папке.
        repo.git(None, &["config", "core.autocrlf", "false"], None)?;
        repo.fits()?;
        Ok(repo)
    }

    pub(super) fn store(&self) -> PathBuf {
        self.store.clone().unwrap_or_default()
    }

    fn copy(dir: &Path) -> Self {
        Self { dir: dir.into(), store: None }
    }

    fn git(&self, index: Option<&Path>, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut command = Command::new("git");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR"] {
            command.env_remove(key);
        }
        if let Some(store) = &self.store {
            command.env("GIT_DIR", store);
            // Новой копии чужая рабочая папка не нужна, остальным командам она говорит, где файлы.
            if args[0] != "worktree" {
                command.env("GIT_WORK_TREE", &self.dir);
            }
        }
        if let Some(path) = index {
            command.env("GIT_INDEX_FILE", path);
        }
        let mut child = command
            .current_dir(&self.dir)
            .args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false", "-c", "core.quotePath=false", "-c", "core.longpaths=true",
                "-c", "user.name=Mecode", "-c", "user.email=team@localhost"])
            .args(args)
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound {
                "Команде нужен Git: в нём она хранит копии проекта. Установите его в мастере настройки.".to_owned()
            } else { format!("Git: {e}") })?;
        // Большой ввод пишем отдельным потоком: Git может отвечать раньше, чем дочитал.
        let writer = input.map(|data| {
            let (mut pipe, data) = (child.stdin.take().unwrap(), data.to_vec());
            std::thread::spawn(move || pipe.write_all(&data))
        });
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("Git {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim().chars().take(900).collect::<String>()));
        }
        if let Some(Err(e)) = writer.map(|thread| thread.join().unwrap_or(Ok(()))) {
            return Err(e.to_string());
        }
        Ok(out.stdout)
    }

    fn value(&self, index: Option<&Path>, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.git(index, args, None)?).trim().to_owned())
    }

    fn untracked(&self, index: Option<&Path>) -> Result<Vec<String>> {
        let list = self.git(index, &["ls-files", "--others", "--exclude-standard", "-z", "--", "."], None)?;
        Ok(list.split(|b| *b == 0).filter(|row| !row.is_empty())
            .map(|row| String::from_utf8_lossy(row).into_owned()).filter(|path| !generated(path)).collect())
    }

    /// Папка целиком пойдёт в хранилище: проверяем размер раньше, чем начнём читать.
    fn fits(&self) -> Result<()> {
        let files = self.untracked(None)?;
        let bytes: u64 = files.iter().filter_map(|path| self.dir.join(path).metadata().ok()).map(|meta| meta.len()).sum();
        if files.len() > MAX_FILES || bytes > MAX_BYTES {
            return Err(format!("В папке слишком много файлов для команды: {}, {} МБ. Откройте папку самого проекта.", files.len(), bytes / 1024 / 1024));
        }
        Ok(())
    }

    /// Все правки папки в индекс, кроме скачанного и, если просят, файлов с ключами.
    fn stage(&self, index: Option<&Path>, secrets: bool) -> Result<()> {
        self.git(index, &["add", "--update"], None)?;
        let mut list = Vec::new();
        for path in self.untracked(index)?.into_iter().filter(|path| secrets || !secret_file(path)) {
            list.extend_from_slice(path.as_bytes());
            list.push(0);
        }
        if !list.is_empty() {
            self.git(index, &["--literal-pathspecs", "add", "--pathspec-from-file=-", "--pathspec-file-nul"], Some(&list))?;
        }
        Ok(())
    }

    fn index(&self, root: &Path, base: &str) -> Result<Index> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let file = Index(root.join(format!("{}.index", Uuid::new_v4())));
        self.git(Some(&file.0), &["read-tree", oid(base)?], None)?;
        Ok(file)
    }

    fn commit(&self, index: Option<&Path>, parent: Option<&str>) -> Result<String> {
        let tree = self.value(index, &["write-tree"])?;
        let mut args = vec!["commit-tree", oid(&tree)?, "-m", "Mecode team snapshot"];
        if let Some(parent) = parent {
            args.extend(["-p", oid(parent)?]);
        }
        let id = self.value(None, &args)?;
        self.git(None, &["update-ref", &format!("refs/mecode/team/{}", oid(&id)?), &id], None)?;
        Ok(id)
    }

    /// С чего начинает команда: последний коммит, а если в папке есть правки, снимок вместе с ними.
    pub(super) fn base(&self, root: &Path) -> Result<String> {
        if self.store.is_some() {
            self.stage(None, false)?;
            return self.commit(None, None);
        }
        let head = self.value(None, &["rev-parse", "--verify", "HEAD"])?;
        oid(&head)?;
        if self.value(None, &["status", "--porcelain", "--untracked-files=normal"])?.is_empty() {
            return Ok(head);
        }
        let file = self.index(root, &head)?;
        self.stage(Some(&file.0), false)?;
        self.commit(Some(&file.0), Some(&head))
    }

    pub(super) fn checkout(&self, root: &Path, base: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        if root.canonicalize().map_err(|e| e.to_string())?.starts_with(self.dir.canonicalize().map_err(|e| e.to_string())?) {
            return Err("Каталог данных Mecode должен быть вне проекта".into());
        }
        let path = root.join(Uuid::new_v4().simple().to_string());
        self.git(None, &["worktree", "add", "--detach", "--", path.to_str().ok_or("Недопустимый путь")?, oid(base)?], None)?;
        Ok(path)
    }

    pub(super) fn files(&self, base: &str, end: &str) -> Result<Vec<String>> {
        let bytes = self.git(None, &["diff", "--name-only", "--no-renames", "-z", oid(base)?, oid(end)?, "--"], None)?;
        let paths = String::from_utf8(bytes).map_err(|_| "Имя файла не в UTF-8")?;
        Ok(paths.split_terminator('\0').map(str::to_owned).collect())
    }

    fn patch(&self, base: &str, end: &str) -> Result<Vec<u8>> {
        let bytes = self.git(None, &["diff", "--no-ext-diff", "--no-textconv", "--no-renames", "--binary", "--full-index", oid(base)?, oid(end)?, "--"], None)?;
        if bytes.len() > MAX_PATCH {
            return Err("Изменения больше 32 МБ: в них попали скачанные или собранные файлы.".into());
        }
        Ok(bytes)
    }

    /// Правки для чтения. Строки с паролями и ключами закрыты: этот же текст получает проверяющий.
    pub(super) fn preview(&self, base: &str, end: &str) -> Result<Preview> {
        self.preview_up_to(base, end, MAX_PREVIEW)
    }

    /// Правки для проверяющего: начало идёт в запрос, а всё целиком, когда не поместилось, — отдельным текстом для файла.
    pub(super) fn for_review(&self, base: &str, end: &str, room: usize) -> Result<(String, Option<String>)> {
        let all = self.preview_up_to(base, end, MAX_PATCH)?.text;
        if all.len() <= room { return Ok((all, None)); }
        Ok((all[..all.floor_char_boundary(room)].to_owned(), Some(all)))
    }

    fn preview_up_to(&self, base: &str, end: &str, max: usize) -> Result<Preview> {
        let bytes = self.git(None, &["diff", "--no-ext-diff", "--no-textconv", "--no-renames", oid(base)?, oid(end)?, "--"], None)?;
        let source = String::from_utf8_lossy(&bytes);
        let mut out = Preview::default();
        let mut secret = false;
        for line in source.lines() {
            if out.text.len() > max {
                out.cut = true;
                break;
            }
            if let Some(names) = line.strip_prefix("diff --git a/") {
                secret = secret_file(names.split(" b/").next().unwrap_or(names));
            }
            let body = line.starts_with(['+', '-', ' ']) && !line.starts_with("+++ ") && !line.starts_with("--- ");
            if body && (secret || crate::workspace::looks_sensitive(&line[1..])) {
                out.hidden = true;
                out.text.push_str(&line[..1]);
                out.text.push_str(say("[скрыто: похоже на пароль или ключ]", "[hidden: looks like a password or key]"));
            } else {
                out.text.push_str(line);
            }
            out.text.push('\n');
        }
        Ok(out)
    }

    /// Правки одного участника поверх уже собранных.
    pub(super) fn combine(&self, root: &Path, current: &str, base: &str, end: &str) -> Result<Merge> {
        let diff = self.patch(base, end)?;
        if diff.is_empty() {
            return Ok(Merge::Done(current.to_owned()));
        }
        if current == base {
            return Ok(Merge::Done(end.to_owned()));
        }
        let file = self.index(root, current)?;
        if let Err(error) = self.git(Some(&file.0), &["apply", "--cached", "--whitespace=nowarn", "-"], Some(&diff)) {
            return Ok(Merge::Conflict(refused(&error).join(", ")));
        }
        self.commit(Some(&file.0), Some(current)).map(Merge::Done)
    }

    /// Перенос в проект после согласия человека. Либо ложатся все правки, либо ни одной.
    pub(super) fn apply(&self, base: &str, end: &str) -> Result<()> {
        self.lay(base, end, false)
    }

    /// Убирает перенесённое, если человек с тех пор не менял те же места.
    pub(super) fn revert(&self, base: &str, end: &str) -> Result<()> {
        self.lay(base, end, true)
    }

    fn lay(&self, base: &str, end: &str, back: bool) -> Result<()> {
        let diff = self.patch(base, end)?;
        if diff.is_empty() {
            return Err("Нет изменений".into());
        }
        let way = if back { "--reverse" } else { "--whitespace=nowarn" };
        self.git(None, &["apply", "--check", "--whitespace=nowarn", way, "-"], Some(&diff)).map_err(|error| {
            let files = refused(&error);
            if files.is_empty() { error } else if back {
                format!("После переноса эти файлы изменились: {}. Вернуть их автоматически нельзя.", files.join(", "))
            } else {
                format!("Пока команда работала, в проекте изменились те же файлы: {}. Верните их прежний вид и перенесите снова.", files.join(", "))
            }
        })?;
        self.git(None, &["apply", "--whitespace=nowarn", way, "-"], Some(&diff)).map(|_| ())
    }
}

/// Файлы, на которых `git apply` остановился.
fn refused(error: &str) -> Vec<String> {
    let mut files = Vec::new();
    for line in error.lines().filter_map(|line| line.split_once("error: ").map(|(_, rest)| rest)) {
        let name = line.strip_prefix("patch failed: ").and_then(|rest| rest.rsplit_once(':')).map(|(name, _)| name)
            .or_else(|| [": patch does not apply", ": already exists in working directory", ": already exists in index", ": No such file or directory",
                ": does not exist in index", ": does not match index"].iter().find_map(|end| line.strip_suffix(end)));
        if let Some(name) = name.map(str::to_owned).filter(|name| !files.contains(name)) {
            files.push(name);
        }
    }
    files
}

/// Копия больше не нужна: её правки уже в снимке. Занятую папку уберёт следующий запуск.
pub(super) fn discard(copy: &Path, root: &Path) {
    let inside = || Some(copy.canonicalize().ok()?.parent()? == root.canonicalize().ok()?);
    if inside() != Some(true) {
        return;
    }
    // Пакеты проекта в копии — ссылка (`crew::borrow`). Сначала убираем её, иначе удаление могло бы зайти в сам проект.
    for entry in std::fs::read_dir(copy).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_symlink()) && std::fs::remove_dir(entry.path()).is_err() && std::fs::remove_file(entry.path()).is_err() {
            return;
        }
    }
    // Чья это копия, знает она сама. Команду даём из хозяина: папку, в которой стоит процесс, Windows не удалит.
    let owner = Repo::copy(copy).value(None, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).map(|dir| Repo::copy(Path::new(&dir)));
    let removed = owner.as_ref().is_ok_and(|repo| repo.git(None, &["worktree", "remove", "--force", "--", &copy.to_string_lossy()], None).is_ok());
    if !removed {
        let _ = std::fs::remove_dir_all(copy);
        if let Ok(repo) = owner { let _ = repo.git(None, &["worktree", "prune"], None); }
    }
}

pub(super) fn live_files(dir: &Path, root: &Path) -> Result<Vec<String>> {
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if dir.parent() != Some(&root) || !dir.join(".git").is_file() {
        return Err("Рабочая копия недоступна".into());
    }
    let bytes = Repo::copy(&dir).git(None, &["--no-optional-locks", "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"], None)?;
    Ok(bytes.split(|b| *b == 0).filter_map(|row| row.get(3..))
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .filter(|name| !generated(name) && !secret_file(name))
        .take(65).collect())
}

/// Всё, что участник сделал в своей копии.
pub(super) fn snapshot(copy: &Path, root: &Path, base: &str) -> Result<String> {
    let repo = Repo::copy(copy);
    let file = repo.index(root, base)?;
    repo.stage(Some(&file.0), true)?;
    repo.commit(Some(&file.0), Some(base))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Place { root: PathBuf, project: PathBuf, copies: PathBuf, stores: PathBuf }
    impl Drop for Place {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); }
    }
    fn place(git: bool) -> Place {
        let root = std::env::temp_dir().join(format!("mecode-team-{}", Uuid::new_v4()));
        let place = Place { project: root.join("Проект с пробелами"), copies: root.join("copies"), stores: root.join("stores"), root };
        fs::create_dir_all(&place.project).unwrap();
        fs::write(place.project.join("a.txt"), "old\n").unwrap();
        if git {
            let own = Repo::copy(&place.project);
            own.git(None, &["init", "-q"], None).unwrap();
            own.git(None, &["add", "."], None).unwrap();
            own.git(None, &["-c", "commit.gpgSign=false", "commit", "-qm", "init"], None).unwrap();
        }
        place
    }
    fn done(merge: Merge) -> String {
        match merge { Merge::Done(id) => id, Merge::Conflict(files) => panic!("конфликт: {files}") }
    }
    fn read(path: PathBuf) -> String { fs::read_to_string(path).unwrap().replace("\r\n", "\n") }

    #[test]
    fn parallel_copies_are_merged_and_moved_only_on_request() {
        for git in [true, false] {
            let p = place(git);
            let repo = Repo::open(&p.project, &p.stores).unwrap();
            assert_eq!(repo.store.is_none(), git, "папке без Git нужно отдельное хранилище");
            let base = repo.base(&p.copies).unwrap();
            let (first, second) = (repo.checkout(&p.copies, &base).unwrap(), repo.checkout(&p.copies, &base).unwrap());
            fs::write(first.join("a.txt"), "new\n").unwrap();
            fs::write(second.join("b.txt"), "second\n").unwrap();
            fs::create_dir_all(second.join("node_modules/x")).unwrap();
            fs::write(second.join("node_modules/x/index.js"), "x").unwrap();
            assert_eq!(live_files(&first, &p.copies).unwrap(), ["a.txt"]);
            assert_eq!(live_files(&second, &p.copies).unwrap(), ["b.txt"]);
            assert!(live_files(&p.project, &p.copies).is_err());
            let a = snapshot(&first, &p.copies, &base).unwrap();
            let b = snapshot(&second, &p.copies, &base).unwrap();
            let end = done(repo.combine(&p.copies, &a, &base, &b).unwrap());
            assert_eq!(repo.files(&base, &end).unwrap(), ["a.txt", "b.txt"], "скачанные пакеты в правки не входят");
            assert!(read(p.project.join("a.txt")) == "old\n" && !p.project.join("b.txt").exists());
            for copy in [&first, &second] { discard(copy, &p.copies); assert!(!copy.exists()); }
            discard(&p.project, &p.copies);
            assert!(p.project.exists(), "удалять можно только свои копии");

            // Чужая правка в другом файле переносу не мешает, в том же файле — останавливает его целиком.
            fs::write(p.project.join("user.txt"), "keep").unwrap();
            fs::write(p.project.join("a.txt"), "mine\n").unwrap();
            let error = repo.apply(&base, &end).unwrap_err();
            assert!(error.contains("a.txt") && !p.project.join("b.txt").exists(), "{error}");
            fs::write(p.project.join("a.txt"), "old\n").unwrap();
            repo.apply(&base, &end).unwrap();
            assert_eq!((read(p.project.join("a.txt")), read(p.project.join("b.txt"))), ("new\n".into(), "second\n".into()));
            assert_eq!(read(p.project.join("user.txt")), "keep");
            if git {
                assert!(Repo::copy(&p.project).value(None, &["diff", "--cached", "--name-only"]).unwrap().is_empty());
            } else {
                assert!(!p.project.join(".git").exists(), "в папке пользователя Git не появляется");
            }
            assert!(repo.apply(&base, &end).is_err());
            // «Вернуть как было» убирает только правки команды.
            fs::write(p.project.join("b.txt"), "second\nmine\n").unwrap();
            assert!(repo.revert(&base, &end).unwrap_err().contains("b.txt"));
            assert_eq!(read(p.project.join("a.txt")), "new\n", "частично ничего не возвращается");
            fs::write(p.project.join("b.txt"), "second\n").unwrap();
            repo.revert(&base, &end).unwrap();
            assert!(read(p.project.join("a.txt")) == "old\n" && !p.project.join("b.txt").exists() && p.project.join("user.txt").exists());
        }
    }

    #[test]
    fn work_starts_from_unsaved_edits_without_secret_files() {
        let p = place(true);
        fs::write(p.project.join("a.txt"), "unsaved\n").unwrap();
        fs::write(p.project.join("draft.txt"), "draft\n").unwrap();
        fs::write(p.project.join(".env"), "KEY=1").unwrap();
        let repo = Repo::open(&p.project, &p.stores).unwrap();
        let base = repo.base(&p.copies).unwrap();
        let copy = repo.checkout(&p.copies, &base).unwrap();
        assert_eq!((read(copy.join("a.txt")), read(copy.join("draft.txt"))), ("unsaved\n".into(), "draft\n".into()));
        assert!(!copy.join(".env").exists());
        fs::write(copy.join("a.txt"), "unsaved\nmore\n").unwrap();
        let end = snapshot(&copy, &p.copies, &base).unwrap();
        assert_eq!(repo.files(&base, &end).unwrap(), ["a.txt"], "правки человека не выдаются за работу команды");
        repo.apply(&base, &end).unwrap();
        assert_eq!(read(p.project.join("a.txt")), "unsaved\nmore\n");
        assert!(p.project.join(".env").exists());
    }

    #[test]
    fn a_folder_inside_another_repository_stays_separate() {
        let p = place(true);
        let inner = p.project.join("site");
        fs::create_dir_all(&inner).unwrap();
        fs::write(inner.join("index.html"), "<p>\n").unwrap();
        let repo = Repo::open(&inner, &p.stores).unwrap();
        assert!(repo.store.is_some());
        let copy = repo.checkout(&p.copies, &repo.base(&p.copies).unwrap()).unwrap();
        assert!(copy.join("index.html").exists() && !copy.join("a.txt").exists());
    }

    #[test]
    fn same_line_edited_twice_is_a_conflict() {
        let p = place(true);
        let repo = Repo::open(&p.project, &p.stores).unwrap();
        let base = repo.base(&p.copies).unwrap();
        let ends: Vec<String> = ["one\n", "two\n"].iter().map(|text| {
            let copy = repo.checkout(&p.copies, &base).unwrap();
            fs::write(copy.join("a.txt"), text).unwrap();
            snapshot(&copy, &p.copies, &base).unwrap()
        }).collect();
        assert!(matches!(repo.combine(&p.copies, &ends[0], &base, &ends[1]).unwrap(), Merge::Conflict(files) if files == "a.txt"));
    }

    #[test]
    fn a_big_change_reaches_the_reviewer_whole() {
        let p = place(true);
        let repo = Repo::open(&p.project, &p.stores).unwrap();
        let base = repo.base(&p.copies).unwrap();
        let copy = repo.checkout(&p.copies, &base).unwrap();
        fs::write(copy.join("big.txt"), format!("{}ПОСЛЕДНЯЯ\npassword = qwerty123\n", "строка правки\n".repeat(40_000))).unwrap();
        let end = snapshot(&copy, &p.copies, &base).unwrap();
        let (start, all) = repo.for_review(&base, &end, 32_000).unwrap();
        let all = all.unwrap();
        assert!(start.len() <= 32_000 && all.starts_with(&start) && all.len() > MAX_PREVIEW);
        assert!(all.contains("+ПОСЛЕДНЯЯ") && !all.contains("qwerty123"));
        assert!(repo.for_review(&base, &base, 32_000).unwrap().1.is_none());
    }

    #[test]
    fn passwords_are_hidden_but_do_not_block_the_transfer() {
        let p = place(true);
        let repo = Repo::open(&p.project, &p.stores).unwrap();
        let base = repo.base(&p.copies).unwrap();
        let copy = repo.checkout(&p.copies, &base).unwrap();
        fs::write(copy.join("login.js"), "const password = form.password;\nsend(form);\n").unwrap();
        fs::write(copy.join(".env"), "PORT=80\n").unwrap();
        fs::write(copy.join("logo.png"), [0u8, 159, 146, 150]).unwrap();
        let end = snapshot(&copy, &p.copies, &base).unwrap();
        let shown = repo.preview(&base, &end).unwrap();
        assert!(shown.hidden && !shown.cut && shown.text.contains("+send(form);"));
        assert!(!shown.text.contains("form.password") && !shown.text.contains("PORT=80"), "{}", shown.text);
        assert!(shown.text.contains("Binary files") && !shown.text.contains("GIT binary patch"));
        repo.apply(&base, &end).unwrap();
        assert!(p.project.join("login.js").exists() && fs::read(p.project.join("logo.png")).unwrap() == [0u8, 159, 146, 150]);
    }
}
