//! События MCP (расширение Events, протокол 2026-07-28): Dot подписывается, Mecode будит его о новом сообщении.
//!
//! Порядок и подпись Standard Webhooks сверены с открытыми проектами под MIT: Pluviobyte/dot2api и uezo/dots-bridge.
use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::STANDARD};
use mecode_core::{Hub, hub::talk::{Listener, lifetime}};
use serde_json::{Value, json};
use std::{net::IpAddr, sync::Arc, time::Duration};

pub(crate) const MESSAGE: &str = "message.created";
const WAIT: Duration = Duration::from_secs(10);
const MAX_REPLY: usize = 16 * 1024;

pub(crate) fn catalog() -> Value {
    json!([{
        "name": MESSAGE,
        "description": "A group or direct message is assigned to you. Call messages with the message ID, then reply.",
        "delivery": ["webhook"],
        "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        "payloadSchema": {"type": "object", "properties": {"message": {"type": "string"}, "text": {"type": "string"}, "direct": {"type": "boolean"}}, "required": ["message", "text"], "additionalProperties": false}
    }])
}

fn key(secret: &str) -> Option<Vec<u8>> {
    STANDARD.decode(secret.strip_prefix("whsec_")?).ok().filter(|k| (24..=64).contains(&k.len()))
}
fn sign(secret: &str, id: &str, stamp: i64, body: &str) -> Option<String> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &key(secret)?);
    Some(format!("v1,{}", STANDARD.encode(hmac::sign(&key, format!("{id}.{stamp}.{body}").as_bytes()))))
}

/// Домашняя сеть, сам компьютер и служебные адреса: туда по чужой просьбе не ходим.
fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_broadcast() || v4.is_documentation() || v4.is_multicast()
                || a == 0 || a >= 240 || (a == 100 && (64..128).contains(&b)) || (a == 198 && (18..20).contains(&b)) || (a == 192 && b == 0 && c == 0))
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && s[1] == 0xdb8) && s[0] != 0x2002 && !(s[0] == 0x2001 && s[1] < 0x200)
        }
    }
}

/// Один запрос на адрес агента: только HTTPS, без перенаправлений и прокси, адрес проверен и закреплён.
async fn post(url: &str, sub: &str, id: &str, secret: &str, body: &str) -> Result<(u16, String), &'static str> {
    let target = reqwest::Url::parse(url).map_err(|_| "invalid_url")?;
    let host = target.host_str().ok_or("invalid_url")?.to_owned();
    #[cfg(test)]
    let local = host == "127.0.0.1";
    #[cfg(not(test))]
    let local = false;
    let mut client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(WAIT);
    if !local {
        if target.scheme() != "https" || target.port().is_some() || !target.username().is_empty() || target.password().is_some() || target.fragment().is_some() { return Err("invalid_url"); }
        let found: Vec<_> = tokio::net::lookup_host((host.as_str(), 443)).await.map_err(|_| "dns_failed")?.collect();
        if found.is_empty() || found.iter().any(|a| !public(a.ip())) { return Err("non_public_address"); }
        client = client.resolve_to_addrs(&host, &found);
    }
    let stamp = chrono::Utc::now().timestamp();
    let mut reply = client.build().map_err(|_| "connection_failed")?.post(target)
        .header("Content-Type", "application/json").header("webhook-id", id).header("webhook-timestamp", stamp)
        .header("webhook-signature", sign(secret, id, stamp, body).ok_or("invalid_secret")?).header("X-MCP-Subscription-Id", sub)
        .body(body.to_owned()).send().await.map_err(|e| if e.is_timeout() { "timeout" } else { "connection_failed" })?;
    let mut text = Vec::new();
    while let Some(part) = reply.chunk().await.map_err(|_| "connection_failed")? {
        text.extend_from_slice(&part);
        if text.len() > MAX_REPLY { return Err("response_too_large"); }
    }
    Ok((reply.status().as_u16(), String::from_utf8_lossy(&text).into_owned()))
}

fn random() -> String { uuid::Uuid::new_v4().simple().to_string() }

/// `events/subscribe`: сначала убеждаемся, что адрес действительно ждёт наших событий.
pub(crate) async fn subscribe(hub: &Hub, agent: &str, credential: &str, params: &Value, grant_until: Option<std::time::Instant>) -> Result<Value, (i32, Value)> {
    let version = hub.subscription_version();
    let bad = || (-32602, json!({"reason": "invalid_params"}));
    let delivery = &params["delivery"];
    if params["name"] != MESSAGE || delivery["mode"].as_str().is_some_and(|m| m != "webhook") { return Err(bad()); }
    let (Some(url), Some(secret)) = (delivery["url"].as_str().filter(|u| u.len() <= 2048), delivery["secret"].as_str()) else { return Err(bad()) };
    if key(secret).is_none() { return Err(bad()); }
    let sub = format!("sub_{agent}");
    let known = hub.listener(agent).is_some_and(|l| l.url == url && l.secret == secret);
    if !known {
        let challenge = random();
        let body = json!({"type": "verification", "challenge": challenge}).to_string();
        let failed = |reason: &str| (-32015, json!({"reason": reason}));
        let (status, text) = post(url, &sub, &format!("verify_{}", random()), secret, &body).await.map_err(failed)?;
        let echoed = serde_json::from_str::<Value>(&text).ok().is_some_and(|v| v["challenge"] == challenge.as_str());
        if !(200..300).contains(&status) || !echoed { return Err(failed("challenge_failed")); }
    }
    let mut expires = lifetime(params["ttlMs"].as_u64());
    // Подписка не может продлить выданный владельцем доступ.
    if let Some(deadline) = grant_until {
        let left = deadline.checked_duration_since(std::time::Instant::now()).ok_or_else(bad)?;
        expires = expires.min(chrono::Utc::now() + chrono::Duration::from_std(left).map_err(|_| bad())?);
    }
    hub.listen(agent, credential, version, Listener { url: url.into(), secret: secret.into(), expires }).map_err(|_| bad())?;
    Ok(json!({"id": sub, "refreshBefore": expires.to_rfc3339(), "cursor": null, "truncated": false}))
}

/// Будит агентов. Три попытки: сервис агента может быть занят несколько секунд.
pub(crate) fn notify(hub: &Arc<Hub>, message: &str, agents: Vec<String>) {
    for agent in agents {
        let subscription = hub.listener(&agent);
        let Some(data) = hub.talk_notification(message, &agent) else { continue };
        let (hub, message) = (hub.clone(), message.to_owned());
        tokio::spawn(async move {
            let id = format!("evt_{}", random());
            let body = json!({"eventId": id, "name": MESSAGE, "timestamp": chrono::Utc::now().to_rfc3339(), "data": data, "cursor": null}).to_string();
            let mut problem = "not_subscribed".to_owned();
            for pause in [0, 2, 8] {
                tokio::time::sleep(Duration::from_secs(pause)).await;
                let Some(to) = hub.listener(&agent) else { break };
                if !subscription.as_ref().is_some_and(|s| s.url == to.url && s.secret == to.secret) { break; }
                match post(&to.url, &format!("sub_{agent}"), &id, &to.secret, &body).await {
                    Ok((status, _)) if (200..300).contains(&status) => return hub.talk_told(&message, &agent, None),
                    Ok((410, _)) => { hub.unlisten(&agent); problem = "http 410".into(); break }
                    Ok((status, _)) => problem = format!("http {status}"),
                    Err(reason) => problem = reason.into(),
                }
            }
            hub.talk_told(&message, &agent, Some(problem));
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use axum::{Json, Router, extract::State, http::HeaderMap, routing::post as route};
    use std::sync::Mutex;

    pub(crate) type Seen = Arc<Mutex<Vec<(HeaderMap, String)>>>;
    /// Сервис агента: повторяет проверочное слово и запоминает события.
    pub(crate) async fn service() -> (String, Seen) {
        async fn take(State(seen): State<Seen>, headers: HeaderMap, body: String) -> Json<Value> {
            let value: Value = serde_json::from_str(&body).unwrap();
            seen.lock().unwrap().push((headers, body));
            Json(json!({"challenge": value["challenge"]}))
        }
        let seen = Seen::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        let app = Router::new().route("/hook", route(take)).with_state(seen.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, seen)
    }

    #[test]
    fn signature_follows_standard_webhooks() {
        // Пример из описания Standard Webhooks.
        let got = sign("whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw", "msg_p5jXN8AQM9LWM0D4loKWxJek", 1614265330, "{\"test\": 2432232314}").unwrap();
        assert_eq!(got, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
        assert!(sign("whsec_AAAA", "m", 1, "").is_none() && sign("plain", "m", 1, "").is_none());
    }
    #[test]
    fn home_network_is_never_called() {
        for ip in ["127.0.0.1", "10.0.0.5", "192.168.1.1", "172.16.0.1", "169.254.169.254", "100.64.0.1", "198.18.0.9", "0.0.0.0", "224.0.0.1", "::1", "fe80::1", "fc00::1", "::ffff:192.168.0.1", "2001:db8::1"] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["104.18.32.47", "1.1.1.1", "2606:4700::1111"] { assert!(public(ip.parse().unwrap()), "{ip}"); }
    }
    #[tokio::test]
    async fn only_plain_https_addresses() {
        for url in ["http://example.com/", "https://example.com:8443/", "https://u:p@example.com/", "https://localhost/", "file:///c:/x", "https://10.0.0.1/"] {
            assert!(post(url, "s", "i", "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw", "{}").await.is_err(), "{url}");
        }
    }
}
