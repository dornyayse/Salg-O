//! A session for somebody who has just signed in on the deployment's own page, to carry back to
//! an app.
//!
//! The desktop and Android apps sign in with Google by having the system browser sign in on the
//! deployment and hand Google's ID token back over loopback (`google_handoff`). A provider whose
//! ID token cannot be replayed into another Firebase sign-in — Apple's carries a nonce only the
//! page that asked for it knows — needs something else to carry: so the page, signed in, asks
//! here for a Firebase **custom token** for its own uid, and that travels instead
//! (`signInWithCustomToken` in the app). The same token pairing hands over, minted by the same
//! key, and mounted where pairing is: steel_online only.
//!
//! **Only for a sign-in that has just happened.** A custom token becomes a session that
//! refreshes for as long as nobody signs out, where an ID token lives an hour — so a caller
//! holding a stolen ID token must not be able to turn it into one. The token's `auth_time` has
//! to be within [`FRESH_SECONDS`], which a page that signed in a moment ago always is and a
//! token taken from somewhere an hour later never is. An API key is refused outright.

use axum::{Json, Router, extract::State, routing::post};
use serde::Serialize;

use crate::http_error::{ApiError, ApiResult};
use crate::auth::AuthUser;
use crate::custom_token::CustomTokens;

/// Where it is asked for.
pub const HANDOFF_TOKEN_PATH: &str = "/api/auth/handoff-token";

/// How long ago the sign-in may have been.
pub const FRESH_SECONDS: u64 = 300;

#[derive(Debug, Serialize)]
pub struct HandoffToken {
    pub custom_token: String,
}

/// Adds `POST {HANDOFF_TOKEN_PATH}`. Mount where pairing is, with the same key.
pub fn attach_handoff_token(router: Router, tokens: CustomTokens) -> Router {
    router.merge(Router::new().route(HANDOFF_TOKEN_PATH, post(issue)).with_state(tokens))
}

async fn issue(State(tokens): State<CustomTokens>, user: AuthUser) -> ApiResult<Json<HandoffToken>> {
    let claims = user.0;
    if claims.key.is_some() {
        return Err(ApiError::Forbidden);
    }
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    if !fresh(claims.auth_time, now) {
        return Err(ApiError::BadRequest("sign in again: this is only given straight after signing in".into()));
    }
    let custom_token = tokens.mint(&claims.sub).map_err(ApiError::Internal)?;
    tracing::info!("a fresh sign-in was handed a session to carry to an app");
    Ok(Json(HandoffToken { custom_token }))
}

/// Whether a sign-in at `auth_time` is recent enough at `now`. One a little in the future is a
/// clock a few seconds apart, and counts.
fn fresh(auth_time: Option<u64>, now: u64) -> bool {
    auth_time.is_some_and(|at| at <= now + 60 && now.saturating_sub(at) <= FRESH_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sign_in_that_has_just_happened() {
        let now = 1_800_000_000;
        assert!(fresh(Some(now - 10), now), "a moment ago");
        assert!(fresh(Some(now - FRESH_SECONDS), now), "at the edge");
        assert!(!fresh(Some(now - FRESH_SECONDS - 1), now), "past it: a token kept from earlier");
        assert!(!fresh(Some(now - 3600), now), "an hour-old token taken from somewhere");
        assert!(!fresh(None, now), "a token that does not say");
        assert!(fresh(Some(now + 20), now), "a clock a little ahead");
        assert!(!fresh(Some(now + 3600), now), "not from the future");
    }
}
