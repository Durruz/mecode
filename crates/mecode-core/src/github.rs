//! Чтение задач GitHub по адресу репозитория из `origin`.
//! Доступ только на чтение открытых задач публичного репозитория; запись не выполняется.

use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Задача GitHub в том виде, в каком её видит интерфейс.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubIssue {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Владелец и репозиторий из адреса `origin`: https, ssh и git-протокол.
pub fn parse_remote(url: &str) -> Option<(String, String)> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("http://github.com/"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let (owner, repo) = rest.split_once('/')?;
    if owner.is_empty() || repo.is_empty() || repo.contains('/') || owner.contains(|c: char| c.is_whitespace()) {
        return None;
    }
    Some((owner.to_owned(), repo.to_owned()))
}

#[derive(Deserialize)]
struct RawIssue {
    number: u64,
    title: String,
    state: String,
    html_url: String,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    pull_request: Option<serde::de::IgnoredAny>,
}

/// Открытые задачи репозитория. Без входа доступны только публичные репозитории;
/// закрытый репозиторий вернёт ошибку GitHub, и это честно показывается пользователю.
pub async fn open_issues(remote: &str, limit: usize) -> Result<Vec<GithubIssue>> {
    let (owner, repo) = parse_remote(remote).context("в origin нет адреса репозитория GitHub")?;
    let limit = limit.clamp(1, 50);
    let client = reqwest::Client::builder()
        .user_agent(format!("Mecode/{}", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(15))
        .build()?;
    let response = client
        .get(format!("https://api.github.com/repos/{owner}/{repo}/issues"))
        .query(&[("state", "open"), ("per_page", &limit.to_string())])
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        anyhow::bail!("GitHub ответил {status}: без входа доступны только открытые задачи публичных репозиториев");
    }
    let raw: Vec<RawIssue> = response.json().await?;
    Ok(raw
        .into_iter()
        .filter(|issue| issue.pull_request.is_none())
        .map(|issue| GithubIssue {
            number: issue.number,
            title: issue.title,
            state: issue.state,
            url: issue.html_url,
            updated_at: issue.updated_at,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "нужна сеть: обращается к api.github.com"]
    async fn public_repository_issues_are_read() {
        let issues = open_issues("https://github.com/Durruz/mecode.git", 5).await.expect("публичный репозиторий читается");
        assert!(issues.len() <= 5);
        assert!(issues.iter().all(|issue| issue.url.starts_with("https://github.com/") && issue.number > 0));
    }

    #[test]
    fn remote_forms_are_parsed() {
        assert_eq!(parse_remote("https://github.com/Durruz/mecode.git"), Some(("Durruz".into(), "mecode".into())));
        assert_eq!(parse_remote("https://github.com/Durruz/mecode"), Some(("Durruz".into(), "mecode".into())));
        assert_eq!(parse_remote("git@github.com:Durruz/mecode.git"), Some(("Durruz".into(), "mecode".into())));
        assert_eq!(parse_remote("ssh://git@github.com/Durruz/mecode.git"), Some(("Durruz".into(), "mecode".into())));
        assert_eq!(parse_remote("https://gitlab.com/a/b.git"), None);
        assert_eq!(parse_remote("https://github.com/owner"), None);
        assert_eq!(parse_remote("https://github.com/owner/repo/extra"), None);
    }
}
