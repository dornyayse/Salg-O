//! A person's club roles as the cloud reported them, remembered on a machine.
//!
//! A race can give a club's members a role (`OrgGrant`), and deciding whether somebody
//! qualifies needs their role in that club. The cloud keeps the clubs; a machine keeps only
//! the races joined onto it, so on a phone or laptop a club-granted role came to nothing
//! and the race the list had just offered would not open.
//!
//! So joining a race also asks the cloud, as the person joining, which clubs they belong to,
//! and the machine keeps the answer under their uid. The role check reads it beside the
//! machine's own clubs. Kept rather than asked per request, because the point of a machine is
//! that it keeps working when the uplink does not; the cost is that a role removed in the
//! cloud lasts here until that person next joins a race on this machine.
//!
//! Untracked: it is the machine's note about the cloud, not part of any race's history.

use std::collections::BTreeMap;

use anyhow::Result;
use steel_core::Core;

use crate::org::OrgRole;

const NAMESPACE: &str = "cloud_org_roles";

/// The clubs `uid` belongs to as the cloud last said, by club id. Empty when never asked.
pub async fn recall(core: &Core, uid: &str) -> Result<BTreeMap<String, OrgRole>> {
    Ok(core.get(NAMESPACE, uid).await?.unwrap_or_default())
}

/// Replaces what is kept for `uid` with the cloud's current answer.
pub async fn remember(core: &Core, uid: &str, roles: &BTreeMap<String, OrgRole>) -> Result<()> {
    core.set_untracked(NAMESPACE, uid, roles).await
}

/// Forgets what is kept for `uid`, because the account is being deleted (`crate::account_deletion`).
pub async fn forget(core: &Core, uid: &str) -> Result<()> {
    core.delete_untracked(NAMESPACE, uid).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_the_cloud_said_is_kept_per_person_and_replaced_whole() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        assert!(recall(&core, "levi").await.unwrap().is_empty());

        let mut roles = BTreeMap::new();
        roles.insert("club".to_owned(), OrgRole::Owner);
        remember(&core, "levi", &roles).await.unwrap();
        assert_eq!(recall(&core, "levi").await.unwrap().get("club"), Some(&OrgRole::Owner));
        assert!(recall(&core, "anna").await.unwrap().is_empty());

        remember(&core, "levi", &BTreeMap::new()).await.unwrap();
        assert!(recall(&core, "levi").await.unwrap().is_empty(), "left the club in the cloud");
    }

    /// The point of it: a club the machine has never stored still counts for a race that
    /// gives that club's members a role.
    #[tokio::test]
    async fn a_club_only_the_cloud_knows_counts_in_the_role_check() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let orgs = crate::org::OrgStore::new(core.clone());
        let before = crate::access::OrgMemberships::load(&orgs, "levi").await.unwrap();
        assert_eq!(before.role_in("club"), None);

        remember(&core, "levi", &BTreeMap::from([("club".to_owned(), OrgRole::Owner)])).await.unwrap();
        let after = crate::access::OrgMemberships::load(&orgs, "levi").await.unwrap();
        assert_eq!(after.role_in("club"), Some(OrgRole::Owner));
    }
}
