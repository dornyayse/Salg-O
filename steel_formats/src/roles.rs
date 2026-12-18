//! Who may do what, on an event and on an organisation.
//!
//! Here rather than in `steel_event` because a format's declared access policy is written
//! in these terms — a collection says "manager and above may write me" — and a format
//! crate that could not name a role would have to describe its policy in some second
//! vocabulary that something else then translated. One vocabulary, one place.

use serde::{Deserialize, Serialize};

/// What a user may do with one event.
///
/// Ordered by capability: every role can do everything the roles below it can. The
/// derived `Ord` follows declaration order, so `Role::Owner > Role::Viewer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Read the event and its results. Cannot change anything.
    Viewer,
    /// Read, plus record punches and readouts at the finish.
    Timekeeper,
    /// Everything a timekeeper can do, plus edit the event itself.
    Manager,
    /// Full control, including membership and deleting the event.
    Owner,
}

impl Role {
    /// Whether this role may edit the event (rename it, change its settings).
    ///
    /// This is the "events I have the role to manage" test.
    pub fn can_manage(self) -> bool {
        self >= Role::Manager
    }

    /// Whether this role may record timing data against the event.
    pub fn can_record(self) -> bool {
        self >= Role::Timekeeper
    }

    /// Whether this role may change membership or delete the event.
    ///
    /// Deliberately owner-only: a manager can run the event but cannot grant
    /// themselves ownership or lock the owner out.
    pub fn can_administer(self) -> bool {
        self >= Role::Owner
    }
}

/// What a user may do inside an organisation.
///
/// Ordered by capability, like [`Role`]: the derived `Ord` follows declaration order, so
/// `OrgRole::Owner > OrgRole::Member`.
///
/// `Staff` has no administrative power of its own — it exists as a tier that events can
/// grant to (see [`DefaultOrgGrant`](crate::spec::DefaultOrgGrant)), separating "trusted to
/// help run events" from "trusted to run the organisation".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrgRole {
    /// Belongs to the organisation and can see it.
    Member,
    /// Trusted to help run the organisation's events.
    Staff,
    /// Manages membership: invitations, join requests, and role changes.
    Admin,
    /// Full control, including visibility and deleting the organisation.
    Owner,
}

impl OrgRole {
    /// Whether this role may invite people, approve join requests and change roles.
    pub fn can_manage_members(self) -> bool {
        self >= OrgRole::Admin
    }

    /// Whether this role may change visibility, delete the org, or grant ownership.
    pub fn can_administer(self) -> bool {
        self >= OrgRole::Owner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_ordering() {
        assert!(Role::Owner > Role::Manager);
        assert!(Role::Manager > Role::Timekeeper);
        assert!(Role::Timekeeper > Role::Viewer);
    }

    #[test]
    fn manage_is_manager_and_above() {
        assert!(!Role::Viewer.can_manage());
        assert!(!Role::Timekeeper.can_manage());
        assert!(Role::Manager.can_manage());
        assert!(Role::Owner.can_manage());
    }

    #[test]
    fn record_is_timekeeper_and_above() {
        assert!(!Role::Viewer.can_record());
        assert!(Role::Timekeeper.can_record());
        assert!(Role::Owner.can_record());
    }

    #[test]
    fn administer_is_owner_only() {
        assert!(!Role::Manager.can_administer());
        assert!(Role::Owner.can_administer());
    }

    #[test]
    fn serialises_lowercase() {
        assert_eq!(serde_json::to_string(&Role::Owner).unwrap(), "\"owner\"");
        assert_eq!(serde_json::from_str::<Role>("\"timekeeper\"").unwrap(), Role::Timekeeper);
        assert_eq!(serde_json::to_string(&OrgRole::Staff).unwrap(), "\"staff\"");
    }
}
