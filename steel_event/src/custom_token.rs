//! Minting a Firebase custom token, so a machine that cannot run a sign-in can still have
//! a session.
//!
//! Everywhere else in steel the servers are **resource servers**: they verify tokens
//! against Google's public keys and hold nothing that could make one ([`crate::auth`]).
//! This module is the exception, and it is worth being plain about what it changes. A
//! service-account key can mint a token for **any uid in the project**, without a password,
//! without a second factor, and without leaving a trace at Google. Verification needs a
//! public key; this needs a private one.
//!
//! So: it lives on **steel_online only**. Not on a venue machine, not in a shipped
//! application, not in the frontend bundle. A deployment that does not configure it simply
//! has no pairing — the routes are not mounted, and the surfaces that would use them say so
//! (see [`crate::pairing`]).
//!
//! # What a custom token is
//!
//! A short JWT signed with the service account's key and addressed to Google's identity
//! service, saying "this uid, please". The client exchanges it through
//! `signInWithCustomToken`, and from that point holds an ordinary Firebase session —
//! ordinary ID tokens, ordinary refresh, ordinary `onAuthStateChanged`. Nothing downstream
//! of the sign-in knows a pairing happened, which is the point: no second identity system,
//! no route that has to accept two kinds of token.
//!
//! It is **not** the Admin SDK. Minting is signing a JWT with claims Google specifies, and
//! `jsonwebtoken` — already here for verification — does the whole of it.

use anyhow::{anyhow, Context, Result};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};

/// Who a custom token is addressed to. Fixed by Google.
const AUDIENCE: &str =
    "https://identitytoolkit.googleapis.com/google.identity.identitytoolkit.v1.IdentityToolkit";

/// How long a minted token may be exchanged for. Google's ceiling is an hour; this is far
/// shorter because the client exchanges it the moment it arrives, and a token that outlives
/// its purpose is only a thing to steal.
const LIFETIME_SECONDS: i64 = 300;

/// The parts of a service-account JSON this needs.
#[derive(Debug, Clone, Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default)]
    project_id: String,
}

/// Where an assertion is exchanged for an access token. Fixed by Google.
pub(crate) const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";

#[derive(Debug, Serialize)]
struct Claims<'a> {
    iss: &'a str,
    sub: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
    uid: &'a str,
}

/// What Google's OAuth endpoint wants in exchange for an access token: the same key,
/// signing a different sentence.
#[derive(Debug, Serialize)]
struct Assertion<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
}

/// A loaded service-account key, able to mint tokens for its project.
///
/// Cloned freely: the key is parsed once, and the parsed form is what is expensive.
#[derive(Clone)]
pub struct CustomTokens {
    client_email: String,
    key: EncodingKey,
    project_id: String,
}

impl std::fmt::Debug for CustomTokens {
    /// Deliberately says nothing about the key.
    ///
    /// A struct holding a private key gets logged eventually — in a panic, in a `{:?}` on
    /// some larger thing — and the derived version would put the key in that line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomTokens")
            .field("client_email", &self.client_email)
            .field("project_id", &self.project_id)
            .finish_non_exhaustive()
    }
}

impl CustomTokens {
    /// Load from the environment, or `None` when this deployment does not do pairing.
    ///
    /// `FIREBASE_SERVICE_ACCOUNT` is a path to the JSON Google issues;
    /// `FIREBASE_SERVICE_ACCOUNT_JSON` is that same JSON inline, for a deployment whose
    /// secrets arrive as environment variables rather than as files.
    ///
    /// A key that is present but unreadable is an **error**, not a `None`: "no pairing
    /// configured" and "the pairing key is broken" produce the same 404 at the far end and
    /// must not produce the same silence here.
    pub fn from_env() -> Result<Option<Self>> {
        if let Ok(inline) = std::env::var("FIREBASE_SERVICE_ACCOUNT_JSON") {
            if !inline.trim().is_empty() {
                return Self::from_json(&inline).map(Some);
            }
        }
        let Some(path) = std::env::var_os("FIREBASE_SERVICE_ACCOUNT") else {
            return Ok(None);
        };
        let path = std::path::PathBuf::from(path);
        let json = std::fs::read_to_string(&path)
            .with_context(|| format!("reading the service account at {}", path.display()))?;
        Self::from_json(&json).map(Some)
    }

    /// Parse a service-account JSON.
    pub fn from_json(json: &str) -> Result<Self> {
        let account: ServiceAccount =
            serde_json::from_str(json).context("that is not a Firebase service-account JSON")?;
        if account.client_email.is_empty() || account.private_key.is_empty() {
            return Err(anyhow!(
                "the service account has no client_email or private_key — is it the web \
                 config rather than the key?"
            ));
        }
        // The PEM arrives with literal `\n` when it has been through an environment
        // variable, which parses as a key with one enormous line and no delimiters.
        let pem = account.private_key.replace("\\n", "\n");
        let key = EncodingKey::from_rsa_pem(pem.as_bytes())
            .context("the service account's private_key is not a readable RSA PEM")?;
        Ok(Self { client_email: account.client_email, key, project_id: account.project_id })
    }

    /// The project this key belongs to, when the JSON said.
    ///
    /// Worth checking against the project the verifier is configured for: a key from the
    /// wrong project mints tokens that are valid, signed, and rejected at the far end for
    /// reasons that read like a client bug.
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    /// A token `uid` can exchange for a session.
    pub fn mint(&self, uid: &str) -> Result<String> {
        if uid.is_empty() {
            return Err(anyhow!("a custom token needs a uid"));
        }
        let now = chrono::Utc::now().timestamp();
        let claims = Claims {
            iss: &self.client_email,
            sub: &self.client_email,
            aud: AUDIENCE,
            iat: now,
            exp: now + LIFETIME_SECONDS,
            uid,
        };
        jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &self.key)
            .context("signing a custom token")
    }

    /// An assertion Google's OAuth endpoint exchanges for an access token on `scope`.
    ///
    /// The other half of what a service-account key is for. A custom token above says "let
    /// this person in"; this says "let *me* call an API as this service account", which is
    /// what [`crate::firebase_accounts`] needs to create an account — minting a session for
    /// a uid and creating the uid in the first place are different privileges and different
    /// exchanges, even though one key does both.
    ///
    /// Scope is taken rather than fixed here, so a caller cannot be given more authority
    /// than the thing it is doing needs by a default set in the wrong place.
    pub(crate) fn access_assertion(&self, scope: &str) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let assertion = Assertion {
            iss: &self.client_email,
            scope,
            aud: TOKEN_ENDPOINT,
            iat: now,
            // Google's ceiling for an assertion is an hour. The access token it returns
            // has its own, shorter, life; this is only the window to redeem it in.
            exp: now + 3600,
        };
        jsonwebtoken::encode(&Header::new(Algorithm::RS256), &assertion, &self.key)
            .context("signing an access-token assertion")
    }
}

/// A loaded key for tests, here rather than in the test module so the pairing tests can
/// have one too — they need something that mints, and generating a second way to make one
/// would be two things to keep true.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::CustomTokens;

    /// The repo's test RSA key, the same one the token-verification tests sign with.
    const TEST_PRIV_PEM: &str = include_str!("../tests/data/test_rsa_pkcs8.pem");

    /// A service-account JSON around that key.
    pub(crate) fn a_service_account() -> String {
        serde_json::json!({
            "type": "service_account",
            "project_id": "steel-test",
            "client_email": "steel@steel-test.iam.gserviceaccount.com",
            "private_key": TEST_PRIV_PEM,
        })
        .to_string()
    }

    pub(crate) fn a_key() -> CustomTokens {
        CustomTokens::from_json(&a_service_account()).expect("the repo's test key should load")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::tests_support::a_service_account;

    #[test]
    fn mints_a_token_google_would_recognise() {
        let tokens = CustomTokens::from_json(&a_service_account()).unwrap();
        let token = tokens.mint("user-123").unwrap();

        // Decoded without verifying: this asserts the shape Google requires, which is what
        // is being built here. The signature is `jsonwebtoken`'s business and it has tests.
        let payload = token.split('.').nth(1).unwrap();
        let bytes = base64::Engine::decode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            payload,
        )
        .unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(claims["uid"], "user-123");
        assert_eq!(claims["aud"], AUDIENCE);
        assert_eq!(claims["iss"], "steel@steel-test.iam.gserviceaccount.com");
        assert_eq!(claims["sub"], claims["iss"]);
        let life = claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap();
        assert_eq!(life, LIFETIME_SECONDS);
        assert!(life <= 3600, "Google refuses anything longer than an hour");
    }

    #[test]
    fn a_pem_that_went_through_an_environment_variable_still_loads() {
        // The failure this prevents is a deployment whose secret manager hands over the
        // key with its newlines escaped, which parses as JSON and then not as a key.
        let escaped = a_service_account().replace("\\n", "\\\\n");
        let tokens = CustomTokens::from_json(&escaped).expect("should read an escaped PEM");
        assert!(tokens.mint("user-123").is_ok());
    }

    #[test]
    fn the_web_config_is_refused_with_a_useful_word() {
        // What somebody reaches for first, because it is the Firebase JSON they already
        // have. It has no key in it and never will.
        let web = serde_json::json!({ "apiKey": "AIza…", "projectId": "steel-test" }).to_string();
        let error = CustomTokens::from_json(&web).unwrap_err().to_string();
        assert!(error.contains("client_email") || error.contains("service-account"), "{error}");
    }

    #[test]
    fn the_key_is_not_in_the_debug_output() {
        let tokens = CustomTokens::from_json(&a_service_account()).unwrap();
        let shown = format!("{tokens:?}");
        assert!(!shown.contains("PRIVATE KEY"), "{shown}");
        assert!(!shown.contains("BEGIN"), "{shown}");
        assert!(shown.contains("steel-test"));
    }

    #[test]
    fn a_uid_is_required() {
        let tokens = CustomTokens::from_json(&a_service_account()).unwrap();
        assert!(tokens.mint("").is_err());
    }
}
