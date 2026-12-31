//! Что изменилось в папке за один ответ агента и как это отменить.
//!
//! До и после хода папка снимается в служебный репозиторий Git в данных Mecode: проект человека, его индекс и история
//! остаются нетронутыми. Разница снимков — карточка под ответом, возврат к первому снимку — «Отменить».
//! Если общая папка состоит из нескольких репозиториев, снимается каждый.

use super::*;
use std::process::Command;

const MAX_ROOTS: usize = 12;
/// Папку без Git приходится хранить целиком: большие не снимаем.
const MAX_FILES: usize = 6_000;
const MAX_BYTES: u64 = 120 * 1024 * 1024;
const MAX_ROWS: usize = 300;
const MAX_DIFF: usize = 200 * 1024;
/// Снимки прошлых недель уже не вернуть: хранить их незачем.
const KEEP_DAYS: u64 = 14;
const HEAD: &str = "Изменения: "; // i18n: слово ядра
/// Скачанное и собранное, а ещё файлы с ключами: их копии в данных Mecode ни к чему.
const EXCLUDE: &str = "node_modules/\n.venv/\nvenv/\n__pycache__/\n.pytest_cache/\n.mypy_cache/\n.next/\n.gradle/\ntarget/\n\
    .env\n.env.*\n*.pem\n*.key\n*.pfx\nid_rsa*\nid_ed25519*\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shot {
    root: PathBuf,
    tree: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    /// `A`, `M` или `D`.
    kind: char,
    /// `None` — двоичный файл.
    lines: Option<(u64, u64)>,
    path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    root: PathBuf,
    before: String,
    after: String,
    rows: Vec<Row>,
}

/// Запись в истории чата. Её разбирает `parseChanges` в `changes-card.js`.
fn entry(parts: &[Part]) -> String {
    let (added, removed) = parts.iter().flat_map(|part| &part.rows).filter_map(|row| row.lines).fold((0, 0), |sum, row| (sum.0 + row.0, sum.1 + row.1));
    let mut text = format!("{HEAD}+{added} −{removed}");
    let mut left = MAX_ROWS;
    for part in parts {
        text.push_str(&format!("\n@ {} {} {} {}", part.before, part.after, part.rows.len(), part.root.display()));
        for row in part.rows.iter().take(left) {
            let (added, removed) = row.lines.map_or(("-".into(), "-".into()), |(added, removed)| (added.to_string(), removed.to_string()));
            text.push_str(&format!("\n{} {added} {removed} {}", row.kind, row.path));
        }
        left = left.saturating_sub(part.rows.len());
    }
    text
}

/// Файлы из карточек изменений после сообщения `since`. Карточка сравнивает снимки папки, поэтому видит и правки командой.
pub(super) fn shown_since(st: &RoomState, since: u64) -> Vec<String> {
    st.messages.iter().filter(|m| m.seq > since && m.kind == MessageKind::Activity).filter_map(|m| parse(&m.text))
        .flatten().flat_map(|part| part.rows).map(|row| row.path).collect()
}

fn parse(text: &str) -> Option<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut lines = text.lines();
    lines.next()?.strip_prefix(HEAD)?;
    let tree = |text: &str| (text.len() >= 40 && text.bytes().all(|c| c.is_ascii_hexdigit())).then(|| text.to_owned());
    for line in lines {
        let mut words = line.splitn(if line.starts_with('@') { 5 } else { 4 }, ' ');
        let kind = words.next()?;
        if kind == "@" {
            let (before, after) = (tree(words.next()?)?, tree(words.next()?)?);
            words.next()?;
            parts.push(Part { before, after, root: PathBuf::from(words.next()?), rows: Vec::new() });
        } else {
            let (added, removed) = (words.next()?, words.next()?);
            let row = Row { kind: kind.chars().next()?, lines: added.parse().ok().zip(removed.parse().ok()), path: words.next()?.to_owned() };
            parts.last_mut()?.rows.push(row);
        }
    }
    (!parts.is_empty()).then_some(parts)
}

fn run(command: &mut Command) -> Option<Vec<u8>> {
    let output = crate::process::quiet(command).stdin(std::process::Stdio::null()).output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn ask(root: &Path, args: &[&str]) -> Option<String> {
    run(Command::new("git").arg("-C").arg(root).args(args)).map(|out| String::from_utf8_lossy(&out).trim().to_owned()).filter(|text| !text.is_empty())
}

/// Папки, которые снимаем по отдельности, и есть ли у каждой свой репозиторий.
fn roots(workspace: &Path) -> Vec<(PathBuf, bool)> {
    if let Some(top) = ask(workspace, &["rev-parse", "--show-toplevel"]) { return vec![(PathBuf::from(top), true)]; }
    let mut nested: Vec<PathBuf> = std::fs::read_dir(workspace).into_iter().flatten().flatten()
        .map(|entry| entry.path()).filter(|path| path.join(".git").exists()).collect();
    nested.sort();
    nested.truncate(MAX_ROOTS);
    std::iter::once((workspace.to_path_buf(), false)).chain(nested.into_iter().map(|path| (path, true))).collect()
}

fn small(root: &Path) -> bool {
    let (mut files, mut bytes, mut queue) = (0, 0, vec![root.to_path_buf()]);
    while let Some(folder) = queue.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let name = entry.file_name();
            if kind.is_dir() && !kind.is_symlink() {
                let skip = EXCLUDE.lines().any(|line| line.strip_suffix('/').is_some_and(|skip| name == skip));
                if !skip && !entry.path().join(".git").exists() { queue.push(entry.path()); }
            } else if kind.is_file() {
                files += 1;
                bytes += entry.metadata().map_or(0, |meta| meta.len());
                if files > MAX_FILES || bytes > MAX_BYTES { return false; }
            }
        }
    }
    true
}

/// Служебный репозиторий одной папки.
struct Store {
    dir: PathBuf,
    root: PathBuf,
}

/// Два агента в одной папке не должны снимать её одновременно: индекс у служебного репозитория один.
static BUSY: Mutex<()> = Mutex::new(());

impl Store {
    fn at(data: &Path, root: &Path) -> Self {
        let key = root.to_string_lossy().to_lowercase().replace('\\', "/");
        Self { dir: data.join("changes").join(&codex_prompt::fingerprint(&key)[..24]), root: root.to_path_buf() }
    }

    fn git(&self) -> Command {
        let mut command = Command::new("git");
        command.current_dir(&self.root).env("GIT_DIR", &self.dir).env("GIT_WORK_TREE", &self.root).env_remove("GIT_INDEX_FILE")
            .args(["-c", "core.quotepath=off", "-c", "core.fsmonitor=false", "-c", "gc.auto=0", "-c", "core.longpaths=true",
                "-c", "advice.addEmbeddedRepo=false", "-c", "core.safecrlf=false"]);
        command
    }

    fn out(&self, args: &[&str]) -> Option<String> {
        run(self.git().args(args)).map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    fn create(&self, repository: bool) -> Option<()> {
        std::fs::create_dir_all(&self.dir).ok()?;
        self.out(&["init", "-q"])?;
        self.out(&["config", "core.bare", "false"])?;
        std::fs::create_dir_all(self.dir.join("info")).ok()?;
        let mut exclude = EXCLUDE.to_owned();
        if repository {
            let common = PathBuf::from(ask(&self.root, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?);
            exclude.push_str(&std::fs::read_to_string(common.join("info/exclude")).unwrap_or_default());
            // Файлы, которые уже есть в истории проекта, второй раз не копируем.
            std::fs::write(self.dir.join("objects/info/alternates"), format!("{}\n", common.join("objects").to_string_lossy().replace('\\', "/"))).ok()?;
            for key in ["core.autocrlf", "core.eol", "core.filemode", "core.ignorecase", "core.symlinks"] {
                if let Some(value) = ask(&self.root, &["config", "--get", key]) { self.out(&["config", key, &value])?; }
            }
            if let Some(own) = ask(&self.root, &["rev-parse", "--path-format=absolute", "--git-dir"]) {
                let _ = std::fs::copy(Path::new(&own).join("index"), self.dir.join("index"));
            }
        } else {
            self.out(&["config", "core.autocrlf", "false"])?;
        }
        std::fs::write(self.dir.join("info/exclude"), exclude).ok()
    }

    fn shoot(&self) -> Option<String> {
        let _ = std::fs::remove_file(self.dir.join("index.lock")); // осталась от закрытого посреди снимка приложения
        if self.out(&["add", "-A", "--ignore-errors", "."]).is_none() {
            // Чужой индекс бывает разделён на части или испорчен: собираем свой заново.
            let _ = std::fs::remove_file(self.dir.join("index"));
            self.out(&["add", "-A", "--ignore-errors", "."]);
        }
        self.out(&["write-tree"]).map(|tree| tree.trim().to_owned()).filter(|tree| !tree.is_empty())
    }

    fn rows(&self, before: &str, after: &str) -> Vec<Row> {
        let Some(list) = self.out(&["diff-tree", "-r", "--no-renames", "--raw", "--numstat", "-z", before, after]) else { return Vec::new() };
        let (mut kinds, mut rows) = (HashMap::new(), Vec::new());
        let mut parts = list.split('\0').filter(|part| !part.is_empty());
        while let Some(part) = parts.next() {
            if let Some(raw) = part.strip_prefix(':') {
                // Вложенный репозиторий снимается отдельно, здесь он виден только номером коммита.
                let link = raw.split(' ').take(2).any(|mode| mode == "160000");
                let kind = raw.split(' ').next_back().and_then(|kind| kind.chars().next()).unwrap_or('M');
                if let Some(path) = parts.next() { kinds.insert(path.to_owned(), (!link).then_some(kind)); }
            } else {
                let mut words = part.splitn(3, '\t');
                let (Some(added), Some(removed), Some(path)) = (words.next(), words.next(), words.next()) else { continue };
                let Some(kind) = kinds.get(path).copied().unwrap_or(Some('M')) else { continue };
                rows.push(Row { kind: if kind == 'T' { 'M' } else { kind }, lines: added.parse().ok().zip(removed.parse().ok()), path: path.to_owned() });
            }
        }
        rows
    }

    /// Возвращает файлы из состояния `from` в состояние `to`. Файл, который с тех пор меняли, трогать нельзя.
    fn restore(&self, from: &str, to: &str) -> anyhow::Result<()> {
        let rows = self.rows(from, to);
        let now = self.shoot().context("не удалось прочитать папку")?;
        let wanted: HashSet<&str> = rows.iter().map(|row| row.path.as_str()).collect();
        let touched: Vec<String> = self.rows(from, &now).into_iter().map(|row| row.path).filter(|path| wanted.contains(path.as_str())).collect();
        anyhow::ensure!(touched.is_empty(), "Эти файлы уже менялись после ответа: {}. Ничего не тронуто.", listed(&touched));
        for row in rows.iter().filter(|row| row.kind == 'D') { std::fs::remove_file(self.root.join(&row.path)).with_context(|| format!("не удалось удалить {}", row.path))?; }
        let back: Vec<&str> = rows.iter().filter(|row| row.kind != 'D').map(|row| row.path.as_str()).collect();
        for group in back.chunks(100) {
            anyhow::ensure!(run(self.git().args(["checkout", "-q", to, "--"]).args(group.iter().map(|path| format!(":(literal){path}")))).is_some(),
                "не удалось записать файлы: {}", listed(&group.iter().map(ToString::to_string).collect::<Vec<_>>()));
        }
        Ok(())
    }
}

fn listed(files: &[String]) -> String {
    let more = files.len().saturating_sub(5);
    let mut text = files.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    if more > 0 { text.push_str(&format!(" и ещё {more}")); }
    text
}

/// `None` — Git не установлен или папка слишком велика.
pub(super) fn shoot(data: &Path, workspace: &Path) -> Option<Vec<Shot>> {
    let plain = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let data_dir = plain(data);
    // Данные Mecode внутри проекта: снимок пришлось бы делать с самого снимка.
    if data_dir.starts_with(plain(workspace)) { return None; }
    let _busy = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let shots: Vec<Shot> = roots(workspace).into_iter().filter_map(|(root, repository)| {
        if data_dir.starts_with(plain(&root)) { return None; }
        let store = Store::at(data, &root);
        if !store.dir.join("info/exclude").exists() {
            if !repository && !small(&root) { return None; }
            if store.create(repository).is_none() {
                let _ = std::fs::remove_dir_all(&store.dir);
                return None;
            }
        }
        store.shoot().map(|tree| Shot { root, tree })
    }).collect();
    (!shots.is_empty()).then_some(shots)
}

/// Запись для ленты. `own` — файлы, о которых сообщил сам агент: в папке мог работать кто-то ещё.
pub(super) fn compare(data: &Path, workspace: &Path, before: &[Shot], own: Option<&[String]>) -> Option<String> {
    let after = shoot(data, workspace)?;
    let parts: Vec<Part> = before.iter().filter_map(|old| {
        let new = after.iter().find(|shot| shot.root == old.root)?;
        if new.tree == old.tree { return None; }
        let mut rows = Store::at(data, &old.root).rows(&old.tree, &new.tree);
        if let Some(own) = own { rows.retain(|row| own.iter().any(|file| file.replace('\\', "/").ends_with(&row.path))); }
        (!rows.is_empty()).then(|| Part { root: old.root.clone(), before: old.tree.clone(), after: new.tree.clone(), rows })
    }).collect();
    (!parts.is_empty()).then(|| entry(&parts))
}

impl Hub {
    /// У режимов и команд свои итоги со списком файлов.
    pub(super) fn watches_changes(&self, room_id: &str) -> bool {
        self.rooms.lock().unwrap().get(room_id).is_some_and(|st| !st.room.workflow && st.room.pair.as_ref().is_none_or(|run| !run.active())
            && st.room.persistent.as_ref().is_none_or(|run| !run.active() && !run.inflight))
    }

    /// Карточка изменений встаёт под ответом. Пока в той же папке работает кто-то ещё, берём только названное самим агентом.
    pub(super) async fn show_changes(&self, room_id: &str, agent: AgentId, workspace: PathBuf, before: Vec<Shot>, since: u64) {
        let own = {
            let rooms = self.rooms.lock().unwrap();
            let Some(st) = rooms.get(room_id) else { return };
            let shared = rooms.values().any(|other| other.room.workspace == workspace && other.running.keys().any(|id| *id != agent || other.room.id != room_id));
            shared.then(|| changes::reported(st, agent, since))
        };
        let data = self.data_dir.clone();
        let task = tokio::task::spawn_blocking(move || compare(&data, &workspace, &before, own.as_deref()));
        let Ok(Ok(Some(text))) = tokio::time::timeout(std::time::Duration::from_secs(8), task).await else { return };
        if let Some(st) = self.rooms.lock().unwrap().get_mut(room_id) { self.push(st, agent.into(), MessageKind::Activity, text); }
    }

    fn changes_of(&self, room_id: &str, seq: u64) -> anyhow::Result<Vec<Part>> {
        let rooms = self.rooms.lock().unwrap();
        let st = rooms.get(room_id).context("комната не найдена")?;
        st.messages.iter().find(|m| m.seq == seq && m.kind == MessageKind::Activity).and_then(|m| parse(&m.text)).context("изменения не найдены")
    }

    /// Правка одного файла в виде unified diff.
    pub fn change_diff(&self, room_id: &str, seq: u64, part: usize, path: &str) -> anyhow::Result<String> {
        let parts = self.changes_of(room_id, seq)?;
        let part = parts.get(part).context("изменения не найдены")?;
        anyhow::ensure!(part.rows.iter().any(|row| row.path == path), "файл не найден");
        let store = Store::at(&self.data_dir, &part.root);
        let text = store.out(&["diff-tree", "-p", "--no-renames", "--no-ext-diff", "--no-color", &part.before, &part.after, "--", &format!(":(literal){path}")])
            .context("Снимок этого ответа уже удалён")?;
        let end = text.floor_char_boundary(MAX_DIFF);
        Ok(text[..end].to_owned())
    }

    /// «Отменить» возвращает файлы как было до ответа, «Вернуть» — как стало после него.
    pub fn undo_changes(&self, room_id: &str, seq: u64, undo: bool) -> anyhow::Result<Room> {
        let parts = self.changes_of(room_id, seq)?;
        {
            let rooms = self.rooms.lock().unwrap();
            let st = rooms.get(room_id).context("комната не найдена")?;
            anyhow::ensure!(st.room.undone.contains(&seq) != undo, "Это уже сделано");
            anyhow::ensure!(!rooms.values().any(|other| other.room.workspace == st.room.workspace && !other.running.is_empty()),
                "Дождитесь ответа агента: он сейчас работает с этой папкой");
        }
        {
            let _busy = BUSY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (index, part) in parts.iter().enumerate() {
                let store = Store::at(&self.data_dir, &part.root);
                let sides = |forward: bool| if undo == forward { (&part.after, &part.before) } else { (&part.before, &part.after) };
                let (from, to) = sides(true);
                anyhow::ensure!(store.out(&["cat-file", "-e", from]).is_some() && store.out(&["cat-file", "-e", to]).is_some(), "Снимок этого ответа уже удалён");
                if let Err(error) = store.restore(from, to) {
                    // Общая папка: либо вернулись все проекты, либо ни один.
                    for done in &parts[..index] {
                        let (from, to) = if undo { (&done.before, &done.after) } else { (&done.after, &done.before) };
                        let _ = Store::at(&self.data_dir, &done.root).restore(from, to);
                    }
                    return Err(error);
                }
            }
        }
        let files: Vec<String> = parts.iter().flat_map(|part| part.rows.iter().map(|row| row.path.clone())).collect();
        let mut rooms = self.rooms.lock().unwrap();
        let st = rooms.get_mut(room_id).context("комната не найдена")?;
        st.room.undone.retain(|known| *known != seq);
        if undo { st.room.undone.push(seq); }
        // Агент должен знать, что его правок в файлах больше нет.
        self.push(st, Author::System, MessageKind::Chat, if undo { format!("Правки отменены: {}", listed(&files)) } else { format!("Правки возвращены: {}", listed(&files)) });
        self.keep_room(st)?;
        Ok(st.room.clone())
    }

    /// Старые снимки занимают место, а вернуть их уже нельзя: файлы ушли вперёд.
    pub(super) fn forget_old_changes(&self) {
        let old = std::time::Duration::from_secs(KEEP_DAYS * 24 * 3600);
        for entry in std::fs::read_dir(self.data_dir.join("changes")).into_iter().flatten().flatten() {
            let used = entry.path().join("index").metadata().and_then(|meta| meta.modified()).ok();
            if used.is_none_or(|used| used.elapsed().is_ok_and(|age| age > old)) { let _ = std::fs::remove_dir_all(entry.path()); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("mecode-turn-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(path.join("work")).unwrap();
            Self(path.canonicalize().map(|path| PathBuf::from(path.to_string_lossy().trim_start_matches(r"\\?\"))).unwrap())
        }
        fn work(&self) -> PathBuf { self.0.join("work") }
        fn data(&self) -> PathBuf { self.0.join("data") }
        fn write(&self, name: &str, text: &str) {
            let path = self.work().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn read(&self, name: &str) -> Option<String> { std::fs::read_to_string(self.work().join(name)).ok() }
        fn repository(&self, name: &str, crlf: &str) {
            let path = self.work().join(name);
            std::fs::create_dir_all(&path).unwrap();
            for args in [&["init", "-q"][..], &["config", "core.autocrlf", crlf], &["add", "-A"], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "x"]] {
                assert!(run(Command::new("git").arg("-C").arg(&path).args(args)).is_some(), "{args:?}");
            }
        }
        fn shoot(&self) -> Vec<Shot> { shoot(&self.data(), &self.work()).unwrap() }
    }
    impl Drop for Folder {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn names(text: &str) -> Vec<String> {
        parse(text).unwrap().iter().flat_map(|part| part.rows.iter().map(|row| {
            let (added, removed) = row.lines.unwrap_or((0, 0));
            format!("{} {} +{added} -{removed}", row.kind, row.path)
        })).collect()
    }

    fn turn(folder: &Folder) -> String {
        let before = folder.shoot();
        folder.write("src/a.txt", "один\r\nтри\r\nчетыре\r\n");
        folder.write("новый файл.txt", "1\n2\n");
        std::fs::remove_file(folder.work().join("old.txt")).unwrap();
        compare(&folder.data(), &folder.work(), &before, None).unwrap()
    }

    #[test]
    fn answer_shows_its_files_and_can_be_undone_and_returned() {
        // С историей Git, с переводом строк по-виндовски и вовсе без Git.
        for git in [Some("true"), Some("false"), None] {
            let folder = Folder::new();
            folder.write("src/a.txt", "один\r\nдва\r\n");
            folder.write("old.txt", "прежний\n");
            folder.write("mine.txt", "не трогать\n");
            if let Some(crlf) = git { folder.repository("", crlf); }
            // Правка человека до ответа в карточку не попадает и отменой не стирается.
            folder.write("mine.txt", "моя правка\n");
            let text = turn(&folder);
            let mut rows = names(&text);
            rows.sort();
            assert_eq!(rows, ["A новый файл.txt +2 -0", "D old.txt +0 -1", "M src/a.txt +2 -1"], "{git:?}");
            assert!(text.starts_with("Изменения: +4 −2\n@ "), "{text}");
            let part = &parse(&text).unwrap()[0];
            let store = Store::at(&folder.data(), &part.root);
            store.restore(&part.after, &part.before).unwrap();
            // С autocrlf переводы строк в возвращённом файле ставит Git, как и при обычном checkout.
            let old = if git == Some("true") { "прежний\r\n" } else { "прежний\n" };
            assert_eq!((folder.read("src/a.txt").as_deref(), folder.read("old.txt").as_deref(), folder.read("новый файл.txt")), (Some("один\r\nдва\r\n"), Some(old), None), "{git:?}");
            assert_eq!(folder.read("mine.txt").as_deref(), Some("моя правка\n"));
            store.restore(&part.before, &part.after).unwrap();
            assert_eq!((folder.read("src/a.txt").as_deref(), folder.read("old.txt")), (Some("один\r\nтри\r\nчетыре\r\n"), None));
            // Человек продолжил работу в этом файле: его правку терять нельзя.
            folder.write("src/a.txt", "моё\n");
            let error = store.restore(&part.after, &part.before).unwrap_err().to_string();
            assert!(error.contains("src/a.txt") && folder.read("новый файл.txt").is_some(), "{error}");
            if git.is_some() {
                let status = ask(&folder.work(), &["diff", "--cached", "--name-only"]);
                assert_eq!(status, None, "индекс проекта остался нетронутым");
            }
        }
    }

    #[test]
    fn common_folder_of_several_projects_shows_changes_of_each() {
        let folder = Folder::new();
        for name in ["app", "site"] {
            folder.write(&format!("{name}/main.txt"), "1\n");
            folder.repository(name, "false");
        }
        folder.write("notes.txt", "1\n");
        let before = folder.shoot();
        folder.write("app/main.txt", "1\n2\n");
        folder.write("site/new.txt", "1\n");
        folder.write("notes.txt", "2\n");
        let text = compare(&folder.data(), &folder.work(), &before, None).unwrap();
        assert_eq!(names(&text), ["M notes.txt +1 -1", "M main.txt +1 -0", "A new.txt +1 -0"]);
        let own = ["app/main.txt".to_owned()];
        assert_eq!(names(&compare(&folder.data(), &folder.work(), &before, Some(&own)).unwrap()), ["M main.txt +1 -0"], "чужие правки не приписываем");
        assert_eq!(compare(&folder.data(), &folder.work(), &folder.shoot(), None), None, "без правок карточки нет");
    }

    #[test]
    fn keys_and_downloads_are_not_copied() {
        let folder = Folder::new();
        folder.write("a.txt", "1\n");
        let before = folder.shoot();
        for name in [".env", "server.key", "node_modules/x/index.js"] { folder.write(name, "секрет\n"); }
        assert_eq!(compare(&folder.data(), &folder.work(), &before, None), None);
    }

    #[test]
    fn damaged_record_is_not_trusted() {
        let tree = "a".repeat(40);
        assert!(parse(&format!("Изменения: +1 −0\n@ {tree} {tree} 1 C:/my folder\nM 1 0 a b.txt")).is_some());
        for bad in ["Изменено", "Изменения: +1 −0", "Изменения: +1 −0\n@ --help x 1 C:/a\nM 1 0 a", "Изменения: +1 −0\nM 1 0 a"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
