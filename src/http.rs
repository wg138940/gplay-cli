use anyhow::{anyhow, Context, Result};
use reqwest::{Certificate, Client, NoProxy, Proxy, Url};
use std::path::Path;
use std::time::Duration;

const SUPPORTED_PROXY_SCHEMES: &[&str] = &["http", "https", "socks5", "socks5h"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum LoadedCert {
    Pem(Vec<u8>),
    Der(Vec<u8>),
}

impl LoadedCert {
    fn to_reqwest_certs(&self) -> Result<Vec<Certificate>> {
        match self {
            Self::Pem(bytes) => {
                let certs = Certificate::from_pem_bundle(bytes)
                    .map_err(|e| anyhow!("invalid PEM certificate: {}", e))?;
                if certs.is_empty() {
                    return Err(anyhow!("no PEM certificates found"));
                }
                Ok(certs)
            }
            Self::Der(bytes) => {
                let cert = Certificate::from_der(bytes)
                    .map_err(|e| anyhow!("invalid DER certificate: {}", e))?;
                Ok(vec![cert])
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyConfig {
    url: Option<String>,
    ca_certs: Vec<LoadedCert>,
    insecure: bool,
}

impl ProxyConfig {
    #[cfg(test)]
    pub fn none() -> Self {
        Self {
            url: None,
            ca_certs: Vec::new(),
            insecure: false,
        }
    }

    #[cfg(test)]
    pub fn from_optional(raw: Option<&str>) -> Result<Self> {
        Self::from_options(raw, None, false)
    }

    pub fn from_options(raw: Option<&str>, ca_cert: Option<&Path>, insecure: bool) -> Result<Self> {
        let url = match raw {
            None => None,
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(anyhow!(
                        "Invalid proxy URL: proxy cannot be empty (expected http://, https://, socks5://, or socks5h://)"
                    ));
                }

                if !trimmed.contains("://") {
                    return Err(anyhow!(
                        "Invalid proxy URL '{}': missing scheme (supported: http://, https://, socks5://, socks5h://)",
                        redact_proxy_url(trimmed)
                    ));
                }

                let parsed = Url::parse(trimmed).map_err(|e| {
                    anyhow!(
                        "Invalid proxy URL '{}': {} (supported schemes: http://, https://, socks5://, socks5h://)",
                        redact_proxy_url(trimmed),
                        e
                    )
                })?;

                if !SUPPORTED_PROXY_SCHEMES.contains(&parsed.scheme()) {
                    return Err(anyhow!(
                        "Unsupported proxy scheme '{}://' in '{}' (supported: http://, https://, socks5://, socks5h://)",
                        parsed.scheme(),
                        redact_proxy_url(trimmed)
                    ));
                }

                match parsed.host_str() {
                    Some(host) if !host.is_empty() => {}
                    _ => {
                        return Err(anyhow!(
                            "Invalid proxy URL '{}': missing proxy host",
                            redact_proxy_url(trimmed)
                        ));
                    }
                }

                // Validate that reqwest accepts this proxy URL as well
                Proxy::all(trimmed).map_err(|e| {
                    anyhow!("Invalid proxy URL '{}': {}", redact_proxy_url(trimmed), e)
                })?;

                Some(trimmed.to_string())
            }
        };

        let mut ca_certs = Vec::new();
        if let Some(path) = ca_cert {
            let loaded = load_ca_cert_file(path)?;
            // Validate certificate(s) upfront by constructing a minimal TLS config
            let mut validator = Client::builder().no_proxy();
            for cert in loaded.to_reqwest_certs()? {
                validator = validator.add_root_certificate(cert);
            }
            validator
                .build()
                .with_context(|| format!("Invalid CA certificate in '{}'", path.display()))?;
            ca_certs.push(loaded);
        }

        Ok(Self {
            url,
            ca_certs,
            insecure,
        })
    }

    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }
}

fn load_ca_cert_file(path: &Path) -> Result<LoadedCert> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("Failed to read CA certificate '{}'", path.display()))?;
    if bytes.is_empty() {
        return Err(anyhow!(
            "Invalid CA certificate '{}': file is empty",
            path.display()
        ));
    }

    if bytes
        .windows(b"-----BEGIN".len())
        .any(|w| w == b"-----BEGIN")
    {
        let loaded = LoadedCert::Pem(bytes);
        loaded
            .to_reqwest_certs()
            .with_context(|| format!("Invalid PEM CA certificate in '{}'", path.display()))?;
        Ok(loaded)
    } else {
        Ok(LoadedCert::Der(bytes))
    }
}

fn redact_proxy_url(raw: &str) -> String {
    if let Ok(mut parsed) = Url::parse(raw) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(None);
        }
        return parsed.to_string();
    }

    if let Some((before_at, after_at)) = raw.rsplit_once('@') {
        if let Some((scheme, _)) = before_at.split_once("://") {
            return format!("{}://***@{}", scheme, after_at);
        }
        return format!("***@{}", after_at);
    }

    raw.to_string()
}

pub fn build_client(timeout: Duration, proxy: &ProxyConfig) -> Result<Client> {
    let mut builder = Client::builder().timeout(timeout);

    if let Some(url) = proxy.url() {
        let reqwest_proxy = Proxy::all(url)
            .with_context(|| format!("Failed to configure proxy '{}'", redact_proxy_url(url)))?
            .no_proxy(NoProxy::from_env());
        builder = builder.no_proxy().proxy(reqwest_proxy);
    }

    for loaded in &proxy.ca_certs {
        for cert in loaded.to_reqwest_certs()? {
            builder = builder.add_root_certificate(cert);
        }
    }

    if proxy.insecure {
        builder = builder.danger_accept_invalid_certs(true);
    }

    builder.build().context("Failed to build HTTP client")
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::net::SocketAddr;
    use std::sync::OnceLock;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    const PROXY_ENV_VARS: &[&str] = &[
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ];

    pub(crate) fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    pub(crate) struct EnvGuard {
        saved: Vec<(&'static str, Option<String>)>,
    }

    impl EnvGuard {
        pub(crate) fn clear_proxy_vars() -> Self {
            let mut saved = Vec::with_capacity(PROXY_ENV_VARS.len());
            for &key in PROXY_ENV_VARS {
                saved.push((key, std::env::var(key).ok()));
                std::env::remove_var(key);
            }
            Self { saved }
        }

        pub(crate) fn set(&self, key: &str, val: &str) {
            std::env::set_var(key, val);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, val) in &self.saved {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    pub(crate) async fn spawn_http_proxy(
        response_body: &'static str,
    ) -> (SocketAddr, tokio::task::JoinHandle<String>) {
        spawn_http_proxy_with_status("200 OK", response_body.as_bytes()).await
    }

    pub(crate) async fn spawn_http_proxy_with_status(
        status: &'static str,
        response_body: &'static [u8],
    ) -> (SocketAddr, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();

            let header = format!(
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                status,
                response_body.len()
            );
            let _ = socket.write_all(header.as_bytes()).await;
            let _ = socket.write_all(response_body).await;
            let _ = socket.shutdown().await;
            req
        });
        (addr, handle)
    }

    pub(crate) async fn spawn_http_connect_proxy() -> (SocketAddr, tokio::task::JoinHandle<String>)
    {
        spawn_http_proxy_with_status("502 Bad Gateway", b"").await
    }

    #[derive(Debug)]
    pub(crate) struct SocksObserved {
        pub(crate) atyp: u8,
        pub(crate) dest: String,
        pub(crate) port: u16,
        pub(crate) auth: Option<(String, String)>,
    }

    pub(crate) async fn spawn_socks5_proxy(
        require_auth: bool,
        response_body: &'static str,
    ) -> (SocketAddr, tokio::task::JoinHandle<SocksObserved>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();

            // 1. Greeting: VER, NMETHODS, METHODS...
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).await.unwrap();
            assert_eq!(hdr[0], 0x05, "expected SOCKS5 version");
            let mut methods = vec![0u8; hdr[1] as usize];
            socket.read_exact(&mut methods).await.unwrap();

            let auth = if require_auth {
                assert!(
                    methods.contains(&0x02),
                    "expected client to offer username/password auth (0x02), got {:?}",
                    methods
                );
                socket.write_all(&[0x05, 0x02]).await.unwrap();

                // RFC 1929 subnegotiation
                let mut auth_hdr = [0u8; 2];
                socket.read_exact(&mut auth_hdr).await.unwrap();
                assert_eq!(auth_hdr[0], 0x01, "expected RFC 1929 auth version 1");
                let mut user = vec![0u8; auth_hdr[1] as usize];
                socket.read_exact(&mut user).await.unwrap();
                let mut plen = [0u8; 1];
                socket.read_exact(&mut plen).await.unwrap();
                let mut pass = vec![0u8; plen[0] as usize];
                socket.read_exact(&mut pass).await.unwrap();

                socket.write_all(&[0x01, 0x00]).await.unwrap();
                Some((
                    String::from_utf8(user).unwrap(),
                    String::from_utf8(pass).unwrap(),
                ))
            } else {
                assert!(
                    methods.contains(&0x00),
                    "expected no-auth method (0x00), got {:?}",
                    methods
                );
                socket.write_all(&[0x05, 0x00]).await.unwrap();
                None
            };

            // 2. CONNECT request: VER, CMD, RSV, ATYP
            let mut req_hdr = [0u8; 4];
            socket.read_exact(&mut req_hdr).await.unwrap();
            assert_eq!(req_hdr[0], 0x05);
            assert_eq!(req_hdr[1], 0x01, "expected CONNECT command");
            let atyp = req_hdr[3];

            let dest = match atyp {
                0x01 => {
                    let mut ip = [0u8; 4];
                    socket.read_exact(&mut ip).await.unwrap();
                    std::net::Ipv4Addr::from(ip).to_string()
                }
                0x03 => {
                    let mut len = [0u8; 1];
                    socket.read_exact(&mut len).await.unwrap();
                    let mut domain = vec![0u8; len[0] as usize];
                    socket.read_exact(&mut domain).await.unwrap();
                    String::from_utf8(domain).unwrap()
                }
                0x04 => {
                    let mut ip = [0u8; 16];
                    socket.read_exact(&mut ip).await.unwrap();
                    std::net::Ipv6Addr::from(ip).to_string()
                }
                other => panic!("unexpected SOCKS5 ATYP: {}", other),
            };

            let mut port_bytes = [0u8; 2];
            socket.read_exact(&mut port_bytes).await.unwrap();
            let port = u16::from_be_bytes(port_bytes);

            // Reply succeeded (0x00), BND.ADDR = 127.0.0.1:0
            socket
                .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 0])
                .await
                .unwrap();

            // Read inner HTTP request over SOCKS tunnel and respond
            let mut http_buf = vec![0u8; 4096];
            let _ = socket.read(&mut http_buf).await.unwrap();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;

            SocksObserved {
                atyp,
                dest,
                port,
                auth,
            }
        });
        (addr, handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_optional_none_returns_empty_config() {
        let cfg = ProxyConfig::from_optional(None).expect("None should succeed");
        assert_eq!(cfg, ProxyConfig::none());
        assert_eq!(cfg.url(), None);
    }

    #[test]
    fn accepts_valid_http_https_socks5_socks5h_urls() {
        let valid_urls = [
            "http://127.0.0.1:8080",
            "https://proxy.example.com:8443",
            "socks5://127.0.0.1:1080",
            "socks5h://127.0.0.1:9050",
            "http://user:pass@127.0.0.1:8080",
            "https://user:p%40ss@proxy.example.com:8443",
            "socks5://alice:secret@[::1]:1080",
            "socks5h://toruser:torpass@127.0.0.1:9050",
            "HTTP://127.0.0.1:8080",
        ];

        for raw in valid_urls {
            let cfg = ProxyConfig::from_optional(Some(raw))
                .unwrap_or_else(|e| panic!("expected '{}' to be valid, got error: {}", raw, e));
            assert!(
                cfg.url().is_some(),
                "expected stored proxy URL for '{}'",
                raw
            );
        }
    }

    #[test]
    fn trims_whitespace_around_proxy_url() {
        let cfg = ProxyConfig::from_optional(Some("  socks5h://127.0.0.1:9050  "))
            .expect("trimmed URL should succeed");
        assert_eq!(cfg.url(), Some("socks5h://127.0.0.1:9050"));
    }

    #[test]
    fn rejects_empty_and_whitespace_proxy_urls() {
        for raw in ["", "   ", "\t\n"] {
            let err = ProxyConfig::from_optional(Some(raw))
                .expect_err(&format!("expected '{}' to be rejected", raw));
            let msg = err.to_string().to_lowercase();
            assert!(
                msg.contains("empty"),
                "expected empty error for '{}', got: {}",
                raw,
                msg
            );
        }
    }

    #[test]
    fn rejects_unsupported_or_missing_schemes() {
        let invalid = [
            "127.0.0.1:8080",
            "localhost:8080",
            "ftp://127.0.0.1:21",
            "socks://127.0.0.1:1080",
            "socks4://127.0.0.1:1080",
        ];

        for raw in invalid {
            let err = ProxyConfig::from_optional(Some(raw))
                .expect_err(&format!("expected '{}' to be rejected", raw));
            let msg = err.to_string();
            assert!(
                msg.contains("http://")
                    && msg.contains("https://")
                    && msg.contains("socks5://")
                    && msg.contains("socks5h://"),
                "expected supported schemes in error for '{}', got: {}",
                raw,
                msg
            );
        }
    }

    #[test]
    fn rejects_malformed_or_hostless_urls() {
        let invalid = [
            "http://",
            "https://",
            "socks5://",
            "socks5h://:9050",
            "socks5h://user:pass@",
            "http://127.0.0.1:99999",
            "http://not a host:8080",
            "socks5h://not a host:9050",
        ];

        for raw in invalid {
            assert!(
                ProxyConfig::from_optional(Some(raw)).is_err(),
                "expected malformed URL '{}' to be rejected",
                raw
            );
        }
    }

    #[test]
    fn error_messages_do_not_leak_proxy_credentials() {
        let err = ProxyConfig::from_optional(Some("ftp://alice:supersecret@127.0.0.1:21"))
            .expect_err("ftp scheme should be rejected");
        let msg = err.to_string();
        assert!(
            !msg.contains("supersecret"),
            "error message leaked proxy password: {}",
            msg
        );
    }

    #[test]
    fn rejects_missing_ca_cert_file() {
        let missing = std::path::Path::new("/nonexistent/gplay-cli-missing-ca.pem");
        let err = ProxyConfig::from_options(None, Some(missing), false)
            .expect_err("missing CA cert file should fail");
        assert!(
            err.to_string().contains("gplay-cli-missing-ca.pem"),
            "expected path in error, got: {}",
            err
        );
    }

    #[test]
    fn rejects_empty_and_invalid_ca_cert_files() {
        let dir = tempfile::tempdir().unwrap();

        let empty_path = dir.path().join("empty.pem");
        std::fs::write(&empty_path, b"").unwrap();
        assert!(
            ProxyConfig::from_options(None, Some(&empty_path), false).is_err(),
            "empty CA cert file should be rejected"
        );

        let bad_pem = dir.path().join("bad.pem");
        std::fs::write(
            &bad_pem,
            b"-----BEGIN CERTIFICATE-----\nnot-valid-base64!!!\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        assert!(
            ProxyConfig::from_options(None, Some(&bad_pem), false).is_err(),
            "corrupt PEM CA cert should be rejected"
        );

        let garbage = dir.path().join("garbage.der");
        std::fs::write(&garbage, b"definitely-not-a-der-cert").unwrap();
        assert!(
            ProxyConfig::from_options(None, Some(&garbage), false).is_err(),
            "garbage DER CA cert should be rejected"
        );
    }

    mod integration {
        use super::test_support::{
            env_lock, spawn_http_connect_proxy, spawn_http_proxy, spawn_socks5_proxy, EnvGuard,
        };
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        #[tokio::test]
        async fn routes_http_request_through_http_proxy_with_basic_auth() {
            let _lock = env_lock().lock().await;
            let _env = EnvGuard::clear_proxy_vars();

            let (proxy_addr, proxy_task) = spawn_http_proxy("via-http-proxy").await;
            let proxy_url = format!("http://user:secret@{}", proxy_addr);
            let cfg = ProxyConfig::from_optional(Some(&proxy_url)).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let resp = client
                .get("http://proxy-target.invalid/hello")
                .send()
                .await
                .expect("HTTP request through proxy should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-http-proxy");

            let raw_req = proxy_task.await.unwrap();
            assert!(
                raw_req.starts_with("GET http://proxy-target.invalid/hello HTTP/1.1"),
                "unexpected proxied request: {}",
                raw_req
            );
            // base64("user:secret") == "dXNlcjpzZWNyZXQ="
            assert!(
                raw_req.to_ascii_lowercase().contains(
                    "proxy-authorization: basic dXNlcjpzZWNyZXQ="
                        .to_ascii_lowercase()
                        .as_str()
                ),
                "expected Proxy-Authorization header in request:\n{}",
                raw_req
            );
        }

        #[tokio::test]
        async fn tunnels_https_target_via_http_connect_proxy() {
            let _lock = env_lock().lock().await;
            let _env = EnvGuard::clear_proxy_vars();

            let (proxy_addr, proxy_task) = spawn_http_connect_proxy().await;
            let proxy_url = format!("http://alice:pw@{}", proxy_addr);
            let cfg = ProxyConfig::from_optional(Some(&proxy_url)).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let _ = client.get("https://https-target.invalid/test").send().await;

            let raw_req = tokio::time::timeout(Duration::from_secs(2), proxy_task)
                .await
                .expect("timed out waiting for proxy to receive HTTP CONNECT")
                .unwrap();
            assert!(
                raw_req.starts_with("CONNECT https-target.invalid:443 HTTP/1.1"),
                "expected HTTP CONNECT request, got:\n{}",
                raw_req
            );
            // base64("alice:pw") == "YWxpY2U6cHc="
            assert!(
                raw_req
                    .to_ascii_lowercase()
                    .contains("proxy-authorization: basic ywxpy2u6chc="),
                "expected Proxy-Authorization header in CONNECT:\n{}",
                raw_req
            );
        }

        #[tokio::test]
        async fn connects_with_tls_to_https_proxy() {
            let _lock = env_lock().lock().await;
            let _env = EnvGuard::clear_proxy_vars();

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let proxy_addr = listener.local_addr().unwrap();
            let proxy_task = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut prefix = [0u8; 3];
                socket.read_exact(&mut prefix).await.unwrap();
                let _ = socket.shutdown().await;
                prefix
            });

            let proxy_url = format!("https://{}", proxy_addr);
            let cfg = ProxyConfig::from_optional(Some(&proxy_url)).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let _ = client.get("http://proxy-target.invalid/hello").send().await;

            let prefix = tokio::time::timeout(Duration::from_secs(2), proxy_task)
                .await
                .expect("timed out waiting for TLS handshake to HTTPS proxy")
                .unwrap();
            // TLS Handshake record starts with 0x16 (Handshake), 0x03 (TLS major version)
            assert_eq!(
                &prefix[..2],
                &[0x16, 0x03],
                "expected TLS ClientHello sent to HTTPS proxy, got {:?}",
                prefix
            );
        }

        #[tokio::test]
        async fn routes_through_socks5h_proxy_with_remote_dns_and_auth() {
            let _lock = env_lock().lock().await;
            let _env = EnvGuard::clear_proxy_vars();

            let (proxy_addr, proxy_task) = spawn_socks5_proxy(true, "via-socks5h").await;
            let proxy_url = format!("socks5h://toruser:torpass@{}", proxy_addr);
            let cfg = ProxyConfig::from_optional(Some(&proxy_url)).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let resp = client
                .get("http://remote-only.invalid/socks5h")
                .send()
                .await
                .expect("SOCKS5h request should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-socks5h");

            let observed = proxy_task.await.unwrap();
            assert_eq!(
                observed.atyp, 0x03,
                "socks5h:// must send ATYP=0x03 (domain name) for remote DNS resolution"
            );
            assert_eq!(observed.dest, "remote-only.invalid");
            assert_eq!(observed.port, 80);
            assert_eq!(
                observed.auth,
                Some(("toruser".to_string(), "torpass".to_string()))
            );
        }

        #[tokio::test]
        async fn routes_through_socks5_proxy_with_local_dns_resolution() {
            let _lock = env_lock().lock().await;
            let _env = EnvGuard::clear_proxy_vars();

            let (proxy_addr, proxy_task) = spawn_socks5_proxy(false, "via-socks5").await;
            let proxy_url = format!("socks5://{}", proxy_addr);
            let cfg = ProxyConfig::from_optional(Some(&proxy_url)).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let resp = client
                .get("http://localhost/socks5")
                .send()
                .await
                .expect("SOCKS5 request should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-socks5");

            let observed = proxy_task.await.unwrap();
            assert!(
                observed.atyp == 0x01 || observed.atyp == 0x04,
                "socks5:// must resolve DNS locally and send IPv4/IPv6 ATYP, got 0x{:02x} ({})",
                observed.atyp,
                observed.dest
            );
            assert_eq!(observed.port, 80);
        }

        #[tokio::test]
        async fn uses_all_proxy_env_var_with_socks5h_when_cli_proxy_is_none() {
            let _lock = env_lock().lock().await;
            let env = EnvGuard::clear_proxy_vars();

            let (proxy_addr, proxy_task) = spawn_socks5_proxy(false, "via-env-socks5h").await;
            env.set("ALL_PROXY", &format!("socks5h://{}", proxy_addr));

            let client = build_client(Duration::from_secs(5), &ProxyConfig::none()).unwrap();
            let resp = client
                .get("http://env-remote.invalid/test")
                .send()
                .await
                .expect("request via ALL_PROXY=socks5h:// should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-env-socks5h");

            let observed = proxy_task.await.unwrap();
            assert_eq!(observed.atyp, 0x03);
            assert_eq!(observed.dest, "env-remote.invalid");
        }

        #[tokio::test]
        async fn uses_https_proxy_env_var_when_cli_proxy_is_none() {
            let _lock = env_lock().lock().await;
            let env = EnvGuard::clear_proxy_vars();

            let (proxy_addr, proxy_task) = spawn_http_connect_proxy().await;
            env.set("HTTPS_PROXY", &format!("http://{}", proxy_addr));

            let client = build_client(Duration::from_secs(5), &ProxyConfig::none()).unwrap();
            let _ = client.get("https://env-https.invalid/test").send().await;

            let raw_req = tokio::time::timeout(Duration::from_secs(2), proxy_task)
                .await
                .expect("timed out waiting for HTTPS_PROXY CONNECT")
                .unwrap();
            assert!(
                raw_req.starts_with("CONNECT env-https.invalid:443 HTTP/1.1"),
                "expected HTTPS_PROXY CONNECT request, got:\n{}",
                raw_req
            );
        }

        #[tokio::test]
        async fn explicit_cli_proxy_overrides_env_proxy() {
            let _lock = env_lock().lock().await;
            let env = EnvGuard::clear_proxy_vars();

            let (env_proxy_addr, env_proxy_task) = spawn_http_proxy("via-env-proxy").await;
            let (cli_proxy_addr, cli_proxy_task) = spawn_http_proxy("via-cli-proxy").await;
            env.set("HTTP_PROXY", &format!("http://{}", env_proxy_addr));

            let cfg =
                ProxyConfig::from_optional(Some(&format!("http://{}", cli_proxy_addr))).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let resp = client
                .get("http://override-target.invalid/test")
                .send()
                .await
                .expect("request should route through CLI proxy");
            assert_eq!(resp.text().await.unwrap(), "via-cli-proxy");

            let _ = cli_proxy_task.await.unwrap();
            env_proxy_task.abort();
        }

        #[tokio::test]
        async fn no_proxy_env_bypasses_explicit_cli_proxy() {
            let _lock = env_lock().lock().await;
            let env = EnvGuard::clear_proxy_vars();

            // Direct origin server on 127.0.0.1
            let (origin_addr, origin_task) = spawn_http_proxy("direct-origin").await;
            // Proxy server that should NOT be used because of NO_PROXY
            let (proxy_addr, proxy_task) = spawn_http_proxy("via-proxy").await;
            env.set("NO_PROXY", "127.0.0.1");

            let cfg = ProxyConfig::from_optional(Some(&format!("http://{}", proxy_addr))).unwrap();
            let client = build_client(Duration::from_secs(5), &cfg).unwrap();

            let resp = client
                .get(format!("http://{}/bypass", origin_addr))
                .send()
                .await
                .expect("request matching NO_PROXY should bypass explicit proxy");
            assert_eq!(resp.text().await.unwrap(), "direct-origin");

            let proxied_resp = client
                .get("http://not-bypassed.invalid/proxied")
                .send()
                .await
                .expect("request not matching NO_PROXY should still use explicit proxy");
            assert_eq!(proxied_resp.text().await.unwrap(), "via-proxy");

            let _ = origin_task.await.unwrap();
            let _ = proxy_task.await.unwrap();
        }

        // Self-signed test-only CA and leaf cert (valid 2020-2120, SAN: mitm-target.invalid)
        const TEST_CA_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIBfTCCASSgAwIBAgIUXel2uVO+1PwwtU77EvVmsegGkPowCgYIKoZIzj0EAwIw
HDEaMBgGA1UEAwwRZ3BsYXktY2xpLXRlc3QtY2EwIBcNMjAwMTAxMDAwMDAwWhgP
MjEyMDAxMDEwMDAwMDBaMBwxGjAYBgNVBAMMEWdwbGF5LWNsaS10ZXN0LWNhMFkw
EwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEHTHaKFb8/UMHSVCiiAum83CppYkI/PtR
Ji+wzKDGm6rWCbgOO1qneYDbZqMYAMTmL2hUkSb6TDBHnxt5VA5FUKNCMEAwHQYD
VR0OBBYEFDlfCOKcCxvGX4dAgmgekqKYlLotMA8GA1UdEwEB/wQFMAMBAf8wDgYD
VR0PAQH/BAQDAgEGMAoGCCqGSM49BAMCA0cAMEQCIFKPT7GRZIzN0phy3JviNUj7
8OQMzaDLaqqczSdzylOeAiAHBUm4v/7egmKrett41E86lPWXOn+afVlilPnA023e
Zw==
-----END CERTIFICATE-----
";

        const TEST_LEAF_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIBlTCCATygAwIBAgIUYAUmcxcYy9ryetLjfYZDAomKD6AwCgYIKoZIzj0EAwIw
HDEaMBgGA1UEAwwRZ3BsYXktY2xpLXRlc3QtY2EwIBcNMjAwMTAxMDAwMDAwWhgP
MjEyMDAxMDEwMDAwMDBaMB4xHDAaBgNVBAMME21pdG0tdGFyZ2V0LmludmFsaWQw
WTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAARugkXp/8xSLPAt6apfUKpbR5FaJbub
0X6HzIhJOrqsnSiizUA8uzzVN40qt4dA0sQ2ma1JvWTssybJplk9hdGbo1gwVjAJ
BgNVHRMEAjAAMA4GA1UdDwEB/wQEAwIHgDATBgNVHSUEDDAKBggrBgEFBQcDATAk
BgNVHREEHTAbghNtaXRtLXRhcmdldC5pbnZhbGlkhwR/AAABMAoGCCqGSM49BAMC
A0cAMEQCIGy6PEWKqxu6rYFDyNoL3tRlBMzlxhMNmkICC9JA8zlCAiA3n+M+A2JP
eK0iIb+6pIKcrSuKM7pi75cgyAhfvCBWMw==
-----END CERTIFICATE-----
";

        const TEST_LEAF_KEY_PEM: &str = "\
-----BEGIN EC PRIVATE KEY-----
MHcCAQEEILdd1CKYh0Pd3qFtrabPM6+eErk30ZAFOdsjaRJuDh9coAoGCCqGSM49
AwEHoUQDQgAEboJF6f/MUizwLemqX1CqW0eRWiW7m9F+h8yISTq6rJ0oos1APLs8
1TeNKreHQNLENpmtSb1k7LMmyaZZPYXRmw==
-----END EC PRIVATE KEY-----
";

        async fn spawn_mitm_https_proxy(
            response_body: &'static str,
        ) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
            use rustls_pki_types::pem::PemObject;
            use rustls_pki_types::{CertificateDer, PrivateKeyDer};
            use std::sync::Arc;

            let certs: Vec<CertificateDer<'static>> =
                CertificateDer::pem_slice_iter(TEST_LEAF_PEM.as_bytes())
                    .map(|c| c.unwrap())
                    .collect();
            let key = PrivateKeyDer::from_pem_slice(TEST_LEAF_KEY_PEM.as_bytes()).unwrap();

            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let server_cfg = rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(certs, key)
                .unwrap();
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_cfg));

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let handle = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    req.starts_with("CONNECT mitm-target.invalid:443 HTTP/1.1"),
                    "expected CONNECT request, got: {}",
                    req
                );
                socket
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .await
                    .unwrap();

                let Ok(mut tls_stream) = acceptor.accept(socket).await else {
                    // Client rejected the untrusted cert during TLS handshake
                    return;
                };

                let mut http_buf = vec![0u8; 4096];
                if tls_stream.read(&mut http_buf).await.is_ok() {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        response_body.len(),
                        response_body
                    );
                    let _ = tls_stream.write_all(resp.as_bytes()).await;
                    let _ = tls_stream.shutdown().await;
                }
            });
            (addr, handle)
        }

        #[tokio::test]
        async fn mitm_https_proxy_rejected_by_default_and_accepted_with_ca_cert_or_insecure() {
            use rustls_pki_types::pem::PemObject;
            use rustls_pki_types::CertificateDer;

            let _lock = env_lock().lock().await;
            let _env = EnvGuard::clear_proxy_vars();

            let dir = tempfile::tempdir().unwrap();
            let ca_pem_path = dir.path().join("test-ca.pem");
            std::fs::write(&ca_pem_path, TEST_CA_PEM).unwrap();

            let ca_der = CertificateDer::from_pem_slice(TEST_CA_PEM.as_bytes()).unwrap();
            let ca_der_path = dir.path().join("test-ca.der");
            std::fs::write(&ca_der_path, ca_der.as_ref()).unwrap();

            // 1. Default (no custom CA, not insecure) must reject untrusted MITM CA
            let (proxy_addr, proxy_task) = spawn_mitm_https_proxy("via-mitm").await;
            let default_cfg =
                ProxyConfig::from_options(Some(&format!("http://{}", proxy_addr)), None, false)
                    .unwrap();
            let default_client = build_client(Duration::from_secs(5), &default_cfg).unwrap();
            let default_err = default_client
                .get("https://mitm-target.invalid/secret")
                .send()
                .await
                .expect_err("default client must reject untrusted MITM CA");
            assert!(
                format!("{:?}", default_err).contains("UnknownIssuer") || default_err.is_connect(),
                "expected TLS cert verification error, got: {:?}",
                default_err
            );
            let _ = proxy_task.await;

            // 2. Custom PEM --ca-cert must trust the MITM CA
            let (proxy_addr, proxy_task) = spawn_mitm_https_proxy("via-mitm-pem").await;
            let pem_cfg = ProxyConfig::from_options(
                Some(&format!("http://{}", proxy_addr)),
                Some(&ca_pem_path),
                false,
            )
            .unwrap();
            let pem_client = build_client(Duration::from_secs(5), &pem_cfg).unwrap();
            let resp = pem_client
                .get("https://mitm-target.invalid/secret")
                .send()
                .await
                .expect("request with matching PEM --ca-cert should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-mitm-pem");
            let _ = proxy_task.await;

            // 3. Custom DER --ca-cert must also trust the MITM CA
            let (proxy_addr, proxy_task) = spawn_mitm_https_proxy("via-mitm-der").await;
            let der_cfg = ProxyConfig::from_options(
                Some(&format!("http://{}", proxy_addr)),
                Some(&ca_der_path),
                false,
            )
            .unwrap();
            let der_client = build_client(Duration::from_secs(5), &der_cfg).unwrap();
            let resp = der_client
                .get("https://mitm-target.invalid/secret")
                .send()
                .await
                .expect("request with matching DER --ca-cert should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-mitm-der");
            let _ = proxy_task.await;

            // 4. --insecure (-k) must bypass TLS verification against MITM proxy
            let (proxy_addr, proxy_task) = spawn_mitm_https_proxy("via-mitm-insecure").await;
            let insecure_cfg =
                ProxyConfig::from_options(Some(&format!("http://{}", proxy_addr)), None, true)
                    .unwrap();
            let insecure_client = build_client(Duration::from_secs(5), &insecure_cfg).unwrap();
            let resp = insecure_client
                .get("https://mitm-target.invalid/secret")
                .send()
                .await
                .expect("request with --insecure should succeed");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(resp.text().await.unwrap(), "via-mitm-insecure");
            let _ = proxy_task.await;
        }
    }
}
