//! Local source inventory. The caller supplies a trusted profile database, not a file in the project.
mod links;
mod memory;
pub use memory::{Memory, forget, memory};
pub use text::Matches;
mod symbols;
mod text;
use crate::checkpoints::{secret_dir, secret_name, skip_dir};
use anyhow::{Context, Result, ensure};
use ignore::{DirEntry, WalkBuilder};
use rusqlite::{Connection, params};
use std::path::Path;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub written: usize,
    pub removed: usize,
}

fn language(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "rs" => "Rust",
            "js" | "mjs" | "cjs" | "jsx" => "JavaScript",
            "ts" | "tsx" => "TypeScript",
            "py" => "Python",
            "html" => "HTML",
            "css" => "CSS",
            "go" => "Go",
            "java" => "Java",
            "c" => "C",
            "cpp" | "hpp" => "C++",
            "cs" => "C#",
            _ => return None,
        },
    )
}

fn allowed(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let Some(name) = entry.file_name().to_str() else {
        return false;
    };
    if name.starts_with('.') || secret_name(name) || secret_dir(name) || skip_dir(name) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    if [
        "credential",
        "secret",
        "private_key",
        "apikey",
        "api_key",
        "password",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if !entry
            .path()
            .symlink_metadata()
            .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
        {
            return false;
        }
    }
    !entry.path_is_symlink()
}

/// Blocking. A complete walk is required before stale rows can be removed.
pub fn refresh(db: &mut Connection, root: &Path) -> Result<Changes> {
    refresh_while(db, root, || true, None)
}

fn refresh_while(
    db: &mut Connection,
    root: &Path,
    active: impl Fn() -> bool,
    mut analyzer: Option<&mut symbols::Analyzer>,
) -> Result<Changes> {
    ensure!(active(), "Cancelled");
    let root = root.canonicalize()?;
    ensure!(root.is_dir(), "Expected a project directory");
    let project = root.to_str().context("Non-UTF8 project root")?;
    let tx = db.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS source_files(
        project TEXT NOT NULL, path TEXT NOT NULL, language TEXT NOT NULL, bytes INTEGER NOT NULL,
        PRIMARY KEY(project,path)) WITHOUT ROWID;
        CREATE TEMP TABLE scan_paths(path TEXT PRIMARY KEY) WITHOUT ROWID;",
    )?;
    // A profile may have been restored with a different project for this registry ID.
    if analyzer.is_some() && tx.execute("DELETE FROM source_files WHERE project<>?", [project])? > 0
    {
        tx.execute("DELETE FROM analyzed", [])?;
    }
    let mut changes = Changes::default();
    {
        let mut mark = tx.prepare("INSERT INTO scan_paths VALUES(?1)")?;
        let mut upsert = tx.prepare(
            "INSERT INTO source_files(project,path,language,bytes) VALUES(?1,?2,?3,?4)
            ON CONFLICT(project,path) DO UPDATE SET language=excluded.language,bytes=excluded.bytes
            WHERE language!=excluded.language OR bytes!=excluded.bytes",
        )?;
        let walk = WalkBuilder::new(&root)
            .require_git(false)
            .parents(false)
            .git_global(false)
            .follow_links(false)
            .filter_entry(allowed)
            .build();
        for (i, item) in walk.enumerate() {
            ensure!(active(), "Cancelled");
            ensure!(i < 100_000, "Project entry limit exceeded");
            let entry = item?;
            if let Some(error) = entry.error() {
                anyhow::bail!("Ignore rules: {error}");
            }
            if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                continue;
            }
            let path = entry.path();
            let Some(lang) = language(path) else {
                continue;
            };
            let rel = path
                .strip_prefix(&root)?
                .to_str()
                .context("Invalid source path")?;
            let meta = entry.metadata()?;
            let size = i64::try_from(meta.len())?;
            if let Some(a) = analyzer.as_mut() {
                a.file(&tx, &root, rel, lang, &meta)?;
            }
            mark.execute([rel])?;
            changes.written += upsert.execute(params![project, rel, lang, size])?;
        }
    }
    changes.removed = tx.execute(
        "DELETE FROM source_files WHERE project=?1 AND path NOT IN (SELECT path FROM scan_paths)",
        [project],
    )?;
    if analyzer.is_some() {
        tx.execute(
            "DELETE FROM analyzed WHERE path NOT IN (SELECT path FROM scan_paths)",
            [],
        )?;
    }
    tx.execute_batch("DROP TABLE temp.scan_paths; DROP TABLE IF EXISTS temp.local_edges")?;
    ensure!(active(), "Cancelled");
    tx.commit()?;
    Ok(changes)
}

#[derive(serde::Serialize, Debug)]
pub struct Summary {
    pub languages: Vec<(String, i64)>,
    pub written: usize,
    pub removed: usize,
    pub skipped: usize,
    pub watching: bool,
    pub symbols: Option<i64>,
}
#[derive(serde::Serialize, Debug)]
pub struct Hit {
    pub name: String,
    pub kind: String,
    pub path: String,
    pub line: i64,
}

use notify::Watcher;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
struct Index {
    root: PathBuf,
    storage: Option<PathBuf>,
    db: Connection,
    watcher: Option<notify::RecommendedWatcher>,
    dirty: Arc<AtomicBool>,
    last: Option<Instant>,
}
impl Index {
    fn open(root: &Path, storage: Option<&Path>) -> Result<Self> {
        let db = if let Some(path) = storage {
            let parent = path.parent().context("No index directory")?;
            std::fs::create_dir_all(parent)?;
            ensure!(
                !parent.canonicalize()?.starts_with(root),
                "Index must be outside project"
            );
            Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                    | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
                    | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )?
        } else {
            Connection::open_in_memory()?
        };
        db.execute_batch("PRAGMA temp_store=MEMORY;PRAGMA foreign_keys=ON;PRAGMA trusted_schema=OFF;PRAGMA cache_size=-4096;")?;
        if storage.is_some() {
            db.execute_batch("CREATE TABLE IF NOT EXISTS analyzed(path TEXT PRIMARY KEY,stamp TEXT NOT NULL,size INTEGER NOT NULL) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS symbols(path TEXT NOT NULL REFERENCES analyzed(path) ON DELETE CASCADE,kind TEXT NOT NULL,name TEXT NOT NULL,line INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS symbols_path ON symbols(path);")?;
        }
        let dirty = Arc::new(AtomicBool::new(true));
        let flag = dirty.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if !matches!(event,Ok(ref e) if e.kind.is_access()) {
                flag.store(true, Ordering::Release);
            }
        })
        .and_then(|mut w| {
            w.watch(root, notify::RecursiveMode::Recursive)?;
            Ok(w)
        })
        .ok();
        Ok(Self {
            root: root.to_owned(),
            storage: storage.map(Path::to_owned),
            db,
            dirty,
            watcher,
            last: None,
        })
    }
}
#[derive(Default)]
pub struct Session {
    generation: AtomicU64,
    current: Mutex<Option<Index>>,
}
impl Session {
    pub fn reset(&self) -> u64 {
        let token = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut slot) = self.current.try_lock() {
            *slot = None;
        }
        token
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<Index>>> {
        self.current
            .lock()
            .map_err(|_| anyhow::anyhow!("Index unavailable"))
    }
    pub fn clear(&self, path: &Path) -> Result<()> {
        let mut slot = self.lock()?;
        if slot.as_ref().and_then(|i| i.storage.as_deref()) == Some(path) {
            self.generation.fetch_add(1, Ordering::SeqCst);
            *slot = None;
        }
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
    pub fn pending(&self, token: u64) -> bool {
        if token != self.generation.load(Ordering::Acquire) {
            return false;
        }
        let Ok(slot) = self.current.try_lock() else {
            return false;
        };
        slot.as_ref().is_some_and(|index| {
            index.dirty.load(Ordering::Acquire)
                || index.last.is_none_or(|t| {
                    t.elapsed()
                        >= Duration::from_secs(if index.watcher.is_some() { 300 } else { 30 })
                })
        })
    }
    pub fn scan(&self, token: u64, root: &Path, storage: Option<&Path>) -> Result<Summary> {
        let active = || self.generation.load(Ordering::SeqCst) == token;
        let mut slot = self.lock()?;
        ensure!(active(), "Cancelled");
        let root = root.canonicalize()?;
        if slot
            .as_ref()
            .is_none_or(|i| i.root != root || i.storage.as_deref() != storage)
        {
            *slot = None;
            *slot = Some(Index::open(&root, storage)?);
        }
        let index = slot.as_mut().context("No database")?;
        index.dirty.store(false, Ordering::Release);
        let mut analyzer = storage.map(|_| symbols::Analyzer::default());
        let result = refresh_while(&mut index.db, &root, active, analyzer.as_mut());
        if !active() || result.is_err() {
            *slot = None;
            anyhow::bail!("Index interrupted");
        }
        let changes = result?;
        index.last = Some(Instant::now());
        let mut query = index.db.prepare(
            "SELECT language,count(*) FROM source_files GROUP BY language ORDER BY count(*) DESC,language",
        )?;
        let languages = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let symbols = if storage.is_some() {
            Some(
                index
                    .db
                    .query_row("SELECT count(*) FROM symbols", [], |r| r.get(0))?,
            )
        } else {
            None
        };
        Ok(Summary {
            languages,
            written: changes.written,
            removed: changes.removed,
            skipped: analyzer.map_or(0, |a| a.skipped),
            watching: index.watcher.is_some(),
            symbols,
        })
    }
    pub fn search(&self, token: u64, term: &str) -> Result<Vec<Hit>> {
        let slot = self.lock()?;
        let index = slot.as_ref().context("Inactive")?;
        ensure!(
            self.generation.load(Ordering::SeqCst) == token && index.storage.is_some(),
            "Inactive"
        );
        let term = term.trim();
        ensure!(!term.is_empty() && term.len() <= 256, "Invalid query");
        let mut stmt=index.db.prepare("SELECT name,kind,path,line FROM symbols WHERE instr(lower(name),lower(?1))>0 OR instr(lower(path),lower(?1))>0 ORDER BY name=?1 COLLATE NOCASE DESC, path,line LIMIT 30")?;
        Ok(stmt
            .query_map([term], |r| {
                Ok(Hit {
                    name: r.get(0)?,
                    kind: r.get(1)?,
                    path: r.get(2)?,
                    line: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn persistent_symbols_update_and_purge() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = dir.join("src");
        fs::create_dir_all(&root)?;
        let db = dir.join("index.sqlite");
        let file = root.join("app.rs");
        fs::write(&file, "fn first() {}")?;
        let s = Session::default();
        let t = s.reset();
        assert_eq!(s.scan(t, &root, Some(&db))?.symbols, Some(1));
        assert_eq!(s.search(t, "FIRST")?[0].line, 1);
        let t = s.reset();
        assert_eq!(s.scan(t, &root, Some(&db))?.written, 0);
        assert_eq!(s.search(t, "first")?.len(), 1);
        std::thread::sleep(Duration::from_millis(30));
        fs::write(&file, "fn other() {}")?;
        s.scan(t, &root, Some(&db))?;
        assert!(s.search(t, "first")?.is_empty());
        assert_eq!(s.search(t, "other")?.len(), 1);
        fs::write(root.join(".gitignore"), "app.rs\n")?;
        assert_eq!(s.scan(t, &root, Some(&db))?.symbols, Some(0));
        s.clear(&db)?;
        assert!(!db.exists());
        assert!(s.search(t, "other").is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn reused_registry_id_never_reuses_foreign_symbols() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let db = dir.join("same.sqlite");
        let s = Session::default();
        for name in ["first", "other"] {
            let root = dir.join(name);
            fs::create_dir_all(&root)?;
            fs::write(root.join("lib.rs"), format!("fn {name}() {{}}"))?;
            let token = s.reset();
            let result = s.scan(token, &root, Some(&db))?;
            assert_eq!(result.languages, vec![("Rust".to_owned(), 1)]);
            s.clear(&dir.join("different.sqlite"))?;
            assert_eq!(s.search(token, "lib.rs")?[0].name, name);
        }
        s.clear(&db)?;
        fs::remove_dir_all(dir)?;
        Ok(())
    }
    #[test]
    fn ignores_private_files_and_isolates_projects() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let a = dir.join("a");
        let b = dir.join("b");
        fs::create_dir_all(a.join("node_modules"))?;
        fs::create_dir_all(&b)?;
        fs::write(a.join(".gitignore"), "generated.rs\n")?;
        for file in [
            "generated.rs",
            "node_modules/pkg.js",
            "secrets.py",
            ".env.js",
            "app.rs",
            "unknown.bin",
        ] {
            fs::write(a.join(file), "abc")?;
        }
        fs::write(b.join("app.rs"), "abc")?;
        let mut db = Connection::open_in_memory()?;
        assert_eq!(refresh(&mut db, &a)?.written, 1);
        assert_eq!(refresh(&mut db, &b)?.written, 1);
        assert_eq!(refresh(&mut db, &a)?, Changes::default());
        fs::write(a.join("app.rs"), "abcd")?;
        assert_eq!(refresh(&mut db, &a)?.written, 1);
        fs::remove_file(a.join("app.rs"))?;
        fs::write(a.join(".gitignore"), "[z-a]\n")?;
        assert!(refresh(&mut db, &a).is_err());
        fs::write(a.join(".gitignore"), "generated.rs\n")?;
        assert_eq!(refresh(&mut db, &a)?.removed, 1);
        assert_eq!(refresh(&mut db, &b)?, Changes::default());
        let session = Session::default();
        let token = session.reset();
        let summary = session.scan(token, &b, None)?;
        assert_eq!(summary.languages, vec![("Rust".to_owned(), 1)]);
        assert_eq!(session.scan(token, &b, None)?.written, 0);
        fs::remove_file(b.join("app.rs"))?;
        assert_eq!(session.scan(token, &b, None)?.removed, 1);
        session.reset();
        assert!(session.scan(token, &b, None).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
