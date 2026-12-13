//! Local source inventory. The caller supplies a trusted profile database, not a file in the project.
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
    refresh_while(db, root, || true)
}

fn refresh_while(db: &mut Connection, root: &Path, active: impl Fn() -> bool) -> Result<Changes> {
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
            let size = i64::try_from(entry.metadata()?.len())?;
            mark.execute([rel])?;
            changes.written += upsert.execute(params![project, rel, lang, size])?;
        }
    }
    changes.removed = tx.execute(
        "DELETE FROM source_files WHERE project=?1 AND path NOT IN (SELECT path FROM scan_paths)",
        [project],
    )?;
    tx.execute_batch("DROP TABLE temp.scan_paths")?;
    ensure!(active(), "Cancelled");
    tx.commit()?;
    Ok(changes)
}

#[derive(serde::Serialize, Debug)]
pub struct Summary {
    pub languages: Vec<(String, i64)>,
    pub written: usize,
    pub removed: usize,
}

/// One active in-memory index. Generation changes cancel an old walk before commit.
#[derive(Default)]
pub struct Session {
    generation: std::sync::atomic::AtomicU64,
    current: std::sync::Mutex<Option<(std::path::PathBuf, Connection)>>,
}
impl Session {
    pub fn reset(&self) -> u64 {
        let token = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        if let Ok(mut slot) = self.current.try_lock() {
            *slot = None;
        }
        token
    }
    pub fn scan(&self, token: u64, root: &Path) -> Result<Summary> {
        let active = || self.generation.load(std::sync::atomic::Ordering::SeqCst) == token;
        let mut slot = self
            .current
            .lock()
            .map_err(|_| anyhow::anyhow!("Index unavailable"))?;
        ensure!(active(), "Cancelled");
        if !slot.as_ref().is_some_and(|(path, _)| path == root) {
            let db = Connection::open_in_memory()?;
            db.execute_batch("PRAGMA temp_store=MEMORY;")?;
            *slot = Some((root.to_owned(), db));
        }
        let (_, db) = slot.as_mut().context("No database")?;
        let result = refresh_while(db, root, active);
        if !active() {
            *slot = None;
            anyhow::bail!("Cancelled");
        }
        let changes = result?;
        let mut query=db.prepare("SELECT language,count(*) FROM source_files GROUP BY language ORDER BY count(*) DESC,language")?;
        let languages = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Summary {
            languages,
            written: changes.written,
            removed: changes.removed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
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
        let summary = session.scan(token, &b)?;
        assert_eq!(summary.languages, vec![("Rust".to_owned(), 1)]);
        assert_eq!(session.scan(token, &b)?.written, 0);
        fs::remove_file(b.join("app.rs"))?;
        assert_eq!(session.scan(token, &b)?.removed, 1);
        session.reset();
        assert!(session.scan(token, &b).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
