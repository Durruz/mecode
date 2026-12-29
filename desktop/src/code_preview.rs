//! Подсветка для чата и редактора. Через границу окна передаются только
//! диапазоны UTF-16 и классы токенов. Исходный текст всегда остаётся в окне.
use std::fmt::Write;

type Span = (usize, usize, &'static str);

#[tauri::command]
pub async fn highlight_code(source: String, language: String) -> Vec<Span> {
    highlight(&source, &language)
}

const WORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "def",
    "default",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "fn",
    "for",
    "from",
    "function",
    "if",
    "impl",
    "import",
    "in",
    "interface",
    "let",
    "match",
    "mod",
    "mut",
    "new",
    "none",
    "null",
    "of",
    "package",
    "pub",
    "return",
    "self",
    "static",
    "struct",
    "switch",
    "throw",
    "trait",
    "true",
    "try",
    "type",
    "undefined",
    "use",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "select",
    "where",
    "join",
    "order",
    "by",
    "group",
    "insert",
    "update",
    "delete",
    "into",
    "values",
    "and",
    "or",
    "not",
];

fn highlight(source: &str, language: &str) -> Vec<Span> {
    if source.len() > 240_000 || source.encode_utf16().count() > 80_000 {
        return vec![];
    }
    let lang = language.to_ascii_lowercase();
    let mut spans = Vec::new();
    let (comment, blocks) = match lang.as_str() {
        "diff" | "patch" => {
            let mut start = 0;
            for line in source.split('\n') {
                let end = start + line.encode_utf16().count();
                let kind = if line.starts_with("@@") {
                    Some("keyword")
                } else if line.starts_with('+') {
                    Some("added")
                } else if line.starts_with('-') {
                    Some("removed")
                } else {
                    None
                };
                if let Some(kind) = kind {
                    spans.push((start, end, kind));
                }
                start = end + 1;
            }
            return spans;
        }
        "py" | "python" | "rb" | "ruby" | "sh" | "bash" | "shell" | "powershell" | "ps1"
        | "yaml" | "yml" => ("#", false),
        "sql" => ("--", false),
        "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "json" | "java" | "rust"
        | "rs" | "go" | "c" | "cpp" | "csharp" | "cs" | "php" | "css" => ("//", true),
        _ => return vec![],
    };
    let bytes = source.as_bytes();
    let mut i = 0;
    let (mut prev, mut offset) = (0, 0);
    while i < bytes.len() {
        let start = i;
        let kind = if bytes[i..].starts_with(comment.as_bytes()) {
            i += source[i..].find('\n').unwrap_or(bytes.len() - i);
            "comment"
        } else if blocks && bytes[i..].starts_with(b"/*") {
            i = source[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |n| i + 4 + n);
            "comment"
        } else if matches!(bytes[i], b'"' | b'\'' | b'`') {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                let b = bytes[i];
                if b == b'\n' && quote != b'`' {
                    break;
                }
                i += 1;
                if b == quote {
                    break;
                }
                if b == b'\\' && i < bytes.len() {
                    i += 1;
                }
            }
            "string"
        } else if word(bytes[i]) {
            while i < bytes.len() && word(bytes[i]) {
                i += 1;
            }
            let token = &source[start..i];
            if number(token) {
                if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                "number"
            } else if token.len() <= 9 && WORDS.iter().any(|w| w.eq_ignore_ascii_case(token)) {
                "keyword"
            } else {
                continue;
            }
        } else {
            // Все разделители ASCII. Внутренние байты UTF-8 не открывают токен.
            i += 1;
            continue;
        };
        let left = offset + source[prev..start].encode_utf16().count();
        offset = left + source[start..i].encode_utf16().count();
        prev = i;
        spans.push((left, offset, kind));
    }
    spans
}

fn word(b: u8) -> bool {
    b == b'_' || b.is_ascii_alphanumeric()
}

fn number(text: &str) -> bool {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else {
        text.bytes().all(|b| b.is_ascii_digit())
    }
}

/// В отличие от git diff, предпросмотр редактора показывает один изменённый
/// участок, включая пустую строку в конце файла.
pub fn editor_diff(before: &str, after: &str) -> String {
    let before = before.replace("\r\n", "\n").replace('\r', "\n");
    if before == after {
        return String::new();
    }
    let a: Vec<_> = before.split('\n').collect();
    let b: Vec<_> = after.split('\n').collect();
    let first = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[first..]
        .iter()
        .rev()
        .zip(b[first..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let mut diff = format!("@@ {} @@", first + 1);
    for (prefix, lines) in [('-', a), ('+', b)] {
        for line in &lines[first..lines.len() - end] {
            let _ = write!(diff, "\n{prefix} {line}");
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn code_spans_are_utf16_and_never_contain_source() {
        let text = "🐈 Я const s = \"<img>\"; // 42\n  return 3.14;";
        let units: Vec<_> = text.encode_utf16().collect();
        let spans = highlight(text, "JS");
        assert_eq!(spans[0], (5, 10, "keyword"));
        let pieces: Vec<_> = spans
            .iter()
            .map(|&(i, j, kind)| (String::from_utf16(&units[i..j]).unwrap(), kind))
            .collect();
        assert_eq!(
            pieces,
            [
                ("const".into(), "keyword"),
                ("\"<img>\"".into(), "string"),
                ("// 42".into(), "comment"),
                ("return".into(), "keyword"),
                ("3.14".into(), "number")
            ]
        );
        assert!(highlight(text, "other").is_empty());
        assert!(highlight(&"if ".repeat(27000), "rs").is_empty());
    }
    #[test]
    fn comments_and_diff() {
        for (src, lang) in [("# Я", "py"), ("-- x", "SQL"), ("/*\n# */", "rust")] {
            assert_eq!(
                highlight(src, lang),
                [(0, src.encode_utf16().count(), "comment")]
            );
        }
        assert_eq!(
            highlight("@@\n-a\n+я\n", "patch"),
            [(0, 2, "keyword"), (3, 5, "removed"), (6, 8, "added")]
        );
        assert_eq!(
            highlight("foo42 0xff 1.5", "cs"),
            [(6, 10, "number"), (11, 14, "number")]
        );
    }
    #[test]
    fn editor_comparison_preserves_trailing_newline() {
        assert_eq!(editor_diff("a\r\nb\r\nc", "a\nx\nc"), "@@ 2 @@\n- b\n+ x");
        assert_eq!(editor_diff("same", "same"), "");
        assert_eq!(editor_diff("first", "first\n"), "@@ 2 @@\n+ ");
    }
}
