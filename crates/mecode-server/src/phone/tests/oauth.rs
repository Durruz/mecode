//! Только локальный Router и подставной получатель событий. Туннель не запускается.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Url;
use sha2::{Digest, Sha256};

const BASE: &str = "https://two-words.trycloudflare.com";
const CALLBACK: &str = "https://client.example.org/return?plugin=1";
const CLIENT: &str = "mecode-dot";
const MCP: &str = "/shtab/mcp";

fn fields(params: &[(&str, &str)]) -> String {
    Url::parse(CALLBACK)
        .unwrap()
        .query_pairs_mut()
        .clear()
        .extend_pairs(params)
        .finish()
        .query()
        .unwrap()
        .into()
}
fn query(verifier: &str, redirect: &str) -> String {
    let params = fields(&[
        ("client_id", CLIENT),
        ("response_type", "code"),
        ("redirect_uri", redirect),
        ("resource", &format!("{BASE}{MCP}")),
        ("scope", "shtab"),
        ("state", "source/one & two"),
        ("code_challenge_method", "S256"),
        (
            "code_challenge",
            &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
        ),
    ]);
    format!("/oauth/authorize?{params}")
}
async fn form(
    b: &Bench,
    path: &str,
    data: &[(&str, &str)],
    cookie: &str,
) -> (StatusCode, HeaderMap, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(path)
        .header("host", HOST)
        .header("origin", BASE)
        .header("cookie", cookie)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(fields(data)))
        .unwrap();
    let (parts, body) = b.app.clone().oneshot(request).await.unwrap().into_parts();
    let value = serde_json::from_slice(&to_bytes(body, 65536).await.unwrap()).unwrap_or_default();
    (parts.status, parts.headers, value)
}
fn prepare(b: &Bench) -> String {
    b.phone
        .hub
        .desk_action(json!({"op":"permission","id":"dot","mode":"write"}))
        .unwrap();
    b.phone.shtab_oauth("dot", BASE, CALLBACK).unwrap()["pin"]
        .as_str()
        .unwrap()
        .into()
}
async fn pair(b: &Bench) -> Value {
    let pin = prepare(b);
    let verifier = uuid::Uuid::new_v4().simple().to_string().repeat(2);
    let path = query(&verifier, CALLBACK);
    let (status, headers, html) = b.send("GET", &path, None, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let page = String::from_utf8(html).unwrap();
    assert!(page.contains(CLIENT) && page.contains("client.example.org") && !page.contains(&pin));
    assert!(
        !serde_json::to_string(&b.phone.hub.shtab())
            .unwrap()
            .contains(&pin)
    );
    let cookie = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let csrf = cookie.split_once('=').unwrap().1;
    let consent = [("client_id", CLIENT), ("pin", pin.as_str()), ("csrf", csrf)];
    assert_eq!(
        form(b, "/oauth/authorize", &consent, "").await.0,
        StatusCode::FORBIDDEN
    );
    let (status, headers, _) = form(b, "/oauth/authorize", &consent, cookie).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        form(b, "/oauth/authorize", &consent, cookie).await.0,
        StatusCode::FORBIDDEN
    );
    let callback = Url::parse(headers["location"].to_str().unwrap()).unwrap();
    assert_eq!(callback.domain(), Some("client.example.org"));
    let params: HashMap<_, _> = callback.query_pairs().collect();
    assert_eq!(params["state"], "source/one & two");
    assert_eq!(params["plugin"], "1");
    let resource = format!("{BASE}{MCP}");
    let mut exchange = [
        ("client_id", CLIENT),
        ("grant_type", "authorization_code"),
        ("code", &params["code"]),
        ("redirect_uri", CALLBACK),
        ("resource", &resource),
        ("code_verifier", "wrong"),
    ];
    assert_eq!(
        form(b, "/oauth/token", &exchange, "").await.0,
        StatusCode::BAD_REQUEST
    );
    exchange[5].1 = &verifier;
    let (status, headers, tokens) = form(b, "/oauth/token", &exchange, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(
        form(b, "/oauth/token", &exchange, "").await.0,
        StatusCode::BAD_REQUEST
    );
    tokens
}
async fn call(b: &Bench, tokens: &Value, method: &str, params: Value) -> (StatusCode, Value) {
    let bearer = format!("Bearer {}", tokens["access_token"].as_str().unwrap());
    let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
    let (status, _, data) = b
        .send("POST", MCP, None, Some(body), &[("authorization", &bearer)])
        .await;
    (status, serde_json::from_slice(&data).unwrap_or_default())
}

#[tokio::test]
async fn separate_switch_exact_callback_and_metadata() {
    let b = Bench::new();
    b.phone.enable_agents(false);
    assert!(b.phone.shtab_oauth("dot", BASE, CALLBACK).is_err());
    let key = b
        .phone
        .hub
        .desk_action(json!({"op":"rotate","id":"dot"}))
        .unwrap();
    let legacy = format!("{MCP}/{}", key["key"].as_str().unwrap());
    for path in [MCP, &legacy, "/.well-known/oauth-authorization-server"] {
        assert_eq!(
            b.send("POST", path, None, Some(json!({})), &[]).await.0,
            StatusCode::NOT_FOUND
        );
    }
    b.phone.enable_agents(true);
    let (status, h, _) = b.send("POST", MCP, None, None, &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(
        h["www-authenticate"]
            .to_str()
            .unwrap()
            .contains("/.well-known/oauth-protected-resource/shtab/mcp")
    );
    for path in [
        "/.well-known/oauth-protected-resource/shtab/mcp",
        "/.well-known/oauth-authorization-server",
    ] {
        let (s, _, body) = b.send("GET", path, None, None, &[]).await;
        assert_eq!(s, StatusCode::OK);
        let doc: Value = serde_json::from_slice(&body).unwrap();
        assert!(doc["issuer"] == BASE || doc["resource"] == format!("{BASE}{MCP}"));
        assert_eq!(
            b.send("GET", path, None, None, &[("host", "wrong.example.org")])
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    assert!(
        b.phone.shtab_oauth("dot", BASE, CALLBACK).is_err(),
        "write access required"
    );
    prepare(&b);
    for bad in [
        "http://client.example.org",
        "https://a@b.org/path",
        "https://client.example.org/#x",
        "https://client.example.org/cb?code=x",
        "https://localhost/cb",
        "https://127.0.0.1/",
    ] {
        assert!(b.phone.shtab_oauth("dot", BASE, bad).is_err());
    }
    let path = query("verifier", "https://client.example.org/return?plugin=2");
    let (s, h, _) = b.send("GET", &path, None, None, &[]).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(!h.contains_key("location"));
    let valid = query("verifier", CALLBACK);
    for bad in [
        valid.replace("S256", "plain"),
        valid.replace(CLIENT, "mecode-duet"),
        valid.replace("scope=shtab", "scope=other"),
    ] {
        assert_eq!(
            b.send("GET", &bad, None, None, &[]).await.0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn refresh_rotates_and_replay_ends_grant() {
    let b = Bench::new();
    let old = pair(&b).await;
    let refresh = [
        ("client_id", CLIENT),
        ("grant_type", "refresh_token"),
        ("refresh_token", old["refresh_token"].as_str().unwrap()),
    ];
    let (status, _, new) = form(&b, "/oauth/token", &refresh, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        call(&b, &old, "ping", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(call(&b, &new, "ping", json!({})).await.0, StatusCode::OK);
    assert_eq!(
        form(&b, "/oauth/token", &refresh, "").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&b, &new, "ping", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn expired_session_cannot_keep_a_subscription() {
    let b = Bench::new();
    let tokens = pair(&b).await;
    let (url, _) = crate::events::tests::service().await;
    let secret = format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode([2; 32])
    );
    let params =
        json!({"name":"message.created","delivery":{"mode":"webhook","url":url,"secret":secret}});
    b.phone
        .oauth
        .lock()
        .unwrap()
        .get_mut(CLIENT)
        .unwrap()
        .deadline = Instant::now() + Duration::from_secs(30);
    let (_, subscription) = call(&b, &tokens, "events/subscribe", params).await;
    assert!(subscription["result"]["id"].is_string());
    let expires = b.phone.hub.listener("dot").unwrap().expires;
    assert!(expires <= chrono::Utc::now() + chrono::Duration::seconds(31));
    b.phone
        .oauth
        .lock()
        .unwrap()
        .get_mut(CLIENT)
        .unwrap()
        .deadline = Instant::now();
    assert_eq!(
        call(&b, &tokens, "ping", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    let refresh = [
        ("client_id", CLIENT),
        ("grant_type", "refresh_token"),
        ("refresh_token", tokens["refresh_token"].as_str().unwrap()),
    ];
    assert_eq!(
        form(&b, "/oauth/token", &refresh, "").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn oauth_event_inbox_reply_and_revocation() {
    let b = Bench::new();
    let tokens = pair(&b).await;
    let (url, seen) = crate::events::tests::service().await;
    let secret = format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode([1; 32])
    );
    let params =
        json!({"name":"message.created","delivery":{"mode":"webhook","url":url,"secret":secret}});
    let (_, subscription) = call(&b, &tokens, "events/subscribe", params).await;
    assert!(subscription["result"]["id"].is_string());
    let hub = &b.phone.hub;
    let (id, targets) = hub.talk_say(&json!({"text":"test","to":["dot"]})).unwrap();
    crate::events::notify(hub, &id, targets);
    for _ in 0..100 {
        if seen.lock().unwrap().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(seen.lock().unwrap().len(), 2);
    let (_, inbox) = call(
        &b,
        &tokens,
        "tools/call",
        json!({"name":"messages","arguments":{}}),
    )
    .await;
    let data: Value =
        serde_json::from_str(inbox["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(data["messages"][0]["message"], id);
    let _ = call(
        &b,
        &tokens,
        "tools/call",
        json!({"name":"reply","arguments":{"message":id,"text":"ok"}}),
    )
    .await;
    assert_eq!(hub.shtab().shared.talk[1]["text"], "ok");
    hub.desk_action(json!({"op":"revoke","id":"dot"})).unwrap();
    assert!(hub.listener("dot").is_none());
    assert_eq!(
        call(&b, &tokens, "ping", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    let next = pair(&b).await;
    b.phone.enable_agents(false);
    b.phone.enable_agents(true);
    assert_eq!(
        call(&b, &next, "ping", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
}
