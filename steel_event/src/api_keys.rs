//! Keys that let a program call steel as the person who made them.
//!
//! An assistant driving the MCP endpoint, a club website, a scoreboard, a script that pulls a
//! start list: callers with no browser, for whom an hourly Firebase session is the wrong shape.
//! What a key may do, how one is presented, and why it can never do more than its owner is in
//! [docs/AI_ACCESS.md](../../docs/AI_ACCESS.md).
//!
//! The secret is `steel_ak_` and 32 random bytes, shown **once**, and kept only as a hex
//! SHA-256 — so a database, its backups and its exports hold nothing that can call anything. A
//! fast hash is right here: argon2 is for a phrase a human chose, these are 256 bits from the
//! system generator. A short prefix stays in the clear so a list of keys can be read.
//!
//! A key is found by its hash, which is also a storage key ([`HASHES`]). Looking a SHA-256 up
//! by name leaks nothing a caller can use: getting any closer to a stored hash means finding a
//! preimage.

use anyhow::{bail, Result};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use steel_core::Core;
use uuid::Uuid;

use crate::rbac::Role;

/// Namespace holding one document per key.
pub const NAMESPACE: &str = "api_keys";

/// Namespace mapping a key's hash to its id: how a presented secret is found.
pub const HASHES: &str = "api_key_hashes";

/// Marks a secret as steel's, on sight and in a secret scanner's rules.
pub const PREFIX: &str = "steel_ak_";

/// How much of the secret is kept in the clear to identify it by: 32 bits, enough to tell
/// rows apart and far too little to be worth guessing the rest from.
const PREFIX_LENGTH: usize = 8;

/// The longest a name may be. A label for a person reading a list, not a description.
const MAX_NAME: usize = 100;

/// How often using a key is written down. Every request would be a write per read.
const LAST_USED_GRAIN_SECONDS: i64 = 15 * 60;

/// One key, as it is stored — **without** anything that could be used to call anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiKey {
    /// Generated UUID, and the storage key.
    pub id: String,
    /// What a person called it: "Claude", "club website", "hall scoreboard".
    pub name: String,
    /// The first [`PREFIX_LENGTH`] characters of the secret's body.
    pub prefix: String,
    /// Hex SHA-256 of the whole secret. The only copy of anything about it.
    pub hash: String,
    /// RFC3339.
    pub created_at: String,
    /// uid of whoever made it — and the person it acts as.
    pub created_by: String,
    /// The most it may do on any event, whatever its owner's own role there. `None` is a key
    /// issued before keys were checked (0.7.0), which is honoured as nothing.
    #[serde(default)]
    pub role: Option<Role>,
    /// The one event it may reach, by id. `None` is every event its owner can.
    #[serde(default)]
    pub event_id: Option<String>,
    /// RFC3339; past it the key is refused. `None` never expires.
    #[serde(default)]
    pub expires_at: Option<String>,
    /// RFC3339, to within [`LAST_USED_GRAIN_SECONDS`].
    #[serde(default)]
    pub last_used_at: Option<String>,
}

impl ApiKey {
    /// How the prefix is shown: enough to recognise, obviously truncated.
    #[must_use]
    pub fn display_prefix(&self) -> String {
        format!("{PREFIX}{}…", self.prefix)
    }

    /// Whether `now` is past its expiry.
    fn expired(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        self.expires_at
            .as_deref()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .is_some_and(|at| at <= now)
    }
}

/// What a presented key grants: the person, and the limits on acting as them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyGrant {
    pub key_id: String,
    pub role: Role,
    pub event_id: Option<String>,
}

/// What somebody asks for when making a key.
#[derive(Debug, Clone)]
pub struct NewKey<'a> {
    pub name: &'a str,
    pub owner: &'a str,
    pub role: Role,
    pub event_id: Option<String>,
    pub expires_at: Option<String>,
}

/// A newly made key: the record, and the one and only sight of the secret.
#[derive(Debug, Clone)]
pub struct MintedApiKey {
    pub key: ApiKey,
    /// The full secret. Returned to the caller that asked for it and then dropped.
    pub secret: String,
}

/// Issues a key.
///
/// The name is trimmed and required: it is what somebody reads when deciding which key to
/// withdraw. Never `Owner`: deleting a race or changing who may touch it is for a person.
pub async fn create(core: &Core, new: NewKey<'_>) -> Result<MintedApiKey> {
    let name = new.name.trim();
    if name.is_empty() {
        bail!("an API key needs a name");
    }
    if name.chars().count() > MAX_NAME {
        bail!("that name is too long (at most {MAX_NAME} characters)");
    }
    if new.role == Role::Owner {
        bail!("a key can be at most a manager");
    }
    if list_for(core, new.owner).await?.len() >= MAX_PER_PERSON {
        bail!("you already hold {MAX_PER_PERSON} keys; revoke one first");
    }
    if let Some(at) = &new.expires_at {
        let at = chrono::DateTime::parse_from_rfc3339(at)
            .map_err(|_| anyhow::anyhow!("the expiry is not an RFC 3339 time"))?;
        if at <= chrono::Utc::now() {
            bail!("that expiry is already past");
        }
    }

    let body: String = rand::rng()
        .random::<[u8; 32]>()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let secret = format!("{PREFIX}{body}");

    let key = ApiKey {
        id: Uuid::new_v4().simple().to_string(),
        name: name.to_owned(),
        prefix: body.chars().take(PREFIX_LENGTH).collect(),
        hash: hash_of(&secret),
        created_at: steel_core::now_ts(),
        created_by: new.owner.to_owned(),
        role: Some(new.role),
        event_id: new.event_id.filter(|id| !id.trim().is_empty()),
        expires_at: new.expires_at,
        last_used_at: None,
    };
    // Untracked: the change trail is a record of a *race*, and a deployment's credentials are
    // not part of any race's history. The same argument `crate::activity` makes at length.
    core.set_untracked(NAMESPACE, &key.id, &key).await?;
    core.set_untracked(HASHES, &key.hash, &key.id).await?;
    Ok(MintedApiKey { key, secret })
}

/// Every key this deployment holds, newest first.
pub async fn list(core: &Core) -> Result<Vec<ApiKey>> {
    let mut keys: Vec<ApiKey> = core
        .get_by_prefix::<ApiKey>(NAMESPACE, "", "$")
        .await?
        .into_iter()
        .map(|(_, key)| key)
        .collect();
    keys.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(keys)
}

/// The keys one person made, newest first.
pub async fn list_for(core: &Core, owner: &str) -> Result<Vec<ApiKey>> {
    Ok(list(core).await?.into_iter().filter(|k| k.created_by == owner).collect())
}

/// One key, by id.
pub async fn get(core: &Core, id: &str) -> Result<Option<ApiKey>> {
    core.get(NAMESPACE, id).await
}

/// Withdraws a key. Revoking one that is not there is a no-op, not an error.
///
/// A hard delete: what a list of keys is *for* is answering "what can call this deployment
/// right now", and a withdrawn row kept on it makes that harder to answer.
pub async fn revoke(core: &Core, id: &str) -> Result<()> {
    if let Some(key) = get(core, id).await? {
        core.delete_untracked(HASHES, &key.hash).await?;
    }
    core.delete_untracked(NAMESPACE, id).await
}

/// The live key behind a presented secret, or `None`: unknown, expired, or from before keys
/// were checked.
pub async fn verify(core: &Core, secret: &str) -> Result<Option<ApiKey>> {
    if !secret.starts_with(PREFIX) {
        return Ok(None);
    }
    let hash = hash_of(secret);
    let Some(id) = core.get::<String>(HASHES, &hash).await? else {
        return Ok(None);
    };
    let Some(key) = get(core, &id).await? else {
        return Ok(None);
    };
    // The index names it; the record has to agree. A stale index row is not a credential.
    if !same_secret(&key.hash, &hash) || key.role.is_none() || key.expired(chrono::Utc::now()) {
        return Ok(None);
    }
    Ok(Some(key))
}

/// What a verified key grants, or `None` for a key that grants nothing.
pub fn grant_of(key: &ApiKey) -> Option<KeyGrant> {
    Some(KeyGrant { key_id: key.id.clone(), role: key.role?, event_id: key.event_id.clone() })
}

/// Notes that a key was used, at most once per [`LAST_USED_GRAIN_SECONDS`]. Best effort.
pub async fn touch(core: &Core, key: &ApiKey) {
    let now = chrono::Utc::now();
    let recent = key
        .last_used_at
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .is_some_and(|at| (now - at.with_timezone(&chrono::Utc)).num_seconds() < LAST_USED_GRAIN_SECONDS);
    if recent {
        return;
    }
    let mut key = key.clone();
    key.last_used_at = Some(steel_core::now_ts());
    if let Err(e) = core.set_untracked(NAMESPACE, &key.id, &key).await {
        tracing::debug!(key = %key.id, "could not note an API key's use: {e:#}");
    }
}

/// Whether a request carrying an API key may go to this route at all.
///
/// The role ceiling is what stops a key writing to an event; this stops it doing what no role
/// on an event governs. Reads go anywhere a person could read, except the key cabinet itself.
/// Writes go only to one event's own routes and to the MCP endpoint, so a key cannot create
/// events, change an organisation, mint keys, pair a device or import a file as a new race.
pub fn may_reach(method: &axum::http::Method, path: &str) -> bool {
    use axum::http::Method;
    if path.starts_with(crate::api::ME_API_KEYS_PATH) {
        return false;
    }
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    if path == crate::mcp::MCP_PATH {
        return true;
    }
    let Some(rest) = path.strip_prefix(crate::api::EVENTS_PATH).and_then(|r| r.strip_prefix('/'))
    else {
        return false;
    };
    // `/api/events/{id}` and below, never the collection itself nor `/api/events/import`, and
    // never the machinery that moves a race between machines: the lease, joining a race to
    // this machine, handing one over, a machine's venue pass. Those are acts of a machine's
    // operator, and joining and handing over forward the caller's credential to the cloud.
    // Nor duplicating one, which makes an event, and making events is a person's.
    let mut segments = rest.split('/');
    let id = segments.next().unwrap_or_default();
    let what = segments.next().unwrap_or_default();
    !id.is_empty() && id != "import" && !MACHINERY.contains(&what)
}

/// The parts of an event a key may read and never write.
const MACHINERY: &[&str] = &["master", "join", "handover", "venue", "duplicate"];

/// The most keys one person may hold. A list of them is read in full on every listing.
pub const MAX_PER_PERSON: usize = 50;

/// Refuses a key on a route [`may_reach`] does not allow, before anything else looks at it.
pub async fn gate(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let presents_a_key = crate::auth::bearer(request.headers()).is_some_and(|t| t.starts_with(PREFIX));
    if presents_a_key && !may_reach(request.method(), request.uri().path()) {
        return (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({
                "error": "an API key cannot do this; it needs a person signed in",
                "api_key": true,
            })),
        )
            .into_response();
    }
    next.run(request).await
}

/// A hex SHA-256, the shape a secret is kept in.
fn hash_of(secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether two secrets are the same, without saying *where* they stopped matching.
fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    async fn core() -> (Core, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Core::open(dir.path().join("db.redb")).unwrap(), dir)
    }

    fn new_key<'a>(name: &'a str, owner: &'a str) -> NewKey<'a> {
        NewKey { name, owner, role: Role::Viewer, event_id: None, expires_at: None }
    }

    /// The secret is handed back once and is not in what was stored. If this ever fails,
    /// every backup and every export of this deployment is a list of working credentials.
    #[tokio::test]
    async fn the_secret_is_never_stored() {
        let (core, _dir) = core().await;
        let minted = create(&core, new_key("club website", "uid")).await.unwrap();
        assert!(minted.secret.starts_with(PREFIX));

        let stored = serde_json::to_string(&list(&core).await.unwrap()).unwrap();
        assert!(!stored.contains(&minted.secret), "the secret is in the store: {stored}");
        let body = minted.secret.strip_prefix(PREFIX).unwrap();
        assert!(!stored.contains(body), "the secret's body is in the store");
    }

    #[tokio::test]
    async fn a_key_can_be_recognised_without_being_usable() {
        let (core, _dir) = core().await;
        let minted = create(&core, new_key("scoreboard", "uid")).await.unwrap();
        assert_eq!(minted.key.prefix.len(), PREFIX_LENGTH);
        assert!(minted.secret.contains(&minted.key.prefix));
        assert!(minted.key.display_prefix().starts_with(PREFIX));
    }

    #[tokio::test]
    async fn a_key_verifies_and_a_wrong_one_does_not() {
        let (core, _dir) = core().await;
        let minted = create(&core, new_key("club website", "uid")).await.unwrap();

        let found = verify(&core, &minted.secret).await.unwrap();
        assert_eq!(found.map(|k| k.id), Some(minted.key.id.clone()));

        for wrong in [
            "steel_ak_0000000000000000000000000000000000000000000000000000000000000000",
            "nonsense",
            "",
        ] {
            assert!(verify(&core, wrong).await.unwrap().is_none(), "{wrong} verified");
        }

        let mut nearly = minted.secret.clone();
        nearly.pop();
        nearly.push(if minted.secret.ends_with('a') { 'b' } else { 'a' });
        assert!(verify(&core, &nearly).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn two_keys_are_never_the_same_key() {
        let (core, _dir) = core().await;
        let first = create(&core, new_key("one", "uid")).await.unwrap();
        let second = create(&core, new_key("two", "uid")).await.unwrap();
        assert_ne!(first.secret, second.secret);
        assert_ne!(first.key.id, second.key.id);
        assert_ne!(first.key.hash, second.key.hash);
        assert_eq!(list(&core).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_revoked_key_stops_working() {
        let (core, _dir) = core().await;
        let minted = create(&core, new_key("temporary", "uid")).await.unwrap();
        assert!(verify(&core, &minted.secret).await.unwrap().is_some());

        revoke(&core, &minted.key.id).await.unwrap();
        assert!(verify(&core, &minted.secret).await.unwrap().is_none(), "still works");
        assert!(list(&core).await.unwrap().is_empty());
        assert!(core.get::<String>(HASHES, &minted.key.hash).await.unwrap().is_none());

        // Twice is not an error: a double-clicked button, or two administrators at once.
        revoke(&core, &minted.key.id).await.unwrap();
    }

    #[tokio::test]
    async fn a_key_needs_a_name_and_a_role_below_owner() {
        let (core, _dir) = core().await;
        assert!(create(&core, new_key("   ", "uid")).await.is_err());
        assert!(create(&core, new_key(&"x".repeat(MAX_NAME + 1), "uid")).await.is_err());
        let owner = NewKey { role: Role::Owner, ..new_key("too much", "uid") };
        assert!(create(&core, owner).await.is_err());
        let minted = create(&core, new_key("  club website  ", "uid")).await.unwrap();
        assert_eq!(minted.key.name, "club website");
    }

    #[tokio::test]
    async fn an_expired_key_is_refused() {
        let (core, _dir) = core().await;
        let past = NewKey { expires_at: Some("2020-01-01T00:00:00Z".into()), ..new_key("old", "uid") };
        assert!(create(&core, past).await.is_err(), "made already expired");

        let soon = (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339();
        let minted = create(&core, NewKey { expires_at: Some(soon), ..new_key("day", "uid") })
            .await
            .unwrap();
        assert!(verify(&core, &minted.secret).await.unwrap().is_some());

        let mut lapsed = minted.key.clone();
        lapsed.expires_at = Some("2020-01-01T00:00:00Z".into());
        core.set_untracked(NAMESPACE, &lapsed.id, &lapsed).await.unwrap();
        assert!(verify(&core, &minted.secret).await.unwrap().is_none());
    }

    /// A key from before 0.7.0 carries no role, and was issued when the screen promised it
    /// opened nothing. It still opens nothing.
    #[tokio::test]
    async fn a_key_from_before_keys_were_checked_grants_nothing() {
        let (core, _dir) = core().await;
        let minted = create(&core, new_key("legacy", "uid")).await.unwrap();
        let mut legacy = minted.key.clone();
        legacy.role = None;
        core.set_untracked(NAMESPACE, &legacy.id, &legacy).await.unwrap();
        assert!(verify(&core, &minted.secret).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn the_newest_key_is_first_and_each_person_sees_their_own() {
        let (core, _dir) = core().await;
        create(&core, new_key("older", "anna")).await.unwrap();
        create(&core, new_key("newer", "bela")).await.unwrap();
        let names: Vec<String> = list(&core).await.unwrap().into_iter().map(|k| k.name).collect();
        assert_eq!(names, ["newer", "older"]);
        let annas: Vec<String> =
            list_for(&core, "anna").await.unwrap().into_iter().map(|k| k.name).collect();
        assert_eq!(annas, ["older"]);
    }

    #[test]
    fn a_key_writes_only_to_an_events_own_routes() {
        use axum::http::Method;
        let ev = crate::api::EVENTS_PATH;
        assert!(may_reach(&Method::GET, "/api/orgs"));
        assert!(may_reach(&Method::POST, &format!("{ev}/abc/plugins/multiday/call/public_view")));
        assert!(may_reach(&Method::PUT, &format!("{ev}/abc/plugins/multiday/data/entries/x")));
        assert!(may_reach(&Method::PATCH, &format!("{ev}/abc")));
        assert!(may_reach(&Method::POST, crate::mcp::MCP_PATH));
        for (method, path) in [
            (Method::POST, ev.to_owned()),
            (Method::POST, format!("{ev}/import")),
            (Method::POST, format!("{ev}/abc/master/claim")),
            (Method::POST, format!("{ev}/abc/join")),
            (Method::POST, format!("{ev}/abc/handover")),
            (Method::POST, format!("{ev}/abc/duplicate")),
            (Method::POST, format!("{ev}/abc/venue/this-machine")),
            (Method::POST, "/api/orgs".to_owned()),
            (Method::POST, crate::api::SUPER_ADMIN_API_KEYS_PATH.to_owned()),
            (Method::GET, crate::api::ME_API_KEYS_PATH.to_owned()),
            (Method::POST, crate::api::ME_API_KEYS_PATH.to_owned()),
        ] {
            assert!(!may_reach(&method, &path), "{method} {path}");
        }
    }
}
