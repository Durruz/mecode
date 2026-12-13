//! Extract declarations, not snippets. Names are untrusted; never render them as HTML.
use anyhow::{Result, ensure};
use rusqlite::{Transaction, params};
use std::{io::Read, path::Path};
use tree_sitter::{Node, Parser};

const MAX_FILE: u64 = 512 * 1024;
#[derive(Default)]
pub(super) struct Analyzer {
    parser: Parser,
    read: u64,
    pub skipped: usize,
}

fn grammar(lang: &str, path: &Path) -> Option<tree_sitter::Language> {
    Some(match lang {
        "Rust" => tree_sitter_rust::LANGUAGE.into(),
        "Python" => tree_sitter_python::LANGUAGE.into(),
        "JavaScript" => tree_sitter_javascript::LANGUAGE.into(),
        "TypeScript"
            if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("tsx")) =>
        {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        }
        "TypeScript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        _ => return None,
    })
}
fn declaration<'a>(node: Node<'a>) -> Option<(&'static str, Node<'a>)> {
    let kind = match node.kind() {
        "function_item"
        | "function_definition"
        | "function_declaration"
        | "generator_function_declaration"
        | "method_definition" => "function",
        "variable_declarator"
            if matches!(
                node.child_by_field_name("value")?.kind(),
                "arrow_function" | "function_expression"
            ) =>
        {
            "function"
        }
        "class_definition" | "class_declaration" | "abstract_class_declaration" => "class",
        "struct_item"
        | "enum_item"
        | "trait_item"
        | "interface_declaration"
        | "type_alias_declaration" => "type",
        "use_declaration" => return Some(("import", node.child_by_field_name("argument")?)),
        "import_from_statement" => {
            return Some(("import", node.child_by_field_name("module_name")?));
        }
        "import_statement" => {
            return Some((
                "import",
                node.child_by_field_name("source")
                    .or_else(|| node.child_by_field_name("name"))?,
            ));
        }
        _ => return None,
    };
    Some((kind, node.child_by_field_name("name")?))
}
fn extract(
    parser: &mut Parser,
    text: &str,
    mut save: impl FnMut(&str, &str, i64) -> Result<()>,
) -> Result<()> {
    let Some(tree) = parser.parse(text, None) else {
        anyhow::bail!("Parse cancelled")
    };
    let mut cursor = tree.walk();
    let mut count = 0;
    loop {
        let node = cursor.node();
        if let Some((kind, field)) = declaration(node) {
            let name = text[field.byte_range()].trim_matches(['\'', '"']);
            if !name.is_empty()
                && name.len() <= 160
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_.$@:/-".contains(c))
            {
                save(kind, name, node.start_position().row as i64 + 1)?;
                count += 1;
                if count == 1000 {
                    break;
                }
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(());
            }
        }
    }
    Ok(())
}
impl Analyzer {
    pub fn file(
        &mut self,
        tx: &Transaction<'_>,
        root: &Path,
        rel: &str,
        lang: &str,
        meta: &std::fs::Metadata,
    ) -> Result<()> {
        let path = root.join(rel);
        let Some(grammar) = grammar(lang, &path) else {
            return Ok(());
        };
        let stamp = meta
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_string();
        let size = i64::try_from(meta.len())?;
        let cached: bool = tx
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM analyzed WHERE path=? AND stamp=? AND size=?)",
            )?
            .query_row(params![rel, stamp, size], |r| r.get(0))?;
        if cached {
            return Ok(());
        }
        tx.prepare_cached("DELETE FROM analyzed WHERE path=?")?
            .execute([rel])?;
        if meta.len() > MAX_FILE || self.read + meta.len() > 128 * 1024 * 1024 {
            self.skipped += 1;
            return Ok(());
        }
        ensure!(path.canonicalize()? == path, "Source path changed");
        let file = std::fs::File::open(&path)?;
        ensure!(file.metadata()?.is_file(), "Not a regular file");
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        self.read += bytes.len() as u64;
        let Ok(text) = std::str::from_utf8(&bytes) else {
            self.skipped += 1;
            return Ok(());
        };
        if bytes.len() as u64 > MAX_FILE || text.contains('\0') {
            self.skipped += 1;
            return Ok(());
        }
        tx.prepare_cached("INSERT INTO analyzed VALUES(?,?,?)")?
            .execute(params![rel, stamp, size])?;
        self.parser.set_language(&grammar)?;
        let mut insert =
            tx.prepare_cached("INSERT INTO symbols(path,kind,name,line) VALUES(?,?,?,?)")?;
        extract(&mut self.parser, text, |kind, name, line| {
            insert.execute(params![rel, kind, name, line])?;
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_declarations_not_comments_or_bodies() -> Result<()> {
        for (lang, code, expected) in [
            (
                "Rust",
                "use std::fs;\nstruct Foo; fn load() { /* fn not_real() {} */ }",
                vec!["std::fs", "Foo", "load"],
            ),
            (
                "Python",
                "from os import path\nclass Foo:\n def load(self): return 'def fake():'",
                vec!["os", "Foo", "load"],
            ),
            (
                "JavaScript",
                "import x from './mod'; class Foo { load() {} }",
                vec!["./mod", "Foo", "load"],
            ),
            (
                "TypeScript",
                "interface Foo {}\nexport const load = (x: Foo) => x;",
                vec!["Foo", "load"],
            ),
        ] {
            let mut parser = Parser::new();
            parser.set_language(&grammar(lang, Path::new("demo")).unwrap())?;
            let mut names = vec![];
            extract(&mut parser, code, |_, name, _| {
                names.push(name.to_owned());
                Ok(())
            })?;
            assert_eq!(names, expected, "{lang}");
        }
        Ok(())
    }
}
