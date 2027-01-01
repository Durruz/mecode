//! OAuth для MCP «Штаба». Клиент регистрируется только в окне на компьютере.
//! Доступ для пробы живёт в памяти до закрытия адреса или выхода из Mecode.
use super::{Phone, PublicOrigin};
use crate::shtab_mcp::{Gate, serve};
use anyhow::ensure;
use axum::{
    Form, Json, Router,
    extract::{DefaultBodyLimit, Extension, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mecode_core::words::say;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

const RESOURCE: &str = "/shtab/mcp";
const COOKIE: &str = "__Host-mecode_oauth";
const ACCESS: Duration = Duration::from_secs(3600);
const PAIR: Duration = Duration::from_secs(300);
const SESSION: Duration = Duration::from_secs(86400);
type Hash = [u8; 32];
fn digest(s: &str) -> Hash {
    Sha256::digest(s.as_bytes()).into()
}
fn random() -> String {
    let mut bytes = [0; 32];
    aws_lc_rs::rand::fill(&mut bytes).expect("system random");
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) type Clients = HashMap<String, Client>;
pub(super) struct Client {
    base: String,
    redirect: String,
    key: String,
    pub(super) deadline: Instant,
    phase: Phase,
}

enum Phase {
    Pair {
        pin: Hash,
        pending: Option<Pending>,
    },
    Code {
        code: Hash,
        challenge: String,
    },
    Authorized {
        access: Hash,
        expires: Instant,
        refresh: Hash,
        used: Vec<Hash>,
    },
}

struct Pending {
    csrf: Hash,
    state: String,
    challenge: String,
}

impl Client {
    fn valid(&self, phone: &Phone, base: &str) -> bool {
        self.base == base
            && self.deadline > Instant::now()
            && phone
                .hub
                .hq_identity(&self.key, false)
                .is_some_and(|(_, write)| write)
    }
}

fn valid_redirect(raw: &str) -> bool {
    if !raw.starts_with("https://")
        || raw.len() > 2048
        || raw.contains(['#', '\\'])
        || raw.bytes().any(|b| b <= 32 || b >= 127)
    {
        return false;
    }
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.domain().is_some_and(|host| {
        host.contains('.')
            && !host.ends_with(".localhost")
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    }) && url.username().is_empty()
        && url.password().is_none()
        && !url
            .query_pairs()
            .any(|(name, _)| matches!(name.as_ref(), "code" | "state" | "iss" | "error"))
}

impl Phone {
    pub(super) fn enable_agents(&self, on: bool) {
        self.agents_enabled.store(on, Ordering::Release);
        if !on {
            self.reset_agents();
        }
    }

    pub(super) fn reset_agents(&self) {
        self.oauth.lock().unwrap().clear();
        self.hub.close_listeners();
    }

    /// Вызывается локальной командой Tauri. Ни в API телефона, ни в MCP этой команды нет.
    pub fn shtab_oauth(&self, id: &str, base: &str, redirect: &str) -> anyhow::Result<Value> {
        ensure!(self.hub.cloud_profile(id).is_some(), "MCP");
        ensure!(
            valid_redirect(redirect),
            say(
                "Вставьте точный HTTPS-адрес возврата из настроек OAuth.",
                "Paste the exact HTTPS redirect URL from the OAuth settings."
            )
        );
        let mut clients = self.oauth.lock().unwrap();
        ensure!(
            self.agents_enabled.load(Ordering::Acquire)
                && self
                    .address
                    .read()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|o| o.as_str() == base),
            say(
                "Заново откройте адрес в подключениях агента.",
                "Reopen the address in the agent's connections."
            )
        );
        let result = self
            .hub
            .desk_action(json!({"op":"rotate","id":id,"base":base,"oauth":true}))?;
        let pin = random();
        clients.retain(|_, entry| entry.valid(self, base));
        clients.insert(
            format!("mecode-{id}"),
            Client {
                base: base.into(),
                redirect: redirect.into(),
                key: result["key"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("MCP"))?
                    .into(),
                deadline: Instant::now() + PAIR,
                phase: Phase::Pair {
                    pin: digest(&pin),
                    pending: None,
                },
            },
        );
        Ok(json!({"pin":pin}))
    }
}

pub(super) fn routes() -> Router<Arc<Phone>> {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource/shtab/mcp",
            get(resource),
        )
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route("/.well-known/oauth-authorization-server", get(discovery))
        .route("/oauth/authorize", get(authorize).post(approve))
        .route("/oauth/token", post(token))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .route(RESOURCE, post(mcp))
}

/// Доступ с телефона сам по себе не включает ни MCP, ни вход агента.
pub(super) async fn guard(
    State(phone): State<Arc<Phone>>,
    mut request: Request,
    next: Next,
) -> Response {
    if !phone.agents_enabled.load(Ordering::Acquire) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let origin = phone.address.read().unwrap().clone();
    let Some(origin) = origin else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !origin
        .as_str()
        .trim_start_matches("https://")
        .eq_ignore_ascii_case(host)
        || headers
            .get(header::ORIGIN)
            .is_some_and(|v| v.as_bytes() != origin.as_str().as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    // У формы подтверждения должен сохраниться Origin при POST на этот же сервер.
    let consent = request.uri().path() == "/oauth/authorize" && request.method() == "GET";
    request.extensions_mut().insert(origin);
    let mut res = next.run(request).await;
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static(if consent {
            "same-origin"
        } else {
            "no-referrer"
        }),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
        "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'"));
    res
}

async fn resource(Extension(origin): Extension<PublicOrigin>) -> Json<Value> {
    let base = origin.as_str();
    Json(
        json!({"resource":format!("{base}{RESOURCE}"), "authorization_servers":[base],
        "scopes_supported":["shtab"], "bearer_methods_supported":["header"]}),
    )
}
async fn discovery(Extension(origin): Extension<PublicOrigin>) -> Json<Value> {
    let base = origin.as_str();
    Json(
        json!({"issuer":base, "authorization_endpoint":format!("{base}/oauth/authorize"),
        "token_endpoint":format!("{base}/oauth/token"), "token_endpoint_auth_methods_supported":["none"],
        "scopes_supported":["shtab"], "grant_types_supported":["authorization_code","refresh_token"],
        "response_types_supported":["code"], "code_challenge_methods_supported":["S256"]}),
    )
}

#[derive(Deserialize)]
struct Authorize {
    response_type: String,
    client_id: String,
    redirect_uri: String,
    state: String,
    resource: String,
    scope: Option<String>,
    code_challenge_method: String,
    code_challenge: String,
}

async fn authorize(
    State(phone): State<Arc<Phone>>,
    Extension(origin): Extension<PublicOrigin>,
    Query(q): Query<Authorize>,
) -> Response {
    let base = origin.as_str();
    let mut clients = phone.oauth.lock().unwrap();
    let Some(c) = clients
        .get_mut(&q.client_id)
        .filter(|c| c.valid(&phone, base))
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if q.response_type != "code"
        || q.redirect_uri != c.redirect
        || q.state.is_empty()
        || q.state.len() > 2048
        || q.resource != format!("{base}{RESOURCE}")
        || q.scope.as_deref().is_some_and(|s| s != "shtab")
        || q.code_challenge_method != "S256"
        || !URL_SAFE_NO_PAD
            .decode(&q.code_challenge)
            .is_ok_and(|v| v.len() == 32)
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Phase::Pair { pending, .. } = &mut c.phase else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let nonce = random();
    *pending = Some(Pending {
        csrf: digest(&nonce),
        state: q.state,
        challenge: q.code_challenge,
    });
    // В HTML попадают только созданные Mecode идентификаторы и проверенное доменное имя.
    let host = Url::parse(&c.redirect)
        .unwrap()
        .domain()
        .unwrap()
        .to_owned();
    let client = q.client_id;
    let title = say("Подключить к Штабу", "Connect to HQ");
    let prompt = say(
        "Сверьте ID и домен. Вставьте одноразовый код с компьютера, чтобы разрешить чтение и запись в Штабе.",
        "Check the ID and domain. Paste the one-time code from your computer to grant read and write access to HQ.",
    );
    let button = say("Разрешить", "Allow");
    let page = format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Mecode · OAuth</title><style>body{{margin:10vh auto;max-width:28rem;padding:1rem;background:#241e1b;color:#f6eee7;font:17px/1.5 system-ui;overflow-wrap:anywhere}}
input,button{{box-sizing:border-box;width:100%;padding:.85rem;border:0;border-radius:.9rem;font:inherit}}button{{margin-top:1rem;background:#f3b285;color:#281c17}}</style>
<main><b>Mecode · OAuth</b><h1>{title}</h1><p>{client}<br>{host}</p><p>{prompt}</p>
<form action="/oauth/authorize" method="post" autocomplete="off"><input type="hidden" name="client_id" value="{client}">
<input type="hidden" name="csrf" value="{nonce}"><input type="password" name="pin" aria-label="Mecode" autocomplete="one-time-code" required>
<button>{button}</button></form></main>"#
    );
    (
        [(
            header::SET_COOKIE,
            format!("{COOKIE}={nonce}; Secure; HttpOnly; SameSite=Strict; Path=/; Max-Age=300"),
        )],
        Html(page),
    )
        .into_response()
}

#[derive(Deserialize)]
struct Approval {
    client_id: String,
    csrf: String,
    pin: String,
}

async fn approve(
    State(phone): State<Arc<Phone>>,
    Extension(origin): Extension<PublicOrigin>,
    headers: HeaderMap,
    Form(form): Form<Approval>,
) -> Response {
    let base = origin.as_str();
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let denied = || StatusCode::FORBIDDEN.into_response();
    if !headers.contains_key(header::ORIGIN)
        || !cookie
            .split(';')
            .any(|v| v.trim().split_once('=') == Some((COOKIE, form.csrf.as_str())))
    {
        return denied();
    }
    let mut clients = phone.oauth.lock().unwrap();
    let Some(c) = clients
        .get_mut(&form.client_id)
        .filter(|c| c.valid(&phone, base))
    else {
        return denied();
    };
    let Phase::Pair {
        pin,
        pending: Some(p),
    } = &c.phase
    else {
        return denied();
    };
    if p.csrf != digest(&form.csrf) || *pin != digest(form.pin.trim()) {
        return denied();
    }
    let code = random();
    let mut redirect = Url::parse(&c.redirect).unwrap();
    redirect
        .query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", &p.state)
        .append_pair("iss", base);
    c.phase = Phase::Code {
        code: digest(&code),
        challenge: p.challenge.clone(),
    };
    c.deadline = Instant::now() + Duration::from_secs(60);
    Redirect::to(redirect.as_str()).into_response()
}

#[derive(Deserialize)]
struct Exchange {
    client_id: String,
    grant_type: String,
    resource: Option<String>,
    scope: Option<String>,
    redirect_uri: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

fn invalid(error: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error":error}))).into_response()
}

async fn token(
    State(phone): State<Arc<Phone>>,
    Extension(origin): Extension<PublicOrigin>,
    Form(form): Form<Exchange>,
) -> Response {
    let base = origin.as_str();
    let mut clients = phone.oauth.lock().unwrap();
    let Some(c) = clients
        .get_mut(&form.client_id)
        .filter(|c| c.valid(&phone, base))
    else {
        return invalid("invalid_grant");
    };
    if form
        .resource
        .as_ref()
        .is_some_and(|s| *s != format!("{base}{RESOURCE}"))
    {
        return invalid("invalid_target");
    }
    if form.scope.as_deref().is_some_and(|s| s != "shtab") {
        return invalid("invalid_scope");
    }
    let now = Instant::now();
    let mut retired = Vec::new();
    match form.grant_type.as_str() {
        "authorization_code" => {
            let Phase::Code { code, challenge } = &c.phase else {
                return invalid("invalid_grant");
            };
            let verifier = form.code_verifier.unwrap_or_default();
            if form.resource.is_none()
                || form.redirect_uri.as_ref() != Some(&c.redirect)
                || form.code.as_deref().map(digest) != Some(*code)
                || !(43..=128).contains(&verifier.len())
                || !verifier
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
                || URL_SAFE_NO_PAD.encode(digest(&verifier)) != *challenge
            {
                return invalid("invalid_grant");
            }
            c.deadline = now + SESSION;
        }
        "refresh_token" => {
            let Phase::Authorized { refresh, used, .. } = &mut c.phase else {
                return invalid("invalid_grant");
            };
            let supplied = digest(&form.refresh_token.unwrap_or_default());
            if used.contains(&supplied) || (*refresh == supplied && used.len() >= 256) {
                if let Some((id, _)) = phone.hub.hq_identity(&c.key, false) {
                    phone.hub.unlisten(&id);
                }
                clients.remove(&form.client_id);
                return invalid("invalid_grant");
            }
            if *refresh != supplied {
                return invalid("invalid_grant");
            }
            retired = std::mem::take(used);
            retired.push(supplied);
        }
        _ => return invalid("unsupported_grant_type"),
    }
    let access = random();
    let refresh = random();
    let expires = (now + ACCESS).min(c.deadline);
    c.phase = Phase::Authorized {
        access: digest(&access),
        expires,
        refresh: digest(&refresh),
        used: retired,
    };
    Json(
        json!({"access_token":access,"token_type":"Bearer","expires_in":(expires-now).as_secs(),
        "refresh_token":refresh,"scope":"shtab"}),
    )
    .into_response()
}

async fn mcp(
    State(phone): State<Arc<Phone>>,
    Extension(origin): Extension<PublicOrigin>,
    Extension(gate): Extension<Gate>,
    req: Request,
) -> Response {
    let base = origin.as_str();
    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer"))
        .map(|(_, v)| digest(v));
    let grant = || {
        phone.oauth.lock().unwrap().values().find_map(|c| {
            let Phase::Authorized {
                access, expires, ..
            } = &c.phase
            else {
                return None;
            };
            (bearer == Some(*access) && *expires > Instant::now() && c.valid(&phone, base))
                .then(|| (c.key.clone(), c.deadline))
        })
    };
    if grant().is_none() {
        let challenge = format!(
            r#"Bearer resource_metadata="{base}/.well-known/oauth-protected-resource{RESOURCE}", scope="shtab""#
        );
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, challenge)],
        )
            .into_response();
    }
    use axum::extract::FromRequest;
    let headers = req.headers().clone();
    let Json(body) = match Json::<Value>::from_request(req, &()).await {
        Ok(body) => body,
        Err(e) => return e.into_response(),
    };
    // Пока читали тело запроса, владелец мог закрыть адрес или отозвать доступ.
    let Some((key, deadline)) = grant() else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    serve(
        &phone.hub,
        &gate,
        &key,
        false,
        &headers,
        body,
        Some(deadline),
    )
    .await
}
