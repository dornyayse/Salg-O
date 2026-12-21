//! Firebase ID-token verification (behind the `auth` feature).
//!
//! steel servers are **resource servers**: the user signs in on the frontend with the
//! Firebase JS SDK, sends the resulting ID token as `Authorization: Bearer <token>`,
//! and the server verifies it here. Verification is the standard Firebase recipe:
//! RS256 signature against Google's public keys, plus `aud`/`iss`/`exp` checks.
//!
//! **Offline:** the Google signing keys are cached to disk, so signatures still verify
//! without internet. Tokens themselves expire after ~1h and refreshing needs network, so a
//! device past expiry is rejected — except by a venue machine, from its own keyboard, for
//! [`OFFLINE_GRACE`] past expiry ([`FirebaseVerifier::verify_offline`]). The finish laptop
//! runs a borrowed race in a forest for longer than an hour, and its operator signed in with
//! an account; somebody at that keyboard can read the database off the disk anyway, which is
//! `local_operator`'s argument for loopback and holds here unchanged. Everybody else on the
//! venue's wifi signs in with the race's phrase, as before.
//!
//! Use [`FirebaseVerifier`] directly, or the axum [`AuthUser`] extractor on protected
//! routes (attach the verifier with [`crate::http`] helpers).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::RwLock;
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Context, Result};
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};

use crate::api::UserInfo;

/// How long past its expiry a token from a venue machine's own keyboard is still taken: a
/// race weekend with no signal.
pub const OFFLINE_GRACE: Duration = Duration::from_secs(72 * 3600);

/// Google's JWK set for Firebase secure tokens (RS256 public keys, rotated ~daily).
const FIREBASE_JWKS_URL: &str =
    "https://www.googleapis.com/service_accounts/v1/jwk/securetoken@system.gserviceaccount.com";

/// Fallback key TTL when the JWKS response carries no usable `max-age`.
const DEFAULT_KEY_TTL: Duration = Duration::from_secs(3600);

/// Configuration for [`FirebaseVerifier`].
#[derive(Debug, Clone)]
pub struct FirebaseConfig {
    /// Firebase project ID. Used for the `aud` and `iss` checks.
    pub project_id: String,
    /// Optional path to persist the Google signing keys, so verification survives a
    /// restart while offline.
    pub jwks_cache_path: Option<PathBuf>,
    /// Allowed clock skew, in seconds, for `exp`/`iat`.
    pub leeway_secs: u64,
}

impl FirebaseConfig {
    /// Config for `project_id`, taking the optional bits (`FIREBASE_JWKS_CACHE`,
    /// `FIREBASE_LEEWAY_SECS`) from the environment with sane defaults. Use this when
    /// the project id comes from somewhere other than env (e.g. `tauri.conf.json`).
    pub fn new(project_id: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            jwks_cache_path: std::env::var_os("FIREBASE_JWKS_CACHE").map(PathBuf::from),
            leeway_secs: std::env::var("FIREBASE_LEEWAY_SECS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(10),
        }
    }

    /// Build from the environment: `FIREBASE_PROJECT_ID` (required),
    /// `FIREBASE_JWKS_CACHE` (optional path), `FIREBASE_LEEWAY_SECS` (optional).
    pub fn from_env() -> Result<Self> {
        let project_id = std::env::var("FIREBASE_PROJECT_ID")
            .context("FIREBASE_PROJECT_ID must be set for Firebase auth")?;
        Ok(Self::new(project_id))
    }
}

/// The raw bearer token off a request, for the places that have to *forward* it.
///
/// Extracting the claims is what [`AuthUser`] is for and is what almost every route
/// wants. This is the other thing: asking another server about the caller means
/// presenting the caller's own token to it, and the verified claims cannot be turned back
/// into one. See [`crate::remote_admin`].
pub fn bearer(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

/// Verified claims from a Firebase ID token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirebaseClaims {
    /// Firebase user id (the token `sub`).
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    /// Avatar URL from the identity provider, if any.
    #[serde(default)]
    pub picture: Option<String>,
    /// Expiry (unix seconds).
    pub exp: u64,
    /// Issued-at (unix seconds).
    pub iat: u64,
    /// When the person last actually signed in (unix seconds) — not when this token was
    /// refreshed, which `iat` is. What "a sign-in that has just happened" is measured by.
    #[serde(default)]
    pub auth_time: Option<u64>,
    /// Set when the caller presented an API key rather than signing in: the limits on acting
    /// as this person. Never read off a token — `skip` means no token can assert it.
    #[serde(skip)]
    pub key: Option<crate::api_keys::KeyGrant>,
    /// The organisation this request acts as (`crate::acting`), resolved by [`AuthUser`]
    /// once the token verified. Never read off the token.
    #[serde(skip)]
    pub acting: Option<crate::acting::Acting>,
}

impl FirebaseClaims {
    /// Project this token's identity into the public [`UserInfo`] DTO.
    pub fn to_user_info(&self) -> UserInfo {
        UserInfo {
            uid: self.sub.clone(),
            email: self.email.clone(),
            email_verified: self.email_verified.unwrap_or(false),
            name: self.name.clone(),
            // Filled in by the `/api/me` handler, which has the server's configuration;
            // a token cannot assert this about itself.
            super_admin: false,
            can_administer: false,
        }
    }
}

/// What gets cached to disk: the raw JWK set plus when it should be refreshed.
#[derive(Serialize, Deserialize)]
struct CachedJwks {
    body: String,
    refresh_after_unix: u64,
}

struct KeyState {
    keys: HashMap<String, DecodingKey>,
    /// When the keys should next be refreshed (best-effort; offline keeps using them).
    refresh_after: Option<SystemTime>,
}

/// Verifies Firebase ID tokens, caching Google's signing keys (in memory + optionally
/// on disk) so it keeps working offline.
pub struct FirebaseVerifier {
    project_id: String,
    issuer: String,
    leeway_secs: u64,
    cache_path: Option<PathBuf>,
    state: RwLock<KeyState>,
}

impl FirebaseVerifier {
    /// Build a verifier: load any disk-cached keys, then best-effort refresh from
    /// Google (ignored if offline). Construction never fails for lack of network.
    pub async fn new(config: FirebaseConfig) -> Result<Self> {
        let issuer = format!("https://securetoken.google.com/{}", config.project_id);
        let verifier = Self {
            project_id: config.project_id,
            issuer,
            leeway_secs: config.leeway_secs,
            cache_path: config.jwks_cache_path,
            state: RwLock::new(KeyState { keys: HashMap::new(), refresh_after: None }),
        };
        verifier.load_cache();
        // Only when they are actually due. A cache written minutes ago holds the same
        // keys Google would answer with, and a machine at a venue starting up on a
        // connection that is technically present but useless would otherwise spend its
        // first request waiting for a fetch it did not need. `verify` refreshes when the
        // deadline passes, which is the moment the answer could have changed.
        if verifier.keys_stale() {
            if let Err(e) = verifier.refresh_keys().await {
                tracing::warn!("could not refresh Firebase keys (offline?): {e}");
            }
        }
        Ok(verifier)
    }

    /// Verify an ID token, returning its claims. Refreshes keys first if they are stale
    /// and the network is reachable; otherwise uses the cached keys.
    pub async fn verify(&self, token: &str) -> Result<FirebaseClaims> {
        self.verify_with(token, None).await
    }

    /// As [`verify`](Self::verify), but taking a token up to `grace` past its expiry: the
    /// signature, audience and issuer are checked exactly as ever.
    pub async fn verify_offline(&self, token: &str, grace: Duration) -> Result<FirebaseClaims> {
        self.verify_with(token, Some(grace)).await
    }

    async fn verify_with(&self, token: &str, grace: Option<Duration>) -> Result<FirebaseClaims> {
        if self.keys_stale() {
            if let Err(e) = self.refresh_keys().await {
                tracing::debug!("key refresh skipped (offline?): {e}");
            }
        }

        let header = decode_header(token).context("malformed token header")?;
        let kid = header.kid.ok_or_else(|| anyhow!("token has no 'kid'"))?;

        let key = {
            let state = self.state.read().unwrap();
            state.keys.get(&kid).cloned()
        }
        .ok_or_else(|| anyhow!("no signing key for kid '{kid}'"))?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[&self.project_id]);
        validation.set_issuer(&[&self.issuer]);
        validation.leeway = self.leeway_secs;
        if grace.is_some() {
            validation.validate_exp = false;
        }

        let data = decode::<FirebaseClaims>(token, &key, &validation)
            .context("token failed verification")?;
        if let Some(grace) = grace {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
            if data.claims.exp.saturating_add(grace.as_secs()) < now {
                return Err(anyhow!("token expired longer ago than a venue machine allows"));
            }
        }
        if data.claims.sub.is_empty() {
            return Err(anyhow!("token 'sub' (uid) is empty"));
        }
        Ok(data.claims)
    }

    /// Whether the cached keys are due for a refresh.
    fn keys_stale(&self) -> bool {
        let state = self.state.read().unwrap();
        match state.refresh_after {
            None => true,
            Some(t) => SystemTime::now() >= t,
        }
    }

    /// Fetch the JWK set from Google, rebuild the in-memory keys, and persist to disk.
    pub async fn refresh_keys(&self) -> Result<()> {
        let resp = crate::http_client::client().get(FIREBASE_JWKS_URL).send().await?.error_for_status()?;
        let ttl = max_age(resp.headers()).unwrap_or(DEFAULT_KEY_TTL);
        let body = resp.text().await?;
        self.install_keys(&body, SystemTime::now() + ttl)?;
        self.write_cache(&body, ttl);
        tracing::debug!("refreshed Firebase signing keys");
        Ok(())
    }

    /// Parse a JWK set body into decoding keys and store them with a refresh deadline.
    fn install_keys(&self, body: &str, refresh_after: SystemTime) -> Result<()> {
        let jwks: JwkSet = serde_json::from_str(body).context("parsing JWK set")?;
        let mut keys = HashMap::new();
        for jwk in jwks.keys {
            if let Ok(key) = DecodingKey::from_rsa_components(&jwk.n, &jwk.e) {
                keys.insert(jwk.kid, key);
            }
        }
        if keys.is_empty() {
            return Err(anyhow!("JWK set contained no usable RSA keys"));
        }
        let mut state = self.state.write().unwrap();
        state.keys = keys;
        state.refresh_after = Some(refresh_after);
        Ok(())
    }

    /// Load keys from the disk cache, if configured and present. Best-effort.
    fn load_cache(&self) {
        let Some(path) = &self.cache_path else { return };
        let Ok(raw) = std::fs::read_to_string(path) else { return };
        let Ok(cached) = serde_json::from_str::<CachedJwks>(&raw) else { return };
        let refresh_after = SystemTime::UNIX_EPOCH + Duration::from_secs(cached.refresh_after_unix);
        if let Err(e) = self.install_keys(&cached.body, refresh_after) {
            tracing::warn!("ignoring unusable Firebase key cache: {e}");
        } else {
            tracing::debug!("loaded Firebase keys from cache");
        }
    }

    /// Persist the JWK set to the disk cache, if configured. Best-effort.
    fn write_cache(&self, body: &str, ttl: Duration) {
        let Some(path) = &self.cache_path else { return };
        let refresh_after_unix = SystemTime::now()
            .checked_add(ttl)
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let cached = CachedJwks { body: body.to_owned(), refresh_after_unix };
        if let Ok(json) = serde_json::to_string(&cached) {
            if let Err(e) = std::fs::write(path, json) {
                tracing::warn!("could not write Firebase key cache: {e}");
            }
        }
    }
}

/// A single RSA JWK (only the fields we need).
#[derive(Deserialize)]
struct Jwk {
    kid: String,
    n: String,
    e: String,
}

#[derive(Deserialize)]
struct JwkSet {
    keys: Vec<Jwk>,
}

/// Parse `max-age` (seconds) from a `Cache-Control` header.
fn max_age(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let cc = headers.get(reqwest::header::CACHE_CONTROL)?.to_str().ok()?;
    for part in cc.split(',') {
        let part = part.trim();
        if let Some(secs) = part.strip_prefix("max-age=") {
            return secs.parse().ok().map(Duration::from_secs);
        }
    }
    None
}

// ── axum integration ──────────────────────────────────────────────────────────

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::StatusCode;

/// Axum extractor for a verified Firebase user. Put it in a handler's arguments to
/// require a valid `Authorization: Bearer <id-token>`; rejects with `401` otherwise.
///
/// Requires an `Extension<Arc<FirebaseVerifier>>` on the router (see
/// [`crate::http::attach_auth`]).
pub struct AuthUser(pub FirebaseClaims);

impl<S: Send + Sync> FromRequestParts<S> for AuthUser {
    type Rejection = (StatusCode, &'static str);

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let mut user = authenticate(parts).await?;
        // Which organisation it acts as (`crate::acting`), now that we know who it is. A
        // failure to tell is acting as nobody in particular, never a refused request.
        if let Some(Some(services)) = parts.extensions.get::<Option<Arc<crate::services::Services>>>() {
            let header = parts.headers.get(crate::acting::ACTING_HEADER).and_then(|v| v.to_str().ok());
            let administrator = services.super_admins.could(&user.0);
            match crate::acting::resolve(services, &user.0.sub, header, administrator).await {
                Ok(acting) => user.0.acting = acting,
                Err(e) => tracing::debug!("could not tell which organisation a request acts as: {e:#}"),
            }
        }
        // Who the request was, for the statistics and the journal — only now that it has
        // been verified, whichever way.
        if let Some(caller) = parts.extensions.get::<crate::stats::Caller>() {
            caller.set(&user.0.sub);
            if let Some(acting) = &user.0.acting {
                caller.set_acting(acting);
            }
        }
        Ok(user)
    }
}

async fn authenticate(parts: &mut Parts) -> Result<AuthUser, (StatusCode, &'static str)> {
    let verifier = parts
        .extensions
        .get::<Arc<FirebaseVerifier>>()
        .cloned()
        .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "auth not configured"))?;

    let token = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));

    let Some(token) = token else {
        // No token at all. On a venue machine that can still be somebody: the person
        // at its keyboard, who may have no account and no internet to make one with.
        // Only from loopback — see `local_operator`, where the reasoning lives — and
        // only where a machine installed the identity, which the cloud never does.
        if let Some(operator) = parts.extensions.get::<Arc<crate::LocalOperator>>()
            && from_this_machine(parts)
        {
            return Ok(AuthUser(operator.claims()));
        }
        return Err((StatusCode::UNAUTHORIZED, "missing bearer token"));
    };

    // A venue token is not a JWT and there is nothing to verify it against but this
    // machine's own store, so it is recognised by its prefix and looked up. Checked
    // first because feeding it to the JWT verifier would only produce a confusing
    // parse error in the log.
    if token.starts_with(crate::venue::TOKEN_PREFIX) {
        return venue_claims(parts, token)
            .await
            .ok_or((StatusCode::UNAUTHORIZED, "invalid token"));
    }
    // An API key: looked up in this server's own store, like a venue token.
    if token.starts_with(crate::api_keys::PREFIX) {
        // Three keys that are not keys from one address and it is out for half an hour,
        // with a right key or a wrong one (`rate_limit::API_KEY`).
        let who = crate::rate_limit::address_of(&parts.headers, &parts.extensions);
        if crate::rate_limit::API_KEY.out(&who).is_some() {
            return Err((StatusCode::TOO_MANY_REQUESTS, "too many wrong API keys from here; try again in half an hour"));
        }
        return match key_claims(parts, token).await {
            Some(user) => Ok(user),
            None => {
                crate::rate_limit::API_KEY.strike(&who, token);
                Err((StatusCode::UNAUTHORIZED, "invalid API key"))
            }
        };
    }

    match verifier.verify(token).await {
        Ok(claims) => Ok(AuthUser(claims)),
        // The same keyboard `LocalOperator` trusts, holding the account it signed in with
        // before the signal went: see the module header.
        Err(_)
            if parts.extensions.get::<Arc<crate::LocalOperator>>().is_some()
                && from_this_machine(parts) =>
        {
            match verifier.verify_offline(token, OFFLINE_GRACE).await {
                Ok(claims) => Ok(AuthUser(claims)),
                Err(e) => {
                    tracing::debug!("token rejected: {e}");
                    Err((StatusCode::UNAUTHORIZED, "invalid token"))
                }
            }
        }
        Err(e) => {
            tracing::debug!("token rejected: {e}");
            Err((StatusCode::UNAUTHORIZED, "invalid token"))
        }
    }
}

/// As [`AuthUser`], for a route the public may also reach.
///
/// `None` is nobody signed in. Only put this on a handler that goes on to decide what an
/// anonymous caller may see — [`crate::access::effective_role_or_public`] is that
/// decision — because on its own this extractor asserts nothing and refuses nothing.
///
/// **A token that was sent and did not verify is still a `401`.** Falling back to the
/// public view for a bad token would be the worst of both: somebody whose session quietly
/// expired would see a stripped-down page with no sign that they were no longer signed
/// in, and would report it as data having gone missing. Sending no token is a statement;
/// sending a broken one is a mistake, and the two get different answers.
pub struct MaybeAuthUser(pub Option<FirebaseClaims>);

impl<S: Send + Sync> FromRequestParts<S> for MaybeAuthUser {
    type Rejection = (StatusCode, &'static str);

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let sent_a_token = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("Bearer "));

        match AuthUser::from_request_parts(parts, state).await {
            Ok(AuthUser(claims)) => Ok(MaybeAuthUser(Some(claims))),
            // The local-operator path inside `AuthUser` also runs with no token, so a
            // venue machine's own keyboard resolves to that person here too rather than
            // to the public — which is right, and is why this delegates instead of
            // re-reading the header itself.
            Err(rejection) if !sent_a_token => {
                if rejection.0 == StatusCode::UNAUTHORIZED {
                    Ok(MaybeAuthUser(None))
                } else {
                    Err(rejection)
                }
            }
            Err(rejection) => Err(rejection),
        }
    }
}

/// Whether the request came from the machine running this server.
///
/// Reads the peer address, which the client cannot set — a `Host` or `Origin` header
/// would be the obvious thing to look at and is exactly the wrong thing, because anybody
/// on the venue's wifi can send whichever they like. Absent connection info is treated as
/// "not this machine": a server that was not started with it should refuse rather than
/// guess, since guessing wrong here hands out an owner.
#[cfg(feature = "auth")]
fn from_this_machine(parts: &Parts) -> bool {
    parts
        .extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|info| info.0.ip().is_loopback())
}

/// The identity behind a venue token, if it names a live session.
///
/// Produces the same [`FirebaseClaims`] every handler already expects, so nothing
/// downstream has to know that some people signed in with a phrase said out loud: the
/// role comes from the event's membership exactly as it does for a real account, and the
/// audit trail records the name they gave.
///
/// The session is found by scanning the events this machine holds, because the token is
/// presented on routes whose event is only known after extraction. That is one read per
/// event and only for venue tokens; a machine at a venue holds a handful of events.
#[cfg(feature = "auth")]
async fn venue_claims(parts: &axum::http::request::Parts, token: &str) -> Option<AuthUser> {
    let services = parts
        .extensions
        .get::<Option<Arc<crate::services::Services>>>()
        .cloned()
        .flatten()?;

    for event in services.events.list().await.ok()? {
        let Ok(Some(session)) = services.venue.session_for(&event.slug, token).await else {
            continue;
        };
        let now = jsonwebtoken::get_current_timestamp();
        let expires = chrono::DateTime::parse_from_rfc3339(&session.expires_at)
            .map(|t| t.timestamp() as u64)
            .unwrap_or(now);
        return Some(AuthUser(FirebaseClaims {
            sub: session.uid,
            email: None,
            email_verified: Some(false),
            // The name they typed, so every screen and every change is attributed to
            // something a person recognises rather than to `venue:e-1:anna`.
            name: Some(session.name),
            picture: None,
            exp: expires,
            iat: now,
            auth_time: None,
            key: None,
            acting: None,
        }));
    }
    None
}

/// The person behind an API key, carrying the key's limits.
///
/// No email: an address is what claims invitations and what an administrator can be named by,
/// and a key must do neither on its owner's behalf. The name is the owner's as last seen, so
/// the history reads as the person who made the key.
#[cfg(feature = "auth")]
async fn key_claims(parts: &axum::http::request::Parts, token: &str) -> Option<AuthUser> {
    let services = parts
        .extensions
        .get::<Option<Arc<crate::services::Services>>>()
        .cloned()
        .flatten()?;
    let core = services.events.core_handle_ref();
    let key = match crate::api_keys::verify(core, token).await {
        Ok(key) => key?,
        Err(e) => {
            tracing::warn!("could not check an API key: {e:#}");
            return None;
        }
    };
    let grant = crate::api_keys::grant_of(&key)?;
    crate::api_keys::touch(core, &key).await;
    let name = services.users.get(&key.created_by).await.ok().flatten().and_then(|p| p.name);
    let now = jsonwebtoken::get_current_timestamp();
    Some(AuthUser(FirebaseClaims {
        sub: key.created_by,
        email: None,
        email_verified: Some(false),
        name,
        picture: None,
        exp: now + 3600,
        iat: now,
        auth_time: None,
        key: Some(grant),
        acting: None,
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use jsonwebtoken::{encode, EncodingKey, Header};

    // A throwaway RSA keypair (2048-bit) for signing test tokens. Generated once for
    // tests only — not a real credential.
    const TEST_PRIV_PEM: &str = include_str!("../tests/data/test_rsa_pkcs8.pem");
    const TEST_PUB_N: &str = include_str!("../tests/data/test_rsa_n.txt");
    const TEST_PUB_E: &str = "AQAB";
    const TEST_KID: &str = "testkey";
    const TEST_PROJECT: &str = "steel-test-project";

    pub(crate) fn verifier_with_test_key() -> FirebaseVerifier {
        let v = FirebaseVerifier {
            project_id: TEST_PROJECT.to_owned(),
            issuer: format!("https://securetoken.google.com/{TEST_PROJECT}"),
            leeway_secs: 0,
            cache_path: None,
            state: RwLock::new(KeyState { keys: HashMap::new(), refresh_after: None }),
        };
        let body = format!(
            r#"{{"keys":[{{"kid":"{TEST_KID}","kty":"RSA","alg":"RS256","use":"sig","n":"{}","e":"{TEST_PUB_E}"}}]}}"#,
            TEST_PUB_N.trim()
        );
        v.install_keys(&body, SystemTime::now() + Duration::from_secs(3600)).unwrap();
        v
    }

    pub(crate) fn mint(claims: &serde_json::Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(TEST_KID.to_owned());
        let key = EncodingKey::from_rsa_pem(TEST_PRIV_PEM.as_bytes()).unwrap();
        encode(&header, claims, &key).unwrap()
    }

    fn now() -> u64 {
        jsonwebtoken::get_current_timestamp()
    }

    #[tokio::test]
    async fn accepts_valid_token() {
        let v = verifier_with_test_key();
        let token = mint(&serde_json::json!({
            "sub": "uid-123", "email": "a@b.c", "email_verified": true,
            "aud": TEST_PROJECT, "iss": v.issuer, "iat": now(), "exp": now() + 3600,
        }));
        let claims = v.verify(&token).await.unwrap();
        assert_eq!(claims.sub, "uid-123");
        assert_eq!(claims.to_user_info().email.as_deref(), Some("a@b.c"));
    }

    #[tokio::test]
    async fn rejects_expired_token() {
        let v = verifier_with_test_key();
        let token = mint(&serde_json::json!({
            "sub": "uid-123", "aud": TEST_PROJECT, "iss": v.issuer,
            "iat": now() - 7200, "exp": now() - 3600,
        }));
        assert!(v.verify(&token).await.is_err());
    }

    #[tokio::test]
    async fn a_venue_machine_takes_its_own_keyboards_token_for_a_while_past_expiry() {
        let v = verifier_with_test_key();
        let lapsed = mint(&serde_json::json!({
            "sub": "uid-123", "aud": TEST_PROJECT, "iss": v.issuer,
            "iat": now() - 5 * 3600, "exp": now() - 4 * 3600,
        }));
        assert_eq!(v.verify_offline(&lapsed, OFFLINE_GRACE).await.unwrap().sub, "uid-123");

        let ancient = mint(&serde_json::json!({
            "sub": "uid-123", "aud": TEST_PROJECT, "iss": v.issuer,
            "iat": now() - 100 * 3600, "exp": now() - 99 * 3600,
        }));
        assert!(v.verify_offline(&ancient, OFFLINE_GRACE).await.is_err());

        let elsewhere = mint(&serde_json::json!({
            "sub": "uid-123", "aud": "some-other-project", "iss": v.issuer,
            "iat": now() - 5 * 3600, "exp": now() - 4 * 3600,
        }));
        assert!(v.verify_offline(&elsewhere, OFFLINE_GRACE).await.is_err(), "the rest is checked as ever");
    }

    #[tokio::test]
    async fn rejects_wrong_audience() {
        let v = verifier_with_test_key();
        let token = mint(&serde_json::json!({
            "sub": "uid-123", "aud": "some-other-project", "iss": v.issuer,
            "iat": now(), "exp": now() + 3600,
        }));
        assert!(v.verify(&token).await.is_err());
    }

    #[tokio::test]
    async fn rejects_unknown_kid() {
        let v = verifier_with_test_key();
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("not-our-key".to_owned());
        let key = EncodingKey::from_rsa_pem(TEST_PRIV_PEM.as_bytes()).unwrap();
        let token = encode(
            &header,
            &serde_json::json!({
                "sub": "uid", "aud": TEST_PROJECT, "iss": v.issuer,
                "iat": now(), "exp": now() + 3600,
            }),
            &key,
        )
        .unwrap();
        assert!(v.verify(&token).await.is_err());
    }
}
