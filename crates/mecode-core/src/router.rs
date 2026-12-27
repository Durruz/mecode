//! Кто должен ответить: разбор @упоминаний.

use crate::model::{AgentId, Target};
use crate::preferences::AcpProfiles;

/// Агенты, упомянутые в тексте. `@all` / `@все` упоминают всех.
pub fn mentions(text: &str, profiles: &AcpProfiles) -> Vec<AgentId> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    let has = |names: &[&str]| names.iter().any(|n| has_mention(&lower, n));
    let all = has(&["all", "все", "both", "оба"]); // i18n: слова человека
    if all || has(&["claude", "клод"]) { // i18n: слова человека
        out.push(AgentId::Claude);
    }
    if all || has(&["codex", "кодекс"]) { // i18n: слова человека
        out.push(AgentId::Codex);
    }
    if all || has(&["acp"]) {
        out.push(AgentId::Acp);
    }
    for (id, profile) in profiles.iter() {
        let alias_reused = profile.archived &&
            profiles.iter().any(|(_, active)| !active.archived && active.alias == profile.alias);
        if (all && profile.freehand_source.is_none()) || (!alias_reused && has_mention(&lower, &profile.alias)) {
            let id = profile.freehand_source.unwrap_or(id);
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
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

pub(crate) fn is_local(agent: AgentId, profiles: &AcpProfiles) -> bool {
    let Some(p) = profiles.get(agent) else { return false };
    let base = p.chat_api.as_ref().map(|api| &api.base_url)
        .or_else(|| p.claude_api.as_ref().map(|api| &api.base_url));
    base.and_then(|s| url::Url::parse(s).ok())
        .is_some_and(|url| crate::agents::claude_api::ClaudeApi::loopback(&url))
}

/// Кому уходит сообщение пользователя.
pub fn user_targets(text: &str, default: Target, profiles: &AcpProfiles) -> Vec<AgentId> {
    // A quoted mention in a local chat must not change the destination.
    if let Some(selected) = default.agent().filter(|&id| is_local(id, profiles)) {
        return vec![selected];
    }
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
    if is_local(from, profiles) {
        return Vec::new();
    }
    mentions(text, profiles).into_iter().filter(|a| *a != from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_profiles_do_not_forward_mentions() {
        let id = AgentId::AcpProfile(uuid::Uuid::new_v4());
        for (api, base) in [("chat_api","http://127.0.0.1:47831/v1"),("claude_api","http://localhost:47831"),("chat_api","https://[::1]:8000")] {
            let mut profiles = AcpProfiles::default();
            let profile = serde_json::json!({"name":"Local","alias":"local","launch":{},
                (api):{"base_url":base,"models":["test"],"keyed":false}});
            let mut data = profile;
            if api == "claude_api" { data[api] = serde_json::json!({"base_url":base,"model":"test"}); }
            profiles.entries.insert(id,serde_json::from_value(data).unwrap());
            for text in ["@claude", "@кодекс", "@all", "@все", "пример: @claude проверь"] {
                assert_eq!(user_targets(text, id.into(), &profiles), [id]);
                assert!(agent_targets(id, text, &profiles).is_empty());
            }
            assert!(user_targets("привет", Target::All, &profiles).contains(&AgentId::Claude));
        }
    }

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
