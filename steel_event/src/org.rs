//! Organisations: groups of users, their roles inside a group, and the two ways to
//! join one (invitation, or requesting to join a public org).
//!
//! **Why an org role can carry an event role.** Granting people access to an event one
//! uid at a time does not survive contact with a club that runs a dozen events a year.
//! An event may instead grant a role to *an org role* — "everyone who is Staff in
//! Northern OC is a Timekeeper on this event" — so membership is maintained once, in
//! the org, and every event that trusts that org follows automatically. Resolving an
//! effective role therefore takes the best of the caller's direct grant and any org
//! grant that applies to them (see [`crate::access`]).
//!
//! Invitations and join requests live *inside* the organisation document, like event
//! membership does, so a group and the pending claims on it are read and written
//! together and cannot drift apart.

use std::collections::BTreeMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use steel_core::Core;
use uuid::Uuid;

use crate::event::slugify;

/// Namespace under which every [`Organisation`] document is stored.
pub const ORGS_NAMESPACE: &str = "organisations";

/// Whether an organisation is listed for strangers to find.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Only reachable by members; never listed, and join requests are not accepted.
    ///
    /// The default, so anything stored before a `visibility` field existed is treated
    /// as private — the safe direction to be wrong in.
    #[default]
    Private,
    /// Listed publicly, and any signed-in user may ask to join.
    Public,
}

// Beside [`Role`](crate::Role) in `steel_formats`, and for the same reason: a format's
// `default_access` names an org role, so the vocabulary has to be somewhere both crates
// can see.
pub use steel_formats::OrgRole;

/// A pending invitation, keyed in [`Organisation::invitations`] by lowercased email.
///
/// Invitations are addressed by email rather than uid because the person being invited
/// often has no account yet — the uid does not exist until they first sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    /// Lowercased email the invitation was sent to.
    pub email: String,
    /// Role the invitee receives on acceptance.
    pub role: OrgRole,
    /// uid of the member who issued it.
    pub invited_by: String,
    /// RFC3339 timestamp.
    pub created_at: String,
}

/// A pending request to join a public organisation, keyed by the requester's uid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinRequest {
    pub uid: String,
    /// Email from the requester's token, so admins can recognise who is asking.
    pub email: Option<String>,
    /// RFC3339 timestamp.
    pub created_at: String,
}

/// A group of users with roles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Organisation {
    /// Generated UUID (v4), simple form. Also the storage key.
    pub id: String,
    pub name: String,
    /// Three to five letters or digits, upper case, unique — `BSTK` — where the name will not
    /// fit: the account button, a race's history. Its admins choose it; one stored before it
    /// existed is made from the name's initials ([`OrgStore::backfill_short_names`]).
    #[serde(default)]
    pub short_name: String,
    /// URL-safe handle, `{slugified-name}-{id-prefix}`.
    pub slug: String,
    pub visibility: Visibility,
    /// uid -> role.
    pub members: BTreeMap<String, OrgRole>,
    /// Lowercased email -> pending invitation.
    #[serde(default)]
    pub invitations: BTreeMap<String, Invitation>,
    /// uid -> pending join request.
    #[serde(default)]
    pub join_requests: BTreeMap<String, JoinRequest>,
    /// A few sentences about the club, on its page.
    #[serde(default)]
    pub description: String,
    /// The club's own website, linked from its page.
    #[serde(default)]
    pub website: String,
    /// A global administrator has marked it as testers: what it and its members make is listed
    /// for its members alone (`crate::testers`). Never told to anybody else.
    #[serde(default)]
    pub testers: bool,
    /// When it was marked, for what is deleted after it (`testers::sweep`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub testers_since: Option<String>,
    /// A global administrator has let it host files for others (`org_files`).
    #[serde(default)]
    pub uploads_allowed: bool,
}

impl Organisation {
    /// Builds an organisation owned by `owner_uid`.
    pub fn new(name: impl Into<String>, visibility: Visibility, owner_uid: impl Into<String>) -> Self {
        let name = name.into();
        let id = Uuid::new_v4().simple().to_string();
        let base = slugify(&name);
        let suffix = &id[..id.len().min(8)];
        let slug = if base.is_empty() { suffix.to_owned() } else { format!("{base}-{suffix}") };

        let mut members = BTreeMap::new();
        members.insert(owner_uid.into(), OrgRole::Owner);

        Self {
            id,
            short_name: short_name_from(&name),
            name,
            slug,
            visibility,
            members,
            invitations: BTreeMap::new(),
            join_requests: BTreeMap::new(),
            description: String::new(),
            website: String::new(),
            uploads_allowed: false,
            testers: false,
            testers_since: None,
        }
    }

    /// The short name, or one made from the name where none was stored yet.
    pub fn short(&self) -> String {
        if self.short_name.is_empty() { short_name_from(&self.name) } else { self.short_name.clone() }
    }

    /// The user's role in this organisation, or `None` if they are not a member.
    pub fn role_of(&self, uid: &str) -> Option<OrgRole> {
        self.members.get(uid).copied()
    }

    /// Number of members holding [`OrgRole::Owner`].
    pub fn owner_count(&self) -> usize {
        self.members.values().filter(|r| **r == OrgRole::Owner).count()
    }
}

/// The shortest and longest a short name may be.
pub const SHORT_NAME_LEN: std::ops::RangeInclusive<usize> = 3..=5;

/// A short name as typed, made upper case — or why it cannot be one.
pub fn checked_short_name(raw: &str) -> std::result::Result<String, String> {
    let short: String = raw.trim().to_uppercase();
    let len = short.chars().count();
    if !SHORT_NAME_LEN.contains(&len) {
        return Err(format!("a short name is {} to {} letters", SHORT_NAME_LEN.start(), SHORT_NAME_LEN.end()));
    }
    if !short.chars().all(char::is_alphanumeric) || !short.chars().any(char::is_alphabetic) {
        return Err("a short name is letters, and digits if need be".into());
    }
    Ok(short)
}

/// A short name made from a name: its words' initials (`Balatoni Szél Tájfutó Klub` → `BSTK`),
/// filled out from the first word when there are fewer than three, cut at five.
pub fn short_name_from(name: &str) -> String {
    let words: Vec<Vec<char>> = name
        .split(|c: char| !c.is_alphanumeric())
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>())
        .filter(|w| !w.is_empty())
        .collect();
    let mut short: Vec<char> = words.iter().map(|w| w[0]).collect();
    if short.len() < *SHORT_NAME_LEN.start() {
        // Too few words: the rest of the words' letters, in order, after their initials.
        let rest = words.iter().flat_map(|w| w[1..].iter().copied());
        short.extend(rest.take(SHORT_NAME_LEN.start() - short.len()));
    }
    while short.len() < *SHORT_NAME_LEN.start() {
        short.push('X');
    }
    if !short.iter().any(|c| c.is_alphabetic()) {
        short[0] = 'X';
    }
    short.truncate(*SHORT_NAME_LEN.end());
    short.into_iter().collect::<String>().to_uppercase()
}

/// Normalises an email for use as an invitation key, so invitations are found
/// regardless of the casing either side typed.
pub fn normalise_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// RFC3339 timestamp for stamping invitations and requests.
fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// A store for [`Organisation`] documents over a [`Core`].
pub struct OrgStore {
    core: Core,
}

impl OrgStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Creates an organisation owned by `owner_uid`, its short name made from its name.
    pub async fn create(
        &self,
        name: &str,
        visibility: Visibility,
        owner_uid: &str,
    ) -> Result<Organisation> {
        self.create_with_short(name, None, visibility, owner_uid).await
    }

    /// Creates an organisation with the short name its founder chose (checked and free), or
    /// one made from its name.
    pub async fn create_with_short(
        &self,
        name: &str,
        short_name: Option<&str>,
        visibility: Visibility,
        owner_uid: &str,
    ) -> Result<Organisation> {
        let mut org = Organisation::new(name, visibility, owner_uid);
        org.short_name = match short_name {
            Some(short) => {
                let short = checked_short_name(short).map_err(|e| anyhow::anyhow!(e))?;
                if self.short_name_taken(&short, None).await? {
                    bail!("the short name {short} is taken");
                }
                short
            }
            None => self.free_short_name(&org.short_name, None).await?,
        };
        self.core
            .set(ORGS_NAMESPACE, &org.id, &org, json!({ "op": "create_org" }))
            .await?;
        Ok(org)
    }

    pub async fn get(&self, id: &str) -> Result<Option<Organisation>> {
        self.core.get(ORGS_NAMESPACE, id).await
    }

    /// Every stored organisation. Used by the listing helpers below.
    pub async fn all(&self) -> Result<Vec<Organisation>> {
        let pairs = self.core.get_by_prefix::<Organisation>(ORGS_NAMESPACE, "", "$").await?;
        Ok(pairs.into_iter().map(|(_, o)| o).collect())
    }

    /// Organisations `uid` belongs to, with their role.
    pub async fn list_for_user(&self, uid: &str) -> Result<Vec<(Organisation, OrgRole)>> {
        Ok(self
            .all()
            .await?
            .into_iter()
            .filter_map(|o| o.role_of(uid).map(|r| (o, r)))
            .collect())
    }

    /// Public organisations the user is *not* already in — the joinable directory.
    pub async fn list_public_joinable(&self, uid: &str) -> Result<Vec<Organisation>> {
        Ok(self
            .all()
            .await?
            .into_iter()
            .filter(|o| o.visibility == Visibility::Public && !o.testers && o.role_of(uid).is_none())
            .collect())
    }

    /// Every public organisation, members' own included — the directory as a whole.
    pub async fn list_public(&self) -> Result<Vec<Organisation>> {
        // Not the testers: an organisation nobody outside it is to come across.
        Ok(self.all().await?.into_iter().filter(|o| o.visibility == Visibility::Public && !o.testers).collect())
    }

    /// An organisation by its id or by its slug, which is what a page address carries.
    ///
    /// The id is tried first because it is a key read; a slug is a scan, as every listing
    /// here already is.
    pub async fn find(&self, handle: &str) -> Result<Option<Organisation>> {
        if let Some(org) = self.get(handle).await? {
            return Ok(Some(org));
        }
        // A slug ends in the id's first eight characters (`teszt-szervezet-a89ce219`), so the
        // keys starting so are the candidates — every organisation page and file request is
        // addressed by slug, and reading every organisation to find one was its cost.
        let prefix = handle.rsplit('-').next().unwrap_or_default();
        if prefix.len() >= 8 && prefix.chars().all(|c| c.is_ascii_hexdigit()) {
            for id in self.core.keys_by_prefix(ORGS_NAMESPACE, prefix).await? {
                if let Some(org) = self.get(&id).await?
                    && org.slug == handle
                {
                    return Ok(Some(org));
                }
            }
        }
        // Not found that way — a slug made some other way, or no such organisation: the whole
        // list, as always. Only a handle that names nothing pays for it.
        Ok(self.all().await?.into_iter().find(|o| o.slug == handle))
    }

    /// Organisations with a pending invitation for `email`.
    pub async fn list_invitations_for(&self, email: &str) -> Result<Vec<Organisation>> {
        let key = normalise_email(email);
        Ok(self
            .all()
            .await?
            .into_iter()
            .filter(|o| o.invitations.contains_key(&key))
            .collect())
    }

    async fn load(&self, id: &str) -> Result<Organisation> {
        self.get(id).await?.ok_or_else(|| anyhow::anyhow!("no such organisation: {id}"))
    }

    /// Whether another organisation than `except` already has `short`.
    pub async fn short_name_taken(&self, short: &str, except: Option<&str>) -> Result<bool> {
        Ok(self.all().await?.iter().any(|o| Some(o.id.as_str()) != except && o.short() == short))
    }

    /// `wanted` if free, else it with a number in place of its last letters (`BSTK2`).
    async fn free_short_name(&self, wanted: &str, except: Option<&str>) -> Result<String> {
        let taken: std::collections::HashSet<String> =
            self.all().await?.iter().filter(|o| Some(o.id.as_str()) != except).map(Organisation::short).collect();
        if !taken.contains(wanted) {
            return Ok(wanted.to_owned());
        }
        for n in 2..1000u32 {
            let tail = n.to_string();
            let keep: String = wanted.chars().take(SHORT_NAME_LEN.end() - tail.len()).collect();
            let candidate = format!("{keep}{tail}");
            if !taken.contains(&candidate) {
                return Ok(candidate);
            }
        }
        bail!("no free short name near {wanted}")
    }

    /// Changes the short name — checked and free.
    pub async fn set_short_name(&self, id: &str, short: &str) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        org.short_name = short.to_owned();
        self.core
            .set_path(ORGS_NAMESPACE, id, "$.short_name", &org.short_name, json!({ "op": "set_org_short_name" }))
            .await?;
        Ok(org)
    }

    /// Gives every organisation stored before short names existed one made from its name,
    /// different from every other's. Run at start-up; does nothing the second time.
    pub async fn backfill_short_names(&self) -> Result<usize> {
        let mut all = self.all().await?;
        all.sort_by(|a, b| a.id.cmp(&b.id));
        let mut done = 0;
        for org in all.into_iter().filter(|o| o.short_name.is_empty()) {
            let short = self.free_short_name(&short_name_from(&org.name), Some(&org.id)).await?;
            self.set_short_name(&org.id, &short).await?;
            done += 1;
        }
        Ok(done)
    }

    /// Renames an organisation. The slug is a stable handle and does not move.
    pub async fn rename(&self, id: &str, name: &str) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        org.name = name.to_owned();
        self.core
            .set_path(ORGS_NAMESPACE, id, "$.name", &org.name, json!({ "op": "rename_org" }))
            .await?;
        Ok(org)
    }

    /// The club's description and website, as its page shows them.
    pub async fn set_details(&self, id: &str, description: &str, website: &str) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        org.description = description.to_owned();
        org.website = website.to_owned();
        self.core
            .set_path(ORGS_NAMESPACE, id, "$.description", &org.description, json!({ "op": "set_org_details" }))
            .await?;
        self.core
            .set_path(ORGS_NAMESPACE, id, "$.website", &org.website, json!({ "op": "set_org_details" }))
            .await?;
        Ok(org)
    }

    /// Marks it as testers, or not — a global administrator's decision (`crate::testers`).
    pub async fn set_testers(&self, id: &str, testers: bool) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        // Marked again while marked keeps the day it was first marked.
        let since = testers.then(|| org.testers_since.clone().filter(|_| org.testers).unwrap_or_else(steel_core::now_ts));
        org.testers = testers;
        org.testers_since = since.clone();
        self.core.set_path(ORGS_NAMESPACE, id, "$.testers", &testers, json!({ "op": "set_org_testers" })).await?;
        self.core.set_path(ORGS_NAMESPACE, id, "$.testers_since", &since, json!({ "op": "set_org_testers" })).await?;
        Ok(org)
    }

    /// Lets it host files for others, or stops it — a global administrator's decision.
    pub async fn set_uploads_allowed(&self, id: &str, allowed: bool) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        org.uploads_allowed = allowed;
        self.core
            .set_path(ORGS_NAMESPACE, id, "$.uploads_allowed", &allowed, json!({ "op": "set_org_uploads_allowed" }))
            .await?;
        Ok(org)
    }

    /// Changes whether the organisation is publicly listed.
    pub async fn set_visibility(&self, id: &str, visibility: Visibility) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        org.visibility = visibility;
        self.core
            .set_path(
                ORGS_NAMESPACE,
                id,
                "$.visibility",
                &visibility,
                json!({ "op": "set_org_visibility" }),
            )
            .await?;
        Ok(org)
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        self.core.delete(ORGS_NAMESPACE, id, json!({ "op": "delete_org" })).await
    }

    /// Grants or changes a member's role. Refuses to strip the last owner, which would
    /// leave the organisation unadministrable.
    pub async fn set_member(&self, id: &str, uid: &str, role: OrgRole) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        if role != OrgRole::Owner
            && org.role_of(uid) == Some(OrgRole::Owner)
            && org.owner_count() == 1
        {
            bail!("cannot demote the last owner of organisation {id}");
        }
        org.members.insert(uid.to_owned(), role);
        self.core
            .set_path(
                ORGS_NAMESPACE,
                id,
                &format!("$.members.{uid}"),
                &role,
                json!({ "op": "set_org_member", "uid": uid }),
            )
            .await?;
        Ok(org)
    }

    /// Removes a member. Removing a non-member is a no-op.
    pub async fn remove_member(&self, id: &str, uid: &str) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        if org.role_of(uid).is_none() {
            return Ok(org);
        }
        if org.role_of(uid) == Some(OrgRole::Owner) && org.owner_count() == 1 {
            bail!("cannot remove the last owner of organisation {id}");
        }
        org.members.remove(uid);
        self.core
            .delete_path(
                ORGS_NAMESPACE,
                id,
                &format!("$.members.{uid}"),
                json!({ "op": "remove_org_member", "uid": uid }),
            )
            .await?;
        Ok(org)
    }

    // ---- invitations ---------------------------------------------------------

    /// Invites `email` to join with `role`. Re-inviting replaces the pending entry.
    pub async fn invite(
        &self,
        id: &str,
        email: &str,
        role: OrgRole,
        invited_by: &str,
    ) -> Result<Organisation> {
        let key = normalise_email(email);
        if key.is_empty() {
            bail!("invitation email must not be empty");
        }
        let mut org = self.load(id).await?;
        let invitation = Invitation {
            email: key.clone(),
            role,
            invited_by: invited_by.to_owned(),
            created_at: now_rfc3339(),
        };
        org.invitations.insert(key.clone(), invitation);
        // The whole map is written, not `$.invitations.{email}`: steel_db turns a JSON
        // path into a pointer by splitting on '.', so an address like
        // `bob@example.com` would be read as two nested keys.
        self.core
            .set_path(
                ORGS_NAMESPACE,
                id,
                "$.invitations",
                &org.invitations,
                json!({ "op": "invite_to_org", "email": key }),
            )
            .await?;
        Ok(org)
    }

    /// Withdraws a pending invitation.
    pub async fn revoke_invitation(&self, id: &str, email: &str) -> Result<Organisation> {
        let key = normalise_email(email);
        let mut org = self.load(id).await?;
        if org.invitations.remove(&key).is_none() {
            return Ok(org);
        }
        // Whole map again, for the same reason as `invite`.
        self.core
            .set_path(
                ORGS_NAMESPACE,
                id,
                "$.invitations",
                &org.invitations,
                json!({ "op": "revoke_org_invitation", "email": key }),
            )
            .await?;
        Ok(org)
    }

    /// Accepts an invitation addressed to `email`, joining `uid` at the invited role.
    ///
    /// The email comes from the caller's verified token, not from user input, so an
    /// invitation can only be redeemed by someone who controls that address.
    pub async fn accept_invitation(&self, id: &str, uid: &str, email: &str) -> Result<Organisation> {
        let key = normalise_email(email);
        let org = self.load(id).await?;
        let Some(invitation) = org.invitations.get(&key).cloned() else {
            bail!("no pending invitation for {key}");
        };
        self.set_member(id, uid, invitation.role).await?;
        self.revoke_invitation(id, &key).await
    }

    /// Declines an invitation; identical to revoking it, but initiated by the invitee.
    pub async fn decline_invitation(&self, id: &str, email: &str) -> Result<Organisation> {
        self.revoke_invitation(id, email).await
    }

    // ---- join requests -------------------------------------------------------

    /// Records a request from `uid` to join. Only meaningful for public orgs.
    pub async fn request_join(
        &self,
        id: &str,
        uid: &str,
        email: Option<&str>,
    ) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        if org.visibility != Visibility::Public {
            bail!("organisation {id} is not open to join requests");
        }
        if org.role_of(uid).is_some() {
            bail!("already a member of organisation {id}");
        }
        let request = JoinRequest {
            uid: uid.to_owned(),
            email: email.map(|e| normalise_email(e)),
            created_at: now_rfc3339(),
        };
        org.join_requests.insert(uid.to_owned(), request.clone());
        self.core
            .set_path(
                ORGS_NAMESPACE,
                id,
                &format!("$.join_requests.{uid}"),
                &request,
                json!({ "op": "request_join_org", "uid": uid }),
            )
            .await?;
        Ok(org)
    }

    /// Approves a pending request, admitting the user at `role`.
    pub async fn approve_join(&self, id: &str, uid: &str, role: OrgRole) -> Result<Organisation> {
        let org = self.load(id).await?;
        if !org.join_requests.contains_key(uid) {
            bail!("no pending join request from {uid}");
        }
        self.set_member(id, uid, role).await?;
        self.reject_join(id, uid).await
    }

    /// Discards a pending request without admitting the user.
    pub async fn reject_join(&self, id: &str, uid: &str) -> Result<Organisation> {
        let mut org = self.load(id).await?;
        if org.join_requests.remove(uid).is_none() {
            return Ok(org);
        }
        self.core
            .delete_path(
                ORGS_NAMESPACE,
                id,
                &format!("$.join_requests.{uid}"),
                json!({ "op": "resolve_join_request", "uid": uid }),
            )
            .await?;
        Ok(org)
    }
}

#[cfg(all(test, feature = "local"))]
mod find_tests {
    use super::*;

    /// A slug finds its organisation through the id it ends in, a bare id prefix too, and a
    /// slug that names nothing finds nothing.
    #[tokio::test]
    async fn a_slug_finds_its_organisation() {
        let dir = tempfile::tempdir().unwrap();
        let store = OrgStore::new(Core::open(dir.path().join("db.redb")).unwrap());
        let club = store.create("Teszt szervezet", Visibility::Public, "anna").await.unwrap();
        let other = store.create("Masik klub", Visibility::Public, "bela").await.unwrap();
        assert_eq!(store.find(&club.slug).await.unwrap().unwrap().id, club.id);
        assert_eq!(store.find(&other.slug).await.unwrap().unwrap().id, other.id);
        assert_eq!(store.find(&club.id).await.unwrap().unwrap().id, club.id);
        assert!(store.find("teszt-szervezet-00000000").await.unwrap().is_none());
        assert!(store.find("no-such-club").await.unwrap().is_none());
    }

    #[test]
    fn a_short_name_is_three_to_five_letters_made_from_the_initials() {
        assert_eq!(short_name_from("Balatoni Szél Tájfutó Klub"), "BSTK");
        assert_eq!(short_name_from("Teszt szervezet"), "TSE", "two words: filled from the letters after the initials");
        assert_eq!(short_name_from("Óbuda"), "ÓBU");
        assert_eq!(short_name_from("Salgótarjáni Dornyay Sportegyesület Tájfutó Szakosztály Ifjúsági"), "SDSTS", "cut at five");
        assert_eq!(short_name_from("?!"), "XXX");
        assert_eq!(checked_short_name(" bstk ").unwrap(), "BSTK");
        assert_eq!(checked_short_name("SDS2").unwrap(), "SDS2");
        assert!(checked_short_name("AB").is_err());
        assert!(checked_short_name("ABCDEF").is_err());
        assert!(checked_short_name("B-TK").is_err());
        assert!(checked_short_name("123").is_err(), "a number is not a name");
    }

    #[tokio::test]
    async fn short_names_are_unique_and_old_organisations_get_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = OrgStore::new(Core::open(dir.path().join("db.redb")).unwrap());
        let a = store.create_with_short("Budapesti Tájfutó Klub", Some("btk"), Visibility::Public, "olga").await.unwrap();
        assert_eq!(a.short_name, "BTK");
        assert!(store.create_with_short("Bükki Tájfutó Klub", Some("BTK"), Visibility::Public, "olga").await.is_err());
        // Made from the name and clashing: a number in place of the last letters.
        let b = store.create("Bükki Tájfutó Klub", Visibility::Public, "olga").await.unwrap();
        assert_eq!(b.short_name, "BTK2");
        assert!(store.short_name_taken("BTK", Some(&b.id)).await.unwrap());
        assert!(!store.short_name_taken("BTK", Some(&a.id)).await.unwrap(), "its own is not taken");

        // One stored before short names existed.
        let mut old = Organisation::new("Balatoni Szél", Visibility::Private, "olga");
        old.short_name.clear();
        store.core.set(ORGS_NAMESPACE, &old.id, &old, json!({})).await.unwrap();
        assert_eq!(store.backfill_short_names().await.unwrap(), 1);
        assert_eq!(store.get(&old.id).await.unwrap().unwrap().short_name, "BSA");
        assert_eq!(store.backfill_short_names().await.unwrap(), 0, "once");
    }
}
