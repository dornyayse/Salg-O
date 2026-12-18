//! The credential a machine talks to the cloud with, and how it keeps one.
//!
//! Everything the sync loop does needs a signed-in identity, and the only place a
//! Firebase session exists is a browser. So the window hands its token down and the loop
//! uses it — which works exactly as long as the window is open and refreshing, and no
//! longer. A Firebase **ID token lasts an hour**. A laptop at a finish line, left running
//! with its window closed or started headless, stopped syncing an hour in and said only
//! that the cloud had refused it.
//!
//! # A refresh token is the thing worth holding
//!
//! An ID token is a receipt; a **refresh token** is the session. It is what the Firebase
//! SDK keeps in the browser, it does not expire on a clock, and it can be exchanged for a
//! fresh ID token whenever one is needed. So the machine holds one of those instead and
//! mints its own — which is precisely what the browser has been doing on its behalf all
//! along, moved to the machine that actually needs to keep working.
//!
//! # What that costs
//!
//! A refresh token is a long-lived credential sitting in a machine's environment. It is
//! the same credential the browser stores, and it is bounded the same way: revoking the
//! user's sessions in Firebase kills it. Somebody who takes the laptop has the session
//! either way — they could simply use the open window. What it does mean is that
//! `STEEL_CLOUD_REFRESH_TOKEN` deserves the care given to a password, and that is said
//! plainly in the deployment notes rather than left to be discovered.
//!
//! # Refreshing early, not on failure
//!
//! The exchange happens before the token expires rather than after a call is refused.
//! Retrying on a 401 would work, but it would make every expiry visible as a failed pass
//! in the logs — and on race day the difference between "this is fine" and "something is
//! wrong" has to survive being read quickly.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use serde::Deserialize;

/// How long before expiry a token is exchanged.
///
/// Generous: the loop wakes every few seconds and a minute of slack costs nothing, while
/// a token that expires between the check and the call costs a whole pass.
const REFRESH_BEFORE: chrono::Duration = chrono::Duration::minutes(5);

/// An ID token and when it stops being one.
#[derive(Debug, Clone)]
struct Minted {
    token: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

/// What a machine signs in with.
///
/// Cloneable and cheap: the sync loop reads it on every pass, and every clone shares one
/// cached token so a hundred passes make at most one exchange an hour.
#[derive(Clone)]
pub struct CloudCredential {
    inner: Arc<Inner>,
}

struct Inner {
    /// Firebase Web API key. Public — it is shipped in the frontend bundle — and needed
    /// to call the token endpoint.
    api_key: String,
    refresh_token: Mutex<Option<String>>,
    /// A token handed down by the window, used until it is close to expiring. Kept apart
    /// from the minted one so a window that is open and refreshing keeps working exactly
    /// as it did.
    handed_down: Mutex<Option<String>>,
    minted: Mutex<Option<Minted>>,
}

/// The Firebase project's web API key — the same public client identifier the frontend
/// ships (`steel_ui/src/firebase.ts`), not a secret. Before it was the default, a phone or a
/// desktop window that went into the background held a refresh token it could not use: its
/// ID token lapsed after an hour, sync stopped and a race could not be handed back.
pub const DEFAULT_API_KEY: &str = "AIzaSyA1MBYCg0rRMAMYJsjkiIJq3sASj3-raOA";

impl CloudCredential {
    /// A credential that can mint tokens with `api_key`, holding nothing yet.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(Inner {
                api_key: api_key.into(),
                refresh_token: Mutex::new(None),
                handed_down: Mutex::new(None),
                minted: Mutex::new(None),
            }),
        }
    }

    /// From the environment: `FIREBASE_API_KEY`, plus `STEEL_CLOUD_REFRESH_TOKEN` or
    /// `STEEL_CLOUD_TOKEN` if either is set.
    ///
    /// Returns a credential even when nothing is configured — a machine whose window
    /// supplies the token has neither variable, and that is the ordinary case. The key falls
    /// back to the project's own ([`DEFAULT_API_KEY`]), because a machine with no environment
    /// to set — the desktop app, a phone — still holds a refresh token and must still mint.
    pub fn from_env() -> Self {
        let key = std::env::var("FIREBASE_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_KEY.to_owned());
        let credential = Self::new(key);
        if let Ok(refresh) = std::env::var("STEEL_CLOUD_REFRESH_TOKEN") {
            credential.set_refresh_token(Some(refresh));
        }
        if let Ok(token) = std::env::var("STEEL_CLOUD_TOKEN") {
            credential.set_id_token(Some(token));
        }
        credential
    }

    /// Stores a session that outlives an ID token. `None` forgets it.
    pub fn set_refresh_token(&self, refresh: Option<String>) {
        let cleaned = refresh.map(|r| r.trim().to_owned()).filter(|r| !r.is_empty());
        let had = cleaned.is_some();
        *self.inner.refresh_token.lock().unwrap() = cleaned;
        if had {
            tracing::info!("holding a refresh token: this machine can sign itself in");
        }
    }

    /// Stores an ID token handed down by the window. `None` forgets it.
    pub fn set_id_token(&self, token: Option<String>) {
        *self.inner.handed_down.lock().unwrap() =
            token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    }

    /// What the window hands down (`set_cloud_token`): an ID token, and the refresh token behind
    /// it when it has one to give.
    ///
    /// - **Signing in**: both — the session is held from now on.
    /// - **Renewing** (every half hour): a new ID token alone — **the held session stays**.
    /// - **Signing out**: neither — both are forgotten.
    ///
    /// The renewal case is the one that went wrong: it used to clear the refresh token whenever
    /// one was held, so half an hour after signing in a machine lost the ability to sign
    /// itself in, and its loop ran on the window's hourly token — refused by the cloud for the
    /// minutes between that token expiring and the window's next renewal, every hour
    /// (docs/HISTORY.md, 2026-12-04).
    pub fn hand_down(&self, token: Option<String>, refresh_token: Option<String>) {
        let signing_out = token.is_none() && refresh_token.is_none();
        self.set_id_token(token);
        if refresh_token.is_some() || signing_out {
            self.set_refresh_token(refresh_token);
        }
    }

    /// Whether this machine can sign itself in without a window.
    pub fn is_self_sufficient(&self) -> bool {
        self.inner.refresh_token.lock().unwrap().is_some() && !self.inner.api_key.is_empty()
    }

    /// The token to send right now. Never blocks and never calls anything.
    ///
    /// The sync loop asks for this on every call, from inside the async runtime, so it
    /// cannot be the thing that goes and fetches one — a blocking exchange there panics
    /// the runtime, and an async one would turn the token callback into a future
    /// threaded through every client in the crate. Minting happens on its own schedule
    /// in [`keep_fresh`](Self::keep_fresh); this only reads what that left behind.
    ///
    /// The window's token wins while it is fresh: a signed-in operator's identity is the
    /// one their colleagues expect to see in the audit trail, and it costs nothing.
    pub fn current(&self) -> Option<String> {
        if let Some(handed) = self.inner.handed_down.lock().unwrap().clone()
            && !expires_within(&handed, REFRESH_BEFORE)
        {
            return Some(handed);
        }

        if let Some(minted) = self.inner.minted.lock().unwrap().clone()
            && minted.expires_at > chrono::Utc::now() + REFRESH_BEFORE
        {
            return Some(minted.token);
        }

        // Nothing fresh. The window's token, spent or not, is all there is — sending it
        // and being refused says more than sending nothing, which is indistinguishable
        // from a machine nobody configured.
        self.inner.handed_down.lock().unwrap().clone()
    }

    /// Keeps a usable token in hand, for as long as this future is polled.
    ///
    /// Runs beside the sync loop rather than inside it. A machine that holds a session
    /// mints its first token within seconds of starting and a fresh one before each
    /// expiry; a machine that holds none does nothing at all and costs nothing.
    pub async fn keep_fresh(self) {
        // Often enough that the five-minute margin is never eaten into, rarely enough to
        // be invisible: an exchange happens about once an hour whatever this is set to.
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if !self.needs_minting() {
                continue;
            }
            if let Err(e) = self.mint().await {
                tracing::warn!("could not sign this machine in: {e:#}");
            }
        }
    }

    /// Whether the held tokens are spent and there is something to mint with.
    fn needs_minting(&self) -> bool {
        if self.inner.refresh_token.lock().unwrap().is_none() {
            return false;
        }
        if let Some(handed) = self.inner.handed_down.lock().unwrap().clone()
            && !expires_within(&handed, REFRESH_BEFORE)
        {
            // A window is open and keeping its own token fresh; there is nothing to do.
            return false;
        }
        match self.inner.minted.lock().unwrap().clone() {
            Some(minted) => minted.expires_at <= chrono::Utc::now() + REFRESH_BEFORE,
            None => true,
        }
    }

    /// Exchanges the refresh token for a fresh ID token.
    async fn mint(&self) -> Result<Option<String>> {
        let Some(refresh) = self.inner.refresh_token.lock().unwrap().clone() else {
            return Ok(None);
        };
        if self.inner.api_key.is_empty() {
            anyhow::bail!("a refresh token is held but FIREBASE_API_KEY is not set");
        }

        let response = crate::http_client::client()
            .post(format!(
                "https://securetoken.googleapis.com/v1/token?key={}",
                self.inner.api_key
            ))
            .form(&[("grant_type", "refresh_token"), ("refresh_token", refresh.as_str())])
            .send()
            .await
            .context("asking Google for a fresh token")?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            // A refused refresh token is not a blip: somebody revoked the session, or the
            // key is wrong. Dropping it stops a machine hammering the endpoint for the
            // rest of the day.
            if status == reqwest::StatusCode::BAD_REQUEST {
                *self.inner.refresh_token.lock().unwrap() = None;
                tracing::error!("this machine's saved session was refused and has been dropped: {body}");
            }
            anyhow::bail!("token exchange failed ({status}): {body}");
        }

        let minted: TokenResponse = response.json().await.context("reading the new token")?;
        let expires_in = minted.expires_in.parse::<i64>().unwrap_or(3600);
        let token = minted.id_token;
        *self.inner.minted.lock().unwrap() = Some(Minted {
            token: token.clone(),
            expires_at: chrono::Utc::now() + chrono::Duration::seconds(expires_in),
        });
        // Google may rotate it; keeping the newest is what makes the machine still work
        // in a week.
        if !minted.refresh_token.is_empty() {
            *self.inner.refresh_token.lock().unwrap() = Some(minted.refresh_token);
        }
        tracing::debug!(expires_in, "signed this machine in");
        Ok(Some(token))
    }
}

/// Google's answer, in the shape it actually sends: numbers as strings.
#[derive(Debug, Deserialize)]
struct TokenResponse {
    id_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_in: String,
}

/// Whether a JWT is spent, or will be within `slack`.
///
/// Read without verifying: this is the holder deciding whether its own token is worth
/// sending, not a server deciding whether to trust one. A token that cannot be read at
/// all is treated as spent, which fails towards minting a new one.
pub fn expires_within(token: &str, slack: chrono::Duration) -> bool {
    let Some(exp) = expiry_of(token) else {
        return true;
    };
    exp <= chrono::Utc::now() + slack
}

/// The `exp` claim of a JWT, without verifying the signature.
fn expiry_of(token: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    use base64::Engine;

    let payload = token.split('.').nth(1)?;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    let exp = claims.get("exp")?.as_i64()?;
    chrono::DateTime::from_timestamp(exp, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    /// A half-hourly renewal from the window keeps the session; only signing out drops it.
    #[test]
    fn a_renewal_keeps_the_session_and_only_signing_out_drops_it() {
        let credential = CloudCredential::new("key");
        credential.hand_down(Some(token_expiring_in(3600)), Some("the-session".into()));
        assert!(credential.is_self_sufficient());

        // The window renews its ID token alone, as it does every thirty minutes.
        credential.hand_down(Some(token_expiring_in(3600)), None);
        assert!(credential.is_self_sufficient(), "a renewal wiped the session");
        assert_eq!(credential.inner.refresh_token.lock().unwrap().as_deref(), Some("the-session"));

        // So when the window's token runs out, the machine mints rather than waiting.
        credential.hand_down(Some(token_expiring_in(60)), None);
        assert!(credential.needs_minting());

        credential.hand_down(None, None);
        assert!(!credential.is_self_sufficient(), "signing out keeps nothing");
    }

    /// A token whose `exp` is `seconds` from now. Unsigned: nothing here verifies one.
    fn token_expiring_in(seconds: i64) -> String {
        let exp = (chrono::Utc::now() + chrono::Duration::seconds(seconds)).timestamp();
        let claims = serde_json::json!({ "sub": "uid-anna", "exp": exp });
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&claims).unwrap());
        format!("header.{payload}.signature")
    }

    #[test]
    fn a_token_is_spent_before_it_expires_not_after() {
        // Refreshing on failure would make every expiry show up as a failed pass, and on
        // race day "this is fine" and "something is wrong" have to look different.
        assert!(!expires_within(&token_expiring_in(3600), REFRESH_BEFORE));
        assert!(expires_within(&token_expiring_in(60), REFRESH_BEFORE));
        assert!(expires_within(&token_expiring_in(-1), REFRESH_BEFORE));
    }

    #[test]
    fn something_that_is_not_a_token_is_treated_as_spent() {
        // Failing towards minting a new one, rather than towards sending rubbish.
        assert!(expires_within("not a jwt", REFRESH_BEFORE));
        assert!(expires_within("", REFRESH_BEFORE));
        assert!(expires_within("a.b.c", REFRESH_BEFORE));
    }

    #[test]
    fn a_fresh_token_from_the_window_is_used_as_it_stands() {
        let credential = CloudCredential::new("");
        credential.set_id_token(Some(token_expiring_in(3600)));
        // No exchange, no network: the signed-in operator's own identity, which is what
        // their colleagues expect to see in the audit trail.
        assert!(credential.current().is_some());
        assert!(!credential.is_self_sufficient());
    }

    #[test]
    fn a_spent_token_and_nothing_to_mint_with_is_still_sent() {
        let credential = CloudCredential::new("");
        let spent = token_expiring_in(-10);
        credential.set_id_token(Some(spent.clone()));
        // Being refused says something; sending nothing says only "missing bearer token",
        // which is the same thing a misconfigured machine says.
        assert_eq!(credential.current(), Some(spent));
    }

    #[test]
    fn nothing_is_minted_while_a_window_is_keeping_its_token_fresh() {
        let credential = CloudCredential::new("key");
        credential.set_refresh_token(Some("refresh-me".into()));
        credential.set_id_token(Some(token_expiring_in(3600)));
        // A window is open and doing the work; an exchange here would be a request for
        // nothing and a second identity in the trail.
        assert!(!credential.needs_minting());

        // The window closes, or its token runs out.
        credential.set_id_token(Some(token_expiring_in(10)));
        assert!(credential.needs_minting());
    }

    #[test]
    fn a_machine_with_no_session_never_tries_to_mint() {
        let credential = CloudCredential::new("key");
        credential.set_id_token(Some(token_expiring_in(-10)));
        // Spent, and nothing to exchange: the loop must not spend the day asking Google
        // for a token it cannot have.
        assert!(!credential.needs_minting());
    }

    #[tokio::test]
    async fn a_machine_with_a_refresh_token_says_it_can_sign_itself_in() {
        let credential = CloudCredential::new("test-api-key");
        assert!(!credential.is_self_sufficient());
        credential.set_refresh_token(Some("  refresh-me  ".into()));
        assert!(credential.is_self_sufficient());
        // Blank is not a credential.
        credential.set_refresh_token(Some("   ".into()));
        assert!(!credential.is_self_sufficient());
    }

    /// A machine with nothing in its environment — the desktop app, a phone — can still mint.
    #[test]
    fn with_no_key_in_the_environment_the_project_s_own_is_used() {
        // SAFETY: tests in this module do not read the variable concurrently.
        unsafe { std::env::remove_var("FIREBASE_API_KEY") };
        let credential = CloudCredential::from_env();
        credential.set_refresh_token(Some("refresh-me".into()));
        assert!(credential.is_self_sufficient());
    }

    #[tokio::test]
    async fn a_refresh_token_without_an_api_key_says_which_half_is_missing() {
        let credential = CloudCredential::new("");
        credential.set_refresh_token(Some("refresh-me".into()));
        // No key to call the endpoint with. The error names the variable rather than
        // reporting a network failure nobody can act on.
        let err = credential.mint().await.expect_err("no key");
        assert!(format!("{err:#}").contains("FIREBASE_API_KEY"), "got {err:#}");
    }
}
