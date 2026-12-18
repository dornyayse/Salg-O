//! The two routes the browser-based Google sign-in needs: `/api/auth/google`.
//!
//! **Mounted by steel_online only**, in the same branch that decides pairing — not because
//! they share a key (they do not: this holds an OAuth client secret, pairing holds the
//! service account) but because they answer the same question, *"can this deployment sign an
//! app in without a webview"*, and a client that finds one and not the other would offer a
//! flow that stops halfway.
//!
//! Neither route is authenticated, and that is the point of them: they exist for somebody who
//! is not signed in yet. What bounds them is not who is asking but what they can do — see
//! [`exchange`], which will only spend a code that came back to a loopback address and only
//! when the caller holds the PKCE verifier.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::google_oauth::{
    ExchangeRequest, ExchangeResponse, GoogleOauth, OauthConfig, is_loopback_redirect,
};
use crate::http_error::{ApiError, ApiResult};

/// Where these live. `/api/auth/…` beside pairing, which is the same kind of thing.
pub const GOOGLE_OAUTH_PATH: &str = "/api/auth/google";

/// Adds `GET {GOOGLE_OAUTH_PATH}` and `POST {GOOGLE_OAUTH_PATH}/exchange`.
pub fn attach_google_oauth(router: Router, oauth: GoogleOauth) -> Router {
    router.merge(
        Router::new()
            .route(GOOGLE_OAUTH_PATH, get(config))
            .route(&format!("{GOOGLE_OAUTH_PATH}/exchange"), post(exchange))
            .with_state(Arc::new(oauth)),
    )
}

/// `GET /api/auth/google` — the client id, so an app can build the URL it opens.
///
/// Public, because it is public: an OAuth client id is in every web page that uses one. What
/// an app cannot get from here is the secret, which is the whole reason the exchange happens
/// on this side.
async fn config(State(oauth): State<Arc<GoogleOauth>>) -> Json<OauthConfig> {
    Json(OauthConfig { client_id: oauth.client_id().to_owned() })
}

/// `POST /api/auth/google/exchange` — a code for Google's ID token.
///
/// Unauthenticated by necessity and bounded by two checks instead.
///
/// **The redirect must be a loopback address.** Google already refuses a redirect URI that is
/// not registered on the client, so this is a second lock rather than the only one; what it
/// stops is this route being a general code exchanger for any host somebody manages to get
/// registered later. A code is worth an identity, and this flow's safety rests on it coming
/// back to a server the person is sitting in front of.
///
/// **The verifier must be present.** Enforced in `GoogleOauth::exchange`, so a client cannot
/// opt out of PKCE by omitting it — which matters because the loopback port is reachable by
/// every other process on that machine.
///
/// What comes back is Google's ID token and nothing else: no refresh token, no access token.
/// The app wants an identity, not an authorisation to act on somebody's Google account, and
/// handing back the rest would be handing over more than this flow is for.
async fn exchange(
    State(oauth): State<Arc<GoogleOauth>>,
    Json(body): Json<ExchangeRequest>,
) -> ApiResult<Json<ExchangeResponse>> {
    if !is_loopback_redirect(&body.redirect_uri) {
        return Err(ApiError::BadRequest(format!(
            "{} is not an address this flow will exchange a code for",
            body.redirect_uri
        )));
    }
    let id_token = oauth
        .exchange(&body.code, &body.code_verifier, &body.redirect_uri)
        .await
        // `BadRequest` rather than `Internal`: everything Google refuses here is something
        // the caller or the operator can act on — an expired code, a redirect URI that is
        // not registered, a verifier that does not match — and its words say which.
        .map_err(|e| ApiError::BadRequest(format!("{e:#}")))?;
    Ok(Json(ExchangeResponse { id_token }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    fn app() -> Router {
        attach_google_oauth(
            Router::new(),
            GoogleOauth::from_parts("id.apps.googleusercontent.com", "shh"),
        )
    }

    async fn post(uri: &str, body: serde_json::Value) -> (StatusCode, String) {
        let res = app()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The client id is offered to anybody, because it is not a secret.
    #[tokio::test]
    async fn the_client_id_is_public() {
        let res = app()
            .oneshot(Request::builder().uri(GOOGLE_OAUTH_PATH).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let config: OauthConfig = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(config.client_id, "id.apps.googleusercontent.com");
    }

    /// A code is only ever exchanged for a loopback callback — refused before Google is
    /// reached, so the check cannot be skipped by a network failure.
    #[tokio::test]
    async fn a_redirect_somewhere_else_is_refused_without_asking_google() {
        for elsewhere in [
            "https://steel.example/auth/callback",
            "http://192.168.1.9:1421/auth/callback",
            "http://evil.example/auth/callback",
            "http://localhost:1421/",
        ] {
            let (status, body) = post(
                &format!("{GOOGLE_OAUTH_PATH}/exchange"),
                serde_json::json!({
                    "code": "4/code",
                    "code_verifier": "a".repeat(43),
                    "redirect_uri": elsewhere,
                }),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{elsewhere} should be refused");
            assert!(body.contains("will exchange a code for"), "{body}");
        }
    }

    /// PKCE cannot be opted out of by leaving the verifier blank.
    #[tokio::test]
    async fn a_missing_verifier_is_refused() {
        let (status, body) = post(
            &format!("{GOOGLE_OAUTH_PATH}/exchange"),
            serde_json::json!({
                "code": "4/code",
                "code_verifier": "",
                "redirect_uri": "http://localhost:1421/auth/callback",
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("PKCE verifier"), "{body}");
    }
}
