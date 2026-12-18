//! Who is copying from the machine running the event, and how far each has got.
//!
//! A master keeps a roll of its followers so that "is everyone up to date?" is a
//! question with an answer. A follower appears the first time it asks for the log,
//! and moves its cursor forward by acknowledging what it stored.
//!
//! # Two kinds, deliberately not one list
//!
//! [`FollowerKind::App`] is another steel_app on the venue network: it *pulls*, it
//! registers itself by pulling, several exist at once, and one that is switched off is
//! nobody's problem.
//!
//! [`FollowerKind::Cloud`] is steel_online, and there is exactly one of it per event. It
//! does not pull — the master *pushes* to it and writes its cursor from the
//! acknowledgement that push returns — and it cannot register itself, because
//! [`FollowerStore::seen`] and [`FollowerStore::ack`] refuse the cloud kind from the
//! pull routes.
//!
//! They are kept apart because the cloud's lag means something different. Everybody who
//! is not at the venue reads through steel_online, so "the cloud is four hundred changes
//! behind" is a service alarm, while the same number against a phone in someone's pocket
//! is not news. Merged into one list, the number that matters would be one row among
//! many, and the master could not express its own most important question — *has the
//! cloud got everything, so may I hand the race on?* — as anything but a search.
//!
//! # Cursors only move forward
//!
//! Acknowledgements are retried and can arrive out of order. An ack for a position
//! behind the one already recorded is dropped rather than applied, because rewinding a
//! cursor would make the master re-send work that was already stored and, worse, hold
//! the log against pruning forever.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::replication::LogPosition;

/// Suffix appended to an event's slug to form its follower namespace.
pub const FOLLOWERS_SUFFIX: &str = "followers";

/// The namespace holding one event's followers.
pub fn follower_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{FOLLOWERS_SUFFIX}")
}

/// The one key the cloud follower lives at. Reserved: an app is stored under an
/// `app:`-prefixed key, so no client id can collide with it however it is spelled.
const CLOUD_KEY: &str = "cloud";

/// How long an app follower's silence is tolerated before the master stops holding the
/// log for it.
///
/// Long enough to cover a laptop carried out of wifi range and back, short enough that a
/// device switched off at lunchtime does not pin the log for the rest of the race. The
/// cloud is never subject to this: if steel_online is behind, that is a reason to keep
/// the entries, not to drop them.
pub const APP_FOLLOWER_STALE_SECONDS: i64 = 900;

/// What kind of client is copying from the master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowerKind {
    /// Another steel_app, pulling over the venue network.
    App,
    /// steel_online, which the master pushes to. One per event.
    Cloud,
}

impl FollowerKind {
    fn key(&self, client_id: &str) -> String {
        match self {
            // Every app under one prefix, so the cloud's key cannot be claimed by one.
            FollowerKind::App => format!("app:{client_id}"),
            FollowerKind::Cloud => CLOUD_KEY.to_owned(),
        }
    }
}

/// One client copying this event, and where it has got to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Follower {
    pub client_id: String,
    pub kind: FollowerKind,
    /// What to call it in the interface — a machine name, or "steel_online".
    pub name: String,
    /// How far it has acknowledged. `None` before its first ack: it has been seen but
    /// has stored nothing, which is exactly the state a follower is in while it takes
    /// its first snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<LogPosition>,
    pub first_seen_at: String,
    pub last_seen_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ack_at: Option<String>,
}

impl Follower {
    /// How far behind `head` this follower is, in changes.
    ///
    /// A follower on another session is behind by everything: its copy is of a different
    /// run of the race and none of it counts.
    pub fn behind(&self, session_id: &str, head_seq: u64) -> u64 {
        match &self.cursor {
            Some(cursor) if cursor.session_id == session_id => head_seq.saturating_sub(cursor.seq),
            _ => head_seq,
        }
    }

    /// Whether this follower has said anything recently enough to still be waited for.
    pub fn is_live_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        // The cloud is always waited for: it being quiet is the problem, not a reason to
        // stop caring about it.
        if self.kind == FollowerKind::Cloud {
            return true;
        }
        match chrono::DateTime::parse_from_rfc3339(&self.last_seen_at) {
            Ok(seen) => {
                now < seen.with_timezone(&chrono::Utc)
                    + chrono::Duration::seconds(APP_FOLLOWER_STALE_SECONDS)
            }
            Err(_) => false,
        }
    }
}

/// The followers of one event, with the cloud kept out of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FollowerRoll {
    /// steel_online, when the master has ever managed to push to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud: Option<Follower>,
    /// Other steel_apps, newest contact first.
    #[serde(default)]
    pub apps: Vec<Follower>,
}

/// Reading and writing one event's follower roll.
pub struct FollowerStore {
    core: Core,
}

impl FollowerStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Records that a client is here, without moving its cursor.
    ///
    /// What a pull does. Kept separate from [`ack`](Self::ack) because reading entries
    /// and storing them are different events: a follower that pulls a page and dies has
    /// been seen and has stored nothing, and the master must go on offering it the same
    /// entries.
    pub async fn seen(
        &self,
        event_slug: &str,
        kind: FollowerKind,
        client_id: &str,
        name: &str,
    ) -> Result<Follower> {
        if client_id.trim().is_empty() {
            bail!("a follower needs an id");
        }
        let now = chrono::Utc::now().to_rfc3339();
        let mut follower = match self.get(event_slug, kind, client_id).await? {
            Some(existing) => existing,
            None => Follower {
                client_id: client_id.to_owned(),
                kind,
                name: name.to_owned(),
                cursor: None,
                first_seen_at: now.clone(),
                last_seen_at: now.clone(),
                last_ack_at: None,
            },
        };
        follower.last_seen_at = now;
        if !name.trim().is_empty() {
            follower.name = name.to_owned();
        }
        self.store(event_slug, &follower).await?;
        Ok(follower)
    }

    /// Moves a follower's cursor to `position`, if that is forward of where it was.
    ///
    /// Registers the follower if this is the first thing heard from it, so a client that
    /// snapshots and acknowledges without ever pulling is still on the roll.
    pub async fn ack(
        &self,
        event_slug: &str,
        kind: FollowerKind,
        client_id: &str,
        name: &str,
        position: &LogPosition,
    ) -> Result<Follower> {
        let mut follower = self.seen(event_slug, kind, client_id, name).await?;

        // Backwards only within the same session; an ack naming a *different* session is
        // a follower that has resnapshotted onto the new run of the race, and its
        // position there is the truth however small the number is.
        let is_forward = match &follower.cursor {
            Some(current) if current.session_id == position.session_id => {
                position.seq > current.seq
            }
            _ => true,
        };
        if !is_forward {
            return Ok(follower);
        }

        follower.cursor = Some(position.clone());
        follower.last_ack_at = Some(chrono::Utc::now().to_rfc3339());
        self.store(event_slug, &follower).await?;
        tracing::debug!(
            client = %follower.client_id,
            kind = ?follower.kind,
            seq = position.seq,
            "follower acknowledged"
        );
        Ok(follower)
    }

    pub async fn get(
        &self,
        event_slug: &str,
        kind: FollowerKind,
        client_id: &str,
    ) -> Result<Option<Follower>> {
        self.core.get(&follower_namespace(event_slug), &kind.key(client_id)).await
    }

    /// The whole roll, the cloud separated from the apps.
    pub async fn roll(&self, event_slug: &str) -> Result<FollowerRoll> {
        let pairs = self
            .core
            .get_by_prefix::<Follower>(&follower_namespace(event_slug), "", "$")
            .await?;
        let mut roll = FollowerRoll::default();
        for (_, follower) in pairs {
            match follower.kind {
                FollowerKind::Cloud => roll.cloud = Some(follower),
                FollowerKind::App => roll.apps.push(follower),
            }
        }
        roll.apps.sort_by(|a, b| b.last_seen_at.cmp(&a.last_seen_at));
        Ok(roll)
    }

    /// Forgets one follower — a machine that has been retired, or an id someone typed
    /// wrong and which would otherwise hold the log open until it went stale.
    pub async fn forget(
        &self,
        event_slug: &str,
        kind: FollowerKind,
        client_id: &str,
    ) -> Result<()> {
        self.core.delete_untracked(&follower_namespace(event_slug), &kind.key(client_id)).await
    }

    /// The highest position every follower that still matters has acknowledged.
    ///
    /// What the log may be pruned through: below it, no follower can still ask for an
    /// entry. `None` when some follower has acknowledged nothing at all on this session,
    /// which is the case where nothing may be dropped.
    ///
    /// App followers that have gone quiet past [`APP_FOLLOWER_STALE_SECONDS`] are left
    /// out — otherwise one phone switched off in a rucksack would hold the whole race's
    /// log. The cloud never is.
    pub async fn acknowledged_through(
        &self,
        event_slug: &str,
        session_id: &str,
    ) -> Result<Option<u64>> {
        let roll = self.roll(event_slug).await?;
        let now = chrono::Utc::now();
        let mut lowest: Option<u64> = None;
        for follower in roll.cloud.into_iter().chain(roll.apps) {
            if !follower.is_live_at(now) {
                continue;
            }
            let seq = match &follower.cursor {
                Some(cursor) if cursor.session_id == session_id => cursor.seq,
                // Seen, but holding nothing of this session: everything is still needed.
                _ => return Ok(None),
            };
            lowest = Some(lowest.map_or(seq, |l: u64| l.min(seq)));
        }
        Ok(lowest)
    }

    /// Untracked, deliberately: a follower's cursor moves several times a minute for the
    /// length of the race, and recording each move in the audit trail would bury what
    /// happened to the competitors under a running commentary on the copying.
    async fn store(&self, event_slug: &str, follower: &Follower) -> Result<()> {
        self.core
            .set_untracked(
                &follower_namespace(event_slug),
                &follower.kind.key(&follower.client_id),
                follower,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (FollowerStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (FollowerStore::new(core), dir)
    }

    fn at(session: &str, seq: u64) -> LogPosition {
        LogPosition { session_id: session.to_owned(), seq }
    }

    #[tokio::test]
    async fn the_cloud_is_not_in_the_list_of_apps() {
        let (store, _dir) = store();
        store.seen("cup-1", FollowerKind::App, "laptop-b", "results laptop").await.unwrap();
        store.seen("cup-1", FollowerKind::App, "phone-1", "start phone").await.unwrap();
        store.seen("cup-1", FollowerKind::Cloud, "steel-online", "steel_online").await.unwrap();

        let roll = store.roll("cup-1").await.unwrap();
        assert_eq!(roll.apps.len(), 2);
        // The one follower whose lag is a service problem is not a row to find among the
        // others.
        assert_eq!(roll.cloud.unwrap().client_id, "steel-online");
    }

    #[tokio::test]
    async fn an_app_cannot_take_the_clouds_place_by_naming_itself_cloud() {
        let (store, _dir) = store();
        store.seen("cup-1", FollowerKind::Cloud, "steel-online", "steel_online").await.unwrap();
        store.seen("cup-1", FollowerKind::App, "cloud", "a cheeky laptop").await.unwrap();

        let roll = store.roll("cup-1").await.unwrap();
        assert_eq!(roll.cloud.unwrap().name, "steel_online");
        assert_eq!(roll.apps.len(), 1);
    }

    #[tokio::test]
    async fn a_cursor_never_goes_backwards() {
        let (store, _dir) = store();
        store
            .ack("cup-1", FollowerKind::App, "laptop-b", "results", &at("s-1", 10))
            .await
            .unwrap();
        // A retried ack from before the last one, arriving late. Applying it would make
        // the master re-send work already stored and hold the log open for nothing.
        let after = store
            .ack("cup-1", FollowerKind::App, "laptop-b", "results", &at("s-1", 4))
            .await
            .unwrap();
        assert_eq!(after.cursor, Some(at("s-1", 10)));
    }

    #[tokio::test]
    async fn resnapshotting_onto_a_new_session_moves_the_cursor_however_small() {
        let (store, _dir) = store();
        store
            .ack("cup-1", FollowerKind::App, "laptop-b", "results", &at("s-1", 900))
            .await
            .unwrap();
        // The race was handed to another machine; position 3 of the new session is ahead
        // of position 900 of a session that no longer exists.
        let moved = store
            .ack("cup-1", FollowerKind::App, "laptop-b", "results", &at("s-2", 3))
            .await
            .unwrap();
        assert_eq!(moved.cursor, Some(at("s-2", 3)));
    }

    #[tokio::test]
    async fn nothing_is_prunable_until_everyone_has_acknowledged_something() {
        let (store, _dir) = store();
        store.seen("cup-1", FollowerKind::App, "laptop-b", "results").await.unwrap();
        store
            .ack("cup-1", FollowerKind::Cloud, "steel-online", "steel_online", &at("s-1", 40))
            .await
            .unwrap();

        // laptop-b has been seen and stored nothing: dropping entries now would leave it
        // with a gap it could never detect.
        assert_eq!(store.acknowledged_through("cup-1", "s-1").await.unwrap(), None);

        store
            .ack("cup-1", FollowerKind::App, "laptop-b", "results", &at("s-1", 12))
            .await
            .unwrap();
        assert_eq!(store.acknowledged_through("cup-1", "s-1").await.unwrap(), Some(12));
    }

    #[tokio::test]
    async fn a_switched_off_app_stops_holding_the_log_but_the_cloud_never_does() {
        let (store, _dir) = store();
        store
            .ack("cup-1", FollowerKind::Cloud, "steel-online", "steel_online", &at("s-1", 40))
            .await
            .unwrap();
        let mut gone = store
            .ack("cup-1", FollowerKind::App, "phone-1", "start phone", &at("s-1", 2))
            .await
            .unwrap();

        // A phone in a rucksack since the start of the race.
        gone.last_seen_at = (chrono::Utc::now() - chrono::Duration::hours(4)).to_rfc3339();
        store.store("cup-1", &gone).await.unwrap();

        assert_eq!(store.acknowledged_through("cup-1", "s-1").await.unwrap(), Some(40));
    }

    #[tokio::test]
    async fn a_follower_on_the_previous_session_is_behind_by_everything() {
        let (store, _dir) = store();
        let follower = store
            .ack("cup-1", FollowerKind::App, "laptop-b", "results", &at("s-1", 90))
            .await
            .unwrap();
        assert_eq!(follower.behind("s-1", 100), 10);
        // Its copy is of a different run of the race, so none of it counts.
        assert_eq!(follower.behind("s-2", 100), 100);
    }
}
