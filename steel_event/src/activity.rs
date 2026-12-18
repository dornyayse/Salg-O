//! When each event was last worked on.
//!
//! An event list sorted by name is a list somebody scrolls; sorted by what they touched
//! last, the race they are running is at the top. That is the whole feature, and it needs
//! a fact nothing was recording: the event document changes when it is *renamed*, not when
//! somebody enters a competitor or reads a card, so its own storage says nothing about
//! whether anybody is using it.
//!
//! # Why it is its own record, and untracked
//!
//! It could be a field on the event, and then every card read would rewrite the event
//! document — a bigger write, and one that appears in the change trail. The trail is a
//! record of *the race*: who changed a competitor's class, who moved a start time. "The
//! event was touched" is bookkeeping about the software, and burying the former under
//! thousands of the latter would make the history useless for the thing it exists for.
//! The replication log and follower roll are kept out of it for the same reason.
//!
//! So this is one small document per event in its own namespace, written with
//! `set_untracked`. It costs one extra key write per data write, which is a real cost on a
//! bulk import — inventing ten thousand entries writes ten thousand of these — and a
//! negligible one on everything a race actually does: a card read, an entry corrected, a
//! start time moved.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

/// Namespace holding one activity record per event.
const NAMESPACE: &str = "event_activity";

/// When an event was last written to, by anybody, through any route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventActivity {
    /// RFC3339, from the same monotonic clock the change trail uses.
    pub touched_at: String,
}

/// How stale a record has to be before a *write* bothers to rewrite it.
///
/// The expensive path is bulk data: inventing ten thousand entries would otherwise write
/// ten thousand of these, and thirty-second granularity turns that into ten thousand cheap
/// reads and one write. The value only has to order a list, so nothing is lost.
///
/// Opening deliberately does **not** go through this — see [`opened`]. It was tried the
/// other way round and a test caught what that costs: three events created together, then
/// the oldest opened, and it stayed at the bottom because its record was still fresh from
/// its own creation. "I opened it and it did not move" is the whole feature failing.
const COALESCE_SECONDS: i64 = 30;

/// Records that an event was just worked on — a write to it or to anything in it.
///
/// Failure is logged and swallowed by callers: a race must not stop because the list could
/// not be re-sorted. The worst case is an event that sorts as though it were older than it
/// is, which is a cosmetic wrong answer to a cosmetic question.
pub async fn touch(core: &Core, event_id: &str) -> Result<()> {
    if !is_stale(core, event_id).await {
        return Ok(());
    }
    force_touch(core, event_id).await
}

/// Whether the stored time is old enough to be worth replacing.
///
/// Absent counts as stale, which is what makes the first touch always land. An unparseable
/// one does too: a record nothing can read is a record worth replacing.
async fn is_stale(core: &Core, event_id: &str) -> bool {
    let held: Option<EventActivity> = core.get(NAMESPACE, event_id).await.ok().flatten();
    let Some(held) = held else { return true };
    let Ok(then) = chrono::DateTime::parse_from_rfc3339(&held.touched_at) else { return true };
    (chrono::Utc::now() - then.with_timezone(&chrono::Utc)).num_seconds() >= COALESCE_SECONDS
}

/// Records that somebody opened an event.
///
/// Always written, unlike a data write. Opening is a deliberate act — somebody chose this
/// race out of a list — and it is rare enough to afford: a page load, a return from
/// another tab, not a loop. Coalescing it made "open the one at the bottom" do nothing
/// whenever that event had been created or worked on in the last half minute.
pub async fn opened(core: &Core, event_id: &str) -> Result<()> {
    force_touch(core, event_id).await
}

/// Records the time regardless of how recent the last one is.
///
/// For the moments that are a step change rather than continued use — creating an event,
/// above all, which must appear at the top of the list immediately and not in half a
/// minute.
pub async fn force_touch(core: &Core, event_id: &str) -> Result<()> {
    let record = EventActivity { touched_at: steel_core::now_ts() };
    core.set_untracked(NAMESPACE, event_id, &record).await?;
    // The events list is ordered by this value and answers from its own index, so moving
    // the time without re-filing the entry would leave the race where it was — which is
    // the whole feature failing quietly. Cheap: it moves one small entry and never opens
    // the event document. Coalescing above is what keeps a bulk import from doing it ten
    // thousand times.
    crate::event_index::touched(core, event_id, &record.touched_at).await
}

/// When one event was last worked on, or an empty string if nothing has recorded it.
///
/// The single-event form of [`all`], for the write path that has just changed one event
/// and needs its place in the ordering.
pub async fn of(core: &Core, event_id: &str) -> Result<String> {
    let held: Option<EventActivity> = core.get(NAMESPACE, event_id).await?;
    Ok(held.map(|record| record.touched_at).unwrap_or_default())
}

/// Every event's last-touched time, keyed by event id.
///
/// One scan rather than a read per event: the list this feeds asks about all of them at
/// once, and an event with no record — never written to since this existed — is simply
/// absent, which the caller reads as "no later than its creation".
pub async fn all(core: &Core) -> Result<std::collections::HashMap<String, String>> {
    let pairs = core.get_by_prefix::<EventActivity>(NAMESPACE, "", "$").await?;
    Ok(pairs.into_iter().map(|(id, record)| (id, record.touched_at)).collect())
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;

    async fn core() -> (Core, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (core, dir)
    }

    #[tokio::test]
    async fn touching_an_event_records_when() {
        let (core, _dir) = core().await;
        touch(&core, "e1").await.unwrap();
        let all = all(&core).await.unwrap();
        assert!(all.contains_key("e1"));
    }

    /// Touched twice in quick succession, the second is skipped: the value only orders a
    /// list, so rewriting it thirty times a minute buys nothing. This is what makes it
    /// affordable to record *opening* an event, which is a read.
    #[tokio::test]
    async fn touching_again_immediately_does_not_rewrite_it() {
        let (core, _dir) = core().await;
        touch(&core, "e1").await.unwrap();
        let first = all(&core).await.unwrap()["e1"].clone();
        touch(&core, "e1").await.unwrap();
        assert_eq!(all(&core).await.unwrap()["e1"], first, "coalesced");
    }

    /// Creating an event is a step change rather than continued use, so it always lands —
    /// a new event has to be at the top of the list now, not in half a minute.
    #[tokio::test]
    async fn forcing_it_always_moves_it_forward() {
        let (core, _dir) = core().await;
        touch(&core, "e1").await.unwrap();
        let first = all(&core).await.unwrap()["e1"].clone();
        force_touch(&core, "e1").await.unwrap();
        let second = all(&core).await.unwrap()["e1"].clone();
        assert!(second > first, "{second} should be later than {first}");
    }

    /// An event nobody has touched is absent rather than zero, so the caller can tell
    /// "never worked on" from "worked on at the epoch".
    #[tokio::test]
    async fn an_untouched_event_has_no_record() {
        let (core, _dir) = core().await;
        touch(&core, "e1").await.unwrap();
        assert!(!all(&core).await.unwrap().contains_key("e2"));
    }
}
