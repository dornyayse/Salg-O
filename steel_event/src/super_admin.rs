//! Global super administrators.
//!
//! Super admins bypass per-resource RBAC entirely: they see every organisation and
//! event, private ones included, and act on them with the highest role. That is a large
//! amount of authority, so it is deliberately **not** something any in-app action can
//! grant — there is no "promote to super admin" endpoint to abuse, and compromising an
//! ordinary owner account cannot escalate into it.
//!
//! Instead the set is server configuration, read once at start-up from the environment:
//!
//! - `STEEL_SUPER_ADMIN_UIDS`   — comma-separated Firebase uids
//! - `STEEL_SUPER_ADMIN_EMAILS` — comma-separated email addresses
//!
//! **Emails must be verified.** A match on the `email` claim is only honoured when the
//! token also carries `email_verified`, because an address the user has not proven
//! control of is not evidence of anything. Matching by uid has no such caveat — a uid
//! is issued by Firebase and cannot be chosen — so uids are the stronger option where
//! you know them.

use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};

use crate::auth::FirebaseClaims;
use crate::org::normalise_email;

/// The set of global administrators: what the environment says, plus what has been granted.
///
/// The two halves are different in kind and are kept apart. `uids`/`emails` are the
/// deployment's configuration, read once and never changed by anything the application
/// does. `granted` is [`crate::admin_grants`] — administrators made by other administrators
/// at runtime, stored in the database and re-read on a timer.
///
/// `granted` is behind an `Arc<RwLock<_>>` so that every clone of this struct — and there
/// are many, one per request extension and one inside every `Caller` — sees a grant the
/// moment it is applied. The alternative, threading a store through every authorization
/// check, would make somebody an administrator on the routes that were remembered and not
/// on the ones that were not, which is the worst of the available failures.
#[derive(Debug, Clone, Default)]
pub struct SuperAdmins {
    uids: BTreeSet<String>,
    emails: BTreeSet<String>,
    granted: Arc<RwLock<BTreeSet<String>>>,
}

impl SuperAdmins {
    /// Reads the set from the environment. Absent or empty variables mean "nobody",
    /// which is the correct default: a misconfigured deployment should grant no
    /// authority rather than too much.
    pub fn from_env() -> Self {
        Self {
            uids: split_env("STEEL_SUPER_ADMIN_UIDS"),
            emails: split_env("STEEL_SUPER_ADMIN_EMAILS")
                .iter()
                .map(|e| normalise_email(e))
                .collect(),
            granted: Arc::default(),
        }
    }

    /// Builds from explicit lists, for tests and embedders.
    pub fn new(
        uids: impl IntoIterator<Item = String>,
        emails: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            uids: uids.into_iter().collect(),
            emails: emails.into_iter().map(|e| normalise_email(&e)).collect(),
            granted: Arc::default(),
        }
    }

    /// Whether anyone is configured at all.
    pub fn is_empty(&self) -> bool {
        self.uids.is_empty() && self.emails.is_empty()
    }

    /// How many entries are configured, for a start-up log line.
    pub fn len(&self) -> usize {
        self.uids.len() + self.emails.len()
    }

    /// Whether these verified claims belong to a super admin.
    ///
    /// Never for an API key: a key acts as its owner on events, not as the deployment.
    ///
    /// Nor for one acting as a club (`crate::acting`): an administrator who chose a club is that
    /// club's member and nothing more, until they choose the administrator again.
    pub fn contains(&self, claims: &FirebaseClaims) -> bool {
        self.could(claims) && !claims.acting.as_ref().is_some_and(|a| a.club().is_some())
    }

    /// Whether these claims belong to somebody who *may* act as an administrator, whatever they
    /// act as now — what offering the choice asks.
    pub fn could(&self, claims: &FirebaseClaims) -> bool {
        if claims.key.is_some() {
            return false;
        }
        self.covers(&claims.sub, claims.email.as_deref(), claims.email_verified == Some(true))
    }

    /// The same question asked of an identity that is not a live token — a stored
    /// [`UserProfile`](crate::user::UserProfile), when the administrator list is being
    /// shown rather than enforced.
    ///
    /// It is the rule itself, with [`contains`](Self::contains) delegating to it, because
    /// two copies of "is this person an administrator" is how a display comes to disagree
    /// with an authorisation — and the display is the one people would believe.
    pub fn covers(&self, uid: &str, email: Option<&str>, email_verified: bool) -> bool {
        if self.uids.contains(uid) || self.is_granted(uid) {
            return true;
        }
        // Unverified addresses are ignored: the user has not shown they control it.
        if !email_verified {
            return false;
        }
        email
            .map(normalise_email)
            .is_some_and(|email| self.emails.contains(&email))
    }

    /// Whether this uid is an administrator because the *environment* says so.
    ///
    /// The question the administration page asks before offering to remove somebody: a
    /// configured administrator comes back on the next restart whatever the store says, so
    /// the only honest answer there is to say where it comes from.
    pub fn is_configured_uid(&self, uid: &str) -> bool {
        self.uids.contains(uid)
    }

    /// As above, for somebody configured by their (verified) address instead.
    pub fn is_configured_email(&self, email: Option<&str>, email_verified: bool) -> bool {
        if !email_verified {
            return false;
        }
        email.map(normalise_email).is_some_and(|email| self.emails.contains(&email))
    }

    /// Whether this uid holds a grant made at runtime.
    pub fn is_granted(&self, uid: &str) -> bool {
        self.granted.read().is_ok_and(|granted| granted.contains(uid))
    }

    /// Replaces the granted set with what the store holds.
    ///
    /// Wholesale rather than one at a time, because the store is the truth and this is a
    /// copy of it: applying a difference would need the two to already agree, which after a
    /// missed refresh or a change on another replica they may not.
    pub fn adopt_granted(&self, uids: BTreeSet<String>) {
        // A poisoned lock means another thread panicked while holding it. The set is a
        // `BTreeSet<String>` being replaced wholesale, so there is no half-written state to
        // protect and refusing to update would leave this replica permanently stale.
        match self.granted.write() {
            Ok(mut held) => *held = uids,
            Err(poisoned) => *poisoned.into_inner() = uids,
        }
    }

    /// The uids granted at runtime.
    pub fn granted_uids(&self) -> BTreeSet<String> {
        self.granted.read().map(|held| held.clone()).unwrap_or_default()
    }

    /// How many people can administer this deployment, counting both halves.
    ///
    /// Configured *emails* are counted as one each, which slightly overcounts if nobody
    /// holds one — but this exists to refuse removing the last administrator, and
    /// overcounting there would let the last one go. So the caller passes the uids it knows
    /// hold a configured address, and the count is of people rather than of entries.
    pub fn administrator_uids(&self, by_email: impl IntoIterator<Item = String>) -> BTreeSet<String> {
        let mut all: BTreeSet<String> = self.uids.iter().cloned().collect();
        all.extend(self.granted_uids());
        all.extend(by_email);
        all
    }
}

fn split_env(key: &str) -> BTreeSet<String> {
    std::env::var(key)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(sub: &str, email: Option<&str>, verified: Option<bool>) -> FirebaseClaims {
        FirebaseClaims {
            sub: sub.to_owned(),
            email: email.map(str::to_owned),
            email_verified: verified,
            name: None,
            picture: None,
            exp: 0,
            iat: 0,
            auth_time: None,
            key: None,
            acting: None,
        }
    }

    #[test]
    fn empty_by_default() {
        let admins = SuperAdmins::default();
        assert!(admins.is_empty());
        assert!(!admins.contains(&claims("anyone", Some("a@b.c"), Some(true))));
    }

    #[test]
    fn matches_by_uid_regardless_of_email_state() {
        let admins = SuperAdmins::new(["uid-1".into()], []);
        assert!(admins.contains(&claims("uid-1", None, None)));
        assert!(!admins.contains(&claims("uid-2", None, None)));
    }

    #[test]
    fn matches_verified_email_case_insensitively() {
        let admins = SuperAdmins::new([], ["Boss@Example.COM".into()]);
        assert!(admins.contains(&claims("x", Some("boss@example.com"), Some(true))));
        assert!(admins.contains(&claims("x", Some("BOSS@EXAMPLE.COM"), Some(true))));
    }

    #[test]
    fn rejects_unverified_email() {
        let admins = SuperAdmins::new([], ["boss@example.com".into()]);
        // The whole point: claiming an address is not the same as controlling it.
        assert!(!admins.contains(&claims("x", Some("boss@example.com"), Some(false))));
        assert!(!admins.contains(&claims("x", Some("boss@example.com"), None)));
    }

    #[test]
    fn other_emails_are_not_admins() {
        let admins = SuperAdmins::new([], ["boss@example.com".into()]);
        assert!(!admins.contains(&claims("x", Some("someone@example.com"), Some(true))));
    }
}
