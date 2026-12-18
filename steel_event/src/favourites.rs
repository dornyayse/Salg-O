//! The races somebody has starred.
//!
//! # Why this is on the server now
//!
//! It was in the browser's `localStorage`, and the argument for that was good: a favourite
//! is a convenience, nobody else needs to know, and losing one costs a click. What broke
//! it was paging. Starring lifts a race to the top of the list, and once the *server*
//! decides which twenty rows the list contains, a star it cannot see cannot lift anything
//! — a favourite on page seven would sit on page seven, which is the feature not working
//! at the one moment it was for.
//!
//! So it is a fact about the account, and it follows somebody from the club laptop to the
//! phone at the venue, which is what the old note said the move would be worth.
//!
//! # Untracked, and not in the audit trail
//!
//! Written with `set_untracked`, for the reason [`crate::activity`] gives at more length:
//! the change trail is a record of *the race* — who moved a start time, who changed a
//! class — and burying that under "somebody starred something" makes it useless for the
//! thing it exists for.
//!
//! # What it is not
//!
//! Not an access control. A star is a bookmark: putting an id here grants nothing, and the
//! listing still decides visibility per event the ordinary way. Somebody may hold a star
//! for a race they were later removed from, and they simply will not see it.

use std::collections::HashSet;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

/// One document per account, keyed by uid.
const NAMESPACE: &str = "event_favourites";

/// How many races one account may star.
///
/// A bound rather than a feature: the ids are sent to the caller and read back on every
/// listing, and a list with no ceiling is a request body somebody can grow without limit.
/// Well above what starring is for — the two or three races you are running this month.
const LIMIT: usize = 200;

/// The starred ids for one account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favourites {
    /// Event ids, in no particular order. The ordering is the list's job.
    #[serde(default)]
    pub ids: Vec<String>,
}

/// The races `uid` has starred. An account that has starred nothing has no document, which
/// reads as none rather than as an error.
pub async fn of(core: &Core, uid: &str) -> Result<HashSet<String>> {
    let held: Option<Favourites> = core.get(NAMESPACE, uid).await?;
    Ok(held.map(|f| f.ids.into_iter().collect()).unwrap_or_default())
}

/// Stars or unstars one race, and returns what the account now holds.
///
/// Idempotent in both directions: starring what is already starred, or unstarring what is
/// not, writes nothing and is not an error. A client that retries a request it never saw
/// the answer to must not toggle it back.
pub async fn set(core: &Core, uid: &str, event_id: &str, starred: bool) -> Result<HashSet<String>> {
    let mut held = of(core, uid).await?;
    let changed = if starred {
        if held.len() >= LIMIT && !held.contains(event_id) {
            anyhow::bail!("you cannot star more than {LIMIT} events");
        }
        held.insert(event_id.to_owned())
    } else {
        held.remove(event_id)
    };
    if changed {
        let mut ids: Vec<String> = held.iter().cloned().collect();
        // Sorted so the stored document is stable — two writes that leave the same set
        // leave the same bytes, which is what keeps a replicated copy from looking changed
        // when it is not.
        ids.sort();
        core.set_untracked(NAMESPACE, uid, &Favourites { ids }).await?;
    }
    Ok(held)
}

/// Forgets the races `uid` starred, because the account is being deleted (`crate::account_deletion`).
pub async fn forget(core: &Core, uid: &str) -> Result<()> {
    core.delete_untracked(NAMESPACE, uid).await
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    async fn core() -> (Core, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Core::open(dir.path().join("db.redb")).unwrap(), dir)
    }

    #[tokio::test]
    async fn an_account_that_has_starred_nothing_holds_nothing() {
        let (core, _dir) = core().await;
        assert!(of(&core, "u1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn starring_and_unstarring_come_back_round() {
        let (core, _dir) = core().await;
        assert!(set(&core, "u1", "e1", true).await.unwrap().contains("e1"));
        assert!(of(&core, "u1").await.unwrap().contains("e1"));
        assert!(!set(&core, "u1", "e1", false).await.unwrap().contains("e1"));
        assert!(of(&core, "u1").await.unwrap().is_empty());
    }

    /// A retried request must not toggle the star back off.
    #[tokio::test]
    async fn starring_twice_is_starring_once() {
        let (core, _dir) = core().await;
        set(&core, "u1", "e1", true).await.unwrap();
        let held = set(&core, "u1", "e1", true).await.unwrap();
        assert_eq!(held.len(), 1);
    }

    /// The venue laptop is shared, and two people signing into it must not inherit each
    /// other's stars. Keyed by uid is what makes that true.
    #[tokio::test]
    async fn two_accounts_do_not_share_stars() {
        let (core, _dir) = core().await;
        set(&core, "u1", "e1", true).await.unwrap();
        assert!(of(&core, "u2").await.unwrap().is_empty());
    }
}
