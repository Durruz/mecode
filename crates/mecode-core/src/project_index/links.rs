//! Resolve local static imports against the committed inventory, never against disk.
use super::{Hit, Session};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use std::{collections::HashSet, sync::atomic::Ordering};

fn resolve(files: &HashSet<String>, source: &str, name: &str) -> Option<String> {
    let (dir, file) = source.rsplit_once('/').unwrap_or(("", source));
    let mut parts: Vec<_> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let ext = file.rsplit_once('.')?.1.to_ascii_lowercase();
    let find = |base: &str, suffixes: &[&str]| {
        suffixes
            .iter()
            .map(|s| format!("{base}{s}"))
            .find(|p| p != source && files.contains(p))
    };
    match ext.as_str() {
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" => {
            if !name.starts_with("./") && !name.starts_with("../") {
                return None;
            }
            for item in name.split('/') {
                match item {
                    "" | "." => {}
                    ".." => {
                        parts.pop()?;
                    }
                    s => parts.push(s),
                }
            }
            let base = parts.join("/");
            if let Some(path) = find(&base, &[""]) {
                return Some(path);
            }
            if matches!(ext.as_str(), "ts" | "tsx")
                && let Some(stem) = base.strip_suffix(".js")
            {
                return find(stem, &[".ts", ".tsx"]);
            }
            let suffixes = if matches!(ext.as_str(), "ts" | "tsx") {
                [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"]
            } else {
                [".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx"]
            };
            find(&base, &suffixes).or_else(|| find(&format!("{base}/index"), &suffixes))
        }
        "py" => {
            let module = name.trim_start_matches('.');
            let dots = name.len() - module.len();
            if dots == 0 {
                parts.clear();
            } else {
                for _ in 1..dots {
                    parts.pop()?;
                }
            }
            if module.is_empty() || module.contains('/') {
                return None;
            }
            parts.extend(module.split('.'));
            find(&parts.join("/"), &[".py", "/__init__.py"])
        }
        "rs" => {
            let mut items = name.split("::").peekable();
            match items.next()? {
                "crate" => {
                    while !["lib.rs", "main.rs"].iter().any(|f| {
                        files.contains(
                            &parts
                                .iter()
                                .copied()
                                .chain([*f])
                                .collect::<Vec<_>>()
                                .join("/"),
                        )
                    }) {
                        parts.pop()?;
                    }
                }
                "self" | "super" => {
                    if !matches!(file, "main.rs" | "lib.rs" | "mod.rs") {
                        parts.push(file.strip_suffix(".rs")?);
                    }
                    if name.starts_with("super::") {
                        parts.pop()?;
                    }
                    while items.peek() == Some(&"super") {
                        items.next();
                        parts.pop()?;
                    }
                }
                _ => return None,
            }
            let start = parts.len();
            parts.extend(items);
            while parts.len() > start {
                if let Some(path) = find(&parts.join("/"), &[".rs", "/mod.rs"]) {
                    return Some(path);
                }
                parts.pop();
            }
            None
        }
        _ => None,
    }
}

// A temporary table is built only on the first graph query after a scan.
fn build(db: &Connection, active: impl Fn() -> bool) -> Result<()> {
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name='local_edges')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let tx = db.unchecked_transaction()?;
    tx.execute_batch("CREATE TEMP TABLE local_edges(src TEXT,dst TEXT,line INTEGER,PRIMARY KEY(src,dst)) WITHOUT ROWID;")?;
    {
        let mut paths = tx.prepare("SELECT path FROM source_files")?;
        let files = paths
            .query_map([], |r| Ok(r.get::<_, String>(0)?.replace('\\', "/")))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        let mut imports = tx.prepare("SELECT path,name,line FROM symbols WHERE kind='import'")?;
        let mut rows = imports.query([])?;
        let mut write=tx.prepare("INSERT INTO local_edges VALUES(?,?,?) ON CONFLICT(src,dst) DO UPDATE SET line=min(line,excluded.line)")?;
        while let Some(row) = rows.next()? {
            ensure!(active(), "Cancelled");
            let src = row.get::<_, String>(0)?.replace('\\', "/");
            if let Some(dst) = resolve(&files, &src, &row.get::<_, String>(1)?) {
                write.execute(params![src, dst, row.get::<_, i64>(2)?])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}
impl Session {
    pub fn links(&self, token: u64, term: &str, reverse: bool) -> Result<Vec<Hit>> {
        let slot = self.lock()?;
        let index = slot.as_ref().context("Inactive")?;
        let active = || self.generation.load(Ordering::SeqCst) == token;
        ensure!(
            active() && index.storage.is_some() && term.len() <= 256,
            "Invalid query"
        );
        build(&index.db, active)?;
        let (key, other) = if reverse {
            ("dst", "src")
        } else {
            ("src", "dst")
        };
        let mut query=index.db.prepare(&format!("SELECT src,dst,line FROM local_edges WHERE instr(lower({key}),lower(?1))>0 ORDER BY {key}=?1 COLLATE NOCASE DESC,{key},{other} LIMIT 30"))?;
        let term = term.trim().replace('\\', "/");
        Ok(query
            .query_map([term], |row| {
                Ok(Hit {
                    path: row.get(0)?,
                    name: row.get(1)?,
                    line: row.get(2)?,
                    kind: "edge".into(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_import_rules() {
        let files = [
            "src/lib.rs",
            "src/api/mod.rs",
            "src/ui.ts",
            "src/x/index.js",
            "app/core.py",
            "app/pkg/__init__.py",
            "main.js",
        ]
        .map(str::to_string)
        .into();
        for (src, name, dst) in [
            ("src/lib.rs", "crate::api::open", "src/api/mod.rs"),
            ("src/lib.rs", "self::api", "src/api/mod.rs"),
            ("src/a.ts", "./ui.js", "src/ui.ts"),
            ("src/a.jsx", "./x", "src/x/index.js"),
            ("src/a.js", "../main.js", "main.js"),
            ("app/view.py", ".core", "app/core.py"),
            ("run.py", "app.pkg", "app/pkg/__init__.py"),
        ] {
            assert_eq!(resolve(&files, src, name).as_deref(), Some(dst));
        }
        for name in ["../../main.js", "main.js", "./missing", "/main.js"] {
            assert_eq!(resolve(&files, "src/a.ts", name), None);
        }
    }
    #[test]
    fn graph_tracks_inventory_and_session() -> Result<()> {
        use std::fs;
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = dir.join("src");
        fs::create_dir_all(&root)?;
        let db = dir.join("cache.sqlite");
        let s = Session::default();
        let token = s.reset();
        fs::write(
            root.join("app.ts"),
            "import './lib';\nimport './lib';\nimport './secrets';",
        )?;
        fs::write(root.join("secrets.ts"), "export const x=1")?;
        s.scan(token, &root, Some(&db))?;
        assert!(s.links(token, "", false)?.is_empty());
        fs::write(root.join("lib.ts"), "import './app';")?;
        s.scan(token, &root, Some(&db))?;
        let out = s.links(token, "app.ts", false)?;
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "lib.ts");
        assert_eq!(out[0].line, 1);
        assert_eq!(s.links(token, "LIB.ts", true)?[0].path, "app.ts");
        assert_eq!(s.links(token, "", false)?.len(), 2);
        fs::write(root.join(".gitignore"), "lib.ts\n")?;
        s.scan(token, &root, Some(&db))?;
        assert!(s.links(token, "", true)?.is_empty());
        s.reset();
        assert!(s.links(token, "", false).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
