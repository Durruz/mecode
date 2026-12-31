//! Compact only the outgoing copy. Never alter stored chat, cursor or user messages.
use super::*;
use std::io::Write;

pub(super) fn review(messages: &[Message]) -> bool {
    messages.iter().any(|m| m.author == Author::System && m.kind == MessageKind::Pair && m.read_only)
}

/// Короткую реплику дешевле показать целиком, чем заменить ссылкой на файл.
const SMALL: usize = 300;
/// Больше этого из изменённых файлов не читаем: сверка идёт перед каждым ходом проверки.
const MAX_FILE: u64 = 512 * 1024;
const MAX_TOTAL: u64 = 4 * 1024 * 1024;

/// Строки изменённых файлов: по ним видно, что код из ответа действительно записан.
fn written_lines(workspace: &Path, files: &[String]) -> HashSet<String> {
    let mut lines = HashSet::new();
    let mut left = MAX_TOTAL;
    for file in files {
        let path = workspace.join(file);
        let Some(size) = path.metadata().ok().filter(|m| m.is_file()).map(|m| m.len()) else { continue };
        if size > MAX_FILE.min(left) { continue; }
        left -= size;
        let Ok(bytes) = std::fs::read(&path) else { continue };
        lines.extend(String::from_utf8_lossy(&bytes).lines().map(str::trim).filter(|line| meaningful(line)).map(str::to_owned));
    }
    lines
}

/// Скобки и пустые строки есть в любом файле и ничего не доказывают.
fn meaningful(line: &str) -> bool { line.chars().any(char::is_alphanumeric) }

/// Код, которого в файлах нет, рецензент должен увидеть: это предложение, пример или забытая правка.
fn is_written(code: &str, diff: bool, written: &HashSet<String>) -> bool {
    let (mut known, mut total) = (0, 0);
    for line in code.lines() {
        let line = if !diff { line } else {
            if ["+++", "---", "@@", "diff ", "index "].iter().any(|head| line.starts_with(head)) || line.starts_with('-') { continue; }
            line.strip_prefix(['+', ' ']).unwrap_or(line)
        }.trim();
        if !meaningful(line) { continue; }
        total += 1;
        known += usize::from(written.contains(line));
    }
    total > 0 && known * 10 >= total * 9
}

// Keep prose, including test claims and caveats. Only omit complete code fences that
// are already in the changed files. Everything else survives.
fn without_code(text: &str, written: &HashSet<String>) -> String {
    let mut result = String::new();
    let mut start: Option<(usize, usize, bool)> = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let marker = line.trim();
        if let Some((at, body, diff)) = start {
            if marker == "```" {
                if is_written(&text[body..offset], diff, written) {
                    result.push_str(say("[код в файлах]\n", "[see files for code]\n"));
                } else {
                    result.push_str(&text[at..offset + line.len()]);
                }
                start = None;
            }
        } else if marker.strip_prefix("```").is_some_and(|lang| matches!(
            lang.trim().to_ascii_lowercase().as_str(),
            "js"|"ts"|"jsx"|"tsx"|"javascript"|"typescript"|"rs"|"rust"|"py"|"python"|"go"|
            "c"|"cpp"|"csharp"|"cs"|"java"|"kotlin"|"swift"|"php"|"ruby"|"rb"|"scala"|
            "html"|"css"|"scss"|"vue"|"svelte"|"sql"|"dart"|"lua"|"zig"|"diff"|"patch"
        )) {
            start = Some((offset, offset + line.len(), marker.ends_with("diff") || marker.ends_with("patch")));
        } else {
            result.push_str(line);
        }
        offset += line.len();
    }
    if let Some((at, ..)) = start { result.push_str(&text[at..]); }
    result.trim_end().to_owned()
}

pub(super) fn excerpt(text: &str, budget: usize) -> String {
    if text.chars().count() <= budget { return text.to_owned(); }
    if budget < 4 { return "…".into(); }
    let head = budget / 3;
    let tail = budget - head - 3;
    if tail == 0 { return text.chars().take(budget - 1).chain(['…']).collect(); }
    let end = text.char_indices().rev().nth(tail.saturating_sub(1)).map_or(text.len(), |(i, _)| i);
    format!("{}\n…\n{}", text.chars().take(head).collect::<String>(), &text[end..])
}

fn save_once(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap())?;
    match std::fs::File::create_new(path) {
        Ok(mut f) => f.write_all(text.as_bytes()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read(path)? == text.as_bytes() => Ok(()),
        Err(e) => Err(e),
    }
}

impl Hub {
    /// Large quotes can be read on demand by local agents. Preview calculates
    /// the identical path without writing anything. Leave text intact on I/O errors.
    pub(super) fn shorten_handoff(&self, st: &RoomState, messages: &mut [Message],
        budget: usize, local: bool, preview: bool) {
        if budget == 0 { return; }
        let pair = st.room.pair.as_ref().filter(|_| messages.iter().any(|m| m.kind == MessageKind::Pair));
        let written = pair.filter(|_| review(messages))
            .map(|p| written_lines(&st.room.workspace, &pair::edited_files(st, p.doer))).unwrap_or_default();
        let mut left = budget;
        for m in messages.iter_mut().rev() {
            if m.kind != MessageKind::Chat || matches!(m.author, Author::User | Author::System) { continue; }
            let in_pair = pair.is_some_and(|p| m.seq > p.task_seq &&
                (m.author == p.doer.into() || m.author == p.reviewer.into()));
            if in_pair {
                // Already parsed into the following system task. Never treat user quotes as protocol.
                if let Some(body) = crate::pair::without_report(&m.text) { m.text = body.to_owned(); }
            }
            if !local {
                // A text-only provider cannot follow an attachment. Keep the start and
                // the end (typically the actual request) and label partial quotes.
                if m.text.chars().count() > left.max(SMALL) {
                    m.text = format!("{} {}", say("[отрывок]", "[excerpt]"), excerpt(&m.text, left.max(SMALL)));
                }
                left = left.saturating_sub(m.text.chars().count());
                continue;
            }
            let compact = if in_pair && !written.is_empty() { without_code(&m.text, &written) } else { m.text.clone() };
            let size = compact.chars().count();
            if size > left.max(SMALL) || (compact != m.text && m.text.chars().count() > budget) {
                let id = format!("handoff-{}-{}", m.seq, &codex_prompt::fingerprint(&m.text)[..16]);
                let path = self.store.attachments_dir(&st.room.id).join(format!("{id}.txt"));
                if !preview && save_once(&path, &m.text).is_err() { continue; }
                m.attachments.push(Attachment {
                    id, name: say("Полный ответ при необходимости", "Full reply if needed").into(),
                    path, size: m.text.len() as u64, is_image: false, local: None,
                });
                m.text = excerpt(&compact, left.max(SMALL));
            } else {
                m.text = compact;
            }
            left = left.saturating_sub(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complete_fences_are_skipped() {
        let text = "intro\n```js\nlet x = 1;\n```\ntested\n```rust\nunfinished";
        let written = HashSet::from(["let x = 1;".to_owned(), "let y = x + 1;".to_owned()]);
        let result = without_code(text, &written);
        assert!(result.starts_with("intro") && result.ends_with("tested\n```rust\nunfinished"));
        assert!(!result.contains("let x"));
        let evidence = "```text\nERROR: failed\n```";
        assert_eq!(without_code(evidence, &written), evidence);
        // Предложенный, но не записанный код рецензент видит целиком.
        for proposal in ["Можно ещё так:\n```js\nlet z = 7;\n```", "```js\nlet x = 1;\nlet z = 7;\n```", "```js\n}\n```"] {
            assert_eq!(without_code(proposal, &written), proposal);
        }
        let applied = "```diff\n--- a/a.js\n+++ b/a.js\n@@ -1 +1,2 @@\n-let x = 0;\n+let x = 1;\n let y = x + 1;\n```";
        assert!(!without_code(applied, &written).contains("let"));
        assert_eq!(without_code(&applied.replace("x = 1", "x = 9"), &written), applied.replace("x = 1", "x = 9"));
        assert_eq!(excerpt("абвгдежзий", 7), "аб\n…\nий");
    }
}
