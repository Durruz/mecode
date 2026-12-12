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
    tx.commit()?;
    Ok(changes)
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
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
