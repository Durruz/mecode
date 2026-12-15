//! Opt-in HTTPS chat for a single private IPv4 /24. No proxy trust on the LAN listener.
use super::*;
use anyhow::{Context, Result, ensure};
use axum::{Extension, extract::DefaultBodyLimit};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{
    net::TcpListener,
    sync::{Mutex, watch},
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self,
        pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    },
};

pub struct Lan {
    hub: Arc<Hub>,
    devices: Arc<devices::Devices>,
    path: PathBuf,
    running: Mutex<Running>,
}
#[derive(Default)]
struct Running {
    task: Option<tokio::task::JoinHandle<()>>,
    error: Option<String>,
    url: Option<String>,
    fingerprint: Option<String>,
}
#[derive(serde::Serialize)]
pub struct LanStatus {
    configured: bool,
    enabled: bool,
    url: Option<String>,
    fingerprint: Option<String>,
    error: Option<String>,
}

pub async fn serve_desktop(hub: Arc<Hub>) -> Result<(SocketAddr, Lan)> {
    let path = hub.data_dir().join("lan-https");
    let devices = devices::Devices::open(hub.data_dir())?;
    let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = tcp.local_addr()?;
    let local = router_with_origin(hub.clone(), None, None, Some(devices.clone()));
    tokio::spawn(async move {
        if let Err(e) = axum::serve(tcp, local).await {
            tracing::error!("local server: {e}");
        }
    });
    let lan = Lan {
        hub,
        devices,
        path,
        running: Mutex::default(),
    };
    if lan.path.join("enabled").is_file()
        && let Err(e) = lan.toggle(true).await
    {
        lan.running.lock().await.error = Some(format!("{e:#}"));
    }
    Ok((addr, lan))
}

impl Lan {
    pub async fn status(&self) -> LanStatus {
        let state = self.running.lock().await;
        LanStatus {
            configured: self.path.join("address").is_file(),
            enabled: state.task.as_ref().is_some_and(|t| !t.is_finished()),
            url: state.url.clone(),
            fingerprint: state.fingerprint.clone(),
            error: state.error.clone(),
        }
    }
    pub async fn toggle(&self, enabled: bool) -> Result<LanStatus> {
        let mut state = self.running.lock().await;
        let flag = self.path.join("enabled");
        if !enabled {
            if let Some(task) = state.task.take() {
                task.abort();
                let _ = task.await;
            }
            *state = Running::default();
            if flag.exists() {
                std::fs::remove_file(flag)?;
            }
        } else if state.task.as_ref().is_none_or(|t| t.is_finished()) {
            let ip: Ipv4Addr = std::fs::read_to_string(self.path.join("address"))?
                .trim()
                .parse()?;
            ensure!(ip.is_private(), "Разрешён только частный IPv4-адрес");
            let address = SocketAddr::from((ip, 8443));
            let url = format!("https://{address}");
            let origin = PublicOrigin::parse(&url)?;
            let cert = CertificateDer::from_pem_file(self.path.join("server.crt"))?;
            let key = PrivateKeyDer::from_pem_file(self.path.join("server.key"))?;
            use sha2::{Digest, Sha256};
            let fingerprint = format!("{:X}", Sha256::digest(cert.as_ref()));
            let config = rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)?;
            let tcp = TcpListener::bind(address)
                .await
                .context("Проверьте IP компьютера и порт 8443")?;
            std::fs::write(&flag, b"on")?;
            let (stop, rx) = watch::channel(());
            let app = lan_router(self.hub.clone(), self.devices.clone(), origin, rx);
            let tls = TlsAcceptor::from(Arc::new(config));
            let task = tokio::spawn(async move {
                // Dropping the sender also closes upgraded WebSockets.
                let _stop = stop;
                let mut connections = JoinSet::new();
                loop {
                    tokio::select! {
                        Some(_) = connections.join_next(), if !connections.is_empty()=>{},
                        result = tcp.accept(), if connections.len()<64=>{
                            let Ok((stream,SocketAddr::V4(peer)))=result else {tokio::time::sleep(Duration::from_millis(100)).await;continue;};
                            if peer.ip().octets()[..3] != ip.octets()[..3] {continue;}
                            let tls=tls.clone();let router=app.clone();
                            connections.spawn(async move {
                                if let Ok(Ok(stream))=timeout(Duration::from_secs(8),tls.accept(stream)).await {
                                    let mut http=hyper::server::conn::http1::Builder::new();
                                    http.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(20));
                                    let _ = http.serve_connection(TokioIo::new(stream),TowerToHyperService::new(router)).with_upgrades().await;
                                }
                            });
                        }
                    }
                }
            });
            *state = Running {
                task: Some(task),
                url: Some(url),
                fingerprint: Some(fingerprint),
                error: None,
            };
        }
        drop(state);
        Ok(self.status().await)
    }
}

#[derive(Clone)]
struct LanSession {
    devices: Arc<devices::Devices>,
    token: String,
    stop: watch::Receiver<()>,
    revoked: watch::Receiver<u64>,
}
async fn lan_events(
    State(hub): State<Arc<Hub>>,
    Extension(mut session): Extension<LanSession>,
    ws: WebSocketUpgrade,
) -> Response {
    ws.on_upgrade(move|socket| async move {
        let cancelled = async {
            loop {
                tokio::select! {
                    _=session.stop.changed()=>break,
                    _=session.revoked.changed()=>if !session.devices.authorize(&session.token).await {break;},
                }
            }
        };
        tokio::select! { biased; _=cancelled=>{}, _=stream_events(hub,socket)=>{} }
    })
}
#[derive(Deserialize)]
struct Pair {
    code: String,
    #[serde(default)]
    name: String,
}
async fn pair(
    Extension(devices): Extension<Arc<devices::Devices>>,
    Json(req): Json<Pair>,
) -> Result<Response, ApiError> {
    let paired = devices
        .pair(&req.code.trim().to_ascii_uppercase(), &req.name)
        .await?;
    let cookie = format!(
        "__Host-mecode_lan={}; Path=/; Max-Age=2592000; Secure; HttpOnly; SameSite=Strict",
        paired.token
    );
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({"ok":true}))).into_response())
}
fn lan_router(
    hub: Arc<Hub>,
    devices: Arc<devices::Devices>,
    origin: PublicOrigin,
    stop: watch::Receiver<()>,
) -> Router {
    // Explicit list: no desktop administration, settings, files, MCP or code-mode endpoints.
    Router::new()
        .route("/", get(index))
        .route("/mecode.webmanifest", get(web_manifest))
        .route("/mecode.png", get(web_icon))
        .route("/notifications.js", get(notification_worker))
        .route(
            "/api/devices/pair",
            post(pair).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/api/health", get(health))
        .route("/api/acp-profiles", get(acp_profiles))
        .route("/api/events", get(lan_events))
        .route("/api/search/messages", get(search_messages))
        .route("/api/rooms", get(list_rooms).post(create_room))
        .route("/api/rooms/{id}", get(get_room))
        .route("/api/rooms/{id}/messages", get(messages).post(send))
        .route("/api/rooms/{id}/agents/{agent}/stop", post(stop_agent))
        .route("/api/rooms/{id}/stop", post(crate::stop))
        .route("/api/rooms/{id}/target", put(set_target))
        .layer(Extension(devices.clone()))
        .layer(middleware::from_fn(move |mut req: Request, next: Next| {
            let origin = origin.clone();
            let devices = devices.clone();
            let stop = stop.clone();
            async move {
                let host = req
                    .headers()
                    .get(header::HOST)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                let path = req.uri().path();
                if !origin.accepts_device(host, req.method(), req.headers(), path) {
                    return StatusCode::FORBIDDEN.into_response();
                }
                if !is_public_interface(path) {
                    let revoked = devices.revoke_signal.subscribe();
                    let Some(token) = req
                        .headers()
                        .get(header::COOKIE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| {
                            v.split(';')
                                .find_map(|s| s.trim().strip_prefix("__Host-mecode_lan="))
                        })
                        .map(str::to_owned)
                    else {
                        return StatusCode::FORBIDDEN.into_response();
                    };
                    if !devices.authorize(&token).await {
                        return StatusCode::FORBIDDEN.into_response();
                    }
                    req.extensions_mut().insert(LanSession {
                        devices,
                        token,
                        stop,
                        revoked,
                    });
                }
                let mut response = next.run(req).await;
                let headers = response.headers_mut();
                headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
                headers.insert(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                );
                headers.insert(
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("no-referrer"),
                );
                response
            }
        }))
        .with_state(hub)
}
