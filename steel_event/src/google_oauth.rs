//! Signing in with Google from an app, through a real browser.
//!
//! **RFC 8252 is the rule**: a native application signs in through the system browser, never an
//! embedded webview, and Google enforces it. So the browser does the signing in and the *result*
//! is carried back — [`pairing`](crate::pairing)'s shape, for the same reason: no second
//! identity system and no route accepting two kinds of token. What differs is that nobody types
//! anything, the app opening the browser itself and so knowing where to come back to.
//!
//! **The exchange is here, not in the app**, because turning an authorization code into a token
//! needs the OAuth client's **secret**, and anything inside an APK or a desktop bundle is
//! public. The app sends the code, this exchanges it, and hands back only Google's ID token —
//! which the app gives to Firebase through the ordinary `signInWithCredential`. So the app needs
//! no key of its own, and a deployment not configured for this simply does not offer it: no
//! client id, no routes, and the app falls back to what it did before.
//!
//! **What protects the loopback.** The redirect goes to `http://localhost:1421/auth/callback`,
//! the app's own server, and a loopback port is reachable by every other process on the machine:
//!
//! * **PKCE** — the code is useless without the verifier, which never leaves the app.
//! * **`state`** — the app accepts only a callback carrying the value it generated, so a code
//!   somebody else obtained cannot be pushed into this app's session.
//!
//! Both are the frontend's to generate and check; this half refuses to exchange a code without a
//! verifier, which makes the first impossible to skip.

use serde::{Deserialize, Serialize};

use crate::Result;

/// Where Google turns an authorization code into tokens.
const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";

/// The OAuth client this deployment signs apps in with.
///
/// Held by the cloud alone. `from_env` returning `None` is the ordinary state of a deployment
/// nobody has configured for this, and the routes are then not mounted at all.
#[derive(Clone)]
pub struct GoogleOauth {
    client_id: String,
    client_secret: String,
}

impl std::fmt::Debug for GoogleOauth {
    /// Without the secret, so it cannot reach a log by being part of something else.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleOauth").field("client_id", &self.client_id).finish_non_exhaustive()
    }
}

impl GoogleOauth {
    /// From `GOOGLE_OAUTH_CLIENT_ID` and `GOOGLE_OAUTH_CLIENT_SECRET`.
    ///
    /// **Both or neither.** One without the other is a half-finished configuration, and the
    /// failure it would cause — a browser sent to Google that comes back to an exchange which
    /// cannot complete — happens at the end of somebody's sign-in rather than at start-up. So
    /// it is an error here, not a `None`, exactly as a broken pairing key is.
    pub fn from_env() -> Result<Option<Self>> {
        let id = std::env::var("GOOGLE_OAUTH_CLIENT_ID").unwrap_or_default();
        let secret = std::env::var("GOOGLE_OAUTH_CLIENT_SECRET").unwrap_or_default();
        let (id, secret) = (id.trim().to_owned(), secret.trim().to_owned());
        match (id.is_empty(), secret.is_empty()) {
            (true, true) => Ok(None),
            (false, false) => Ok(Some(Self { client_id: id, client_secret: secret })),
            (true, false) => Err(anyhow::anyhow!(
                "GOOGLE_OAUTH_CLIENT_SECRET is set without GOOGLE_OAUTH_CLIENT_ID"
            )),
            (false, true) => Err(anyhow::anyhow!(
                "GOOGLE_OAUTH_CLIENT_ID is set without GOOGLE_OAUTH_CLIENT_SECRET"
            )),
        }
    }

    /// From values held elsewhere — for tests, and for a deployment that keeps its
    /// configuration somewhere other than the environment.
    pub fn from_parts(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self { client_id: client_id.into(), client_secret: client_secret.into() }
    }

    /// The client id, which is public — the app needs it to build the URL it opens.
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// Exchange an authorization code for Google's ID token.
    ///
    /// `redirect_uri` has to be byte-for-byte the one the app sent to Google, because Google
    /// compares them; it is taken from the caller rather than assumed so that a machine
    /// serving a port other than the default still works, and it is **checked** below rather
    /// than trusted.
    pub async fn exchange(
        &self,
        code: &str,
        verifier: &str,
        redirect_uri: &str,
    ) -> Result<String> {
        if verifier.trim().is_empty() {
            return Err(anyhow::anyhow!("an authorization code cannot be exchanged without its PKCE verifier"));
        }
        let response = crate::http_client::client()
            .post(TOKEN_ENDPOINT)
            .form(&[
                ("code", code),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("redirect_uri", redirect_uri),
                ("grant_type", "authorization_code"),
                ("code_verifier", verifier),
            ])
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("could not reach Google to exchange the code: {e}"))?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            // Google's own words, which name the actual fault — a redirect URI that is not
            // registered, an expired code, a mismatched verifier. Passed through because
            // every one of those is something the operator has to act on, and "sign-in
            // failed" would send them looking in the wrong place.
            return Err(anyhow::anyhow!("Google refused the code exchange ({status}): {body}"));
        }
        let tokens: TokenResponse = serde_json::from_str(&body)
            .map_err(|e| anyhow::anyhow!("Google's token response was not what was expected: {e}"))?;
        match tokens.id_token {
            Some(token) if !token.is_empty() => Ok(token),
            _ => Err(anyhow::anyhow!(
                "Google returned no ID token — was `openid` missing from the requested scope?"
            )),
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
}

/// Body of the exchange request.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ExchangeRequest {
    /// The authorization code Google put in the redirect.
    pub code: String,
    /// The PKCE verifier the app generated and never sent to Google.
    pub code_verifier: String,
    /// The redirect URI the app used, which Google will compare against.
    pub redirect_uri: String,
}

/// What the app gets back: Google's ID token, for `signInWithCredential`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ExchangeResponse {
    pub id_token: String,
}

/// What a client needs to start the flow. The client id is public by design.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OauthConfig {
    pub client_id: String,
}

/// Whether `redirect_uri` is one this flow is willing to exchange for.
///
/// **Loopback only.** Google already refuses a redirect URI that is not registered on the
/// client, so this is the second lock rather than the only one — but it is the one that stops
/// this route being a general-purpose code exchanger for whatever host an attacker registers
/// on the same client. A code is worth an identity, and the whole design rests on it coming
/// back to a server the person is sitting in front of.
///
/// The path is checked too: the app serves its whole frontend on this origin, and only one
/// page of it is the one waiting for a code.
pub fn is_loopback_redirect(redirect_uri: &str) -> bool {
    let Ok(url) = url_host_and_path(redirect_uri) else { return false };
    let (scheme, host, path) = url;
    if scheme != "http" {
        return false;
    }
    if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
        return false;
    }
    path == CALLBACK_PATH
}

/// The one page a code may come back to.
pub const CALLBACK_PATH: &str = "/auth/callback";

/// Enough of a URL parse for the check above, without taking a URL crate for it.
///
/// Deliberately strict: anything with credentials, a query or a fragment in it is refused by
/// failing to match the exact path, and a port is allowed but not examined — which port the
/// app serves on is its own business and Google's registered list is what bounds it.
fn url_host_and_path(raw: &str) -> std::result::Result<(String, String, String), ()> {
    let rest = raw.strip_prefix("http://").map(|r| ("http", r)).ok_or(())?;
    let (scheme, rest) = rest;
    if rest.contains('@') || rest.contains('?') || rest.contains('#') {
        return Err(());
    }
    let (authority, path) = match rest.split_once('/') {
        Some((a, p)) => (a, format!("/{p}")),
        None => (rest, String::new()),
    };
    // A bracketed IPv6 literal keeps its brackets; anything else splits on the last colon.
    let host = if let Some(end) = authority.find(']') {
        authority[..=end].to_owned()
    } else {
        authority.rsplit_once(':').map_or(authority, |(h, _)| h).to_owned()
    };
    Ok((scheme.to_owned(), host, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both halves of the configuration, or neither. A deployment with one is misconfigured
    /// in a way that only shows at the end of somebody's sign-in.
    #[test]
    fn half_a_configuration_is_an_error_rather_than_nothing() {
        // Serialised through a mutex would be nicer, but these variables are read once each
        // and the test sets and clears them around a single call.
        unsafe { std::env::remove_var("GOOGLE_OAUTH_CLIENT_ID") };
        unsafe { std::env::remove_var("GOOGLE_OAUTH_CLIENT_SECRET") };
        assert!(GoogleOauth::from_env().unwrap().is_none(), "nothing configured is not an error");

        unsafe { std::env::set_var("GOOGLE_OAUTH_CLIENT_ID", "id.apps.googleusercontent.com") };
        assert!(GoogleOauth::from_env().is_err(), "an id with no secret is a misconfiguration");

        unsafe { std::env::set_var("GOOGLE_OAUTH_CLIENT_SECRET", "shh") };
        let configured = GoogleOauth::from_env().unwrap().expect("both halves");
        assert_eq!(configured.client_id(), "id.apps.googleusercontent.com");

        unsafe { std::env::remove_var("GOOGLE_OAUTH_CLIENT_ID") };
        assert!(GoogleOauth::from_env().is_err(), "a secret with no id is one too");
        unsafe { std::env::remove_var("GOOGLE_OAUTH_CLIENT_SECRET") };
    }

    /// The secret must not be printable, because a struct that holds one gets logged by
    /// being a field of something else long before anybody intends it.
    #[test]
    fn the_secret_is_not_in_the_debug_output() {
        let oauth = GoogleOauth {
            client_id: "id.apps.googleusercontent.com".into(),
            client_secret: "the-actual-secret".into(),
        };
        let shown = format!("{oauth:?}");
        assert!(shown.contains("id.apps.googleusercontent.com"));
        assert!(!shown.contains("the-actual-secret"), "{shown}");
    }

    /// Only a loopback address, and only the one page that waits for a code.
    #[test]
    fn only_the_apps_own_callback_is_exchanged_for() {
        assert!(is_loopback_redirect("http://localhost:1421/auth/callback"));
        assert!(is_loopback_redirect("http://127.0.0.1:1421/auth/callback"));
        assert!(is_loopback_redirect("http://localhost/auth/callback"), "a default port is fine");
        assert!(is_loopback_redirect("http://[::1]:1421/auth/callback"));
        // Another port is the machine's own business — Google's registered list bounds it.
        assert!(is_loopback_redirect("http://localhost:1431/auth/callback"));

        assert!(!is_loopback_redirect("https://steel.example/auth/callback"), "not somewhere else");
        assert!(!is_loopback_redirect("http://192.168.1.9:1421/auth/callback"), "not a LAN host");
        assert!(!is_loopback_redirect("http://evil.example/auth/callback"));
        assert!(!is_loopback_redirect("http://localhost:1421/"), "not any page");
        assert!(!is_loopback_redirect("http://localhost:1421/auth/callback?x=1"), "no query");
        assert!(
            !is_loopback_redirect("http://localhost@evil.example/auth/callback"),
            "credentials in the authority must not pass for a host"
        );
    }

    /// A code with no verifier is refused before it reaches Google, so PKCE cannot be
    /// skipped by a client that simply leaves it out.
    #[tokio::test]
    async fn a_code_without_a_verifier_is_refused() {
        let oauth = GoogleOauth { client_id: "id".into(), client_secret: "shh".into() };
        let err = oauth
            .exchange("4/code", "   ", "http://localhost:1421/auth/callback")
            .await
            .expect_err("should refuse");
        assert!(err.to_string().contains("PKCE verifier"), "{err}");
    }
}
