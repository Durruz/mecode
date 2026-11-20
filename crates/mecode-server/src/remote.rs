use axum::http::{HeaderMap, Method, Uri, header};

#[derive(Clone, Debug)]
pub struct PublicOrigin {
    origin: String,
    host: String,
}

impl PublicOrigin {
    pub fn parse(value: &str) -> anyhow::Result<Self> {
        let uri: Uri = value.parse()?;
        let authority = uri
            .authority()
            .ok_or_else(|| anyhow::anyhow!("Укажите домен для HTTPS"))?;
        anyhow::ensure!(
            uri.scheme_str() == Some("https")
                && !authority.as_str().contains('@')
                && !authority.host().is_empty()
                && !matches!(
                    authority.host().to_ascii_lowercase().as_str(),
                    "localhost" | "127.0.0.1" | "[::1]"
                )
                && uri.path() == "/"
                && uri.query().is_none()
                && !value.contains('#'),
            "Укажите HTTPS origin без пути, параметров и учётных данных"
        );
        let host = if authority.port_u16() == Some(443) {
            authority.host()
        } else {
            authority.as_str()
        }
        .to_ascii_lowercase();
        Ok(Self {
            origin: format!("https://{host}"),
            host,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.origin
    }

    pub(crate) fn accepts(
        &self,
        host: &str,
        method: &Method,
        headers: &HeaderMap,
        path: &str,
    ) -> bool {
        if !host.eq_ignore_ascii_case(&self.host) {
            return false;
        }
        let authenticated = headers
            .get("x-mecode-authenticated")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|user| !user.trim().is_empty());
        let origin = headers.get(header::ORIGIN);
        authenticated
            && match origin {
                Some(value) => value.as_bytes() == self.origin.as_bytes(),
                None => matches!(*method, Method::GET | Method::HEAD) && path != "/api/events",
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn get(addr: std::net::SocketAddr, host: &str, headers: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request =
            format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[test]
    fn public_origin_requires_https_and_bare_authority() {
        assert!(PublicOrigin::parse("http://remote.example").is_err());
        assert!(PublicOrigin::parse("https://remote.example/path").is_err());
        assert!(PublicOrigin::parse("https://user@remote.example").is_err());
        assert!(PublicOrigin::parse("https://remote.example/?q=x").is_err());
        assert!(PublicOrigin::parse("https://remote.example/#x").is_err());
        assert!(PublicOrigin::parse("https://localhost:8443").is_err());
        assert_eq!(
            PublicOrigin::parse("https://remote.example:443")
                .unwrap()
                .as_str(),
            "https://remote.example"
        );
        assert_eq!(
            PublicOrigin::parse("https://REMOTE.EXAMPLE:8443/")
                .unwrap()
                .as_str(),
            "https://remote.example:8443"
        );
    }

    #[test]
    fn remote_requires_authenticated_proxy_and_exact_origin_for_writes_and_events() {
        let remote = PublicOrigin::parse("https://remote.example").unwrap();
        let host = "remote.example";
        let mut headers = HeaderMap::new();
        assert!(!remote.accepts(host, &Method::GET, &headers, "/"));
        headers.insert("x-mecode-authenticated", HeaderValue::from_static("owner"));
        assert!(remote.accepts(host, &Method::GET, &headers, "/"));
        assert!(!remote.accepts(host, &Method::GET, &headers, "/api/events"));
        assert!(!remote.accepts(host, &Method::POST, &headers, "/api/rooms"));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://other.example"),
        );
        assert!(!remote.accepts(host, &Method::GET, &headers, "/api/events"));
        assert!(!remote.accepts(host, &Method::POST, &headers, "/api/rooms"));
        headers.insert(
            header::ORIGIN,
            HeaderValue::from_static("https://remote.example"),
        );
        assert!(remote.accepts(host, &Method::GET, &headers, "/api/events"));
        assert!(remote.accepts(host, &Method::POST, &headers, "/api/rooms"));
        assert!(!remote.accepts("other.example", &Method::GET, &headers, "/"));
    }

    #[tokio::test]
    async fn loopback_listener_checks_remote_requests_at_the_router_boundary() {
        let folder =
            std::env::temp_dir().join(format!("mecode-public-origin-test-{}", std::process::id()));
        let hub = mecode_core::Hub::new(mecode_core::Config::default(), &folder).unwrap();
        let origin = PublicOrigin::parse("https://mecode.example.test").unwrap();
        let (addr, server) = crate::serve_with_origin(hub, 0, Some(origin))
            .await
            .unwrap();
        assert!(addr.ip().is_loopback());
        assert!(
            get(addr, "mecode.example.test", "")
                .await
                .starts_with("HTTP/1.1 403")
        );
        let authenticated = get(
            addr,
            "mecode.example.test",
            "X-Mecode-Authenticated: owner\r\n",
        )
        .await;
        assert!(authenticated.starts_with("HTTP/1.1 200"));
        assert!(authenticated.contains("cache-control: no-store"));
        assert!(
            get(
                addr,
                "mecode.example.test",
                "X-Mecode-Authenticated: owner\r\nOrigin: https://other.example.test\r\n"
            )
            .await
            .starts_with("HTTP/1.1 403")
        );
        assert!(
            get(addr, &addr.to_string(), "")
                .await
                .starts_with("HTTP/1.1 200")
        );
        server.abort();
        let _ = server.await;
        let _ = std::fs::remove_dir(&folder);
    }
}
