//! The tent's link to the cloud as **one WebSocket**, with plain HTTP behind it.
//!
//! The master agent's calls — the heartbeat, the long poll on the queue, the push, the ack — are
//! ordinary requests to ordinary routes. Over the socket they stay exactly that: each message is
//! one request, which the cloud runs through **its own router** (every route, every auth layer,
//! the same fencing by instance and epoch) and answers with one message. Nothing about who may
//! write changes; only the wire does. See `docs/RACE_DAY_SYNC.md`, *The link*.
//!
//! **HTTP stays.** A machine whose socket is down — not yet up, dropped, refused by a proxy —
//! sends the same request over HTTP, and so does one whose request got no answer on the socket.
//! That is safe because every one of these calls already is: the claim and the push are fenced
//! and idempotent, a collection handed out and never received comes again, a submission carries
//! its id. `STEEL_SYNC_SOCKET=off` keeps a machine on HTTP alone.
//!
//! A message is binary: four bytes of header length, the header as JSON (`id`, and the method,
//! path and headers of a request or the status and headers of an answer), then the body as it
//! is — a gzipped push stays gzipped, and the cloud unpacks it before dispatching.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Where the cloud listens.
pub const SOCKET_PATH: &str = "/api/machine/socket";

/// The header of a message: a request one way, its answer the other.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Frame {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// `frame` and `body` as one binary message.
pub fn encode(frame: &Frame, body: &[u8]) -> Vec<u8> {
    let header = serde_json::to_vec(frame).unwrap_or_default();
    let mut out = Vec::with_capacity(4 + header.len() + body.len());
    out.extend_from_slice(&(header.len() as u32).to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(body);
    out
}

/// A binary message back into its header and body.
pub fn decode(message: &[u8]) -> Option<(Frame, &[u8])> {
    let len = u32::from_be_bytes(message.get(..4)?.try_into().ok()?) as usize;
    let header = message.get(4..4 + len)?;
    Some((serde_json::from_slice(header).ok()?, &message[4 + len..]))
}

// ---- the cloud's end ---------------------------------------------------------------------

#[cfg(feature = "auth")]
pub use server::attach;

#[cfg(feature = "auth")]
mod server {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
    use axum::http::{HeaderValue, Request, StatusCode, header};
    use axum::response::{IntoResponse, Response};
    use tower::ServiceExt;

    /// The most requests one socket has in flight at once: a tent has a handful.
    const IN_FLIGHT: usize = 16;
    /// The largest message taken or answer given: a push of a whole race, generously.
    const LARGEST: usize = 64 * 1024 * 1024;

    /// Mounts [`SOCKET_PATH`] over `router`, which must already carry every route and the auth
    /// layers — beside MCP, last in [`crate::http::attach_auth`].
    pub fn attach(router: Router) -> Router {
        let inner = router.clone();
        router.route(
            SOCKET_PATH,
            axum::routing::get(move |upgrade: WebSocketUpgrade, request: Request<Body>| {
                let inner = inner.clone();
                async move { open(inner, upgrade, request).await }
            }),
        )
    }

    /// Only somebody signed in gets a socket: asked of the router itself, as `/api/me`.
    async fn open(inner: Router, upgrade: WebSocketUpgrade, request: Request<Body>) -> Response {
        let Some(authorization) = request.headers().get(header::AUTHORIZATION).cloned() else {
            return (StatusCode::UNAUTHORIZED, "sign in first").into_response();
        };
        let Ok(me) = Request::get(crate::api::ME_PATH).header(header::AUTHORIZATION, authorization).body(Body::empty()) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let Ok(answer) = inner.clone().oneshot(me).await;
        if !answer.status().is_success() {
            return (answer.status(), "not signed in").into_response();
        }
        upgrade.max_message_size(LARGEST).on_upgrade(move |socket| serve(inner, socket))
    }

    /// Answers the socket's requests, several at once, until it closes.
    async fn serve(inner: Router, socket: WebSocket) {
        use futures_util::{SinkExt, StreamExt};
        let (mut sink, mut stream) = socket.split();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Message>(64);
        let writer = tokio::spawn(async move {
            while let Some(message) = rx.recv().await {
                if sink.send(message).await.is_err() {
                    break;
                }
            }
        });
        let limit = Arc::new(tokio::sync::Semaphore::new(IN_FLIGHT));
        while let Some(Ok(message)) = stream.next().await {
            let Message::Binary(bytes) = message else {
                if matches!(message, Message::Close(_)) {
                    break;
                }
                continue;
            };
            let Ok(permit) = limit.clone().acquire_owned().await else { break };
            let (inner, tx) = (inner.clone(), tx.clone());
            tokio::spawn(async move {
                let answer = answer(inner, &bytes).await;
                let _ = tx.send(Message::Binary(answer.into())).await;
                drop(permit);
            });
        }
        drop(tx);
        let _ = writer.await;
    }

    /// One request from the socket, run through the router; its answer as a message.
    async fn answer(inner: Router, message: &[u8]) -> Vec<u8> {
        let Some((frame, body)) = decode(message) else {
            return encode(&Frame { id: 0, method: None, path: None, status: Some(400), headers: vec![] }, b"unreadable message");
        };
        let reply = |status: u16, headers: Vec<(String, String)>, body: &[u8]| {
            encode(&Frame { id: frame.id, method: None, path: None, status: Some(status), headers }, body)
        };
        let mut builder = Request::builder()
            .method(frame.method.as_deref().unwrap_or("GET"))
            .uri(frame.path.as_deref().unwrap_or("/"));
        let mut body = body.to_vec();
        for (name, value) in &frame.headers {
            // A gzipped push is unpacked here: the router's own decompression sits at the
            // serving edge, outside it.
            if name.eq_ignore_ascii_case("content-encoding") && value.eq_ignore_ascii_case("gzip") {
                use std::io::Read as _;
                let mut plain = Vec::new();
                if flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut plain).is_err() {
                    return reply(400, vec![], b"the body is not gzip");
                }
                body = plain;
                continue;
            }
            if let Ok(value) = HeaderValue::from_str(value) {
                builder = builder.header(name.as_str(), value);
            }
        }
        let Ok(request) = builder.body(Body::from(body)) else {
            return reply(400, vec![], b"that request could not be made");
        };
        let Ok(response) = inner.oneshot(request).await;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_owned(), v.to_owned())))
            .collect();
        let bytes = axum::body::to_bytes(response.into_body(), LARGEST).await.unwrap_or_default();
        reply(status, headers, &bytes)
    }
}

// ---- the tent's end ----------------------------------------------------------------------

/// One machine's socket to one cloud, kept open and reopened. Requests go over it while it is
/// up ([`Tunnel::send`]); `None` from `send` is the caller's cue to use HTTP.
pub struct Tunnel {
    outgoing: tokio::sync::mpsc::Sender<Vec<u8>>,
    waiting: Arc<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<Vec<u8>>>>>,
    up: Arc<AtomicBool>,
    next: AtomicU64,
}

/// An answer from the socket.
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// The machine's one socket to the cloud at `base_url`, opened on first use and shared by every
/// race it runs. `None` where `STEEL_SYNC_SOCKET=off`, or outside a running Tokio runtime.
#[cfg(feature = "auth")]
pub fn shared(base_url: &str, token: Arc<dyn Fn() -> Option<String> + Send + Sync>) -> Option<Arc<Tunnel>> {
    static OPEN: std::sync::OnceLock<Mutex<HashMap<String, Arc<Tunnel>>>> = std::sync::OnceLock::new();
    if std::env::var("STEEL_SYNC_SOCKET").is_ok_and(|v| v.eq_ignore_ascii_case("off")) || tokio::runtime::Handle::try_current().is_err() {
        return None;
    }
    let mut open = OPEN.get_or_init(Mutex::default).lock().unwrap();
    Some(open.entry(base_url.to_owned()).or_insert_with(|| Tunnel::open(base_url, token)).clone())
}

impl Tunnel {
    /// Opens the socket to the cloud at `base_url` and keeps it open; `token` is asked afresh
    /// on every (re)connection.
    #[cfg(feature = "auth")]
    pub fn open(base_url: &str, token: Arc<dyn Fn() -> Option<String> + Send + Sync>) -> Arc<Self> {
        let url = format!(
            "{}{SOCKET_PATH}",
            base_url.trim_end_matches('/').replacen("https://", "wss://", 1).replacen("http://", "ws://", 1)
        );
        let (outgoing, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
        let tunnel = Arc::new(Self { outgoing, waiting: Arc::default(), up: Arc::default(), next: AtomicU64::new(1) });
        let (waiting, up) = (tunnel.waiting.clone(), tunnel.up.clone());
        tokio::spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;
            let mut backoff = Duration::from_secs(1);
            loop {
                match crate::http_client::websocket(&url, token().as_deref()).await {
                    Ok(socket) => {
                        tracing::info!("the link to the cloud is a WebSocket now");
                        backoff = Duration::from_secs(1);
                        up.store(true, Ordering::SeqCst);
                        let (mut sink, mut stream) = socket.split();
                        let mut ping = tokio::time::interval(Duration::from_secs(20));
                        // The debug throttle changing means reconnecting, through its relay or
                        // past it (`throttle.rs`).
                        let mut throttle = crate::throttle::changes();
                        throttle.mark_unchanged();
                        loop {
                            tokio::select! {
                                _ = throttle.changed() => break,
                                out = rx.recv() => match out {
                                    Some(bytes) => if sink.send(Message::Binary(bytes.into())).await.is_err() { break },
                                    None => return,
                                },
                                _ = ping.tick() => if sink.send(Message::Ping(Vec::new().into())).await.is_err() { break },
                                inbound = stream.next() => match inbound {
                                    Some(Ok(Message::Binary(bytes))) => {
                                        if let Some((frame, _)) = decode(&bytes)
                                            && let Some(reply) = waiting.lock().unwrap().remove(&frame.id)
                                        {
                                            let _ = reply.send(bytes.to_vec());
                                        }
                                    }
                                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                                    Some(Ok(_)) => {}
                                },
                            }
                        }
                        up.store(false, Ordering::SeqCst);
                        // Whatever was in flight is answered by HTTP instead.
                        waiting.lock().unwrap().clear();
                        tracing::info!("the WebSocket to the cloud closed; HTTP until it is back");
                    }
                    Err(e) => tracing::debug!("no WebSocket to the cloud yet: {e:#}"),
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        });
        tunnel
    }

    /// Whether the socket is up.
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::SeqCst)
    }

    /// Sends one request over the socket and waits up to `timeout` for its answer. `None` when
    /// the socket is down or no answer came — send it over HTTP.
    pub async fn send(&self, method: &str, path: &str, headers: Vec<(String, String)>, body: Vec<u8>, timeout: Duration) -> Option<Answer> {
        if !self.is_up() {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.waiting.lock().unwrap().insert(id, reply);
        let frame = Frame { id, method: Some(method.to_owned()), path: Some(path.to_owned()), status: None, headers };
        if self.outgoing.send(encode(&frame, &body)).await.is_err() {
            self.waiting.lock().unwrap().remove(&id);
            return None;
        }
        let bytes = match tokio::time::timeout(timeout, answer).await {
            Ok(Ok(bytes)) => bytes,
            _ => {
                self.waiting.lock().unwrap().remove(&id);
                return None;
            }
        };
        let (frame, body) = decode(&bytes)?;
        tracing::debug!(method, path, status = frame.status, "answered over the socket");
        Some(Answer { status: frame.status?, headers: frame.headers, body: body.to_vec() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_its_header_and_its_body() {
        let frame = Frame { id: 7, method: Some("POST".into()), path: Some("/api/events/x/master/sync".into()), status: None, headers: vec![("content-encoding".into(), "gzip".into())] };
        let message = encode(&frame, b"\x1f\x8bbody");
        let (back, body) = decode(&message).unwrap();
        assert_eq!(back, frame);
        assert_eq!(body, b"\x1f\x8bbody");
        assert!(decode(&message[..3]).is_none());
    }
}
