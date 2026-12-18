//! Administrators made at runtime, rather than at start-up.
//!
//! [`crate::super_admin`] holds the original arrangement: the set of global administrators is
//! server configuration, read once, so there is no endpoint granting that authority and no way
//! for a compromised session to escalate into it. This module gives part of that up, because the
//! other side kept costing more — a deployment's environment is not somewhere an operator can
//! reach on a Saturday (an Azure setting and a restart, dropping every open connection), and a
//! uid is not something anybody knows in advance, so adding an administrator meant asking them to
//! sign in, copying their uid off this very page, pasting it into a setting and restarting.
//!
//! What is kept:
//!
//! * **Configured administrators cannot be removed here.** They come back on the next restart
//!   whatever this store says, so a button that appeared to remove one would be lying. The
//!   environment is the floor; this store can only add.
//! * **The last administrator cannot be removed.** With no configured administrator left the only
//!   way back is an environment variable and a restart, which on somebody else's deployment is a
//!   support ticket.
//! * **Only somebody steel has already seen can be promoted.** A uid nobody has presented is
//!   either a typo or somebody else's.
//! * Every change is logged with who made it, and the grant records who granted it and when,
//!   because "why is this person an administrator" gets asked months later.
//!
//! **Reaching the other replicas.** The grants are in the database, but
//! [`SuperAdmins`](crate::super_admin::SuperAdmins) is an in-memory set consulted on every
//! request and nothing tells it to look again. [`watch`] re-reads the store on a timer, so a
//! grant made on one replica takes effect on the others within [`REFRESH`]; the replica that made
//! it applies it immediately. That window is the honest cost of keeping the check synchronous —
//! `access.rs` consults it on every event and organisation request, where a database read would
//! be a round trip on the hot path of everything.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::super_admin::SuperAdmins;

/// Where the grants live. One document: the whole set is read at once and is tiny.
pub const ADMIN_GRANTS_NAMESPACE: &str = "settings";
pub const ADMIN_GRANTS_KEY: &str = "super_admins";

/// How often a replica re-reads the grants. See the module note on the window.
pub const REFRESH: Duration = Duration::from_secs(15);

/// Why somebody is an administrator, for a page that has to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdminSource {
    /// From `STEEL_SUPER_ADMIN_UIDS` / `_EMAILS`. Not removable from the application.
    Configured,
    /// Granted here by another administrator.
    Granted,
}

/// One grant, and its provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// The uid of the administrator who granted it.
    pub by: String,
    /// When, RFC3339.
    pub at: String,
}

/// The stored set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminGrants {
    #[serde(default)]
    pub granted: BTreeMap<String, Grant>,
}

impl AdminGrants {
    fn uids(&self) -> BTreeSet<String> {
        self.granted.keys().cloned().collect()
    }
}

/// Reads and writes the grants.
#[derive(Clone)]
pub struct AdminGrantStore {
    core: Core,
}

impl AdminGrantStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// The stored grants, or an empty set when nothing has ever been granted.
    pub async fn load(&self) -> Result<AdminGrants> {
        Ok(self
            .core
            .get::<AdminGrants>(ADMIN_GRANTS_NAMESPACE, ADMIN_GRANTS_KEY)
            .await?
            .unwrap_or_default())
    }

    /// Adds a grant, and returns the whole set as it now stands.
    ///
    /// Granting somebody who already has one refreshes who granted it, which is the
    /// truthful answer: two administrators pressing the same button a week apart is not an
    /// error, and the later one is who to ask about it.
    pub async fn grant(&self, uid: &str, by: &str) -> Result<AdminGrants> {
        let mut grants = self.load().await?;
        grants.granted.insert(
            uid.to_owned(),
            Grant { by: by.to_owned(), at: chrono::Utc::now().to_rfc3339() },
        );
        self.save(&grants).await?;
        Ok(grants)
    }

    /// Removes a grant. Removing one that is not there is not an error — the caller wanted
    /// this uid to not be an administrator, and it is not.
    pub async fn revoke(&self, uid: &str) -> Result<AdminGrants> {
        let mut grants = self.load().await?;
        grants.granted.remove(uid);
        self.save(&grants).await?;
        Ok(grants)
    }

    /// Untracked on purpose.
    ///
    /// The change log is the history of a *race* — it is read back per event, merged across
    /// that event's namespaces, and revertible. An administrator grant belongs to no event,
    /// would never appear in that history, and reverting one through a generic undo is not
    /// something anybody should be able to do by accident. Who granted it is in the document
    /// itself, and the log line names who and when.
    async fn save(&self, grants: &AdminGrants) -> Result<()> {
        self.core.set_untracked(ADMIN_GRANTS_NAMESPACE, ADMIN_GRANTS_KEY, grants).await
    }

    /// Loads the grants into the live administrator set.
    pub async fn apply_to(&self, admins: &SuperAdmins) -> Result<usize> {
        let grants = self.load().await?;
        let uids = grants.uids();
        let count = uids.len();
        admins.adopt_granted(uids);
        Ok(count)
    }

    /// Keeps a replica's in-memory set in step with the store.
    ///
    /// Spawned once at start-up. Failures are logged and retried on the next pass rather
    /// than ending the loop: a database that is briefly unreachable must not permanently
    /// stop a deployment from learning about its own administrators.
    pub fn watch(self, admins: SuperAdmins) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(REFRESH);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticker.tick().await;
                let started = std::time::Instant::now();
                let applied = self.apply_to(&admins).await;
                crate::stats::background(None, "admin_grants.refresh", started.elapsed().as_secs_f64() * 1000.0, applied.is_err());
                if let Err(e) = applied {
                    tracing::warn!("could not refresh the administrator grants: {e:#}");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (AdminGrantStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (AdminGrantStore::new(core), dir)
    }

    #[tokio::test]
    async fn nothing_granted_is_an_empty_set_rather_than_an_error() {
        let (store, _dir) = store();
        assert_eq!(store.load().await.unwrap(), AdminGrants::default());
    }

    #[tokio::test]
    async fn a_grant_survives_and_says_who_made_it() {
        let (store, _dir) = store();
        store.grant("anna", "root").await.unwrap();

        let grants = store.load().await.unwrap();
        assert_eq!(grants.granted["anna"].by, "root");
        assert!(!grants.granted["anna"].at.is_empty());
    }

    #[tokio::test]
    async fn granting_twice_records_the_later_grantor() {
        let (store, _dir) = store();
        store.grant("anna", "root").await.unwrap();
        let grants = store.grant("anna", "someone-else").await.unwrap();
        assert_eq!(grants.granted.len(), 1);
        assert_eq!(grants.granted["anna"].by, "someone-else");
    }

    #[tokio::test]
    async fn revoking_what_was_never_granted_is_not_an_error() {
        let (store, _dir) = store();
        assert!(store.revoke("nobody").await.is_ok());
    }

    #[tokio::test]
    async fn the_live_set_picks_up_what_is_stored() {
        let (store, _dir) = store();
        let admins = SuperAdmins::new(["root".to_owned()], []);
        store.grant("anna", "root").await.unwrap();

        assert!(!admins.covers("anna", None, false), "not until it is loaded");
        store.apply_to(&admins).await.unwrap();
        assert!(admins.covers("anna", None, false));

        // And a revocation takes it away again, which is the half that would be easy to
        // get wrong by only ever adding.
        store.revoke("anna").await.unwrap();
        store.apply_to(&admins).await.unwrap();
        assert!(!admins.covers("anna", None, false));
        assert!(admins.covers("root", None, false), "the configured one is untouched");
    }
}
