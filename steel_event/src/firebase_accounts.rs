//! Creating an account — the one thing steel does *to* an identity rather than with one.
//!
//! Everywhere else the servers are resource servers: a token arrives, it is verified against
//! Google's public keys, and steel forms an opinion about what its holder may do
//! ([`crate::auth`]). What that leaves undone turns up at every club — somebody has to time
//! Saturday's race, has no account, will not make one on a phone in a car park, and cannot use
//! Google because the club laptop signs in as the club. The event passphrase
//! ([`crate::venue`]) is right for a helper and wrong for a person who needs an account of
//! their own: it is event-scoped, cannot own anything, and disappears with the race.
//!
//! **Needs the service-account key** ([`crate::custom_token`]), the same one pairing uses, with
//! the warning sharpened: a key that can mint a session for any uid can also make the uid. Held
//! by steel_online alone. No key, no route, and the button says so rather than failing at the
//! far end.
//!
//! **Deliberately nothing else.** No listing, deleting, password reset, disabling or bulk
//! import: Firebase's console does all of those, is already the source of truth, and every one
//! of them widens what reaching an administrator's session is worth. One at a time, too — a
//! loop creating fifty accounts from a spreadsheet is a different feature with different
//! failure modes, and nobody has asked for it.
//!
//! The account is ordinary from the moment it exists: password sign-in, an address, optionally
//! a display name, and a token downstream cannot distinguish from a Google one. No second
//! identity system, which is why pairing was built the way it was.

use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::custom_token::{CustomTokens, TOKEN_ENDPOINT};
use crate::org::normalise_email;

/// The API this calls, and the authority it asks for.
///
/// `identitytoolkit` rather than `cloud-platform`: the broad scope would let this key do
/// anything the service account can do in the project, and an access token is a bearer
/// credential that lives in this process's memory for an hour.
const SCOPE: &str = "https://www.googleapis.com/auth/identitytoolkit";

/// Where accounts are created. The project is appended by [`FirebaseAccounts::create`].
const IDENTITY_BASE: &str = "https://identitytoolkit.googleapis.com";

/// How long to wait on Google. Generous next to the rest of the API, because this is one
/// deliberate press by one administrator rather than anything on a page-load path.
const TIMEOUT: Duration = Duration::from_secs(15);

/// Renew an access token this long before it expires, so a call never starts with one that
/// dies in flight.
const RENEW_EARLY: Duration = Duration::from_secs(60);

/// The shortest password this will set.
///
/// Firebase's own floor is six. This asks for more because of who chooses it: not the
/// account's owner picking something they will remember, but an administrator typing
/// something for somebody else, once, under time pressure — which is exactly the situation
/// that produces `password`. The dialog offers to generate one.
pub const MIN_PASSWORD: usize = 8;

/// Google's ceiling, refused here so the far end does not have to.
const MAX_PASSWORD: usize = 4096;

/// What an administrator asked for.
#[derive(Clone, Deserialize)]
pub struct NewAccount {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub display_name: Option<String>,
    /// Whether to record the address as proven.
    ///
    /// Off by default, and worth understanding before turning on: a verified address is
    /// what `STEEL_SUPER_ADMIN_EMAILS` matches on ([`crate::super_admin`]), so this is not
    /// only cosmetic. Nobody has proven anything here — an administrator typed an address —
    /// and the honest default is to say so.
    #[serde(default)]
    pub email_verified: bool,
}

impl std::fmt::Debug for NewAccount {
    /// Says nothing about the password.
    ///
    /// The derived version would put it in a log line the first time this struct appeared
    /// inside something larger that got `{:?}`'d, and a password in a log is a password
    /// that has to be changed everywhere the log went.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewAccount")
            .field("email", &self.email)
            .field("display_name", &self.display_name)
            .field("email_verified", &self.email_verified)
            .finish_non_exhaustive()
    }
}

/// The account that now exists.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreatedAccount {
    /// The Firebase uid, which is what every membership list and change entry is written
    /// in — so it is the field an administrator is most likely to want to copy.
    pub uid: String,
    /// The address as stored — trimmed and lowercased, which is not always what was typed.
    pub email: String,
    /// The display name as stored, once trimmed and with an empty box read as no name.
    ///
    /// Carried back so the caller records exactly what Firebase holds rather than what was
    /// asked for; the two differ by whatever `check` tidied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// Why a creation did not happen.
#[derive(Debug)]
pub enum AccountError {
    /// The request was answerable and the answer is no. The string is shown to the
    /// administrator, so it is written for them rather than for a log.
    Refused(String),
    /// Something on our side or Google's. Not shown; logged.
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for AccountError {
    fn from(e: anyhow::Error) -> Self {
        AccountError::Failed(e)
    }
}

/// A request that has been checked and tidied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Checked {
    pub email: String,
    pub password: String,
    pub display_name: Option<String>,
    pub email_verified: bool,
}

/// Checks and tidies a request, before any of it reaches Google.
///
/// Here rather than at the far end for the ordinary reason: the answers are better. Google
/// refuses a short password with `WEAK_PASSWORD : Password should be at least 6 characters`,
/// which is true, unhelpful, and does not mention the rule this deployment actually applies.
pub(crate) fn check(request: &NewAccount) -> Result<Checked, String> {
    let email = normalise_email(request.email.trim());
    // Not a full address grammar — that is a famously bad idea and Google validates it
    // anyway. This catches the things that are certainly wrong and would otherwise cost a
    // round trip: nothing typed, a name with no domain, two addresses pasted together.
    if email.is_empty() {
        return Err("an email address is needed".to_owned());
    }
    if email.split('@').count() != 2 || email.starts_with('@') || email.ends_with('@') {
        return Err("that does not look like an email address".to_owned());
    }
    if email.contains(char::is_whitespace) {
        return Err("an email address cannot contain a space".to_owned());
    }

    if request.password.chars().count() < MIN_PASSWORD {
        return Err(format!("the password needs at least {MIN_PASSWORD} characters"));
    }
    if request.password.len() > MAX_PASSWORD {
        return Err("that password is too long".to_owned());
    }

    // An empty box is no name rather than a name that is empty: Firebase would store the
    // empty string and every screen would show a person with a blank where a name goes.
    let display_name = request
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned);

    Ok(Checked {
        email,
        password: request.password.clone(),
        display_name,
        email_verified: request.email_verified,
    })
}

/// Turns Google's answer into something to show an administrator.
///
/// Identity Toolkit reports its refusals as a `SCREAMING_CASE` code in an error message.
/// The three that matter are things the administrator can fix in the dialog they are
/// looking at; everything else is passed through as-is rather than translated into a guess,
/// because a wrong explanation is worse than an unfamiliar code.
pub(crate) fn refusal(status: u16, body: &str) -> AccountError {
    let code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let head = code.split(':').next().unwrap_or_default().trim().to_owned();

    match head.as_str() {
        "EMAIL_EXISTS" => AccountError::Refused("that address already has an account".to_owned()),
        "INVALID_EMAIL" => AccountError::Refused("Firebase refused that email address".to_owned()),
        "WEAK_PASSWORD" => {
            AccountError::Refused("Firebase refused that password as too weak".to_owned())
        }
        // Password sign-in switched off in the Firebase console. Worth naming, because
        // nothing else in steel would ever have told the operator.
        "OPERATION_NOT_ALLOWED" => AccountError::Refused(
            "email and password sign-in is turned off for this Firebase project".to_owned(),
        ),
        "TOO_MANY_ATTEMPTS_TRY_LATER" => {
            AccountError::Refused("Firebase is rate-limiting this project — try again".to_owned())
        }
        // A 401 or 403 here is the key, not the request: wrong project, revoked key, or the
        // Identity Toolkit API not enabled. That is the operator's problem and it is worth
        // saying which of ours it is, since the alternative reads as "creating users is
        // broken".
        _ if status == 401 || status == 403 => AccountError::Refused(format!(
            "Firebase refused this deployment's service-account key ({status}). It needs the \
             Identity Toolkit API enabled and the Service Account Token Creator role."
        )),
        "" => AccountError::Failed(anyhow!("identity toolkit answered {status}")),
        other => AccountError::Refused(format!("Firebase refused this: {other}")),
    }
}

/// An access token, and when it stops being usable.
struct Access {
    token: String,
    expires: Instant,
}

/// The service-account key, pointed at the project's accounts.
pub struct FirebaseAccounts {
    tokens: CustomTokens,
    project_id: String,
    client: reqwest::Client,
    /// Cached because one press by an administrator would otherwise cost two round trips to
    /// Google, and the second one is the same answer every time for an hour.
    access: Mutex<Option<Access>>,
    /// Where the two Google endpoints are. Overridden only by tests, which point them at a
    /// server on localhost; there is no environment variable for it, because an identity
    /// endpoint that can be moved from outside the binary is a way to have accounts created
    /// somewhere else.
    token_endpoint: String,
    identity_base: String,
}

impl std::fmt::Debug for FirebaseAccounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FirebaseAccounts").field("project_id", &self.project_id).finish_non_exhaustive()
    }
}

impl FirebaseAccounts {
    /// Builds from a loaded key.
    ///
    /// `project_id` is the project accounts are created in. The key usually names it; a
    /// caller passes the deployment's own so that a key from the wrong project fails at the
    /// first attempt with Google's own words, rather than silently creating accounts in a
    /// project nobody is verifying tokens against.
    pub fn new(tokens: CustomTokens, project_id: String) -> Self {
        Self {
            tokens,
            project_id,
            client: crate::http_client::client(),
            access: Mutex::new(None),
            token_endpoint: TOKEN_ENDPOINT.to_owned(),
            identity_base: IDENTITY_BASE.to_owned(),
        }
    }

    /// The project accounts are created in.
    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    /// Points both endpoints at a test server.
    #[cfg(test)]
    pub(crate) fn against(mut self, base: &str) -> Self {
        self.token_endpoint = format!("{base}/token");
        self.identity_base = base.to_owned();
        self
    }

    /// A usable access token, from the cache when there is one.
    async fn access_token(&self) -> Result<String> {
        let mut held = self.access.lock().await;
        if let Some(access) = held.as_ref().filter(|a| Instant::now() < a.expires) {
            return Ok(access.token.clone());
        }

        let assertion = self.tokens.access_assertion(SCOPE)?;
        let response = self
            .client
            .post(&self.token_endpoint)
            .timeout(TIMEOUT)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", &assertion),
            ])
            .send()
            .await
            .context("asking Google for an access token")?;

        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            // The body is Google's, and it says useful things like `invalid_grant` for a
            // clock that is wrong. It carries no secret of ours — the assertion went the
            // other way.
            return Err(anyhow!("Google refused the service-account assertion ({status}): {body}"));
        }

        #[derive(Deserialize)]
        struct Granted {
            access_token: String,
            expires_in: u64,
        }
        let granted: Granted =
            serde_json::from_str(&body).context("reading Google's access-token answer")?;

        let life = Duration::from_secs(granted.expires_in).saturating_sub(RENEW_EARLY);
        *held = Some(Access {
            token: granted.access_token.clone(),
            expires: Instant::now() + life,
        });
        Ok(granted.access_token)
    }

    /// Creates the account, or says why not.
    pub async fn create(&self, request: &NewAccount) -> Result<CreatedAccount, AccountError> {
        let checked = check(request).map_err(AccountError::Refused)?;

        let token = self.access_token().await?;
        let url = format!("{}/v1/projects/{}/accounts", self.identity_base, self.project_id);

        // Built by hand rather than by serialising `Checked`, so the password cannot end up
        // somewhere else by a field being added to that struct later.
        let mut body = serde_json::json!({
            "email": checked.email,
            "password": checked.password,
            "emailVerified": checked.email_verified,
        });
        if let Some(name) = &checked.display_name {
            body["displayName"] = serde_json::Value::String(name.clone());
        }

        let response = self
            .client
            .post(&url)
            .bearer_auth(token)
            .timeout(TIMEOUT)
            .json(&body)
            .send()
            .await
            .map_err(|e| AccountError::Failed(anyhow!("reaching Google: {e}")))?;

        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(refusal(status, &text));
        }

        #[derive(Deserialize)]
        struct Made {
            #[serde(default, rename = "localId")]
            local_id: String,
        }
        let made: Made = serde_json::from_str(&text)
            .map_err(|e| AccountError::Failed(anyhow!("reading Google's answer: {e}")))?;
        if made.local_id.is_empty() {
            return Err(AccountError::Failed(anyhow!(
                "Google accepted the account but named no uid"
            )));
        }

        Ok(CreatedAccount {
            uid: made.local_id,
            email: checked.email,
            display_name: checked.display_name,
        })
    }

    /// Deletes the account at Google — its owner asked, through
    /// [`crate::account_deletion`]. An account that is already gone counts as deleted: the
    /// person is retrying after a failure further along, and the answer they want is yes.
    pub async fn delete(&self, uid: &str) -> Result<(), AccountError> {
        let token = self.access_token().await?;
        let url = format!("{}/v1/projects/{}/accounts:delete", self.identity_base, self.project_id);
        let response = self
            .client
            .post(&url)
            .bearer_auth(token)
            .timeout(TIMEOUT)
            .json(&serde_json::json!({ "localId": uid }))
            .send()
            .await
            .map_err(|e| AccountError::Failed(anyhow!("reaching Google: {e}")))?;

        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        if (200..300).contains(&status) || text.contains("USER_NOT_FOUND") {
            return Ok(());
        }
        Err(refusal(status, &text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked_for(email: &str, password: &str) -> NewAccount {
        NewAccount {
            email: email.to_owned(),
            password: password.to_owned(),
            display_name: None,
            email_verified: false,
        }
    }

    #[test]
    fn an_address_is_lowercased_and_trimmed() {
        // So `Anna@Club.HU` and `anna@club.hu` cannot become two accounts, and so the
        // address matches `STEEL_SUPER_ADMIN_EMAILS`, which normalises the same way.
        let checked = check(&asked_for("  Anna@Club.HU  ", "a-good-password")).unwrap();
        assert_eq!(checked.email, "anna@club.hu");
    }

    #[test]
    fn the_obviously_wrong_addresses_are_refused_here() {
        for bad in ["", "   ", "anna", "@club.hu", "anna@", "a@b@c", "anna @club.hu"] {
            assert!(
                check(&asked_for(bad, "a-good-password")).is_err(),
                "{bad:?} should not have been accepted"
            );
        }
    }

    #[test]
    fn a_short_password_is_refused_with_the_rule_in_the_words() {
        let error = check(&asked_for("anna@club.hu", "short")).unwrap_err();
        assert!(error.contains(&MIN_PASSWORD.to_string()), "{error}");
    }

    #[test]
    fn a_blank_name_is_no_name() {
        let mut request = asked_for("anna@club.hu", "a-good-password");
        request.display_name = Some("   ".to_owned());
        assert_eq!(check(&request).unwrap().display_name, None);

        request.display_name = Some("  Anna Kovács  ".to_owned());
        assert_eq!(check(&request).unwrap().display_name.as_deref(), Some("Anna Kovács"));
    }

    #[test]
    fn the_password_is_not_in_the_debug_output() {
        let request = asked_for("anna@club.hu", "hunter2-and-then-some");
        let shown = format!("{request:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("anna@club.hu"));
    }

    /// The refusals an administrator can act on, in Google's own wire shape.
    #[test]
    fn google_s_codes_become_sentences() {
        let body = |code: &str| {
            serde_json::json!({ "error": { "code": 400, "message": code } }).to_string()
        };

        let shown = |code: &str| match refusal(400, &body(code)) {
            AccountError::Refused(message) => message,
            other => panic!("{code} should be a refusal, got {other:?}"),
        };

        assert!(shown("EMAIL_EXISTS").contains("already has an account"));
        assert!(shown("WEAK_PASSWORD : Password should be at least 6 characters").contains("weak"));
        assert!(shown("OPERATION_NOT_ALLOWED").contains("turned off"));
        // Unknown codes are passed through rather than guessed at.
        assert!(shown("SOMETHING_NEW").contains("SOMETHING_NEW"));
    }

    #[test]
    fn a_rejected_key_says_it_is_the_key() {
        let message = match refusal(403, "{}") {
            AccountError::Refused(message) => message,
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(message.contains("service-account key"), "{message}");
        assert!(message.contains("Identity Toolkit"), "{message}");
    }

    #[test]
    fn an_empty_body_is_ours_to_worry_about_not_the_administrator_s() {
        // Nothing an administrator can do about it, so it is a 500 and a log line rather
        // than a sentence in a dialog.
        assert!(matches!(refusal(500, ""), AccountError::Failed(_)));
    }
}
