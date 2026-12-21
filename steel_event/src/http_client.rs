//! The one HTTPS client this crate makes, and the roots it trusts.
//!
//! `reqwest::Client::new()` looks like it has no configuration in it. It has one, and it is the
//! most important one: **which certificates to believe**. Left alone, reqwest 0.13 answers with
//! `rustls-platform-verifier` — ask the operating system — which is a good default on the three
//! desktops and a **panic** on Android, whose trust store is behind the JVM and which needs a
//! JNI context nothing in a Tauri mobile build hands it. That panic cost a release; the story is
//! in `docs/HISTORY.md`.
//!
//! **So the roots are compiled in** (`webpki-roots`, Mozilla's set) and the platform is not
//! asked: the same answer on a phone, a venue laptop and a container. The cost, stated: a
//! certificate trusted **only** because somebody installed a CA into the operating system — a
//! corporate middlebox, a private CA on every device — is not trusted here. Nothing steel
//! reaches is in that position, the deployment and `venue_cert`'s names being Let's Encrypt. A
//! self-signed venue certificate (`STEEL_TLS_SELF_SIGNED`) is trusted by neither this nor the
//! platform verifier, so it is not a regression.
//!
//! Note the trap: reqwest's `rustls` feature links the platform verifier whatever else is
//! asked for (its old `webpki-roots` feature, gone since 0.13.2, only made Mozilla's roots
//! *available*). It is used unless reqwest is handed a TLS configuration outright, which is what
//! [`builder`] does, from this crate's own `webpki-roots`.
//!
//! **Everything goes through here.** Fifteen call sites each built their own client, and every
//! one was a separate chance to get this wrong on a platform nobody was testing.
//! `no_client_is_built_outside_this_module` fails the build rather than the phone.

use std::sync::{Arc, OnceLock};

/// The TLS configuration every client in this crate shares.
///
/// Built once. Parsing the root set and building a `ClientConfig` is not free, and the
/// agents here build clients on paths that run every few seconds.
fn tls() -> rustls::ClientConfig {
    static CONFIG: OnceLock<rustls::ClientConfig> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            // Whatever the process was already using, so this does not quietly become a
            // second cryptographic backend beside reqwest's own. `aws_lc_rs` is the
            // fallback because it is what reqwest installs when nothing else has.
            let provider = rustls::crypto::CryptoProvider::get_default()
                .cloned()
                .unwrap_or_else(|| Arc::new(rustls::crypto::aws_lc_rs::default_provider()));

            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };

            let mut config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("the safe default protocol versions are always supported")
                .with_root_certificates(roots)
                .with_no_client_auth();
            // **HTTP/2 where the server offers it**, HTTP/1.1 where not. Reqwest negotiates
            // this itself only on a configuration it built: one handed to it is used as it is,
            // so without this line it spoke 1.1 to a deployment that serves 2. On 2, the
            // agent's waiting "anything for me?" and its push share one connection — one TLS
            // handshake after a dropped uplink instead of one per request in flight.
            config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
            config
        })
        .clone()
}

/// A client builder with this crate's roots already on it.
///
/// For the callers that need to say something more — a timeout, a redirect policy. Anything
/// set here is kept; only the TLS configuration is decided for them.
pub fn builder() -> reqwest::ClientBuilder {
    // Which version is asking, on every request (`crate::compat`).
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(crate::compat::VERSION_HEADER, reqwest::header::HeaderValue::from_static(env!("CARGO_PKG_VERSION")));
    let builder = reqwest::Client::builder()
        .default_headers(headers)
        .use_preconfigured_tls(tls())
        .proxy(reqwest::Proxy::custom(crate::throttle::proxy_for));
    // Naming a proxy turns off reqwest's own reading of `HTTPS_PROXY` and friends, so they are
    // read here instead, behind the throttle.
    environment_proxies(builder)
}

/// `HTTPS_PROXY`, `HTTP_PROXY` and `ALL_PROXY` (either case) with `NO_PROXY`, as reqwest reads
/// them when no proxy is named.
fn environment_proxies(mut builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let read = |name: &str| {
        std::env::var(name)
            .or_else(|_| std::env::var(name.to_lowercase()))
            .ok()
            .filter(|v| !v.is_empty())
    };
    type Make = fn(String) -> reqwest::Result<reqwest::Proxy>;
    let named: [(&str, Make); 3] = [
        ("HTTPS_PROXY", reqwest::Proxy::https),
        ("HTTP_PROXY", reqwest::Proxy::http),
        ("ALL_PROXY", reqwest::Proxy::all),
    ];
    for (name, make) in named {
        if let Some(Ok(proxy)) = read(name).map(make) {
            builder = builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_env()));
        }
    }
    builder
}

/// The ordinary client: this crate's roots and reqwest's defaults for everything else.
///
/// Panics if it cannot be built, exactly as `reqwest::Client::new()` does — a process that
/// cannot make an HTTPS client cannot reach its deployment, and failing at the first request
/// instead is how the Android bug stayed hidden.
///
/// **One, shared**, and rebuilt when the debug throttle changes (`throttle.rs`), so that no pooled
/// connection made under the old setting carries on under the new one. Which is also why a
/// long-lived struct asks for this at each request rather than keeping a client of its own.
pub fn client() -> reqwest::Client {
    static HELD: std::sync::Mutex<Option<(u64, reqwest::Client)>> = std::sync::Mutex::new(None);
    let generation = crate::throttle::generation();
    let mut held = HELD.lock().unwrap();
    match held.as_ref() {
        Some((made, client)) if *made == generation => client.clone(),
        _ => {
            let client = builder().build().expect("an HTTPS client with compiled-in roots is always buildable");
            *held = Some((generation, client.clone()));
            client
        }
    }
}

/// A WebSocket to `url` (`ws://` or `wss://`), signed in with `token` — the tent's link to the
/// cloud (`machine_socket.rs`).
///
/// Here rather than beside its caller for the reason this module exists: on the same compiled-in
/// roots as every other client, never the platform's. HTTP/1.1 only in the handshake, since a
/// WebSocket is an HTTP/1.1 upgrade and a server that picked `h2` would refuse it.
pub async fn websocket(
    url: &str,
    token: Option<&str>,
) -> anyhow::Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut request = url.into_client_request()?;
    if let Some(token) = token {
        request.headers_mut().insert(reqwest::header::AUTHORIZATION, format!("Bearer {token}").parse()?);
    }
    let mut config = tls();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let connector = tokio_tungstenite::Connector::Rustls(Arc::new(config));
    // No proxy setting reaches a WebSocket, so the debug throttle's relay is dialled here.
    let host = request.uri().host().unwrap_or_default().to_owned();
    let secure = request.uri().scheme_str() == Some("wss");
    let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
    if let Some(stream) = crate::throttle::connect_through(&host, port).await? {
        let (socket, _) = tokio_tungstenite::client_async_tls_with_config(request, stream, None, Some(connector)).await?;
        return Ok(socket);
    }
    let (stream, _) = tokio_tungstenite::connect_async_tls_with_config(request, None, false, Some(connector)).await?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    /// The compiled-in roots actually verify a real certificate.
    ///
    /// `#[ignore]` because it needs the internet, like the other live tests here. It is
    /// worth having because the failure it catches is not a compile error: swapping the
    /// verifier out is exactly the kind of change that builds cleanly and then trusts
    /// nothing, and the first thing to notice would be a machine that cannot sign in.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn the_compiled_in_roots_verify_a_real_certificate() {
        let response = super::client()
            .get("https://securetoken.google.com/")
            .send()
            .await
            .expect("the TLS handshake should succeed on compiled-in roots");
        // Any answer at all means the certificate was accepted; the status is Google's
        // business, not this test's.
        assert!(response.status().as_u16() > 0);
    }

    /// **The deployment is spoken to over HTTP/2**, which it serves: a preconfigured TLS
    /// setup that forgot to offer `h2` builds, works, and quietly speaks 1.1.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn the_deployment_is_reached_over_http2() {
        let response = super::client().get("https://salg-o.hu/api/version").send().await.unwrap();
        assert_eq!(response.version(), reqwest::Version::HTTP_2);
    }

    #[test]
    fn http2_is_offered_before_http1() {
        assert_eq!(super::tls().alpn_protocols, vec![b"h2".to_vec(), b"http/1.1".to_vec()]);
    }

    /// Every client in this crate has to come from this module, or the platform verifier is
    /// back — on one code path, on one platform, found at a venue.
    ///
    /// Reading the sources rather than the compiled crate because the mistake is textual:
    /// somebody writes the obvious thing, it compiles everywhere, and it panics only on a
    /// phone. `http_client.rs` itself is the one file allowed to say it.
    #[test]
    fn no_client_is_built_outside_this_module() {
        let mut offenders = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                if path.file_name().is_some_and(|f| f == "http_client.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (n, line) in text.lines().enumerate() {
                    // The test's own mention of the pattern would otherwise match it.
                    if line.contains("reqwest::Client::new()")
                        || line.contains("reqwest::Client::builder()")
                    {
                        offenders.push(format!("{}:{}", path.display(), n + 1));
                    }
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "these build a reqwest client directly, which on Android means the \
             platform verifier and a panic — use `http_client::client()` or \
             `http_client::builder()`:\n  {}",
            offenders.join("\n  ")
        );
    }
}
