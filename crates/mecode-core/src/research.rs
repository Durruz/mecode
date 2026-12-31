//! Веб-поиск и чтение страниц: ядро само получает источники, чтобы чат мог на них ссылаться.
//!
//! Поиск идёт через HTML-версию DuckDuckGo (без ключей API). Страница скачивается с
//! ограничением размера и тайм-аутом, из HTML вынимается текст. Адреса проверяются:
//! только `http`/`https`, без учётных данных и без локальных и приватных хостов —
//! чат не должен превращаться в средство доступа к внутренней сети.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{say_format, words::say};

/// Предел скачиваемой страницы.
pub const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
/// Предел текста, который попадает в сообщение.
pub const MAX_TEXT_CHARS: usize = 20_000;
/// Сколько результатов берём из выдачи.
pub const MAX_RESULTS: usize = 8;

/// Найденный источник.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub fetched_at: DateTime<Utc>,
}

/// Страница источника с извлечённым текстом.
#[derive(Clone, Debug, Serialize)]
pub struct SourcePage {
    pub source: Source,
    pub text: String,
    pub truncated: bool,
}

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Mecode/0.1")
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(PublicDns))
        .redirect(reqwest::redirect::Policy::custom(|redirect| {
            if redirect.previous().len() >= 5 {
                return redirect.error("слишком много перенаправлений");
            }
            match check_url(redirect.url().as_str()) {
                Ok(_) => redirect.follow(),
                Err(error) => redirect.error(error.to_string()),
            }
        }))
        .build()?)
}

struct PublicDns;

impl reqwest::dns::Resolve for PublicDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Vec<_> = addresses.filter(|address| !is_private(address.ip())).collect();
            if public.is_empty() {
                return Err(std::io::Error::other("домен не имеет общедоступного адреса").into());
            }
            let resolved: reqwest::dns::Addrs = Box::new(public.into_iter());
            Ok(resolved)
        })
    }
}

/// Проверяет адрес: только веб, без учётных данных и локальных хостов.
pub fn check_url(raw: &str) -> anyhow::Result<url::Url> {
    let url = url::Url::parse(raw.trim()).map_err(|error| anyhow::anyhow!("некорректный адрес: {error}"))?;
    anyhow::ensure!(matches!(url.scheme(), "http" | "https"), "поддерживаются только адреса http и https");
    anyhow::ensure!(url.username().is_empty() && url.password().is_none(), "адрес не должен содержать логин и пароль");
    match url.host().ok_or_else(|| anyhow::anyhow!("в адресе нет хоста"))? {
        url::Host::Ipv4(ip) => anyhow::ensure!(!is_private(ip.into()), "локальные и приватные адреса недоступны"),
        url::Host::Ipv6(ip) => anyhow::ensure!(!is_private(ip.into()), "локальные и приватные адреса недоступны"),
        url::Host::Domain(host) => {
            let host = host.trim_end_matches('.');
            anyhow::ensure!(
                !(host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".internal")),
                "локальные адреса недоступны"
            );
            anyhow::ensure!(host.contains('.'), "в адресе нет домена");
        }
    }
    Ok(url)
}

fn is_private(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            first == 0 || first >= 224 || (first == 100 && (64..=127).contains(&second))
                || ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_documentation()
        }
        std::net::IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_private(mapped.into());
            }
            // Only global unicast. Exclude transition and documentation prefixes.
            let [first, second, ..] = ip.segments();
            first & 0xe000 != 0x2000 || first == 0x2002 || (first == 0x2001 && second == 0x0db8)
        }
    }
}

/// Поиск в интернете: до `limit` результатов.
pub async fn search(query: &str, limit: usize) -> anyhow::Result<Vec<Source>> {
    let query = query.trim();
    anyhow::ensure!(!query.is_empty(), "пустой поисковый запрос");
    anyhow::ensure!(query.chars().count() <= 300, "слишком длинный запрос");
    let limit = limit.clamp(1, MAX_RESULTS);
    let url = format!("https://html.duckduckgo.com/html/?q={}", percent_encode(query));
    let response = client()?.get(url).send().await?.error_for_status()?;
    let bytes = read_capped(response, MAX_PAGE_BYTES).await?;
    let html = String::from_utf8_lossy(&bytes);
    let results = parse_results(&html, limit);
    anyhow::ensure!(!results.is_empty(), "поиск не вернул результатов");
    Ok(results)
}

/// Скачивает страницу и извлекает текст.
pub async fn fetch(url: &str) -> anyhow::Result<SourcePage> {
    let parsed = check_url(url)?;
    let response = client()?.get(parsed.clone()).send().await?;
    let response = response.error_for_status()?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("text/html")
        .to_ascii_lowercase();
    anyhow::ensure!(
        content_type.contains("text/html") || content_type.contains("text/plain"),
        "это не текстовая страница: {content_type}"
    );
    let bytes = read_capped(response, MAX_PAGE_BYTES).await?;
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let text = if content_type.contains("text/plain") { normalize(&raw) } else { html_to_text(&raw) };
    anyhow::ensure!(!text.trim().is_empty(), "на странице нет текста");
    let title = html_title(&raw).unwrap_or_else(|| parsed.host_str().unwrap_or("Источник").to_string());
    let (text, truncated) = if text.chars().count() > MAX_TEXT_CHARS {
        (text.chars().take(MAX_TEXT_CHARS).collect::<String>(), true)
    } else {
        (text, false)
    };
    Ok(SourcePage {
        source: Source { title, url: parsed.to_string(), snippet: text.chars().take(240).collect(), fetched_at: Utc::now() },
        text,
        truncated,
    })
}

async fn read_capped(mut response: reqwest::Response, cap: usize) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        let room = cap.saturating_sub(out.len());
        if room == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..chunk.len().min(room)]);
    }
    Ok(out)
}

/// Разбирает выдачу HTML-версии DuckDuckGo.
pub fn parse_results(html: &str, limit: usize) -> Vec<Source> {
    let mut out = Vec::new();
    let mut rest = html;
    while out.len() < limit {
        let Some(anchor) = rest.find("result__a") else { break };
        let tag_start = rest[..anchor].rfind('<').unwrap_or(anchor);
        let tag_end = match rest[anchor..].find('>') {
            Some(end) => anchor + end + 1,
            None => break,
        };
        let tag = &rest[tag_start..tag_end];
        let href = attribute(tag, "href").unwrap_or_default();
        let title_html = match rest[tag_end..].find("</a>") {
            Some(end) => &rest[tag_end..tag_end + end],
            None => break,
        };
        let after_title = tag_end + title_html.len();
        rest = &rest[after_title..];
        let Some(url) = result_url(&href) else { continue };
        let Some(snippet_html) = snippet_after(rest) else { continue };
        let snippet = normalize(&strip_tags(&snippet_html));
        if snippet.is_empty() && normalize(&strip_tags(title_html)).is_empty() {
            continue;
        }
        out.push(Source {
            title: normalize(&strip_tags(title_html)),
            url,
            snippet,
            fetched_at: Utc::now(),
        });
    }
    out
}

/// Текст выдачи: берём фрагмент после заголовка до конца сниппета.
fn snippet_after(rest: &str) -> Option<String> {
    let anchor = rest.find("result__snippet")?;
    let start = rest[anchor..].find('>')? + anchor + 1;
    let end = rest[start..].find("</a>")? + start;
    Some(rest[start..end].to_string())
}

/// Достаёт настоящий адрес из редиректа `duckduckgo.com/l/?uddg=…`.
fn result_url(href: &str) -> Option<String> {
    let decoded = decode_entities(href);
    let url = match decoded.find("uddg=") {
        Some(at) => {
            let value = &decoded[at + 5..];
            let value = value.split('&').next().unwrap_or(value);
            percent_decode(value)
        }
        None if decoded.starts_with("//") => format!("https:{decoded}"),
        None => decoded,
    };
    check_url(&url).ok().map(|url| url.to_string())
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let marker = format!("{name}=\"");
    let start = tag.find(&marker)? + marker.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

/// Заголовок страницы из `<title>`.
pub fn html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = lower[start..].find('>')? + start + 1;
    let end = lower[open_end..].find("</title>")? + open_end;
    let title = normalize(&strip_tags(&html[open_end..end]));
    (!title.is_empty()).then_some(title)
}

/// Текст страницы: без скриптов, стилей, комментариев и разметки.
pub fn html_to_text(html: &str) -> String {
    // Одна копия в нижнем регистре на всю страницу: ASCII-замена не меняет длину, смещения совпадают.
    let lower = html.to_ascii_lowercase();
    let mut text = String::with_capacity(html.len() / 3);
    let mut pos = 0;
    while let Some(found) = html[pos..].find('<') {
        let lt = pos + found;
        text.push_str(&html[pos..lt]);
        // Блоки, содержимое которых не текст.
        let skip_to = ["<script", "<style", "<noscript", "<svg", "<!--"]
            .iter()
            .find(|marker| lower[lt..].starts_with(**marker))
            .map(|marker| {
                let (closing, end) = if *marker == "<!--" { ("-->".to_owned(), "-->") } else { (format!("</{}", &marker[1..]), ">") };
                lower[lt..]
                    .find(&closing)
                    .and_then(|start| lower[lt + start..].find(end).map(|close| lt + start + close + end.len()))
                    .unwrap_or(html.len())
            });
        if let Some(next) = skip_to {
            text.push(' ');
            pos = next;
            continue;
        }
        pos = lt;
        let Some(end) = html[lt..].find('>') else { break };
        // Блочные теги превращаются в перевод строки, чтобы абзацы не склеивались.
        let tag = &html[lt..lt + end + 1];
        if !tag.starts_with("<a ") && !tag.starts_with("</a") {
            text.push(' ');
        }
        pos = lt + end + 1;
    }
    text.push_str(&html[pos..]);
    normalize(&decode_entities(&text))
}

fn strip_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for ch in text.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            ch if !inside => out.push(ch),
            _ => {}
        }
    }
    decode_entities(&out)
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        // Сущность короткая: дальше не ищем, иначе текст из одних `&` читается за квадрат длины.
        let end = tail.bytes().take(11).position(|byte| byte == b';');
        let Some(end) = end else {
            out.push('&');
            rest = &rest[pos + 1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            other => other.strip_prefix('#').and_then(|code| {
                if let Some(hex) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                } else {
                    code.parse::<u32>().ok().and_then(char::from_u32)
                }
            }),
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[pos + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*byte as char),
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok());
                match hex {
                    Some(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Сообщение для агента: вопрос и источники с номерами для ссылок.
pub fn compose_message(question: &str, pages: &[SourcePage]) -> String {
    let mut out = say_format!("Вопрос: {}\n\nИсточники:\n", "Question: {}\n\nSources:\n", question.trim());
    for (index, page) in pages.iter().enumerate() {
        out.push_str(&format!(
            "\n[{}] {} — {}\n{}\n",
            index + 1,
            page.source.title,
            page.source.url,
            page.text.chars().take(4000).collect::<String>()
        ));
    }
    out.push_str(say("\nОтвечай по этим источникам и ссылайся на них по номерам в квадратных скобках, например [1]. Если источники противоречат друг другу, скажи об этом прямо и укажи, где расхождение.\n",
        "\nAnswer from these sources and cite them by number in square brackets, for example [1]. If the sources contradict each other, say so directly and point out where they differ.\n"));
    out
}

/// Дописывает источник в журнал `research.jsonl`: ссылки можно проверить после хода.
pub fn append_source(path: &std::path::Path, source: &Source) {
    use std::io::Write;
    let write = || -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{}", serde_json::to_string(source)?)?;
        Ok(())
    };
    if let Err(error) = write() {
        tracing::warn!("не удалось записать источник в журнал: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH_HTML: &str = r#"
    <div class="result results_links">
      <a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fdocs%3Fa%3D1&amp;rut=abc">Документация &amp; примеры</a>
      <a class="result__snippet" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fdocs">Короткое описание <b>страницы</b>.</a>
    </div>
    <div class="result results_links">
      <a rel="nofollow" class="result__a" href="https://rust-lang.org/">Rust</a>
      <a class="result__snippet" href="https://rust-lang.org/">Язык программирования.</a>
    </div>
    "#;

    #[test]
    fn parses_results_from_ddg_html() {
        let found = parse_results(SEARCH_HTML, 5);
        assert_eq!(found.len(), 2, "оба результата найдены: {found:?}");
        assert_eq!(found[0].url, "https://example.com/docs?a=1");
        assert_eq!(found[0].title, "Документация & примеры");
        assert_eq!(found[0].snippet, "Короткое описание страницы.");
        assert_eq!(found[1].url, "https://rust-lang.org/");
        assert_eq!(parse_results(SEARCH_HTML, 1).len(), 1, "лимит соблюдается");
    }

    #[test]
    fn rejects_local_and_private_addresses() {
        for url in [
            "http://localhost/",
            "http://127.0.0.1:8080/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data",
            "ftp://example.com/",
            "https://user:pass@example.com/",
            "http://[::1]/",
            "http://[::ffff:192.168.1.1]/",
            "http://100.64.0.1/",
            "https://host.internal./",
        ] {
            assert!(check_url(url).is_err(), "адрес должен быть отклонён: {url}");
        }
        assert!(check_url("https://example.com/page?q=1").is_ok());
    }

    #[tokio::test]
    async fn resolver_rejects_nonpublic_addresses() {
        use reqwest::dns::Resolve;
        let host = "localhost".parse().unwrap();
        assert!(PublicDns.resolve(host).await.is_err());
    }

    #[test]
    fn extracts_readable_text_and_title() {
        let html = r#"<html><head><title>Заголовок &amp; подзаголовок</title>
            <style>body{color:red}</style><script>var x = 1 < 2;</script></head>
            <body><h1>Заголовок</h1><p>Первый абзац.</p><p>Второй&nbsp;абзац&nbsp;&mdash; с сущностями.</p>
            <!-- комментарий --><div>Третий</div></body></html>"#;
        assert_eq!(html_title(html).as_deref(), Some("Заголовок & подзаголовок"));
        let text = html_to_text(html);
        assert!(!text.contains("var x"), "скрипты выброшены: {text}");
        assert!(!text.contains("color:red"), "стили выброшены");
        assert!(!text.contains("комментарий"));
        assert!(text.contains("Первый абзац."), "текст абзаца: {text}");
        assert!(text.contains("Второй абзац — с сущностями."), "сущности раскрыты: {text}");
        assert!(text.contains("Третий"));
    }

    #[test]
    fn unclosed_tag_does_not_repeat_the_text_before_it() {
        assert_eq!(html_to_text("<p>Текст 1 < 2"), "Текст 1 < 2");
        assert_eq!(html_to_text("<P>До</P><SCRIPT>x</SCRIPT>после<!-- нет конца"), "До после");
    }

    #[test]
    fn large_pages_take_linear_time() {
        const SIZE: usize = 2 * 1024 * 1024;
        for piece in ["<b>x", "&", "<!---->", "<script></script>"] {
            let html = piece.repeat(SIZE / piece.len());
            let started = std::time::Instant::now();
            html_to_text(&html);
            // Раньше 2 МиБ тегов занимали почти минуту даже в сборке release.
            let elapsed = started.elapsed();
            assert!(elapsed < std::time::Duration::from_secs(10), "{piece}: {elapsed:?}");
        }
    }

    #[test]
    fn builds_message_with_numbered_sources() {
        let page = SourcePage {
            source: Source {
                title: "Пример".into(),
                url: "https://example.com/".into(),
                snippet: String::new(),
                fetched_at: Utc::now(),
            },
            text: "Текст источника".into(),
            truncated: false,
        };
        let message = compose_message("Что нового?", &[page]);
        assert!(message.contains("Вопрос: Что нового?"));
        assert!(message.contains("[1] Пример — https://example.com/"));
        assert!(message.contains("Текст источника"));
        assert!(message.contains("в квадратных скобках"));
    }
}
