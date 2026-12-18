//! One continuous period of mastership, and everything that happened inside it.
//!
//! A [`MasterLease`](crate::master::MasterLease) says *who* is running an event right
//! now. A session says *which run of the race* that is: it opens when a machine takes
//! the claim, and closes when the claim is released, handed on, or lapses. Every change
//! the master makes belongs to exactly one session and is numbered inside it, which is
//! what lets a follower carry a cursor as small as `(session_id, seq)`.
//!
//! # Why not just use the epoch
//!
//! The epoch already increments on every claim, so it would divide the changes just as
//! finely. It is the wrong identifier for a *client's* cursor for one reason: it is a
//! counter in a document, and a database restored from a backup, or an event copied
//! between deployments, can hand out an epoch that has been used before. A follower
//! comparing counters would carry on from a cursor into an unrelated log and silently
//! miss everything in between. A uuid cannot collide that way — a follower that sees a
//! session id it does not recognise knows to start again.
//!
//! So the two coexist and keep their own jobs: the epoch fences writes on the server, the
//! session identifies the log a client is reading.
//!
//! # The sequence lives here
//!
//! `last_seq` on the session document is the high-water mark of its log, and new
//! positions are allocated by incrementing it — an atomic read-modify-write in
//! steel_core, so two writes on the master can never be handed the same number. It also
//! means a *closed* session still answers "how many changes were made under it" long
//! after its log has been pruned.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use steel_core::Core;

use crate::audit::Actor;

/// Suffix appended to an event's slug to form its session namespace.
pub const SESSION_SUFFIX: &str = "session";

/// The namespace holding one event's sessions.
pub fn session_namespace(event_slug: &str) -> String {
    format!("{event_slug}:{SESSION_SUFFIX}")
}

/// Why a session stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEnd {
    /// The holder gave the event back to the cloud.
    Released,
    /// The holder handed the event to another machine.
    Transferred,
    /// An owner took the event off a machine that was still renewing.
    Forced,
    /// Nobody closed it: a new claim found it open and stale.
    Lapsed,
}

/// One period during which a single machine ran an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterSession {
    /// Fresh uuid per session. The identifier a follower's cursor names.
    pub id: String,
    /// The fencing epoch this session belongs to. One session per epoch, always.
    pub epoch: u64,
    pub instance_id: String,
    pub instance_name: String,
    /// uid of whoever put this machine in charge.
    pub opened_by: String,
    pub opened_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_because: Option<SessionEnd>,
    /// Highest position allocated in this session's log. `0` means nothing happened.
    #[serde(default, deserialize_with = "whole_number")]
    pub last_seq: u64,
}

/// Reads a position back whether it was stored as an integer or a float.
///
/// `num_incr` is arithmetic on JSON numbers, and JSON arithmetic is `f64` — so a session
/// that has allocated five positions holds `5.0`, which a plain `u64` field refuses. The
/// alternative is carrying the count as an `f64` everywhere it is used, which would put
/// a float in every cursor comparison for no gain: positions are integers well inside
/// the range `f64` represents exactly.
pub(crate) fn whole_number<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u64, D::Error> {
    let number = serde_json::Number::deserialize(deserializer)?;
    number
        .as_u64()
        .or_else(|| number.as_f64().map(|f| f as u64))
        .ok_or_else(|| serde::de::Error::custom(format!("{number} is not a position")))
}

impl MasterSession {
    /// Whether this session is still the one changes are being written into.
    pub fn is_open(&self) -> bool {
        self.closed_at.is_none()
    }
}

/// Reading and writing one event's sessions.
pub struct SessionStore {
    core: Core,
}

impl SessionStore {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Opens a session for a claim that has just been taken.
    ///
    /// The caller has already established that the claim is theirs; this only records the
    /// period. Any session left open by a previous holder is closed as
    /// [`SessionEnd::Lapsed`], because a machine that stops answering never gets the
    /// chance to close its own.
    pub async fn open(
        &self,
        event_slug: &str,
        epoch: u64,
        instance_id: &str,
        instance_name: &str,
        opened_by: &str,
        actor: &Actor,
    ) -> Result<MasterSession> {
        for stale in self.list(event_slug).await?.into_iter().filter(MasterSession::is_open) {
            self.close(event_slug, &stale.id, SessionEnd::Lapsed, actor).await?;
        }

        let session = MasterSession {
            id: uuid::Uuid::new_v4().simple().to_string(),
            epoch,
            instance_id: instance_id.to_owned(),
            instance_name: instance_name.to_owned(),
            opened_by: opened_by.to_owned(),
            opened_at: chrono::Utc::now().to_rfc3339(),
            closed_at: None,
            ended_because: None,
            last_seq: 0,
        };
        untracked(
                &self.core,
                &session_namespace(event_slug),
                &session.id,
                &session,
                actor.context_with(
                    "session_open",
                    json!({ "session": session.id, "epoch": epoch, "instance": instance_id }),
                ),
            )
            .await?;
        Ok(session)
    }

    /// Records a session that was opened somewhere else, keeping the id it already has.
    ///
    /// The machine running an event registers its claim in the cloud, so the session is
    /// minted there — but the master is where the changes are made and numbered, so it
    /// needs the same record locally, under the same id. Minting a second one would give
    /// the two halves of one period of mastership different names, and every follower's
    /// cursor would mean something different depending on which server it asked.
    ///
    /// An existing record is left alone: its `last_seq` is the count of what has actually
    /// been logged here, and resetting it would hand out positions that were already used.
    pub async fn adopt(
        &self,
        event_slug: &str,
        session: &MasterSession,
        actor: &Actor,
    ) -> Result<MasterSession> {
        if let Some(existing) = self.get(event_slug, &session.id).await? {
            return Ok(existing);
        }
        for stale in self.list(event_slug).await?.into_iter().filter(MasterSession::is_open) {
            self.close(event_slug, &stale.id, SessionEnd::Lapsed, actor).await?;
        }
        untracked(
                &self.core,
                &session_namespace(event_slug),
                &session.id,
                session,
                actor.context_with("session_adopt", json!({ "session": session.id })),
            )
            .await?;
        Ok(session.clone())
    }

    /// Moves a session's high-water mark forward to `seq`, never backwards.
    ///
    /// For the copy of a session held by a server that is not doing the numbering — the
    /// cloud, above all, which learns how far the race has got from what the master
    /// pushes. Without it the cloud would tell every client the master had made no
    /// changes at all.
    pub async fn advance_to(
        &self,
        event_slug: &str,
        id: &str,
        seq: u64,
        actor: &Actor,
    ) -> Result<Option<MasterSession>> {
        let Some(mut session) = self.get(event_slug, id).await? else {
            return Ok(None);
        };
        if session.last_seq >= seq {
            return Ok(Some(session));
        }
        session.last_seq = seq;
        untracked(
                &self.core,
                &session_namespace(event_slug),
                id,
                &session,
                actor.context_with("session_advance", json!({ "session": id, "seq": seq })),
            )
            .await?;
        Ok(Some(session))
    }

    pub async fn get(&self, event_slug: &str, id: &str) -> Result<Option<MasterSession>> {
        self.core.get(&session_namespace(event_slug), id).await
    }

    /// Every session on this event, newest first.
    pub async fn list(&self, event_slug: &str) -> Result<Vec<MasterSession>> {
        let pairs = self
            .core
            .get_by_prefix::<MasterSession>(&session_namespace(event_slug), "", "$")
            .await?;
        let mut out: Vec<MasterSession> = pairs.into_iter().map(|(_, v)| v).collect();
        out.sort_by(|a, b| b.opened_at.cmp(&a.opened_at).then(b.epoch.cmp(&a.epoch)));
        Ok(out)
    }

    /// Closes a session. Closing one that is already closed keeps the first answer:
    /// a machine that releases after its lease lapsed did not un-lapse it.
    pub async fn close(
        &self,
        event_slug: &str,
        id: &str,
        because: SessionEnd,
        actor: &Actor,
    ) -> Result<Option<MasterSession>> {
        let Some(mut session) = self.get(event_slug, id).await? else {
            return Ok(None);
        };
        if !session.is_open() {
            return Ok(Some(session));
        }
        session.closed_at = Some(chrono::Utc::now().to_rfc3339());
        session.ended_because = Some(because);
        untracked(
                &self.core,
                &session_namespace(event_slug),
                &session.id,
                &session,
                actor.context_with(
                    "session_close",
                    json!({ "session": session.id, "because": because }),
                ),
            )
            .await?;
        Ok(Some(session))
    }

    /// Takes the next position in a session's log.
    ///
    /// An atomic increment, so concurrent writes on the master are never handed the same
    /// number. A session that has been deleted yields `None` rather than restarting the
    /// count, which would hand a follower a position it had already seen.
    pub async fn next_seq(&self, event_slug: &str, id: &str, actor: &Actor) -> Result<Option<u64>> {
        // Untracked like the rest of a session (`untracked`), and still atomic: the backend's own
        // increment, so concurrent writes on the master are never handed the same number.
        let _ = actor;
        let next = self
            .core
            .num_incr_untracked(&session_namespace(event_slug), id, "$.last_seq", 1.0)
            .await?;
        Ok(next.map(|n| n as u64))
    }
}

/// **Untracked** (`docs/ARCHIVING.md`, *Part 1*): a replication session is the sync's
/// bookkeeping — its change history, with one entry for every position handed out, was read by
/// nothing. `_why` is what the tracked write recorded, kept at the call sites.
async fn untracked<T: serde::Serialize>(
    core: &Core,
    namespace: &str,
    key: &str,
    value: &T,
    _why: serde_json::Value,
) -> Result<()> {
    core.set_untracked(namespace, key, value).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (SessionStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (SessionStore::new(core), dir)
    }

    fn actor() -> Actor {
        Actor::user("uid-anna")
    }

    async fn open(store: &SessionStore, epoch: u64, instance: &str) -> MasterSession {
        store
            .open("cup-1", epoch, instance, &format!("{instance} laptop"), "uid-anna", &actor())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_new_session_starts_empty_and_open() {
        let (store, _dir) = store();
        let session = open(&store, 1, "laptop-a").await;
        assert_eq!(session.last_seq, 0);
        assert!(session.is_open());
        assert_eq!(store.get("cup-1", &session.id).await.unwrap().unwrap(), session);
    }

    #[tokio::test]
    async fn opening_a_session_closes_one_a_dead_machine_left_open() {
        let (store, _dir) = store();
        let abandoned = open(&store, 1, "laptop-a").await;
        // The machine never came back to close it, which is the normal way a session
        // ends when a laptop's battery goes.
        let next = open(&store, 2, "laptop-b").await;

        let old = store.get("cup-1", &abandoned.id).await.unwrap().unwrap();
        assert!(!old.is_open());
        assert_eq!(old.ended_because, Some(SessionEnd::Lapsed));
        assert!(next.is_open());
    }

    #[tokio::test]
    async fn positions_are_dense_and_never_repeat() {
        let (store, _dir) = store();
        let session = open(&store, 1, "laptop-a").await;
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push(store.next_seq("cup-1", &session.id, &actor()).await.unwrap().unwrap());
        }
        assert_eq!(seen, [1, 2, 3, 4, 5]);
        assert_eq!(store.get("cup-1", &session.id).await.unwrap().unwrap().last_seq, 5);
    }

    #[tokio::test]
    async fn concurrent_writers_are_never_handed_the_same_position() {
        let (store, _dir) = store();
        let store = std::sync::Arc::new(store);
        let session = open(&store, 1, "laptop-a").await;

        // Two SI stations reading cards at once on the same machine is the ordinary case,
        // and a repeated position would silently overwrite a change in the log.
        let mut tasks = Vec::new();
        for _ in 0..32 {
            let store = store.clone();
            let id = session.id.clone();
            tasks.push(tokio::spawn(async move {
                store.next_seq("cup-1", &id, &Actor::system()).await.unwrap().unwrap()
            }));
        }
        let mut got = Vec::new();
        for task in tasks {
            got.push(task.await.unwrap());
        }
        got.sort_unstable();
        assert_eq!(got, (1..=32).collect::<Vec<u64>>());
    }

    #[tokio::test]
    async fn closing_keeps_the_first_reason() {
        let (store, _dir) = store();
        let session = open(&store, 1, "laptop-a").await;
        store.close("cup-1", &session.id, SessionEnd::Transferred, &actor()).await.unwrap();
        // A release arriving after the race was handed on must not rewrite how it ended.
        let closed = store
            .close("cup-1", &session.id, SessionEnd::Released, &actor())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(closed.ended_because, Some(SessionEnd::Transferred));
    }

    #[tokio::test]
    async fn sessions_come_back_newest_first() {
        let (store, _dir) = store();
        let first = open(&store, 1, "laptop-a").await;
        let second = open(&store, 2, "laptop-b").await;
        let ids: Vec<String> = store.list("cup-1").await.unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, [second.id, first.id]);
    }
}
