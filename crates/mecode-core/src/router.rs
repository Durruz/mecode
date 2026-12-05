//! Кто должен ответить: разбор @упоминаний.

use crate::model::{AgentId, Target};
use crate::preferences::AcpProfiles;

/// Агенты, упомянутые в тексте. `@all` / `@все` упоминают всех.
fn mentions(text: &str, profiles: &AcpProfiles) -> Vec<AgentId> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    let has = |names: &[&str]| names.iter().any(|n| has_mention(&lower, n));
    let all = has(&["all", "все", "both", "оба"]);
    if all || has(&["claude", "клод"]) {
        out.push(AgentId::Claude);
    }
    if all || has(&["codex", "кодекс"]) {
        out.push(AgentId::Codex);
    }
    if all || has(&["acp"]) {
        out.push(AgentId::Acp);
    }
    out.extend(profiles.iter().filter_map(|(id, profile)| {
        let alias_reused = profile.archived &&
            profiles.iter().any(|(_, active)| !active.archived && active.alias == profile.alias);
        (all || (!alias_reused && has_mention(&lower, &profile.alias))).then_some(id)
    }));
    out
}

/// `@name`, за которым не идёт буква или цифра (чтобы `@claudeX` не считался).
fn has_mention(lower: &str, name: &str) -> bool {
    let pat = format!("@{name}");
    let mut start = 0;
    while let Some(pos) = lower[start..].find(&pat) {
        let at = start + pos;
        let end = at + pat.len();
        let before_ok = lower[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        let after_ok = lower[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if before_ok && after_ok {
            return true;
        }
        start = end;
    }
    false
}

/// Кому уходит сообщение пользователя.
pub fn user_targets(text: &str, default: Target, profiles: &AcpProfiles) -> Vec<AgentId> {
    let m = mentions(text, profiles);
    if !m.is_empty() {
        return m;
    }
    default.agent().map_or_else(
        || AgentId::ALL.into_iter().chain(profiles.iter().map(|(id, _)| id)).collect(),
        |agent| vec![agent],
    )
}

/// Кого будит ответ агента: только другого агента, если тот упомянут.
pub fn agent_targets(from: AgentId, text: &str, profiles: &AcpProfiles) -> Vec<AgentId> {
    mentions(text, profiles).into_iter().filter(|a| *a != from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mentions() {
        let profiles = &AcpProfiles::default();
        assert_eq!(mentions("@claude глянь", profiles), vec![AgentId::Claude]);
        assert_eq!(mentions("эй @Codex, ты тут?", profiles), vec![AgentId::Codex]);
        assert_eq!(mentions("@all привет", profiles), AgentId::ALL.to_vec());
        assert_eq!(mentions("@все привет", profiles), AgentId::ALL.to_vec());
        assert!(mentions("claude без собаки", profiles).is_empty());
        assert!(mentions("mail@codex.com", profiles).is_empty());
        assert!(mentions("@claudeX", profiles).is_empty());
    }

    #[test]
    fn user_routing_uses_default_without_mentions() {
        let profiles = &AcpProfiles::default();
        assert_eq!(user_targets("привет", Target::All, profiles), AgentId::ALL.to_vec());
        assert_eq!(user_targets("привет", Target::Codex, profiles), vec![AgentId::Codex]);
        assert_eq!(user_targets("@claude привет", Target::Codex, profiles), vec![AgentId::Claude]);
    }

    #[test]
    fn agent_does_not_wake_itself() {
        let profiles = &AcpProfiles::default();
        assert!(agent_targets(AgentId::Claude, "я @claude", profiles).is_empty());
        assert_eq!(agent_targets(AgentId::Claude, "@codex проверь", profiles), vec![AgentId::Codex]);
        assert_eq!(agent_targets(AgentId::Codex, "@all готово", profiles), vec![AgentId::Claude, AgentId::Acp]);
        assert_eq!(mentions("@acp глянь", profiles), vec![AgentId::Acp]);
    }
}
