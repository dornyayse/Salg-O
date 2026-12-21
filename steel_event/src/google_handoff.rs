//! Carrying an authorization code from the system browser into the app: `/api/auth/google/…`.
//!
//! **Mounted by steel_app only**, and never by steel_online — where "loopback" means another
//! process in the same container rather than a person at the machine.
//!
//! # The gap this bridges
//!
//! Google sign-in has to happen in the system browser (see [`google_oauth`](crate::google_oauth)),
//! and the browser is a **different process** from the app. It ends up on
//! `http://localhost:1421/auth/callback` holding the authorization code — which is the app's
//! own server, so the page it is served is the app's frontend, but the *window* is Chrome's
//! and shares nothing with the app's webview. No storage, no session, no way to hand a value
//! across.
//!
//! What both sides do share is this server. So the browser posts the code here and the app's
//! window collects it. That is the whole of this module.
//!
//! # Why this is safe to have unauthenticated
//!
//! It has to be: nobody is signed in yet, which is the point of the exercise. Four things
//! bound it instead, and the first is the one that matters.
//!
//! * **Loopback only**, by peer address — the same rule and the same reasoning as
//!   [`local_operator`](crate::local_operator). A machine on the venue's wifi cannot reach
//!   it, so a code cannot be pushed in from the network.
//! * **A code alone is worthless.** Spending it needs the PKCE verifier, which never leaves
//!   the app's window. Something that plants a code here achieves nothing except that the
//!   real sign-in fails.
//! * **The app checks `state`.** It only accepts a handoff carrying the value it generated,
//!   so a code from somebody else's sign-in is discarded rather than adopted.
//! * **One slot, once, briefly.** Collecting takes the value away, and anything older than
//!   [`GOOGLE_HANDOFF_TTL`] is gone — a code left behind by an abandoned sign-in is not
//!   waiting for the next one.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::http_error::{ApiError, ApiResult};

/// Where the browser posts and the window collects.
pub const GOOGLE_HANDOFF_PATH: &str = "/api/auth/google/handoff";

/// How long a code waits to be collected.
///
/// Short: the app is polling for it within a second of the browser landing, and Google's own
/// codes expire in minutes anyway. What this really bounds is how long an abandoned sign-in
/// leaves something behind.
pub const GOOGLE_HANDOFF_TTL: Duration = Duration::from_secs(120);

/// What the browser hands over. Also what the window collects.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleHandoff {
    /// The value the app generated and put in the authorization URL, so it can tell its own
    /// sign-in from anybody else's.
    pub state: String,
    /// Google's authorization code — useless without the verifier the app kept.
    pub code: String,
}

/// The one slot, and the moment it was filled. One per kind of handoff.
pub struct HandoffSlot<T = GoogleHandoff> {
    held: Mutex<Option<(T, Instant)>>,
}

impl<T> Default for HandoffSlot<T> {
    fn default() -> Self {
        Self { held: Mutex::new(None) }
    }
}

impl<T> HandoffSlot<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Put a code in, replacing whatever was there.
    ///
    /// Replacing rather than refusing: the thing most likely to be in the slot already is an
    /// earlier attempt by the same person, and making them wait out a stale one would be the
    /// server being precious about its own bookkeeping.
    fn fill(&self, handoff: T) {
        if let Ok(mut held) = self.held.lock() {
            *held = Some((handoff, Instant::now()));
        }
    }

    /// Take the code, if there is a fresh one. Leaves the slot empty either way.
    fn take(&self) -> Option<T> {
        let mut held = self.held.lock().ok()?;
        let (handoff, at) = held.take()?;
        (at.elapsed() <= GOOGLE_HANDOFF_TTL).then_some(handoff)
    }
}

/// Adds `POST` and `GET {GOOGLE_HANDOFF_PATH}`. Mount **before** `attach_auth`.
pub fn attach_google_handoff(router: Router, slot: Arc<HandoffSlot<GoogleHandoff>>) -> Router {
    router.merge(
        Router::new()
            .route(GOOGLE_HANDOFF_PATH, post(hand_over).get(collect))
            .with_state(slot),
    )
}

/// Where the desktop app's sign-in comes back: `GOOGLE_DESKTOP_SIGN_IN_PATH` on the deployment
/// signed somebody in with Google and sent the browser to this machine's
/// `/auth/desktop-callback`, which posts the result here for the window to collect.
///
/// Its own route and slot rather than a second shape on [`GOOGLE_HANDOFF_PATH`], which the
/// Android app's browser fallback uses: the desktop's flow can change without touching it.
/// Mounted by the desktop app only.
pub const GOOGLE_DESKTOP_HANDOFF_PATH: &str = "/api/auth/google/desktop-handoff";

/// What the deployment's page hands the app's window: Google's ID token, which the window
/// gives Firebase (`signInWithCredential`), or — for a provider whose token cannot be replayed,
/// Apple's — a Firebase custom token minted for the person who just signed in there
/// (`handoff_token`, `signInWithCustomToken`). Either is worth an identity, so the same four
/// bounds as a code apply, `state` above all — a token planted here signs nobody in unless it
/// carries the value this window generated.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopHandoff {
    pub state: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_token: Option<String>,
}

/// Adds `POST` and `GET {GOOGLE_DESKTOP_HANDOFF_PATH}`. Mount **before** `attach_auth`.
pub fn attach_google_desktop_handoff(router: Router, slot: Arc<HandoffSlot<DesktopHandoff>>) -> Router {
    router.merge(
        Router::new()
            .route(GOOGLE_DESKTOP_HANDOFF_PATH, post(hand_over_desktop).get(collect_desktop))
            .with_state(slot),
    )
}

async fn hand_over_desktop(
    State(slot): State<Arc<HandoffSlot<DesktopHandoff>>>,
    request: axum::extract::Request,
) -> ApiResult<Json<serde_json::Value>> {
    if !from_this_machine(request.extensions()) {
        return Err(ApiError::NotFound);
    }
    let bytes = axum::body::to_bytes(request.into_body(), 16 * 1024)
        .await
        .map_err(|_| ApiError::BadRequest("that is not a handoff".into()))?;
    let handoff: DesktopHandoff = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::BadRequest(format!("that is not a handoff: {e}")))?;
    let carried = !handoff.id_token.trim().is_empty() || handoff.custom_token.as_deref().is_some_and(|t| !t.trim().is_empty());
    if handoff.state.trim().is_empty() || !carried {
        return Err(ApiError::BadRequest("a handoff needs both a state and a token".into()));
    }
    slot.fill(handoff);
    tracing::info!("a sign-in was handed to this machine's window by a browser");
    Ok(Json(serde_json::json!({ "held": true })))
}

async fn collect_desktop(
    State(slot): State<Arc<HandoffSlot<DesktopHandoff>>>,
    request: axum::extract::Request,
) -> ApiResult<Json<Option<DesktopHandoff>>> {
    if !from_this_machine(request.extensions()) {
        return Err(ApiError::NotFound);
    }
    Ok(Json(slot.take()))
}

/// Reads the peer address, which a client cannot set.
///
/// A `Host` or `Origin` header is the obvious thing to look at and exactly the wrong one:
/// anybody on the venue's wifi can send whichever they like. Absent connection info is "not
/// this machine" — a server started without it should refuse rather than guess.
fn from_this_machine(headers: &axum::http::Extensions) -> bool {
    headers
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|info| info.0.ip().is_loopback())
}

/// `POST` — the browser, having been redirected back, hands the code to the app.
async fn hand_over(
    State(slot): State<Arc<HandoffSlot<GoogleHandoff>>>,
    request: axum::extract::Request,
) -> ApiResult<Json<serde_json::Value>> {
    if !from_this_machine(request.extensions()) {
        // Not advertised as forbidden: a route that only exists for the machine itself should
        // not tell the network it is there.
        return Err(ApiError::NotFound);
    }
    let bytes = axum::body::to_bytes(request.into_body(), 8 * 1024)
        .await
        .map_err(|_| ApiError::BadRequest("that is not a handoff".into()))?;
    let handoff: GoogleHandoff = serde_json::from_slice(&bytes)
        .map_err(|e| ApiError::BadRequest(format!("that is not a handoff: {e}")))?;
    if handoff.state.trim().is_empty() || handoff.code.trim().is_empty() {
        return Err(ApiError::BadRequest("a handoff needs both a state and a code".into()));
    }
    slot.fill(handoff);
    tracing::info!("a Google authorization code was handed to this machine by a browser");
    Ok(Json(serde_json::json!({ "held": true })))
}

/// `GET` — the app's window collects it, once.
async fn collect(
    State(slot): State<Arc<HandoffSlot<GoogleHandoff>>>,
    request: axum::extract::Request,
) -> ApiResult<Json<Option<GoogleHandoff>>> {
    if !from_this_machine(request.extensions()) {
        return Err(ApiError::NotFound);
    }
    Ok(Json(slot.take()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    /// Builds the router with a peer address, since that is what the check reads.
    fn app(slot: Arc<HandoffSlot>) -> Router {
        attach_google_handoff(Router::new(), slot)
    }

    fn with_peer(mut req: Request<Body>, ip: &str) -> Request<Body> {
        let addr: std::net::SocketAddr = format!("{ip}:5000").parse().unwrap();
        req.extensions_mut().insert(axum::extract::ConnectInfo(addr));
        req
    }

    async fn post(slot: &Arc<HandoffSlot>, ip: &str, body: serde_json::Value) -> StatusCode {
        let req = with_peer(
            Request::builder()
                .method("POST")
                .uri(GOOGLE_HANDOFF_PATH)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
            ip,
        );
        app(slot.clone()).oneshot(req).await.unwrap().status()
    }

    async fn get(slot: &Arc<HandoffSlot>, ip: &str) -> (StatusCode, String) {
        let req = with_peer(
            Request::builder().uri(GOOGLE_HANDOFF_PATH).body(Body::empty()).unwrap(),
            ip,
        );
        let res = app(slot.clone()).oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The desktop's own slot: a token crosses once, only from this machine, only with a state.
    #[tokio::test]
    async fn a_desktop_token_crosses_once_from_this_machine_only() {
        let slot = Arc::new(HandoffSlot::<DesktopHandoff>::new());
        let send = |ip: &str, body: serde_json::Value| {
            let slot = slot.clone();
            let req = with_peer(
                Request::builder()
                    .method("POST")
                    .uri(GOOGLE_DESKTOP_HANDOFF_PATH)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
                ip,
            );
            async move { attach_google_desktop_handoff(Router::new(), slot).oneshot(req).await.unwrap().status() }
        };
        let take = |ip: &str| {
            let slot = slot.clone();
            let req = with_peer(Request::builder().uri(GOOGLE_DESKTOP_HANDOFF_PATH).body(Body::empty()).unwrap(), ip);
            async move {
                let res = attach_google_desktop_handoff(Router::new(), slot).oneshot(req).await.unwrap();
                let status = res.status();
                let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
                (status, String::from_utf8_lossy(&bytes).into_owned())
            }
        };
        let token = serde_json::json!({ "state": "st4te", "id_token": "eyJ.token" });
        assert_eq!(send("192.168.1.20", token.clone()).await, StatusCode::NOT_FOUND, "not from the network");
        assert_eq!(send("127.0.0.1", serde_json::json!({ "state": "", "id_token": "x" })).await, StatusCode::BAD_REQUEST);
        assert_eq!(send("127.0.0.1", token).await, StatusCode::OK);
        assert_eq!(take("192.168.1.20").await.0, StatusCode::NOT_FOUND);
        let (status, held) = take("127.0.0.1").await;
        assert_eq!(status, StatusCode::OK);
        assert!(held.contains("eyJ.token"), "{held}");
        assert_eq!(take("127.0.0.1").await.1, "null", "taken once");
    }

    /// The ordinary journey: a browser on this machine hands a code over, the window takes it.
    #[tokio::test]
    async fn a_code_crosses_from_the_browser_to_the_window() {
        let slot = Arc::new(HandoffSlot::new());
        let body = serde_json::json!({ "state": "st4te", "code": "4/code" });
        assert_eq!(post(&slot, "127.0.0.1", body).await, StatusCode::OK);

        let (status, held) = get(&slot, "127.0.0.1").await;
        assert_eq!(status, StatusCode::OK);
        assert!(held.contains("4/code"), "{held}");

        // Once. A second collection finds nothing, so a code cannot be replayed into a later
        // sign-in by anything that reads this route.
        let (status, empty) = get(&slot, "127.0.0.1").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(empty, "null");
    }

    /// Not from the network. This is the check the whole design rests on.
    #[tokio::test]
    async fn the_venues_wifi_can_neither_hand_over_nor_collect() {
        let slot = Arc::new(HandoffSlot::new());
        slot.fill(GoogleHandoff { state: "st4te".into(), code: "4/code".into() });

        let body = serde_json::json!({ "state": "theirs", "code": "4/theirs" });
        assert_eq!(post(&slot, "192.168.1.9", body).await, StatusCode::NOT_FOUND);
        let (status, _) = get(&slot, "192.168.1.9").await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // And what was there is untouched, so a refused attempt cannot even clear the slot.
        let (_, held) = get(&slot, "127.0.0.1").await;
        assert!(held.contains("4/code"), "{held}");
    }

    /// A server started without connection info refuses rather than guessing.
    #[tokio::test]
    async fn no_peer_address_is_not_this_machine() {
        let slot = Arc::new(HandoffSlot::new());
        let res = app(slot)
            .oneshot(Request::builder().uri(GOOGLE_HANDOFF_PATH).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    /// Both halves or nothing: a handoff with no state is one the app could not check.
    #[tokio::test]
    async fn a_handoff_needs_both_halves() {
        let slot = Arc::new(HandoffSlot::new());
        for body in [
            serde_json::json!({ "state": "", "code": "4/code" }),
            serde_json::json!({ "state": "st4te", "code": "" }),
        ] {
            assert_eq!(post(&slot, "127.0.0.1", body).await, StatusCode::BAD_REQUEST);
        }
    }
}
