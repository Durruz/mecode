//! Что случилось с агентом, по тексту ошибки: кончился лимит, нужен вход, нет связи. Один разбор на всё приложение:
//! по нему окно рисует карточку с кнопками (`issues.js`), а ядро решает, ждать ли обновления лимита (`hub/after_limit.rs`).

use std::ops::Deref;

use serde::{Deserialize, Serialize};

use crate::model::{AgentId, Author, Message, MessageKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Песочница Codex не запустилась.
    Sandbox,
    /// Программы агента нет.
    Missing,
    /// Запрос не выпустила сама сеть: VPN или прокси.
    Network,
    Forbidden,
    Auth,
    Limit,
    Overloaded,
    /// Сервис не принял сам запрос: код 400 или 422.
    Rejected,
    Offline,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub id: Kind,
    /// Чья программа не запустилась.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentId>,
}

/// Код отдельным числом: «HTTP 14290» — не 429, а «500 строк» — не ошибка сервера.
fn code(text: &str, wanted: &str) -> bool {
    text.match_indices(wanted).any(|(at, _)| {
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric() && c != '_');
        edge(text[..at].chars().next_back()) && edge(text[at + wanted.len()..].chars().next())
    })
}

/// «HTTP 503», «status: 502», «Error code: 500»: код рядом со словом, которое его объясняет.
fn said_code(text: &str, fits: impl Fn(&str) -> bool) -> bool {
    ["http", "status", "error"].iter().any(|word| text.match_indices(word).any(|(at, _)| {
        let skip = |rest: &str| rest.trim_start_matches([' ', ':', '\t']).to_owned();
        let rest = skip(&text[at + word.len()..]);
        let rest = rest.strip_prefix("code").map_or(rest.clone(), skip);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.len() == 3 && fits(&digits) && !rest[3..].starts_with(|c: char| c.is_alphanumeric())
    }))
}

/// Имя программы из «не удалось запустить `…`».
fn program(text: &str) -> Option<&str> {
    text.split_once("не удалось запустить `")?.1.split_once('`').map(|(name, _)| name).filter(|name| !name.is_empty()) // i18n: слова ядра
}

fn program_agent(program: &str) -> Option<AgentId> {
    let file = program.strip_suffix(" app-server").unwrap_or(program).rsplit(['/', '\\']).next()?;
    match file.strip_suffix(".exe").or_else(|| file.strip_suffix(".cmd")).unwrap_or(file) {
        "claude" => Some(AgentId::Claude),
        "codex" => Some(AgentId::Codex),
        _ => None,
    }
}

pub fn classify(text: &str, author: Option<AgentId>) -> Option<Issue> {
    let text = text.to_lowercase();
    let has = |marks: &[&str]| marks.iter().any(|mark| text.contains(mark));
    if has(&["песочница codex не запустилась"]) { // i18n: слова ядра
        return Some(Issue { id: Kind::Sandbox, agent: None });
    }
    // Здесь причина и совет уже в самом тексте, общая карточка спрятала бы их в подробности.
    if text.starts_with("локальная модель не готова") { return None; } // i18n: слова ядра
    if let Some(program) = program(&text) {
        // Своя команда запуска ничего не говорит об агенте, его называет автор сообщения.
        let agent = program_agent(program).or(author.filter(|agent| matches!(agent, AgentId::Claude | AgentId::Codex)));
        return Some(Issue { id: Kind::Missing, agent });
    }
    let hit = text.split("hit your ").skip(1).any(|rest| {
        rest.split("limit").next().is_some_and(|words| words.len() < rest.len() && words.chars().all(|c| c.is_ascii_alphanumeric() || " -_".contains(c)))
    });
    let id = if code(&text, "403") {
        if has(&["request blocked before it reached anthropic"]) { Kind::Network } else { Kind::Forbidden }
    } else if code(&text, "401") || has(&["unauthorised", "unauthorized", "unauthenticated", "not logged in", "login required", "sign in", "invalid api key", "invalid_api_key",
        "expired token", "token expired", "авторизац", "войдите", "истёк", "api-ключ не найден"]) { // i18n: слова ядра
        Kind::Auth
    } else if hit || code(&text, "429") || has(&["rate limit", "rate_limit", "rate-limit", "ratelimit", "usage limit", "usage_limit", "usage-limit", "usagelimit",
        "quota", "too many requests", "limit reached", "лимит"]) { // i18n: слова ядра
        Kind::Limit
    } else if code(&text, "529") || said_code(&text, |code| code.starts_with('5')) || has(&["overloaded", "service unavailable", "internal server error", "bad gateway", "gateway timeout", "high demand"]) {
        Kind::Overloaded
    } else if said_code(&text, |code| matches!(code, "400" | "422")) {
        Kind::Rejected
    } else if has(&["enotfound", "econnrefused", "econnreset", "etimedout", "eai_again", "fetch failed", "getaddrinfo", "dns error", "connection error", "connection refused",
        "connection reset", "unable to connect", "error sending request", "stream disconnected", "network error", "timed out", "превышено время"]) { // i18n: слова ядра
        Kind::Offline
    } else if has(&["interrupted", "aborted", "canceled", "cancelled", "прерван", "оборван"]) { // i18n: слова ядра
        Kind::Interrupted
    } else {
        return None;
    };
    Some(Issue { id, agent: None })
}

/// Сообщение для окна: рядом с ошибкой стоит её разбор. На диск он не попадает.
#[derive(Clone, Debug, Serialize)]
pub struct Shown {
    #[serde(flatten)]
    message: Message,
    #[serde(skip_serializing_if = "Option::is_none")]
    issue: Option<Issue>,
}

impl From<Message> for Shown {
    fn from(message: Message) -> Self {
        let author = match message.author {
            Author::Claude => Some(AgentId::Claude),
            Author::Codex => Some(AgentId::Codex),
            _ => None,
        };
        let issue = (message.kind == MessageKind::Error).then(|| classify(&message.text, author)).flatten();
        Self { message, issue }
    }
}

impl Deref for Shown {
    type Target = Message;
    fn deref(&self) -> &Message {
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> Option<Kind> {
        classify(text, None).map(|issue| issue.id)
    }

    #[test]
    fn the_text_tells_what_has_happened() {
        let cases: &[(Kind, &[&str])] = &[
            (Kind::Missing, &["не удалось запустить `claude`: установлен ли он и есть ли в PATH?: program not found", "не удалось запустить `codex app-server`", "не удалось запустить `D:\\cli\\claude.exe`: установлен ли он"]),
            (Kind::Auth, &["API Error: 401 OAuth token has expired", "Not logged in · Please run /login", "API-ключ не найден. Добавьте его в настройках агентов."]),
            (Kind::Limit, &["You've hit your limit · resets 3pm", "You've hit your 5-hour limit · resets 9:10pm (Europe/Moscow)", "HTTP 429 Too Many Requests", "You've hit your usage limit.", "Лимит исчерпан"]),
            (Kind::Overloaded, &["API Error: 529 Overloaded", "API Error: 500 Internal server error", "Selected model is at capacity: high demand", "status code: 503", "HTTP 502"]),
            (Kind::Offline, &["API Error: Connection error.", "getaddrinfo ENOTFOUND api.anthropic.com", "stream disconnected before completion: error sending request for url", "Unable to connect to API (ECONNREFUSED)"]),
            (Kind::Network, &["API Error: Request blocked before it reached Anthropic's API (HTTP 403)"]),
            (Kind::Forbidden, &["HTTP 403: model is not available", "403 quota project"]),
            (Kind::Interrupted, &["Ход прерван перезапуском"]),
            (Kind::Sandbox, &["Песочница Codex не запустилась, поэтому его команды не выполняются."]),
        ];
        for (id, texts) in cases {
            for text in *texts { assert_eq!(kind(text), Some(*id), "{text}"); }
        }
        assert_eq!(kind("HTTP 400. Сервис отказал и не назвал причину."), Some(Kind::Rejected));
        for text in ["Локальная модель не готова (HTTP 400). Проверьте выбранную модель", "Файл длиннее 500 строк", "HTTP 14290", "hit your target. No limit", "Prompt is too long: context limit", "error 5000"] {
            assert_eq!(kind(text), None, "{text}");
        }
    }

    #[test]
    fn a_missing_program_names_its_agent() {
        let agent = |text: &str, author| classify(text, author).unwrap().agent;
        assert_eq!(agent("не удалось запустить `D:\\cli\\claude.exe`: нет", None), Some(AgentId::Claude));
        assert_eq!(agent("не удалось запустить `codex app-server`", None), Some(AgentId::Codex));
        assert_eq!(agent("не удалось запустить `opencode`: нет", None), None);
        assert_eq!(agent("не удалось запустить `D:\\my-cli.exe app-server`", Some(AgentId::Codex)), Some(AgentId::Codex));
    }

    #[test]
    fn only_errors_carry_the_verdict_to_the_window() {
        let message = |kind| Message { seq: 1, author: Author::Codex, kind, text: "HTTP 429".into(), ts: chrono::Utc::now(), attachments: Vec::new(), plan: false, read_only: false, to: Vec::new() };
        let shown = serde_json::to_value(Shown::from(message(MessageKind::Error))).unwrap();
        assert_eq!((shown["issue"]["id"].as_str(), shown["text"].as_str(), shown["author"].as_str()), (Some("limit"), Some("HTTP 429"), Some("codex")));
        assert!(serde_json::to_value(Shown::from(message(MessageKind::Chat))).unwrap().get("issue").is_none());
    }
}
