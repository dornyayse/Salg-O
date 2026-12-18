//! The routes behind pairing.
//!
//! Mounted by **steel_online only**, and only when a service-account key is configured —
//! which, like [`crate::venue_http`], is the security boundary of the whole feature and is
//! a mounting decision rather than a check inside a handler. A check can be got wrong by a
//! later edit; a route that was never mounted cannot be reached at all. Here it matters
//! more than usual: mounting these on a venue machine would mean putting a key that can
//! mint a session for **any account in the project** on a laptop that lives in a car boot.
//!
//! See [`crate::pairing`] for the exchange and what each half of it stops.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::auth::AuthUser;
use crate::http_error::{ApiError, ApiResult};
use crate::pairing::{DeviceDescription, PairingRequest, PairingState, PairingStarted, Pairings};

/// Where the exchange lives.
pub const PAIRING_PATH: &str = "/api/auth/pairing";

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the other routers.
///
/// Taking the store by value rather than reading configuration here is what keeps the
/// boundary a mounting decision: a caller with no key cannot call this at all.
pub fn attach_pairing(router: Router, pairings: Pairings) -> Router {
    let routes = Router::new()
        // No token: this is what a device with no session asks first.
        .route(PAIRING_PATH, post(start))
        // No token either, and it is the only step that hands anything over — guarded by
        // the secret the device made, which nobody else has.
        .route(&format!("{PAIRING_PATH}/{{code}}"), get(collect))
        // These two need a signed-in caller, because whose account is being handed over is
        // read from the token and never from the body.
        .route(&format!("{PAIRING_PATH}/{{code}}/request"), get(describe))
        .route(&format!("{PAIRING_PATH}/approve"), post(approve))
        .with_state(pairings);
    router.merge(routes)
}

#[derive(Debug, Deserialize)]
pub struct StartRequest {
    /// SHA-256 of the secret the device just made, hex. The secret itself must not be here
    /// and the server would have no use for it.
    pub verifier_hash: String,
    #[serde(default)]
    pub device: DeviceDescription,
}

#[derive(Debug, Deserialize)]
pub struct ApproveRequest {
    pub code: String,
}

/// Whether this deployment does pairing at all, for a client deciding what to offer.
#[derive(Debug, Serialize)]
pub struct PairingOffered {
    pub available: bool,
    pub expires_in_seconds: i64,
}

async fn start(
    State(pairings): State<Pairings>,
    Json(body): Json<StartRequest>,
) -> ApiResult<Json<PairingStarted>> {
    let started = pairings
        .start(&body.verifier_hash, body.device)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(Json(started))
}

/// What the approval page shows before anybody presses anything.
///
/// Behind a token so a stranger cannot walk the code space to find out which codes are
/// live — and a wrong code counts as a guess here exactly as it does when approving, so
/// this is not the cheaper way to do the same search.
async fn describe(
    State(pairings): State<Pairings>,
    _user: AuthUser,
    Path(code): Path<String>,
) -> ApiResult<Json<PairingRequest>> {
    match pairings.describe(&code).await? {
        Some(request) => Ok(Json(request)),
        None => Err(ApiError::NotFound),
    }
}

/// Hand this caller's account to whoever is holding the code.
///
/// The uid comes from the verified token on the request. A body that could name a uid would
/// be a route for giving away somebody else's account.
async fn approve(
    State(pairings): State<Pairings>,
    user: AuthUser,
    Json(body): Json<ApproveRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    pairings
        .approve(&body.code, &user.0.sub)
        .await
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    Ok(Json(serde_json::json!({ "approved": true })))
}

/// The device asking whether it may come in yet.
///
/// The secret travels in a header rather than in the path, so it stays out of access logs,
/// proxy logs and browser history — all three of which keep URLs and none of which should
/// hold the one thing that makes a code worth having.
async fn collect(
    State(pairings): State<Pairings>,
    Path(code): Path<String>,
    headers: axum::http::HeaderMap,
) -> ApiResult<Json<PairingState>> {
    let verifier = headers
        .get(VERIFIER_HEADER)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::BadRequest(format!("{VERIFIER_HEADER} is required")))?;
    Ok(Json(pairings.collect(&code, verifier).await?))
}

/// Where the device presents the secret it made at the start.
pub const VERIFIER_HEADER: &str = "x-steel-pairing-verifier";

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    async fn a_server() -> (Router, Pairings) {
        let dir = tempfile::tempdir().unwrap();
        let core = steel_core::Core::open(dir.path().join("t.redb")).unwrap();
        std::mem::forget(dir);
        let pairings = Pairings::new(core, crate::custom_token::tests_support::a_key());
        (attach_pairing(Router::new(), pairings.clone()), pairings)
    }

    async fn body_of(response: axum::response::Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    }

    /// The two routes that take no token, and what each of them will not do without one.
    #[tokio::test]
    async fn a_device_with_nothing_can_start_and_ask() {
        let (router, _) = a_server().await;
        let hash = crate::pairing::hash_of("a-secret");

        let response = router
            .clone()
            .oneshot(
                Request::post(PAIRING_PATH)
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({ "verifier_hash": hash }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let started = body_of(response).await;
        let code = started["code"].as_str().unwrap().to_string();

        // Asking is allowed with no token; the answer is that nobody has approved it.
        let response = router
            .clone()
            .oneshot(
                Request::get(format!("{PAIRING_PATH}/{code}"))
                    .header(VERIFIER_HEADER, "a-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_of(response).await["state"], "waiting");
    }

    /// Collecting without the secret is refused before anything else is considered.
    #[tokio::test]
    async fn the_secret_is_required_to_collect() {
        let (router, pairings) = a_server().await;
        let started = pairings
            .start(&crate::pairing::hash_of("a-secret"), DeviceDescription::default())
            .await
            .unwrap();
        pairings.approve(&started.code, "user-1").await.unwrap();

        let response = router
            .clone()
            .oneshot(
                Request::get(format!("{PAIRING_PATH}/{}", started.code))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        // And with the wrong one, the pairing is simply not there as far as they know.
        let response = router
            .oneshot(
                Request::get(format!("{PAIRING_PATH}/{}", started.code))
                    .header(VERIFIER_HEADER, "not-the-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(body_of(response).await["state"], "gone");
    }

    /// Approving needs a token, and there is no way to say whose account it is.
    ///
    /// The second half is the one worth a test: a body that could name a uid would be a
    /// route for handing over somebody else's account, and it is the kind of field that
    /// gets added later for a good-sounding reason.
    #[tokio::test]
    async fn approving_without_a_token_is_refused() {
        let (router, pairings) = a_server().await;
        let started = pairings
            .start(&crate::pairing::hash_of("a-secret"), DeviceDescription::default())
            .await
            .unwrap();

        let response = router
            .oneshot(
                Request::post(format!("{PAIRING_PATH}/approve"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        // A uid in the body, which must get nobody anywhere.
                        serde_json::json!({ "code": started.code, "uid": "somebody-else" })
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_ne!(response.status(), StatusCode::OK);

        // Still waiting: nothing was approved.
        assert!(matches!(
            pairings.collect(&started.code, "a-secret").await.unwrap(),
            PairingState::Waiting
        ));
    }
}
