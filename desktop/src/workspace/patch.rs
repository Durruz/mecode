//! Разбираем только уже проверенный и ограниченный по размеру текст для просмотра.
//! Для обычного текстового просмотра и мобильного API оставляем исходную строку.
use serde::Serialize;

#[derive(Serialize)]
#[serde(untagged)]
pub enum Patch {
    Text(String),
    Lines(Vec<Line>),
}

impl Patch {
    pub(super) fn new(text: String, review: bool) -> Self {
        if review {
            Self::Lines(lines(&text))
        } else {
            Self::Text(text)
        }
    }
}

// Компактные кортежи: тип, старый номер, новый номер и строка с префиксом Git.
#[derive(Serialize, Debug, PartialEq)]
pub struct Line(&'static str, Option<u64>, Option<u64>, String);

fn range_start(s: &str) -> Option<u64> {
    let (n, len) = s.split_once(',').unwrap_or((s, "1"));
    len.parse::<u64>().ok()?;
    n.parse().ok()
}

fn hunk(s: &str) -> Option<(u64, u64)> {
    let (ranges, _) = s.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    Some((range_start(old)?, range_start(new)?))
}

fn advance(n: &mut u64) -> Option<u64> {
    let current = *n;
    *n = n.saturating_add(1);
    (current != 0).then_some(current)
}

fn lines(text: &str) -> Vec<Line> {
    let mut position = None;
    text.lines()
        .map(|line| {
            if line.starts_with("@@") {
                position = hunk(line);
            } else if line.starts_with("diff --git ") {
                position = None;
            }
            let (kind, old, new) = match (position.as_mut(), line.as_bytes().first()) {
                (Some((a, b)), Some(b' ')) => ("context", advance(a), advance(b)),
                (Some((a, _)), Some(b'-')) => ("removed", advance(a), None),
                (Some((_, b)), Some(b'+')) => ("added", None, advance(b)),
                _ => ("meta", None, None),
            };
            Line(kind, old, new, line.into())
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct File<'a> {
    name: &'a str,
    lines: Vec<Line>,
}

pub(crate) fn files<'a>(patch: &'a str, paths: &'a [String]) -> Vec<File<'a>> {
    // git diff и --name-only получены с одинаковым --no-renames и в одном порядке.
    // Для путей с кавычками и кириллицей берём имя из --name-only -z.
    patch
        .strip_prefix("diff --git ")
        .into_iter()
        .flat_map(|text| text.split("\ndiff --git "))
        .enumerate()
        .map(|(i, part)| {
            let name = paths
                .get(i)
                .map(String::as_str)
                .unwrap_or_else(|| part.lines().next().unwrap_or_default());
            let body = part
                .find("\n@@ ")
                .map(|pos| &part[pos + 1..])
                .unwrap_or_default();
            File {
                name,
                lines: lines(body),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headers_and_code_with_git_prefixes() {
        let v = lines("--- a/x\r\n+++ b/x\r\n@@ -8,2 +12,2 @@ context\r\n---old\r\n+++new\r\n same\r\n\\ No newline at end of file\n@@ -0,0 +1 @@\n+привет\n");
        assert_eq!(v.len(), 9);
        assert!(v[..3].iter().all(|l| l.0 == "meta"));
        assert_eq!(v[3], Line("removed", Some(8), None, "---old".into()));
        assert_eq!(v[4], Line("added", None, Some(12), "+++new".into()));
        assert_eq!(v[5], Line("context", Some(9), Some(13), " same".into()));
        assert_eq!(v[6].0, "meta");
        assert_eq!(v[8], Line("added", None, Some(1), "+привет".into()));
    }
    #[test]
    fn team_keeps_paths_and_empty_files() {
        let names = ["бета.txt".into(), "x.bin".into()];
        let data = files("diff --git a/b b/b\nindex 1..2\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/x b/x\nBinary files differ\n",&names);
        assert_eq!(data.len(), 2);
        assert_eq!(data[0].name, "бета.txt");
        assert_eq!(data[0].lines.len(), 3);
        assert!(data[1].lines.is_empty());
        assert!(files("", &names).is_empty());
    }
}
