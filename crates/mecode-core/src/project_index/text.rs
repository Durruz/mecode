//! Explicit literal search. Never put source lines or queries in the persistent cache.
use super::{Hit, Session, allowed, language};
use anyhow::{Result, ensure};
use ignore::WalkBuilder;
use std::{io::Read, sync::atomic::Ordering};

#[derive(serde::Serialize)]
pub struct Matches {
    pub hits: Vec<Hit>,
    pub skipped: usize,
    pub limited: bool,
}

impl Session {
    pub fn text(&self, token: u64, term: &str) -> Result<Matches> {
        let active = || self.generation.load(Ordering::SeqCst) == token;
        let slot = self.lock()?;
        let index = slot.as_ref().ok_or_else(|| anyhow::anyhow!("Inactive"))?;
        ensure!(active() && index.storage.is_some(), "Inactive");
        ensure!(
            !term.trim().is_empty() && term.len() <= 256,
            "Invalid query"
        );
        let root = &index.root;
        ensure!(
            root.canonicalize()? == *root && root.is_dir(),
            "Project changed"
        );
        let mut result = Matches {
            hits: vec![],
            skipped: 0,
            limited: false,
        };
        let mut budget = 128 * 1024 * 1024u64;
        let mut bytes = Vec::new();
        let walk = WalkBuilder::new(root)
            .require_git(false)
            .parents(false)
            .git_global(false)
            .follow_links(false)
            .filter_entry(allowed)
            .sort_by_file_path(|a, b| a.cmp(b))
            .build();
        for (i, item) in walk.enumerate() {
            ensure!(active(), "Cancelled");
            if i >= 100_000 || budget == 0 {
                result.limited = true;
                break;
            }
            let entry = item?;
            ensure!(entry.error().is_none(), "Invalid ignore rules");
            let path = entry.path();
            if !entry.file_type().is_some_and(|t| t.is_file()) || language(path).is_none() {
                continue;
            }
            const MAX: u64 = 512 * 1024;
            if entry.metadata()?.len() > MAX {
                result.skipped += 1;
                continue;
            }
            ensure!(path.canonicalize()? == path, "Source changed");
            let file = std::fs::File::open(path)?;
            ensure!(file.metadata()?.is_file(), "Not a file");
            bytes.clear();
            file.take((MAX + 1).min(budget + 1))
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > budget {
                result.limited = true;
                break;
            }
            budget -= bytes.len() as u64;
            let Ok(text) = std::str::from_utf8(&bytes) else {
                result.skipped += 1;
                continue;
            };
            if bytes.len() as u64 > MAX || bytes.contains(&0) {
                result.skipped += 1;
                continue;
            }
            for (line_no, line) in text.lines().enumerate() {
                let Some(pos) = line.find(term) else {
                    continue;
                };
                if result.hits.len() == 30 {
                    result.limited = true;
                    return Ok(result);
                }
                let start = line[..pos]
                    .char_indices()
                    .rev()
                    .nth(40)
                    .map_or(0, |(i, _)| i);
                let end = line[pos..]
                    .char_indices()
                    .nth(128)
                    .map_or(line.len(), |(i, _)| pos + i);
                result.hits.push(Hit {
                    path: path.strip_prefix(root)?.to_string_lossy().into_owned(),
                    line: line_no as i64 + 1,
                    kind: "text".into(),
                    name: format!(
                        "{}{}{}",
                        if start > 0 { "…" } else { "" },
                        &line[start..end],
                        if end < line.len() { "…" } else { "" }
                    ),
                });
            }
        }
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn live_search_respects_rules_limits_and_session() -> Result<()> {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let root = dir.join("src");
        fs::create_dir_all(&root)?;
        let db = dir.join("cache.sqlite");
        let s = Session::default();
        let token = s.reset();
        s.scan(token, &root, None)?;
        assert!(s.text(token, "пример").is_err());
        s.scan(token, &root, Some(&db))?;
        for path in ["secrets.py", "hidden.js", ".env.js", "file.bin"] {
            fs::write(root.join(path), "пример.*")?;
        }
        fs::write(root.join(".gitignore"), "hidden.js\n")?;
        fs::write(
            root.join("style.css"),
            format!("first\n{}пример.* end", "ы".repeat(200)),
        )?;
        fs::write(root.join("bad.rs"), [0xff, 0])?;
        let r = s.text(token, "пример.*")?;
        assert_eq!(r.hits.len(), 1);
        assert_eq!(r.skipped, 1);
        assert_eq!(r.hits[0].line, 2);
        assert!(r.hits[0].name.contains("пример.*"));
        fs::write(root.join("style.css"), "пример\n".repeat(31))?;
        let r = s.text(token, "пример")?;
        assert!(r.limited);
        assert_eq!(r.hits.len(), 30);
        assert!(s.text(token, " ").is_err());
        s.reset();
        assert!(s.text(token, "пример").is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
