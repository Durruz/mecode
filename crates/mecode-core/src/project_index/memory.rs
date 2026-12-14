//! User-written project notes are not disposable index data.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::Path;

#[derive(Default, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub revision: String,
    pub decisions: String,
    pub tasks: String,
    pub preferences: String,
}

fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA secure_delete=ON;
        CREATE TABLE IF NOT EXISTS notes(id INTEGER PRIMARY KEY, workspace TEXT NOT NULL, revision TEXT NOT NULL, decisions TEXT NOT NULL, tasks TEXT NOT NULL, preferences TEXT NOT NULL);")?;
    Ok(db)
}

/// Compare revisions inside the write transaction so a stale editor cannot overwrite another one.
pub fn memory(path: &Path, id: u64, workspace: &str, edit: Option<Memory>) -> Result<Memory> {
    if edit.is_none() && !path.try_exists()? {
        return Ok(Memory::default());
    }
    let id = i64::try_from(id)?;
    let mut db = open(path)?;
    let tx = db.transaction()?;
    let current = tx
        .query_row(
            "SELECT revision,decisions,tasks,preferences FROM notes WHERE id=? AND workspace=?",
            params![id, workspace],
            |r| {
                Ok(Memory {
                    revision: r.get(0)?,
                    decisions: r.get(1)?,
                    tasks: r.get(2)?,
                    preferences: r.get(3)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default();
    let Some(mut next) = edit else {
        return Ok(current);
    };
    ensure!(next.revision == current.revision, "Stale revision");
    let fields = [&next.decisions, &next.tasks, &next.preferences];
    ensure!(
        fields
            .iter()
            .all(|v| v.chars().count() <= 8000 && !v.contains('\0')),
        "Invalid notes"
    );
    if fields.iter().all(|v| v.trim().is_empty()) {
        tx.execute(
            "DELETE FROM notes WHERE id=? AND workspace=?",
            params![id, workspace],
        )?;
        next = Memory::default();
    } else {
        next.revision = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT OR REPLACE INTO notes VALUES(?,?,?,?,?,?)",
            params![
                id,
                workspace,
                next.revision,
                next.decisions,
                next.tasks,
                next.preferences
            ],
        )?;
    }
    tx.commit()?;
    Ok(next)
}
pub fn forget(path: &Path, id: u64) -> Result<()> {
    let id = i64::try_from(id)?;
    if path.try_exists()? {
        open(path)?.execute("DELETE FROM notes WHERE id=?", [id])?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notes_survive_reopen_and_reject_stale_writes() -> Result<()> {
        let db = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let read = || memory(&db, 1, "a", None);
        assert_eq!(read()?, Memory::default());
        assert!(!db.exists());
        let first = memory(
            &db,
            1,
            "a",
            Some(Memory {
                tasks: "Задача".into(),
                ..Memory::default()
            }),
        )?;
        assert_eq!(first, read()?);
        assert_eq!(memory(&db, 1, "b", None)?, Memory::default());
        assert!(memory(&db, 1, "a", Some(Memory::default())).is_err());
        assert!(
            memory(
                &db,
                1,
                "a",
                Some(Memory {
                    decisions: "x".repeat(8001),
                    ..read()?
                })
            )
            .is_err()
        );
        memory(
            &db,
            2,
            "b",
            Some(Memory {
                preferences: "dark".into(),
                ..Memory::default()
            }),
        )?;
        memory(
            &db,
            1,
            "a",
            Some(Memory {
                revision: first.revision,
                ..Memory::default()
            }),
        )?;
        assert_eq!(read()?, Memory::default());
        assert_eq!(memory(&db, 2, "b", None)?.preferences, "dark");
        forget(&db, 2)?;
        assert_eq!(memory(&db, 2, "b", None)?, Memory::default());
        std::fs::remove_file(db)?;
        Ok(())
    }
}
