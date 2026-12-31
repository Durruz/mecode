//! Поиск похожих на секреты значений в переносимом конфиге.
//!
//! Проверка намеренно консервативна: известные форматы токенов блокируют
//! экспорт, а длинные строки без пробелов только предупреждают. Свободный
//! текст и произвольные аргументы нельзя проверить на сто процентов, поэтому
//! интерфейс обязан показать найденное и запросить подтверждение.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use crate::portable::Bundle;

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub path: String,
    pub kind: String,
    pub severity: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Scan {
    pub blocked: Vec<Finding>,
    pub warnings: Vec<Finding>,
    pub sections: BTreeMap<String, usize>,
    pub note: String,
}

impl Scan {
    pub fn is_clean(&self) -> bool {
        self.blocked.is_empty() && self.warnings.is_empty()
    }
}

/// Сканирует весь документ, включая аргументы ACP/MCP, URL, инструкции и
/// пользовательские кнопки. Путь `omitted` пропускается: там только имена.
pub fn scan(bundle: &Bundle) -> Scan {
    let mut result = Scan {
        note: "Проверка ловит известные форматы токенов и параметры вида token=…, но не гарантирует 100% для свободного текста. Перед сохранением просмотрите разделы и найденные места.".to_owned(),
        ..Scan::default()
    };
    result
        .sections
        .insert("settings".into(), usize::from(bundle.settings.is_some()));
    if let Some(settings) = &bundle.settings {
        result
            .sections
            .insert("profiles".into(), settings.acp_profiles.entries.len());
        result
            .sections
            .insert("projects".into(), settings.project_context.len());
        result.sections.insert(
            "project_permissions".into(),
            settings.project_agent_permissions.len(),
        );
        result
            .sections
            .insert("mcp_servers".into(), settings.mcp_servers.len());
        result.sections.insert(
            "instructions".into(),
            usize::from(!settings.custom_instructions.trim().is_empty()),
        );
        result.sections.insert(
            "shortcuts".into(),
            bundle
                .ui
                .as_ref()
                .map_or(0, |ui| ui.preferences.shortcut_map.len()),
        );
    }
    result
        .sections
        .insert("ui".into(), usize::from(bundle.ui.is_some()));
    result
        .sections
        .insert("ui_config".into(), usize::from(bundle.ui_config.is_some()));

    if let Ok(value) = serde_json::to_value(bundle) {
        walk(&value, "", &mut result);
    }
    result
}

fn walk(value: &Value, path: &str, result: &mut Scan) {
    if path == "omitted" || path.starts_with("omitted.") {
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let next = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                walk(child, &next, result);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                walk(child, &format!("{path}[{index}]"), result);
            }
        }
        Value::String(text) => inspect(text, path, result),
        _ => {}
    }
}

fn inspect(text: &str, path: &str, result: &mut Scan) {
    if let Some(kind) = hard_token(text) {
        result.blocked.push(Finding {
            path: path.to_owned(),
            kind: kind.to_owned(),
            severity: "block".into(),
            detail: masked(text),
        });
    }
    if looks_like_url_with_credentials(text) {
        result.blocked.push(Finding {
            path: path.to_owned(),
            kind: "URL с логином и паролем".into(),
            severity: "block".into(),
            detail: masked(text),
        });
    }
    if let Some(chunk) = high_entropy_chunk(text) {
        // Известный токен уже заблокирован; не дублируем предупреждением.
        if hard_token(text).is_none() {
            result.warnings.push(Finding {
                path: path.to_owned(),
                kind: "Длинная строка без пробелов".into(),
                severity: "warn".into(),
                detail: format!(
                    "{} символов, похоже на ключ или идентификатор",
                    chunk.chars().count()
                ),
            });
        }
    }
}

fn hard_token(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    for (prefix, kind) in [
        ("sk-ant-", "ключ Anthropic"),
        ("sk-proj-", "ключ OpenAI"),
        ("sk-", "ключ API"),
        ("ghp_", "токен GitHub"),
        ("github_pat_", "токен GitHub"),
        ("glpat-", "токен GitLab"),
        ("xoxb-", "токен Slack"),
        ("xoxp-", "токен Slack"),
        ("aiza", "ключ Google API"),
        ("npm_", "токен npm"),
        ("pypi-", "токен PyPI"),
        ("-----begin", "закрытый ключ"),
    ] {
        if let Some(position) = lower.find(prefix) {
            let rest = &text[position + prefix.len()..];
            let value = rest
                .trim_start_matches([' ', '"', '\'', '=', ':'])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .count();
            if value >= 12 || prefix == "-----begin" {
                return Some(kind);
            }
        }
    }
    if (lower.contains("bearer ") || lower.contains("authorization: bearer"))
        && text
            .split_whitespace()
            .last()
            .is_some_and(|part| part.len() >= 16 && part.chars().any(|c| c.is_ascii_digit()))
    {
        return Some("Bearer-токен");
    }
    for key in [
        "api_key=",
        "apikey=",
        "access_token=",
        "refresh_token=",
        "auth_token=",
        "token=",
        "secret=",
        "password=",
        "client_secret=",
    ] {
        if let Some(position) = lower.find(key) {
            let value: String = text[position + key.len()..]
                .chars()
                .skip_while(|c| matches!(c, '"' | '\'' | ' '))
                .take_while(|c| !c.is_whitespace() && !matches!(c, '&' | '"' | '\'' | ','))
                .collect();
            if value.len() >= 8 && value.chars().any(|c| c.is_ascii_digit()) {
                return Some("параметр с токеном");
            }
        }
    }
    None
}

fn looks_like_url_with_credentials(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let Some(scheme) = lower.find("://") else {
        return false;
    };
    let authority = &text[scheme + 3..];
    let end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
    let host = &authority[..end];
    host.contains('@')
        && host
            .split('@')
            .next()
            .is_some_and(|user| user.contains(':'))
}

fn high_entropy_chunk(text: &str) -> Option<&str> {
    text.split_whitespace().find(|chunk| {
        let len = chunk.chars().count();
        if len < 40 || chunk.contains('/') || chunk.contains('\\') || chunk.contains('@') {
            return false;
        }
        let allowed = chunk
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '='));
        let has_alpha = chunk.chars().any(|c| c.is_ascii_alphabetic());
        let has_digit = chunk.chars().any(|c| c.is_ascii_digit());
        let uuid_like = len == 36
            && chunk.chars().filter(|c| *c == '-').count() == 4
            && chunk.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        allowed && has_alpha && has_digit && !uuid_like
    })
}

fn masked(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 8 {
        return "…".into();
    }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars.iter().skip(chars.len().saturating_sub(4)).collect();
    format!("{head}…{tail} ({} символов)", chars.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        AgentId, AgentSettings, CompactionPolicy, EnvironmentVars, ProviderOptions, Retention,
        Target,
    };
    use crate::portable::{Bundle, Source};
    use crate::preferences::{AcpLaunch, AcpProfiles, AgentDefaults, Preferences};

    fn preferences() -> Preferences {
        Preferences {
            persistent_mode_enabled: false,
            custom_instructions: "Отвечай кратко".into(),
            max_agent_hops: 4,
            max_concurrent_agents: Some(2),
            default_target: Target::All,
            agent_defaults: AgentDefaults {
                claude: AgentSettings::default(),
                codex: AgentSettings::default(),
                acp: AgentSettings::default(),
            },
            auto_title_rooms: true,
            provider_start_retries: 2,
            provider_options: ProviderOptions::default(),
            environment: EnvironmentVars::default(),
            resume_interrupted: true,
            continue_after_limit: true,
            auto_models: Default::default(),
            computer: Default::default(),
            retention: Retention::default(),
            disabled_agents: vec![AgentId::Acp],
            acp_agent: AcpLaunch::default(),
            acp_profiles: AcpProfiles::default(),
            project_context: Default::default(),
            project_agent_permissions: Default::default(),
            mcp_servers: Default::default(),
            context_compaction: CompactionPolicy::default(),
            memory_budget_chars: 1000,
            language: String::new(),
        }
    }

    #[test]
    fn flags_tokens_in_args_urls_and_text() {
        let mut prefs = preferences();
        prefs.acp_agent.args = vec!["--token=ghp_1234567890abcdefghij".into()];
        prefs.custom_instructions = "используй sk-ant-api03-abcdefghijklmnopqrstuvwxyz".into();
        prefs.project_context.insert(
            "C:/work".into(),
            crate::model::ProjectContext {
                instructions: "https://user:secret@example.com/repo".into(),
                ..Default::default()
            },
        );
        let bundle = Bundle::build("0.1.8", Source::default(), &prefs, None);
        let scan = scan(&bundle);
        assert!(
            scan.blocked
                .iter()
                .any(|finding| finding.path.contains("acp_agent.args"))
        );
        assert!(
            scan.blocked
                .iter()
                .any(|finding| finding.path.contains("custom_instructions"))
        );
        assert!(
            scan.blocked
                .iter()
                .any(|finding| finding.kind.contains("URL"))
        );
    }

    #[test]
    fn clean_export_has_no_findings() {
        let bundle = Bundle::build("0.1.8", Source::default(), &preferences(), None);
        let scan = scan(&bundle);
        assert!(scan.blocked.is_empty(), "{:?}", scan.blocked);
    }
}
