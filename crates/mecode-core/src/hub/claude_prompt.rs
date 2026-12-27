//! Что Claude Code уже знает в этом разговоре.
//!
//! `--append-system-prompt` он записывает при первом сообщении и до сжатия шлёт эту запись без изменений,
//! даже если при продолжении передан другой текст (проверено на 2.1.356, `--system-prompt-snapshot`).
//! Поэтому изменившиеся правила, заметки и инструкции идут вместе с сообщением, а прежние не повторяются.
use super::codex_prompt::{PROJECT, fingerprint};
use super::prompts::with_global;
use crate::model::AgentPromptState as State;

pub(super) struct Update {
    pub prompt: String,
    pub state: State,
    /// Символов инструкций пользователя и контекста проекта в самом сообщении.
    pub global: usize,
    pub project: usize,
}

/// `known` — что получила эта же сессия. `None` в продолжающемся разговоре значит «неизвестно»: присылаем всё.
pub(super) fn update(messages: String, known: Option<&State>, session: Option<&str>, rules: &str, project: &str, global: &str) -> Update {
    let global = global.trim();
    let state = State {
        session: session.unwrap_or_default().to_owned(),
        rules: fingerprint(rules), project: fingerprint(project), global: fingerprint(global),
    };
    let resumed = session.is_some();
    let mut sent = Update { prompt: messages, state, global: 0, project: 0 };
    if known.map(|k| &k.global) != Some(&sent.state.global) && (resumed || !global.is_empty()) {
        sent.prompt = with_global(sent.prompt, global, resumed);
        sent.global = global.chars().count();
    }
    if !resumed { return sent; }
    let mut news = String::new();
    if known.map(|k| &k.rules) != Some(&sent.state.rules) {
        news.push_str("Current Mecode rules (replace earlier ones):\n");
        news.push_str(rules.trim());
        news.push('\n');
    }
    if known.map(|k| &k.project) != Some(&sent.state.project) && (known.is_some() || !project.is_empty()) {
        news.push_str(PROJECT);
        news.push_str(if project.is_empty() { "(empty)\n" } else { project });
        sent.project = project.chars().count();
    }
    if !news.is_empty() {
        sent.prompt = format!("{}\n\n---\n\n{}", news.trim(), sent.prompt);
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_conversation_gets_only_what_changed() {
        let first = update("MSG".into(), None, None, "RULES", "PROJECT_A", "GLOBAL");
        assert!(first.prompt.contains("GLOBAL") && first.prompt.ends_with("MSG"));
        assert!(!first.prompt.contains("RULES") && !first.prompt.contains("PROJECT_A"), "их запишет сам Claude Code");
        let mut known = first.state;
        known.session = "s".into();
        let same = update("MSG".into(), Some(&known), Some("s"), "RULES", "PROJECT_A", " GLOBAL ");
        assert_eq!(same.prompt, "MSG");
        assert_eq!((same.global, same.project), (0, 0));

        let project = update("MSG".into(), Some(&known), Some("s"), "RULES", "PROJECT_B", "GLOBAL");
        assert!(project.prompt.contains("PROJECT_B") && !project.prompt.contains("RULES") && !project.prompt.contains("GLOBAL"));
        assert!(update("MSG".into(), Some(&known), Some("s"), "RULES", "", "GLOBAL").prompt.contains("(empty)"), "удалённые заметки больше не действуют");
        assert!(update("MSG".into(), Some(&known), Some("s"), "SHARED", "PROJECT_A", "GLOBAL").prompt.contains("SHARED"));
        let cleared = update("MSG".into(), Some(&known), Some("s"), "RULES", "PROJECT_A", "");
        assert!(cleared.prompt.len() > "MSG".len() && !cleared.prompt.contains("GLOBAL"), "отменённые инструкции названы отменёнными");

        // Чат из прежней версии или после сжатия: что помнит агент, неизвестно.
        let all = update("MSG".into(), None, Some("s"), "RULES", "PROJECT_A", "GLOBAL").prompt;
        assert!(["RULES", "PROJECT_A", "GLOBAL", "MSG"].iter().all(|part| all.contains(part)));
    }
}
