//! Signing in at the venue, with no internet and no accounts. `docs/RACE_DAY_SYNC.md` has the
//! operator's half of this.
//!
//! Every other way into steel needs a Firebase account, which needs the internet. The helper at
//! registration has no account and is not going to make one in a field, and somebody who *has*
//! one cannot sign in with no signal to verify their token against. So the machine running the
//! event issues its own way in: **one passphrase for the event**, said out loud.
//!
//! It is not an account and not a password: a phrase said across a car park is known by
//! everybody within earshot. What makes it safe enough is what it cannot do —
//!
//! * **one event**, so a phrase overheard at one race is worthless at the next;
//! * **only from a steel_app**, never the cloud, by where the routes are mounted;
//! * **never an owner** — renaming, membership and deletion stay with a real account, see
//!   [`VenueRole`];
//! * **it expires**, by default at the end of the day, and rotating the phrase ends every
//!   session issued under the old one at once;
//! * **guessing is slowed** — failures counted per event, a burst locks sign-in briefly. Not a
//!   defence against somebody determined and already on the venue's wifi; enough against a
//!   script trying the thousand commonest words.
//!
//! **Roles go by name**: *Anna is a manager, everybody else records* — the conversation the
//! organiser is having anyway, written where the software can act on it.
//!
//! **Two people will type "Anna"**, so every sign-in gets a three-digit tag: `Anna#546`. It is
//! the handle the race knows that person by — audit trail, the list of who is signed in, their
//! own screen — and it is not a secret and not a check. The tag belongs to the *sign-in*, not
//! the person: signing in twice gives `Anna#546` then `Anna#213`, because nothing here can tell
//! they are the same human and pretending otherwise would merge two people's work the first
//! time it was wrong. The guarantee runs the other way: no two people signed in at once share a
//! handle. A signed-in helper can also be given a role by handle — "that Anna, the one on
//! download".

use anyhow::{bail, Result};
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use argon2::Argon2;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use steel_core::Core;

use crate::audit::Actor;
use crate::rbac::Role;

/// Suffix appended to an event's slug to form its venue-access namespace.
pub const VENUE_SUFFIX: &str = "venue";

/// The single document holding the passphrase and the default.
const ACCESS_KEY: &str = "access";

/// How long a session lasts by default: a race day, and no longer.
pub const DEFAULT_SESSION_HOURS: u32 = 12;

/// The shortest phrase that may be set.
///
/// Long enough that guessing needs more than a dictionary of colours, short enough to be
/// said across a car park and typed on a phone with cold hands. Four short words beat one
/// long one and the interface says so.
pub const MIN_PASSPHRASE: usize = 8;

/// Failures in a row before sign-in on this event pauses.
///
/// Thirty: the device that keeps guessing is put out long before, by itself
/// (`rate_limit::VENUE_PASSPHRASE`, ten wrong). This pause is everybody's, so it is kept for
/// guesses coming from many devices at once — at ten, one phone could shut every helper out
/// of the race for as long as it kept trying.
const LOCKOUT_AFTER: u32 = 30;

/// How long that pause lasts.
const LOCKOUT_SECONDS: i64 = 60;

/// The prefix every venue token carries, so the extractor can tell one from a Firebase
/// token without trying to parse it as a JWT.
pub const TOKEN_PREFIX: &str = "steelvenue_";

/// What a venue helper may be.
///
/// Deliberately not the whole ladder. Owner is missing because a phrase said out loud must
/// not be able to rename the event, change who has access to it, or delete it — those need
/// an account somebody is answerable for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VenueRole {
    /// Read the race. For a screen showing results in the finish tent.
    Viewer,
    /// Record punches and enter competitors. What most helpers need.
    Timekeeper,
    /// Everything about running the race, short of who may see it.
    Manager,
}

impl VenueRole {
    /// The role the rest of the system knows.
    pub fn as_role(self) -> Role {
        match self {
            VenueRole::Viewer => Role::Viewer,
            VenueRole::Timekeeper => Role::Timekeeper,
            VenueRole::Manager => Role::Manager,
        }
    }
}

/// How an event lets people in at the venue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VenueAccess {
    /// PHC-format Argon2 hash.
    ///
    /// Stored, obviously — it is the thing being checked against. Kept out of every HTTP
    /// answer by [`VenueAccessView`], which is what the routes return: skipping it here
    /// instead would have meant never writing it down at all.
    pub passphrase_hash: String,
    /// What somebody gets whose name is not on the list.
    pub default_role: VenueRole,
    /// Names the master has given a role of their own, lower-cased.
    #[serde(default)]
    pub people: std::collections::BTreeMap<String, VenueRole>,
    pub session_hours: u32,
    /// Bumped every time the phrase is set. Sessions carry the value they were issued
    /// under, so rotating the phrase ends all of them without hunting them down.
    #[serde(default)]
    pub generation: u64,
    pub updated_at: String,
    pub updated_by: String,
    #[serde(default)]
    failures: u32,
    #[serde(default)]
    locked_until: Option<String>,
}

impl VenueAccess {
    /// The role this name should get.
    pub fn role_for(&self, name: &str) -> VenueRole {
        self.people.get(&normalise(name)).copied().unwrap_or(self.default_role)
    }
}

/// A helper's session on one event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VenueSession {
    /// The synthetic uid this person acts as. Carries the event id, so a token can only
    /// ever be a member of the event it was issued for.
    pub uid: String,
    /// What they typed, as they typed it — for the audit trail and the interface.
    pub name: String,
    /// The three digits the master issued, so two people called Anna are two people.
    #[serde(default)]
    pub tag: String,
    pub role: VenueRole,
    pub event_id: String,
    pub issued_at: String,
    pub expires_at: String,
    /// The passphrase generation this was issued under.
    pub generation: u64,
}

impl VenueSession {
    pub fn is_live_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        chrono::DateTime::parse_from_rfc3339(&self.expires_at)
            .map(|until| now < until.with_timezone(&chrono::Utc))
            .unwrap_or(false)
    }
}

/// What an event's venue access looks like from outside this machine.
///
/// A separate type rather than a serde attribute on the stored one: the hash has to be
/// written to storage and must never be written to a response, and those are two different
/// questions about the same field. Answering them in one place got it wrong in the obvious
/// direction — the hash stopped being stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VenueAccessView {
    pub enabled: bool,
    pub default_role: VenueRole,
    pub people: std::collections::BTreeMap<String, VenueRole>,
    pub session_hours: u32,
    pub updated_at: String,
    pub updated_by: String,
}

impl From<&VenueAccess> for VenueAccessView {
    fn from(access: &VenueAccess) -> Self {
        Self {
            enabled: true,
            default_role: access.default_role,
            people: access.people.clone(),
            session_hours: access.session_hours,
            updated_at: access.updated_at.clone(),
            updated_by: access.updated_by.clone(),
        }
    }
}

impl VenueSession {
    /// What the race calls this person: `Anna#546`.
    pub fn handle(&self) -> String {
        handle_of(&self.name, &self.tag)
    }
}

/// What a successful sign-in hands back.
#[derive(Debug, Clone, Serialize)]
pub struct IssuedSession {
    /// The bearer token. Shown once and never stored in readable form.
    pub token: String,
    pub uid: String,
    pub name: String,
    /// The three digits issued with this sign-in.
    pub tag: String,
    /// `name#tag`, ready to show.
    pub handle: String,
    pub role: VenueRole,
    pub expires_at: String,
}

/// A name and its tag, as one string.
pub fn handle_of(name: &str, tag: &str) -> String {
    if tag.is_empty() {
        name.trim().to_owned()
    } else {
        format!("{}#{tag}", name.trim())
    }
}

/// The namespace holding one event's venue access.
pub fn venue_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{VENUE_SUFFIX}")
}

/// A name reduced to what two spellings of it have in common.
fn normalise(name: &str) -> String {
    name.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The uid a tagged helper acts as on one event.
///
/// The event id is in it on purpose: membership is per event, so a token minted here can
/// never carry a role anywhere else, whatever somebody does with it. The tag is in it so
/// that two people who typed the same name are two members with two roles and two trails.
pub fn venue_uid(event_id: &str, name: &str, tag: &str) -> String {
    match tag.is_empty() {
        true => format!("venue:{event_id}:{}", normalise(name)),
        false => format!("venue:{event_id}:{}#{tag}", normalise(name)),
    }
}

/// Whether a uid was minted by this mechanism rather than by a real sign-in.
pub fn is_venue_uid(uid: &str) -> bool {
    uid.starts_with("venue:")
}

/// Reading and writing one event's venue access.
pub struct VenueStore {
    core: Core,
}

impl VenueStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    pub async fn get(&self, event_slug: &str) -> Result<Option<VenueAccess>> {
        self.core.get(&venue_namespace(event_slug), ACCESS_KEY).await
    }

    /// Sets or rotates the phrase, and ends every session issued under the old one.
    pub async fn set_passphrase(
        &self,
        event_slug: &str,
        passphrase: &str,
        default_role: VenueRole,
        session_hours: Option<u32>,
        uid: &str,
        actor: &Actor,
    ) -> Result<VenueAccess> {
        let phrase = passphrase.trim();
        if phrase.chars().count() < MIN_PASSPHRASE {
            bail!("a passphrase needs at least {MIN_PASSPHRASE} characters — a few short words beat one long one");
        }

        let existing = self.get(event_slug).await?;
        let access = VenueAccess {
            passphrase_hash: hash_passphrase(phrase)?,
            default_role,
            // A rotation keeps the roster: the people helping have not changed, only the
            // phrase has.
            people: existing.as_ref().map(|a| a.people.clone()).unwrap_or_default(),
            session_hours: session_hours
                .unwrap_or(DEFAULT_SESSION_HOURS)
                // A day at the outside: this is for a race, not a login.
                .clamp(1, 24),
            generation: existing.as_ref().map(|a| a.generation + 1).unwrap_or(1),
            updated_at: chrono::Utc::now().to_rfc3339(),
            updated_by: uid.to_owned(),
            failures: 0,
            locked_until: None,
        };
        self.store(event_slug, &access, actor, "venue_passphrase_set").await?;
        tracing::info!(
            event = %event_slug,
            generation = access.generation,
            "venue passphrase set; any sessions from the previous one are now void"
        );
        Ok(access)
    }

    /// Gives one person a role of their own, or removes it so they take the default.
    pub async fn set_person(
        &self,
        event_slug: &str,
        name: &str,
        role: Option<VenueRole>,
        actor: &Actor,
    ) -> Result<VenueAccess> {
        let Some(mut access) = self.get(event_slug).await? else {
            bail!("this event does not let people in at the venue yet");
        };
        let key = normalise(name);
        if key.is_empty() {
            bail!("a name is needed");
        }
        match role {
            Some(role) => access.people.insert(key, role),
            None => access.people.remove(&key),
        };
        access.updated_at = chrono::Utc::now().to_rfc3339();
        self.store(event_slug, &access, actor, "venue_person_set").await?;
        Ok(access)
    }

    /// Stops venue sign-in altogether and voids every session.
    pub async fn disable(&self, event_slug: &str, actor: &Actor) -> Result<()> {
        self.core
            .delete(
                &venue_namespace(event_slug),
                ACCESS_KEY,
                actor.context("venue_disabled"),
            )
            .await?;
        for (key, _) in self
            .core
            .get_by_prefix::<VenueSession>(&venue_namespace(event_slug), "session:", "$")
            .await?
        {
            self.core.delete_untracked(&venue_namespace(event_slug), &key).await?;
        }
        tracing::info!(event = %event_slug, "venue sign-in turned off and every session ended");
        Ok(())
    }

    /// Checks a name and phrase, and issues a session if they are right.
    ///
    /// The returned token is the only time it exists in readable form; what is stored is
    /// its hash, so a copy of the database does not hand somebody everybody's sessions.
    pub async fn sign_in(
        &self,
        event_slug: &str,
        event_id: &str,
        name: &str,
        passphrase: &str,
        actor: &Actor,
    ) -> Result<IssuedSession> {
        let Some(mut access) = self.get(event_slug).await? else {
            bail!("this event does not let people in at the venue");
        };
        if name.trim().is_empty() {
            bail!("a name is needed, so the race knows who did what");
        }

        let now = chrono::Utc::now();
        if let Some(until) = access
            .locked_until
            .as_deref()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            && now < until.with_timezone(&chrono::Utc)
        {
            bail!("too many wrong tries — wait a moment and try again");
        }

        if !verify_passphrase(passphrase.trim(), &access.passphrase_hash) {
            access.failures += 1;
            if access.failures >= LOCKOUT_AFTER {
                access.failures = 0;
                access.locked_until =
                    Some((now + chrono::Duration::seconds(LOCKOUT_SECONDS)).to_rfc3339());
                tracing::warn!(
                    event = %event_slug,
                    "venue sign-in locked briefly after repeated wrong passphrases"
                );
            }
            self.store(event_slug, &access, &Actor::system(), "venue_sign_in_failed").await?;
            bail!("that passphrase is not right for this event");
        }

        if access.failures != 0 || access.locked_until.is_some() {
            access.failures = 0;
            access.locked_until = None;
            self.store(event_slug, &access, &Actor::system(), "venue_sign_in_ok").await?;
        }

        let role = access.role_for(name);
        let tag = self.free_tag(event_slug, name).await?;
        let token = mint_token();
        let session = VenueSession {
            uid: venue_uid(event_id, name, &tag),
            name: name.trim().to_owned(),
            tag: tag.clone(),
            role,
            event_id: event_id.to_owned(),
            issued_at: now.to_rfc3339(),
            expires_at: (now + chrono::Duration::hours(access.session_hours as i64)).to_rfc3339(),
            generation: access.generation,
        };

        // Untracked: a session is machinery, and a day of helpers signing in would
        // otherwise fill the event's history with sign-ins rather than with the race.
        self.core
            .set_untracked(&venue_namespace(event_slug), &session_key(&token), &session)
            .await?;

        tracing::info!(
            event = %event_slug,
            helper = %session.handle(),
            role = ?role,
            "somebody signed in at the venue"
        );
        let _ = actor;
        Ok(IssuedSession {
            handle: session.handle(),
            token,
            uid: session.uid,
            name: session.name,
            tag,
            role,
            expires_at: session.expires_at,
        })
    }

    /// Three digits nobody else signed in under this name is using.
    ///
    /// Random rather than counted up, because a counter tells everybody how many people
    /// have signed in and makes the next handle guessable — and a handle is written on a
    /// screen for people to read out. Only live sessions of the *same name* are checked:
    /// `Anna#546` and `Béla#546` are not confusable by anybody.
    async fn free_tag(&self, event_slug: &str, name: &str) -> Result<String> {
        let wanted = normalise(name);
        let taken: std::collections::BTreeSet<String> = self
            .sessions(event_slug)
            .await?
            .into_iter()
            .filter(|s| normalise(&s.name) == wanted)
            .map(|s| s.tag)
            .collect();

        // 900 possibilities against the handful of people helping at a race: a free one
        // is found on the first or second try in every realistic case.
        for _ in 0..64 {
            let tag = format!("{:03}", rand::rng().random_range(100..1000));
            if !taken.contains(&tag) {
                return Ok(tag);
            }
        }
        bail!("too many people are signed in under that name — try another spelling");
    }

    /// The session a token names, if it is live and was issued under the current phrase.
    pub async fn session_for(
        &self,
        event_slug: &str,
        token: &str,
    ) -> Result<Option<VenueSession>> {
        let Some(session) = self
            .core
            .get::<VenueSession>(&venue_namespace(event_slug), &session_key(token))
            .await?
        else {
            return Ok(None);
        };
        if !session.is_live_at(chrono::Utc::now()) {
            return Ok(None);
        }
        // Issued before the phrase was rotated: the organiser changed it for a reason.
        match self.get(event_slug).await? {
            Some(access) if access.generation == session.generation => Ok(Some(session)),
            _ => Ok(None),
        }
    }

    /// Every live session, for the screen that shows who is signed in.
    pub async fn sessions(&self, event_slug: &str) -> Result<Vec<VenueSession>> {
        let now = chrono::Utc::now();
        let generation = self.get(event_slug).await?.map(|a| a.generation).unwrap_or(0);
        let mut out: Vec<VenueSession> = self
            .core
            .get_by_prefix::<VenueSession>(&venue_namespace(event_slug), "session:", "$")
            .await?
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| s.is_live_at(now) && s.generation == generation)
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Change what one signed-in helper may do, by their handle's uid.
    ///
    /// The roster goes by name and so reaches every Anna at once; this is the other case
    /// — the organiser can see that `Anna#546` is the one on download and wants to give
    /// *her* the race, not both of them. It lasts for this sign-in only, on purpose: the
    /// decision was about a person standing there, not about a name.
    pub async fn set_session_role(
        &self,
        event_slug: &str,
        uid: &str,
        role: VenueRole,
        actor: &Actor,
    ) -> Result<VenueSession> {
        let namespace = venue_namespace(event_slug);
        let found = self
            .core
            .get_by_prefix::<VenueSession>(&namespace, "session:", "$")
            .await?
            .into_iter()
            .find(|(_, s)| s.uid == uid);
        let Some((key, mut session)) = found else {
            bail!("that helper is not signed in");
        };
        session.role = role;
        self.core
            .set(
                &namespace,
                &key,
                &session,
                actor.context_with("venue_session_role", json!({ "uid": uid, "role": role })),
            )
            .await?;
        Ok(session)
    }

    async fn store(
        &self,
        event_slug: &str,
        access: &VenueAccess,
        actor: &Actor,
        op: &str,
    ) -> Result<()> {
        self.core
            .set(
                &venue_namespace(event_slug),
                ACCESS_KEY,
                access,
                actor.context_with(op, json!({ "generation": access.generation })),
            )
            .await
    }
}

/// Where a token's session is stored: under a hash of it, never the token itself.
fn session_key(token: &str) -> String {
    use std::hash::{Hash, Hasher};
    // Not a password hash and does not need to be: the token is 32 random bytes, so there
    // is nothing to guess. This only keeps the readable form out of the database.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    token.hash(&mut hasher);
    let short = hasher.finish();
    // Argon2's salt machinery is overkill here; a second pass keeps collisions away.
    let mut second = std::collections::hash_map::DefaultHasher::new();
    (token, short).hash(&mut second);
    format!("session:{short:016x}{:016x}", second.finish())
}

/// A fresh token: 32 random bytes, prefixed so it is recognisable on sight.
fn mint_token() -> String {
    let bytes: [u8; 32] = rand::rng().random();
    let body: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{TOKEN_PREFIX}{body}")
}

/// Argon2id, with the crate's defaults.
fn hash_passphrase(passphrase: &str) -> Result<String> {
    // The salt is generated here, from the crate's own `rand`, rather than by the hasher's
    // generator, which wants a `rand_core` of its own. Sixteen random bytes is what that would
    // have produced anyway.
    let salt: [u8; 16] = rand::rng().random();
    Argon2::default()
        .hash_password_with_salt(passphrase.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| anyhow::anyhow!("could not store the passphrase: {e}"))
}

/// Whether `passphrase` is the one behind `stored`.
fn verify_passphrase(passphrase: &str, stored: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    Argon2::default().verify_password(passphrase.as_bytes(), &parsed).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (VenueStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (VenueStore::new(core), dir)
    }

    fn actor() -> Actor {
        Actor::user("uid-anna")
    }

    async fn opened(store: &VenueStore) -> VenueAccess {
        store
            .set_passphrase(
                "cup-1",
                "green field cup",
                VenueRole::Timekeeper,
                None,
                "uid-anna",
                &actor(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_name_and_the_phrase_are_enough_to_get_in() {
        let (store, _dir) = store();
        opened(&store).await;

        let session = store
            .sign_in("cup-1", "e-1", "Béla", "green field cup", &actor())
            .await
            .unwrap();
        assert_eq!(session.role, VenueRole::Timekeeper, "the default");
        assert!(session.token.starts_with(TOKEN_PREFIX));
        // Three digits, and the handle is what the race calls this person.
        assert_eq!(session.tag.len(), 3);
        assert!(session.tag.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(session.handle, format!("Béla#{}", session.tag));
        // The identity carries the event, so it can never be a member of another one.
        assert_eq!(session.uid, format!("venue:e-1:béla#{}", session.tag));

        let found = store.session_for("cup-1", &session.token).await.unwrap().unwrap();
        assert_eq!(found.name, "Béla");
        assert_eq!(found.handle(), session.handle);
    }

    #[tokio::test]
    async fn two_people_typing_one_name_are_two_people() {
        let (store, _dir) = store();
        opened(&store).await;

        let one = store
            .sign_in("cup-1", "e-1", "Anna", "green field cup", &actor())
            .await
            .unwrap();
        let two = store
            .sign_in("cup-1", "e-1", "Anna", "green field cup", &actor())
            .await
            .unwrap();

        // The whole point: same name typed twice, two members of the event, two trails.
        assert_ne!(one.tag, two.tag);
        assert_ne!(one.uid, two.uid);

        // And the master can tell them apart on the screen that lists who is in.
        let live = store.sessions("cup-1").await.unwrap();
        assert_eq!(live.len(), 2);
        let handles: Vec<String> = live.iter().map(VenueSession::handle).collect();
        assert!(handles.contains(&one.handle));
        assert!(handles.contains(&two.handle));
    }

    #[tokio::test]
    async fn one_signed_in_helper_can_be_given_the_race_without_the_other() {
        let (store, _dir) = store();
        opened(&store).await;
        let one = store
            .sign_in("cup-1", "e-1", "Anna", "green field cup", &actor())
            .await
            .unwrap();
        let two = store
            .sign_in("cup-1", "e-1", "Anna", "green field cup", &actor())
            .await
            .unwrap();

        store
            .set_session_role("cup-1", &one.uid, VenueRole::Manager, &actor())
            .await
            .unwrap();

        let by_uid = |uid: &str, live: &[VenueSession]| {
            live.iter().find(|s| s.uid == uid).unwrap().role
        };
        let live = store.sessions("cup-1").await.unwrap();
        assert_eq!(by_uid(&one.uid, &live), VenueRole::Manager);
        assert_eq!(by_uid(&two.uid, &live), VenueRole::Timekeeper, "the other Anna is untouched");
        // And it follows the token, not just the list.
        let found = store.session_for("cup-1", &one.token).await.unwrap().unwrap();
        assert_eq!(found.role, VenueRole::Manager);
    }

    #[tokio::test]
    async fn the_master_can_give_one_person_a_different_role() {
        let (store, _dir) = store();
        opened(&store).await;
        store
            .set_person("cup-1", "Anna Kovács", Some(VenueRole::Manager), &actor())
            .await
            .unwrap();

        // Spelling and spacing are not the point of the list.
        let anna = store
            .sign_in("cup-1", "e-1", "  anna   kovács ", "green field cup", &actor())
            .await
            .unwrap();
        assert_eq!(anna.role, VenueRole::Manager);

        let other = store
            .sign_in("cup-1", "e-1", "Csaba", "green field cup", &actor())
            .await
            .unwrap();
        assert_eq!(other.role, VenueRole::Timekeeper, "everybody else takes the default");
    }

    #[tokio::test]
    async fn the_wrong_phrase_gets_nowhere() {
        let (store, _dir) = store();
        opened(&store).await;
        let err = store
            .sign_in("cup-1", "e-1", "Béla", "green field club", &actor())
            .await
            .expect_err("wrong phrase");
        assert!(err.to_string().contains("not right"), "got {err}");
    }

    #[tokio::test]
    async fn rotating_the_phrase_ends_the_sessions_it_issued() {
        let (store, _dir) = store();
        opened(&store).await;
        let session = store
            .sign_in("cup-1", "e-1", "Béla", "green field cup", &actor())
            .await
            .unwrap();
        assert!(store.session_for("cup-1", &session.token).await.unwrap().is_some());

        // Somebody who should not have it now has it: the organiser changes the phrase,
        // and everybody signed in under the old one is out.
        store
            .set_passphrase("cup-1", "amber gate cup", VenueRole::Viewer, None, "uid-anna", &actor())
            .await
            .unwrap();
        assert!(store.session_for("cup-1", &session.token).await.unwrap().is_none());
        // And the list of who does what survives, because the people have not changed.
        let access = store.get("cup-1").await.unwrap().unwrap();
        assert_eq!(access.generation, 2);
    }

    #[tokio::test]
    async fn a_rotation_keeps_the_roster() {
        let (store, _dir) = store();
        opened(&store).await;
        store.set_person("cup-1", "Anna", Some(VenueRole::Manager), &actor()).await.unwrap();
        store
            .set_passphrase("cup-1", "amber gate cup", VenueRole::Viewer, None, "uid-anna", &actor())
            .await
            .unwrap();

        let anna = store.sign_in("cup-1", "e-1", "Anna", "amber gate cup", &actor()).await.unwrap();
        assert_eq!(anna.role, VenueRole::Manager, "the people helping have not changed");
    }

    #[tokio::test]
    async fn a_phrase_short_enough_to_guess_is_refused() {
        let (store, _dir) = store();
        let err = store
            .set_passphrase("cup-1", "cup", VenueRole::Viewer, None, "uid-anna", &actor())
            .await
            .expect_err("too short");
        assert!(err.to_string().contains("characters"), "got {err}");
    }

    #[tokio::test]
    async fn a_burst_of_wrong_tries_pauses_sign_in() {
        let (store, _dir) = store();
        opened(&store).await;
        for _ in 0..LOCKOUT_AFTER {
            let _ = store.sign_in("cup-1", "e-1", "Béla", "wrong phrase here", &actor()).await;
        }
        // Even the right phrase waits: a script trying the thousand commonest words does
        // not get to keep going while nobody is looking at the screen.
        let err = store
            .sign_in("cup-1", "e-1", "Béla", "green field cup", &actor())
            .await
            .expect_err("locked");
        assert!(err.to_string().contains("wait a moment"), "got {err}");
    }

    #[tokio::test]
    async fn turning_it_off_ends_everything() {
        let (store, _dir) = store();
        opened(&store).await;
        let session = store
            .sign_in("cup-1", "e-1", "Béla", "green field cup", &actor())
            .await
            .unwrap();

        store.disable("cup-1", &actor()).await.unwrap();
        assert!(store.get("cup-1").await.unwrap().is_none());
        assert!(store.session_for("cup-1", &session.token).await.unwrap().is_none());
        assert!(store.sessions("cup-1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_expired_session_is_not_a_session() {
        let (store, _dir) = store();
        opened(&store).await;
        let session = store
            .sign_in("cup-1", "e-1", "Béla", "green field cup", &actor())
            .await
            .unwrap();

        // Backdate it past its own expiry, which is what tomorrow looks like.
        let mut stored = store.session_for("cup-1", &session.token).await.unwrap().unwrap();
        stored.expires_at = (chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
        store
            .core
            .set_untracked(&venue_namespace("cup-1"), &session_key(&session.token), &stored)
            .await
            .unwrap();

        assert!(store.session_for("cup-1", &session.token).await.unwrap().is_none());
    }

    #[test]
    fn a_venue_identity_is_recognisable_and_event_scoped() {
        assert!(is_venue_uid(&venue_uid("e-1", "Anna", "546")));
        assert!(!is_venue_uid("nruQZ3fkNHWHguzoWzyVSlna9f23"));
        // The same person at two races is two identities, so a token from one is a
        // member of nothing at the other.
        assert_ne!(venue_uid("e-1", "Anna", "546"), venue_uid("e-2", "Anna", "546"));
        // Two names that are the same name, tagged apart.
        assert_ne!(venue_uid("e-1", "Anna", "546"), venue_uid("e-1", "Anna", "213"));
        assert_eq!(venue_uid("e-1", " ANNA ", "546"), venue_uid("e-1", "anna", "546"));
    }

    #[tokio::test]
    async fn the_hash_is_stored_but_never_answered_with() {
        let (store, _dir) = store();
        let access = opened(&store).await;
        // Stored, or nothing could be checked against it...
        assert!(store.get("cup-1").await.unwrap().unwrap().passphrase_hash.starts_with("$argon2"));
        // ...and absent from what any route hands back.
        let view = serde_json::to_string(&VenueAccessView::from(&access)).unwrap();
        assert!(!view.contains("argon2"), "got {view}");
        assert!(!view.contains("hash"), "got {view}");
    }

    #[test]
    fn the_passphrase_is_not_stored_in_readable_form() {
        let hash = hash_passphrase("green field cup").unwrap();
        assert!(!hash.contains("green field cup"));
        assert!(hash.starts_with("$argon2"));
        assert!(verify_passphrase("green field cup", &hash));
        assert!(!verify_passphrase("green field club", &hash));
    }

    /// A passphrase stored before argon2 0.6 still opens the race: this hash was made by
    /// argon2 0.5.3, and machines keep theirs across an upgrade.
    #[test]
    fn a_passphrase_hashed_by_the_older_crate_still_verifies() {
        let stored = "$argon2id$v=19$m=19456,t=2,p=1$BwcHBwcHBwcHBwcHBwcHBw$eavOXMSKwi1y7hx6CVW0lIxIgpt9HnChCu05hIHjbdY";
        assert!(verify_passphrase("kupa-2026", stored));
        assert!(!verify_passphrase("kupa-2025", stored));
    }

    #[tokio::test]
    async fn the_stored_session_never_holds_the_token() {
        let (store, _dir) = store();
        opened(&store).await;
        let issued = store
            .sign_in("cup-1", "e-1", "Béla", "green field cup", &actor())
            .await
            .unwrap();

        // A copy of the database must not hand somebody everybody's sessions.
        let raw = store
            .core
            .get_by_prefix::<serde_json::Value>(&venue_namespace("cup-1"), "session:", "$")
            .await
            .unwrap();
        let dump = serde_json::to_string(&raw).unwrap();
        assert!(!dump.contains(&issued.token), "the token is in the database");
    }
}
