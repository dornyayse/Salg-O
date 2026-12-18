//! **Who has changed an event, and from what** — every person-and-device pair behind its
//! history, with when each last wrote. What the changes page's filter lists
//! (`GET {EVENTS_PATH}/{id}/history/authors`), kept rather than worked out: the trail is a
//! scan over every change of every collection, and a race read for hours has thousands.
//!
//! Noted beside `activity::touch` in the write funnels, by the cloud as a machine's push lands
//! (each change under its own author) and by an undo. Untracked, like activity: bookkeeping
//! about the history, not part of it. A pair already noted is rewritten only when its time is
//! more than [`COALESCE_SECONDS`] old, so a station reading a card every few seconds costs a
//! read, not a write.
//!
//! An event written before this was kept has no complete list, so the first read fills it from
//! the trail once ([`crate::audit::trail_authors`]) and marks it `complete`. A write that goes
//! past the funnels (the event document's own settings) is caught by that fill only; the page
//! adds whatever pairs it has loaded besides, so such a gap shows as a pair appearing late
//! rather than never.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::audit::Actor;

const NAMESPACE: &str = "history_authors";

/// How stale a pair's time must be before a write bothers to move it.
const COALESCE_SECONDS: i64 = 30;

/// One person on one device. `uid` absent: the server itself; `device` absent: not recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// When this pair last wrote, RFC3339 (to [`COALESCE_SECONDS`]).
    pub last_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Authors {
    /// Filled from the whole trail at least once, so nothing older is missing.
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    authors: Vec<Author>,
}

async fn read(core: &Core, event_id: &str) -> Authors {
    core.get(NAMESPACE, event_id).await.ok().flatten().unwrap_or_default()
}

/// Notes that `actor` just wrote to the event. Failure is logged, never raised: a race must
/// not stop because a filter could not learn a name.
pub async fn note(core: &Core, event_id: &str, actor: &Actor) {
    let uid = actor.uid().map(str::to_owned);
    let device = actor.operation().and_then(|op| op.device.clone());
    let mut held = read(core, event_id).await;
    let now = steel_core::now_ts();
    match held.authors.iter_mut().find(|a| a.uid == uid && a.device == device) {
        Some(known) if !stale(&known.last_at) => return,
        Some(known) => known.last_at = now,
        None => held.authors.push(Author { uid, device, last_at: now }),
    }
    if let Err(e) = core.set_untracked(NAMESPACE, event_id, &held).await {
        tracing::warn!(event = %event_id, error = %e, "could not note who changed the event");
    }
}

fn stale(at: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(at)
        .map(|then| (chrono::Utc::now() - then.with_timezone(&chrono::Utc)).num_seconds() >= COALESCE_SECONDS)
        .unwrap_or(true)
}

/// Every pair, most recent first — filled from the trail the first time it is asked for.
pub async fn list(services: &crate::Services, event: &crate::event::Event) -> Result<Vec<Author>> {
    let core = services.events.core_handle_ref();
    let mut held = read(core, &event.id).await;
    if !held.complete {
        for (uid, device, at) in crate::audit::trail_authors(services, event).await? {
            match held.authors.iter_mut().find(|a| a.uid == uid && a.device == device) {
                Some(known) if known.last_at >= at => {}
                Some(known) => known.last_at = at,
                None => held.authors.push(Author { uid, device, last_at: at }),
            }
        }
        held.complete = true;
        core.set_untracked(NAMESPACE, &event.id, &held).await?;
    }
    let mut authors = held.authors;
    authors.sort_by(|a, b| b.last_at.cmp(&a.last_at));
    Ok(authors)
}
