//! Resolving what a caller may do with an event.
//!
//! A user can reach an event two ways: a direct grant on the event, or membership of
//! an organisation the event trusts. Both are consulted and the **most capable** wins,
//! so adding an org grant can only ever widen access, never silently narrow someone's
//! existing direct role.
//!
//! This is the only place that answer is computed. Handlers ask here rather than
//! reading `event.members` themselves, so org grants cannot be honoured on one route
//! and forgotten on another.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;

use crate::auth::FirebaseClaims;
use crate::event::Event;
use crate::org::{OrgRole, OrgStore, Organisation, Visibility};
use crate::rbac::Role;
use crate::super_admin::SuperAdmins;

/// Who is asking, plus whether they hold global authority.
///
/// Passed around instead of a bare uid so the super-admin bypass cannot be forgotten
/// at a call site: every function that decides access takes this, and every one of
/// them therefore sees the flag.
#[derive(Debug, Clone, Copy)]
pub struct Caller<'a> {
    pub uid: &'a str,
    pub super_admin: bool,
    /// The most this caller may be on any event — an API key's role. `None` is no limit.
    pub ceiling: Option<Role>,
    /// The one event this caller may reach — an API key's event. `None` is any.
    pub only_event: Option<&'a str>,
    /// The organisation the page said it acts as (`crate::acting`): only its grants count.
    /// `None` — nothing said — counts every organisation the caller belongs to.
    pub acting_org: Option<&'a str>,
}

impl<'a> Caller<'a> {
    /// Builds from verified claims and the configured administrator set.
    pub fn new(claims: &'a FirebaseClaims, admins: &SuperAdmins) -> Self {
        Self {
            uid: &claims.sub,
            super_admin: admins.contains(claims),
            ceiling: claims.key.as_ref().map(|k| k.role),
            only_event: claims.key.as_ref().and_then(|k| k.event_id.as_deref()),
            acting_org: claims.acting.as_ref().and_then(|a| a.club()),
        }
    }

    /// A plain user, for tests and internal calls.
    pub fn user(uid: &'a str) -> Self {
        Self { uid, super_admin: false, ceiling: None, only_event: None, acting_org: None }
    }
}

/// A caller's organisation memberships, cached for one request.
///
/// Resolving an event's org grants needs the caller's role in each granting org.
/// Listing events would otherwise re-read the same organisations once per event, so
/// the caller's memberships are fetched once and shared.
pub struct OrgMemberships {
    roles: HashMap<String, OrgRole>,
}

impl OrgMemberships {
    /// Loads every organisation `uid` belongs to: this server's own, and on a machine the
    /// cloud's as last reported for them ([`crate::cloud_org_roles`]), the higher role where
    /// both name one club.
    pub async fn load(orgs: &OrgStore, uid: &str) -> Result<Self> {
        let mut roles: HashMap<String, OrgRole> =
            crate::cloud_org_roles::recall(orgs.core(), uid).await?.into_iter().collect();
        for (org, role) in orgs.list_for_user(uid).await? {
            let held = roles.entry(org.id).or_insert(role);
            *held = (*held).max(role);
        }
        Ok(Self { roles })
    }

    /// The memberships that can matter **for one event**: in the organisations it grants access
    /// to, and no others.
    ///
    /// Every event request authorises through this, and [`load`](Self::load) reads every
    /// organisation to find one person's — so an event with no grants, which is most, now
    /// reads none, and one with grants reads only those. The answer for the event is the same:
    /// a grant is the only thing a membership is consulted for.
    pub async fn for_event(orgs: &OrgStore, uid: &str, event: &crate::event::Event) -> Result<Self> {
        if event.org_grants.is_empty() {
            return Ok(Self { roles: HashMap::new() });
        }
        let granted: std::collections::HashSet<&str> = event.org_grants.iter().map(|g| g.org_id.as_str()).collect();
        let mut roles: HashMap<String, OrgRole> = crate::cloud_org_roles::recall(orgs.core(), uid)
            .await?
            .into_iter()
            .filter(|(org, _)| granted.contains(org.as_str()))
            .collect();
        for org_id in granted {
            if let Some(org) = orgs.get(org_id).await?
                && let Some(role) = org.role_of(uid)
            {
                let held = roles.entry(org.id).or_insert(role);
                *held = (*held).max(role);
            }
        }
        // On the machine hosting this race: its organisations' qualifying members, as the cloud
        // last said — what keeps a helper's club role working when the venue's internet goes.
        for (org_id, role) in crate::hosted_roles::roles_for(orgs.core(), &event.id, uid).await? {
            let held = roles.entry(org_id).or_insert(role);
            *held = (*held).max(role);
        }
        Ok(Self { roles })
    }

    /// Builds directly from already-loaded organisations, for callers that have them.
    pub fn from_pairs(pairs: impl IntoIterator<Item = (Organisation, OrgRole)>) -> Self {
        Self {
            roles: pairs.into_iter().map(|(org, role)| (org.id, role)).collect(),
        }
    }

    /// The caller's role in one organisation, if any.
    pub fn role_in(&self, org_id: &str) -> Option<OrgRole> {
        self.roles.get(org_id).copied()
    }
}

/// The caller's effective role on `event`, or `None` if they have no access at all.
///
/// Takes the greatest of:
/// - global authority, which outranks everything;
/// - their direct grant in `event.members`;
/// - every org grant whose organisation they belong to at or above `min_org_role`;
/// - [`Role::Viewer`], if the event is public.
///
/// Because it is a maximum, none of these can reduce access another already gave — a
/// public event cannot demote its own owner, and an org grant cannot weaken a direct
/// role.
pub fn effective_role(
    event: &Event,
    caller: Caller<'_>,
    memberships: &OrgMemberships,
) -> Option<Role> {
    // Public behind a password this request did not present reads as private: members only.
    let visibility = if crate::event_password::locked(event) { Visibility::Private } else { event.visibility };
    role_from_parts(&event.id, &event.members, &event.org_grants, visibility, caller, memberships)
}

/// The same decision, from the three things it is actually made of.
///
/// Exists because the events list answers off [`crate::event_index`], whose entries carry
/// these three fields and not a whole [`Event`] — and a second opinion about who may see a
/// race, living in the index module, is exactly how the two come to disagree. One rule,
/// two callers.
pub fn role_from_parts(
    event_id: &str,
    members: &BTreeMap<String, Role>,
    org_grants: &[crate::event::OrgGrant],
    visibility: Visibility,
    caller: Caller<'_>,
    memberships: &OrgMemberships,
) -> Option<Role> {
    if caller.only_event.is_some_and(|only| only != event_id) {
        return None;
    }
    let held = held_role(members, org_grants, visibility, caller, memberships)?;
    Some(caller.ceiling.map_or(held, |ceiling| held.min(ceiling)))
}

/// [`role_from_parts`] before a key's limits.
fn held_role(
    members: &BTreeMap<String, Role>,
    org_grants: &[crate::event::OrgGrant],
    visibility: Visibility,
    caller: Caller<'_>,
    memberships: &OrgMemberships,
) -> Option<Role> {
    if caller.super_admin {
        return Some(Role::Owner);
    }

    let direct = members.get(caller.uid).copied();

    // Acting as one organisation, only its grants: a member of two clubs is one of them at a
    // time (`docs/ACTING_AS.md`).
    let via_org = org_grants
        .iter()
        .filter(|grant| caller.acting_org.is_none_or(|acting| acting == grant.org_id))
        .filter(|grant| {
            memberships
                .role_in(&grant.org_id)
                .is_some_and(|held| held >= grant.min_org_role)
        })
        .map(|grant| grant.event_role)
        .max();

    // A public event is readable by any signed-in user; writing still needs a real role.
    // Somebody *not* signed in is a different question, answered by
    // [`effective_role_or_public`] — they get `Access::Public`, which is not a role and
    // satisfies only what a plugin explicitly published.
    let via_visibility = (visibility == Visibility::Public).then_some(Role::Viewer);

    [direct, via_org, via_visibility].into_iter().flatten().max()
}

/// What a caller may do with an event, when the caller might be nobody at all.
///
/// Two cases rather than an `Option<Role>`, because "no role" means two opposite things
/// on a route the public may reach — somebody signed in with no access, who must be
/// refused, and somebody not signed in reading a published race, who must be served. A
/// bare `None` at a call site reads as the first and behaves as the second, which is the
/// kind of mistake that only shows up as an event's entry list on the open internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// A caller with a role on the event, whether direct, via an org, or by visibility.
    Role(Role),
    /// Nobody signed in, reading an event published to the world.
    Public,
}

impl Access {
    /// The role behind this access, or `None` for the public.
    ///
    /// The shape [`Capability::satisfied_by_caller`](crate::Capability::satisfied_by_caller)
    /// takes, so a handler checks a declared capability without unpacking this itself.
    pub fn role(self) -> Option<Role> {
        match self {
            Access::Role(role) => Some(role),
            Access::Public => None,
        }
    }

    /// Whether this is somebody, as opposed to the public.
    pub fn is_signed_in(self) -> bool {
        matches!(self, Access::Role(_))
    }
}

/// [`effective_role`], for a route the public may also reach.
///
/// `caller` is `None` when nobody is signed in. The answer is `None` — no access at all —
/// for a signed-in caller with no role, and for an anonymous caller on an event that is
/// not public. Handlers turn that into a **404**, not a 403: a 403 confirms the event
/// exists, and a private race's existence is not something an anonymous request gets to
/// establish by trying ids.
///
/// Demo events need no special case here: they are forced private at creation and cannot
/// be published (`Event::set_visibility`), so they can never reach the public branch.
pub fn effective_role_or_public(
    event: &Event,
    caller: Option<Caller<'_>>,
    memberships: &OrgMemberships,
) -> Option<Access> {
    match caller {
        Some(caller) => effective_role(event, caller, memberships).map(Access::Role),
        None => (event.visibility == Visibility::Public && !crate::event_password::locked(event))
            .then_some(Access::Public),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Acting as one organisation, only its grants count; saying nothing, every membership.
    #[test]
    fn only_the_acting_organisations_grant_counts() {
        let mut event = Event::new("Cup");
        for (org, role) in [("club-a", Role::Viewer), ("club-b", Role::Manager)] {
            event.org_grants.push(crate::event::OrgGrant { org_id: org.into(), min_org_role: OrgRole::Member, event_role: role });
        }
        let memberships = OrgMemberships { roles: [("club-a".to_owned(), OrgRole::Staff), ("club-b".to_owned(), OrgRole::Staff)].into() };
        let unsaid = Caller::user("anna");
        assert_eq!(effective_role(&event, unsaid, &memberships), Some(Role::Manager));
        let as_a = Caller { acting_org: Some("club-a"), ..Caller::user("anna") };
        assert_eq!(effective_role(&event, as_a, &memberships), Some(Role::Viewer));
        let as_b = Caller { acting_org: Some("club-b"), ..Caller::user("anna") };
        assert_eq!(effective_role(&event, as_b, &memberships), Some(Role::Manager));
        // A role on the race itself is the person's, whatever they act as.
        event.members.insert("anna".into(), Role::Owner);
        assert_eq!(effective_role(&event, as_a, &memberships), Some(Role::Owner));
        // An organisation with no grant here: nothing through organisations.
        event.members.clear();
        let elsewhere = Caller { acting_org: Some("club-c"), ..Caller::user("anna") };
        assert_eq!(effective_role(&event, elsewhere, &memberships), None);
    }

    fn event_with_grant(min_org_role: OrgRole, event_role: Role) -> Event {
        let mut event = Event::new("Cup");
        event.org_grants.push(crate::event::OrgGrant {
            org_id: "org-1".into(),
            min_org_role,
            event_role,
        });
        event
    }

    fn memberships(pairs: &[(&str, OrgRole)]) -> OrgMemberships {
        OrgMemberships {
            roles: pairs.iter().map(|(id, r)| ((*id).to_owned(), *r)).collect(),
        }
    }

    #[test]
    fn nobody_signed_in_reads_a_public_event_and_nothing_else() {
        let mut event = Event::new("Cup");
        assert_eq!(effective_role_or_public(&event, None, &memberships(&[])), None);
        event.visibility = Visibility::Public;
        assert_eq!(
            effective_role_or_public(&event, None, &memberships(&[])),
            Some(Access::Public)
        );
        // And the public is not a role: a handler asking for one gets nothing, so a
        // capability check cannot accidentally pass them off as a viewer.
        assert_eq!(Access::Public.role(), None);
        assert!(!Access::Public.is_signed_in());
    }

    #[test]
    fn signing_in_still_decides_access_the_same_way() {
        let mut event = Event::new("Cup");
        event.members.insert("owner".into(), Role::Owner);
        let caller = Caller::user("owner");
        assert_eq!(
            effective_role_or_public(&event, Some(caller), &memberships(&[])),
            Some(Access::Role(Role::Owner))
        );
        // A signed-in stranger on a private event is refused, where the public would be
        // refused too — the two answers agree here and diverge only once it is published.
        assert_eq!(
            effective_role_or_public(&event, Some(Caller::user("nobody")), &memberships(&[])),
            None
        );
        event.visibility = Visibility::Public;
        assert_eq!(
            effective_role_or_public(&event, Some(Caller::user("nobody")), &memberships(&[])),
            Some(Access::Role(Role::Viewer))
        );
    }

    #[test]
    fn no_access_without_direct_or_org_grant() {
        let event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        assert_eq!(effective_role(&event, Caller::user("nobody"), &memberships(&[])), None);
    }

    #[test]
    fn org_membership_confers_the_granted_role() {
        let event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        let mine = memberships(&[("org-1", OrgRole::Staff)]);
        assert_eq!(effective_role(&event, Caller::user("u"), &mine), Some(Role::Timekeeper));
    }

    #[test]
    fn org_role_below_the_threshold_confers_nothing() {
        let event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        let mine = memberships(&[("org-1", OrgRole::Member)]);
        assert_eq!(effective_role(&event, Caller::user("u"), &mine), None);
    }

    #[test]
    fn higher_org_roles_also_qualify() {
        // Granting to Staff covers Admin and Owner, which rank above it.
        let event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        for held in [OrgRole::Staff, OrgRole::Admin, OrgRole::Owner] {
            let mine = memberships(&[("org-1", held)]);
            assert_eq!(effective_role(&event, Caller::user("u"), &mine), Some(Role::Timekeeper));
        }
    }

    #[test]
    fn membership_of_another_org_does_not_apply() {
        let event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        let mine = memberships(&[("org-2", OrgRole::Owner)]);
        assert_eq!(effective_role(&event, Caller::user("u"), &mine), None);
    }

    #[test]
    fn the_more_capable_of_direct_and_org_wins() {
        let mut event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        event.members.insert("u".into(), Role::Viewer);
        let mine = memberships(&[("org-1", OrgRole::Staff)]);
        // Org grant is better than the direct viewer role.
        assert_eq!(effective_role(&event, Caller::user("u"), &mine), Some(Role::Timekeeper));

        // ...and a stronger direct role is not weakened by a lesser org grant.
        event.members.insert("u".into(), Role::Owner);
        assert_eq!(effective_role(&event, Caller::user("u"), &mine), Some(Role::Owner));
    }

    #[test]
    fn super_admins_outrank_everything() {
        let event = Event::new("Cup");
        let caller = Caller { super_admin: true, ..Caller::user("root") };
        // No membership, no org grant, private event — still full control.
        assert_eq!(effective_role(&event, caller, &memberships(&[])), Some(Role::Owner));
    }

    #[test]
    fn a_key_is_never_more_than_its_ceiling_nor_anywhere_but_its_event() {
        let mut event = Event::new_owned_by("Cup", "alice");
        let read_only = Caller { ceiling: Some(Role::Viewer), ..Caller::user("alice") };
        assert_eq!(effective_role(&event, read_only, &memberships(&[])), Some(Role::Viewer));

        // A ceiling limits; it never grants.
        let manager = Caller { ceiling: Some(Role::Manager), ..Caller::user("stranger") };
        assert_eq!(effective_role(&event, manager, &memberships(&[])), None);

        let elsewhere = Caller { only_event: Some("another"), ..Caller::user("alice") };
        assert_eq!(effective_role(&event, elsewhere, &memberships(&[])), None);
        let id = event.id.clone();
        let here = Caller { only_event: Some(&id), ..Caller::user("alice") };
        assert_eq!(effective_role(&event, here, &memberships(&[])), Some(Role::Owner));

        // Not even a public race outside its one event.
        event.visibility = Visibility::Public;
        assert_eq!(effective_role(&event, elsewhere, &memberships(&[])), None);
    }

    #[test]
    fn public_events_are_readable_by_anyone_signed_in() {
        let mut event = Event::new("Cup");
        assert_eq!(effective_role(&event, Caller::user("stranger"), &memberships(&[])), None);

        event.visibility = Visibility::Public;
        assert_eq!(
            effective_role(&event, Caller::user("stranger"), &memberships(&[])),
            Some(Role::Viewer)
        );
    }

    #[test]
    fn making_an_event_public_does_not_demote_its_owner() {
        let mut event = Event::new_owned_by("Cup", "alice");
        event.visibility = Visibility::Public;
        assert_eq!(
            effective_role(&event, Caller::user("alice"), &memberships(&[])),
            Some(Role::Owner)
        );
    }

    #[test]
    fn the_best_of_several_org_grants_wins() {
        let mut event = event_with_grant(OrgRole::Staff, Role::Timekeeper);
        event.org_grants.push(crate::event::OrgGrant {
            org_id: "org-2".into(),
            min_org_role: OrgRole::Member,
            event_role: Role::Manager,
        });
        let mine = memberships(&[("org-1", OrgRole::Staff), ("org-2", OrgRole::Member)]);
        assert_eq!(effective_role(&event, Caller::user("u"), &mine), Some(Role::Manager));
    }
}
