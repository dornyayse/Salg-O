//! The events list, answered without reading every event.
//!
//! **Why not a per-user index.** [`crate::access::effective_role`] makes a **public** event
//! visible to every signed-in user, and most races end up public — so "which events may this uid
//! see" is very nearly all of them, and a per-uid index would be a per-uid copy of the lot,
//! maintained with a fan-out over every member on every write.
//!
//! So: one ordered index, one compact entry per event, holding enough to *decide* access
//! ([`EventIndexEntry::members`], `org_grants`, `visibility`), *filter* (name, slug, date) and
//! *sort*, and nothing else. A page is one ordered range plus an `mget` of the twenty documents
//! actually returned; the full event document — whose `schema.config` is an organiser's whole
//! answer sheet — is never opened for a row nobody asked for.
//!
//! The residual cost, stated: `total` means looking at every entry, because "how many races
//! match" is a question about all of them. One range over small documents rather than a fetch of
//! every large one — a win, but not O(page). The next step, if a deployment outgrows it, is to
//! stop answering with an exact total.
//!
//! **The order is in the key.** Both backends range over ordered keys natively (`steel_db`'s
//! `Range`), so the answer comes out ordered without sorting anything. Newest-first means the key
//! ascends as the time descends, hence the complements in [`recency_key`] and [`date_key`]. Two
//! orderings, two indexes, written in one pass: "what was I working on" and "the day it is run"
//! are both asked and neither is derivable from the other.
//!
//! **Nothing to migrate.** No index means a full scan builds one on the first listing, and the
//! proof that it is complete is a **sentinel written only by that scan**, never the presence of
//! an entry — otherwise the first write to an un-indexed deployment leaves a one-entry index and
//! the list shows one race out of a thousand.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use steel_core::Core;

use crate::event::{Event, OrgGrant};
use crate::org::Visibility;
use crate::rbac::Role;

/// One entry per event, ordered by when it was last worked on. Newest first.
pub const RECENT_NAMESPACE: &str = "event_index";

/// The same entries, ordered by the day the race is run. Newest first, undated last.
pub const DATE_NAMESPACE: &str = "event_index_date";

/// Where each event's current index keys are recorded, so an entry can be found — and
/// removed — by event id.
///
/// Both orderings put a *time* in the key, and both times change: an entry cannot be
/// rewritten in place, it has to be deleted from where it was and written where it now
/// belongs. Without this that would mean scanning the index for the id.
pub const LOCATION_NAMESPACE: &str = "event_index_at";

/// Marks a full scan as having happened. See the module note on why a member is not proof.
/// Versioned, so an entry shape that gained a field is rebuilt rather than read half-empty:
/// `_v2` added `format`, and every entry written before it would otherwise match no
/// format filter until its event happened to be written to again; `_v3` added `demo`, `_v4`
/// `organisers`.
const SENTINEL: &str = "__built_v4";

/// Where one event's entries currently sit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Location {
    /// Key under [`RECENT_NAMESPACE`].
    recent: String,
    /// Key under [`DATE_NAMESPACE`].
    date: String,
}

/// What the list needs to know about one event without opening it.
///
/// Deliberately not a projection of [`EventSummary`](crate::api::EventSummary): this
/// carries what it takes to *decide and narrow*, and the summary is built from the real
/// document for the twenty rows that survive. Anything added here is paid for on every
/// event in the deployment, on every listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventIndexEntry {
    pub id: String,
    pub name: String,
    pub slug: String,
    /// Direct grants, for [`crate::access::role_from_parts`].
    #[serde(default)]
    pub members: BTreeMap<String, Role>,
    /// Collective grants, likewise.
    #[serde(default)]
    pub org_grants: Vec<OrgGrant>,
    #[serde(default)]
    pub visibility: Visibility,
    /// The day the race is run, when its format records one. Already resolved through
    /// [`crate::api::event_date`], so listing never parses a format's config.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// The format it runs (`multiday`), for narrowing by kind of competition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Who it is organised by (`Event::organiser_ids`) — what narrowing and searching by club
    /// go by, rather than who has a grant on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub organisers: Vec<String>,
    /// A practice event (`Event::demo`), which a list may leave out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub demo: bool,
    /// Lowercased addresses with an invitation still pending.
    ///
    /// Here so that "has anybody invited me?" — asked on every listing, answered "no"
    /// almost every time — costs no document reads at all.
    #[serde(default)]
    pub invited: Vec<String>,
    /// When it was last worked on, or its creation time if nothing has touched it. The
    /// value the `recent` ordering is built from, carried so the row can show it.
    #[serde(default)]
    pub touched_at: String,
    #[serde(default)]
    pub created_at: String,
}

impl EventIndexEntry {
    /// Builds the entry for an event as it now stands.
    ///
    /// `touched_at` is the activity record, which lives outside the event document — an
    /// empty one falls back to the creation time, so an event nobody has written to since
    /// this began being recorded sorts by when it was made rather than at the beginning
    /// of time.
    pub fn of(event: &Event, touched_at: &str) -> Self {
        Self {
            id: event.id.clone(),
            name: event.name.clone(),
            slug: event.slug.clone(),
            members: event.members.clone(),
            org_grants: event.org_grants.clone(),
            visibility: event.visibility,
            date: crate::api::event_date(event),
            format: event.schema.as_ref().map(|s| s.plugin_id.clone()),
            organisers: event.organiser_ids(),
            demo: event.demo,
            invited: event.invitations.keys().cloned().collect(),
            touched_at: touched_at.to_owned(),
            created_at: event.created_at.clone(),
        }
    }

    /// The value the `recent` ordering uses: when it was last worked on, else when it was
    /// created.
    fn recency(&self) -> &str {
        if self.touched_at.is_empty() { &self.created_at } else { &self.touched_at }
    }

    /// Whether free text typed into the search box matches this event.
    ///
    /// The slug as well as the name, because the slug is what appears in a URL somebody
    /// has been sent, and searching for what you were given should find it.
    fn matches_text(&self, needle: &str) -> bool {
        self.name.to_lowercase().contains(needle) || self.slug.to_lowercase().contains(needle)
    }
}

/// How the list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventSort {
    /// By when each event was last written to. What was I working on.
    #[default]
    Recent,
    /// By the day the race is run. How somebody looks for a race they remember by *when*.
    Date,
    /// By the day the race is run, earliest first — a calendar, read the way a federation's
    /// event list is: what is on this week, then next. Undated races still come last.
    #[serde(rename = "date_asc")]
    DateAsc,
}

impl EventSort {
    fn namespace(self) -> &'static str {
        match self {
            EventSort::Recent => RECENT_NAMESPACE,
            EventSort::Date | EventSort::DateAsc => DATE_NAMESPACE,
        }
    }
}

/// What the caller is asking the list for.
#[derive(Debug, Clone, Default)]
pub struct EventQuery {
    /// Free text over name and slug, already trimmed. Empty means no text filter.
    pub q: String,
    /// Organisations whose name the text matches — among those the caller may see — so a race
    /// is found by who runs it as well. Filled by the route, which knows the caller.
    pub q_orgs: HashSet<String>,
    pub visibility: Option<Visibility>,
    /// Inclusive `YYYY-MM-DD` bounds on the day the race is run. An event with no date
    /// matches neither, because "March" must not mean "March, and these others".
    pub from: Option<String>,
    pub to: Option<String>,
    pub sort: EventSort,
    /// Organisations to narrow to: an event survives if any of them holds a grant on it.
    /// Empty means no narrowing.
    pub orgs: HashSet<String>,
    /// Format ids to narrow to (`multiday`). Empty means no narrowing.
    pub formats: HashSet<String>,
    /// Leave practice events out.
    pub hide_demo: bool,
    /// Ids the caller has starred. They rise to the top of whatever the ordering is —
    /// including from a page nobody would have reached, which is the reason these are a
    /// server-side fact now rather than a browser one.
    pub favourites: HashSet<String>,
    pub offset: usize,
    pub limit: usize,
}

impl EventQuery {
    /// Whether an entry survives the filters. Access is decided separately, by the caller.
    fn admits(&self, entry: &EventIndexEntry) -> bool {
        if let Some(want) = self.visibility
            && entry.visibility != want
        {
            return false;
        }
        if !self.q.is_empty()
            && !entry.matches_text(&self.q)
            && !entry.organisers.iter().any(|o| self.q_orgs.contains(o))
        {
            return false;
        }
        if !self.orgs.is_empty() && !entry.organisers.iter().any(|o| self.orgs.contains(o)) {
            return false;
        }
        if !self.formats.is_empty()
            && !entry.format.as_ref().is_some_and(|f| self.formats.contains(f))
        {
            return false;
        }
        if self.hide_demo && entry.demo {
            return false;
        }
        if self.from.is_some() || self.to.is_some() {
            let Some(day) = entry.date.as_deref().filter(|d| !d.is_empty()) else {
                return false;
            };
            if self.from.as_deref().is_some_and(|from| day < from) {
                return false;
            }
            if self.to.as_deref().is_some_and(|to| day > to) {
                return false;
            }
        }
        true
    }
}

/// One page of the list, and how long the list is.
#[derive(Debug, Clone)]
pub struct EventPage {
    /// The entries on this page, in order, favourites first.
    pub entries: Vec<(EventIndexEntry, Role)>,
    /// How many events match in total, across every page.
    pub total: usize,
}

// ---- maintenance ------------------------------------------------------------------

/// Writes (or rewrites) one event's entries in both orderings.
///
/// Untracked, like the activity record it is partly built from: this is bookkeeping about
/// the software, and the change trail is a record of the race. See [`crate::activity`],
/// which makes the same argument at more length.
///
/// The old entries are removed first. Both keys carry a time, so an event that has just
/// been worked on belongs somewhere else in the ordering, and leaving the old key behind
/// would list it twice.
pub async fn record(core: &Core, event: &Event, touched_at: &str) -> Result<()> {
    let entry = EventIndexEntry::of(event, touched_at);
    let was = core.get::<Location>(LOCATION_NAMESPACE, &event.id).await?;
    let now = Location {
        recent: recency_key(entry.recency(), &entry.id),
        date: date_key(entry.date.as_deref(), &entry.id),
    };

    // **Write the new entry before deleting the old one**, and move the pointer in between.
    //
    // The order is the whole of the safety here, because these are four separate writes and
    // nothing makes them one. Deleting first — which this did — means a process stopped in
    // the middle leaves the event out of the index altogether: a race that has vanished from
    // everybody's list. Writing first means the worst case is the event listed twice, which
    // the reader notices and repairs (`page`).
    //
    // A duplicate is a bad row on a screen. A disappearance is a race nobody can find.
    core.set_untracked(RECENT_NAMESPACE, &now.recent, &entry).await?;
    core.set_untracked(DATE_NAMESPACE, &now.date, &entry).await?;
    core.set_untracked(LOCATION_NAMESPACE, &event.id, &now).await?;

    if let Some(was) = was {
        if was.recent != now.recent {
            core.delete_untracked(RECENT_NAMESPACE, &was.recent).await?;
        }
        if was.date != now.date {
            core.delete_untracked(DATE_NAMESPACE, &was.date).await?;
        }
    }
    Ok(())
}

/// Drops one event's entries. A no-op for an event that has none.
pub async fn remove(core: &Core, event_id: &str) -> Result<()> {
    let Some(location) = core.get::<Location>(LOCATION_NAMESPACE, event_id).await? else {
        return Ok(());
    };
    core.delete_untracked(RECENT_NAMESPACE, &location.recent).await?;
    core.delete_untracked(DATE_NAMESPACE, &location.date).await?;
    core.delete_untracked(LOCATION_NAMESPACE, event_id).await
}

/// Re-files one event after its activity record moved, without rebuilding the entry.
///
/// The hot path: a card read touches the event, and the only thing that changed about the
/// list is where this race sits in it. Reads the entry it already has rather than the
/// event document.
pub async fn touched(core: &Core, event_id: &str, touched_at: &str) -> Result<()> {
    let Some(location) = core.get::<Location>(LOCATION_NAMESPACE, event_id).await? else {
        // Never indexed — nothing to move. The next full scan or event write files it.
        return Ok(());
    };
    let Some(mut entry) =
        core.get::<EventIndexEntry>(RECENT_NAMESPACE, &location.recent).await?
    else {
        return Ok(());
    };
    entry.touched_at = touched_at.to_owned();
    let moved = Location { recent: recency_key(entry.recency(), event_id), date: location.date };

    // New first, pointer next, old last — see `record` for why. Stopping between the delete
    // and the write used to take the event off the list; now the worst case is a duplicate,
    // which `page` repairs.
    core.set_untracked(RECENT_NAMESPACE, &moved.recent, &entry).await?;
    // The date ordering holds the same entry and its `touched_at` is shown on the row, so
    // it is rewritten in place — its key does not depend on the value that changed.
    core.set_untracked(DATE_NAMESPACE, &moved.date, &entry).await?;
    core.set_untracked(LOCATION_NAMESPACE, event_id, &moved).await?;
    if moved.recent != location.recent {
        core.delete_untracked(RECENT_NAMESPACE, &location.recent).await?;
    }
    Ok(())
}

/// Builds the whole index from the event documents, and marks it built.
///
/// The one path that writes the sentinel. Runs when a deployment has no index yet, which
/// is every deployment the first time it is listed after this shipped.
pub async fn rebuild(core: &Core, events: &[Event]) -> Result<()> {
    let activity = crate::activity::all(core).await.unwrap_or_default();
    for event in events {
        let touched = activity.get(&event.id).map(String::as_str).unwrap_or_default();
        record(core, event, touched).await?;
    }
    core.set_untracked(LOCATION_NAMESPACE, SENTINEL, &true).await
}

/// Whether a full scan has ever been done. See the module note: a member is not proof.
pub async fn is_built(core: &Core) -> Result<bool> {
    Ok(core.get::<bool>(LOCATION_NAMESPACE, SENTINEL).await?.unwrap_or(false))
}

// ---- reading ----------------------------------------------------------------------

/// One page of events the caller may see.
///
/// `visible` decides access for one entry — [`crate::access::role_from_parts`] wearing the
/// caller's identity. It is a closure rather than something this module knows about,
/// because deciding who may see a race is `access`'s single job and a second opinion on it
/// living here is how the two come to disagree.
pub async fn page<F>(core: &Core, query: &EventQuery, visible: F) -> Result<EventPage>
where
    F: Fn(&EventIndexEntry) -> Option<Role>,
{
    let all = core
        .get_by_prefix::<EventIndexEntry>(query.sort.namespace(), "", "$")
        .await?;

    // Ordered by the key, which carries the sort — so nothing is sorted here beyond
    // lifting the starred ones, which is a stable partition of an already-ordered list.
    let mut starred: Vec<(EventIndexEntry, Role)> = Vec::new();
    let mut rest: Vec<(EventIndexEntry, Role)> = Vec::new();
    // One row per event, and the stale keys to sweep up. See `repair_duplicates`.
    let mut seen: HashSet<String> = HashSet::new();
    let mut stale: Vec<String> = Vec::new();
    for (key, entry) in all {
        // **The first entry for an event wins, and any later one is a leftover.**
        //
        // An event should appear once. It can appear more than once because writing its
        // entry is several writes and nothing makes them one: a process stopped in the
        // middle, or two replicas writing at the same moment, leaves an entry at a key the
        // pointer no longer names — and nothing afterwards knows to delete it, because the
        // pointer is how anything finds it.
        //
        // That is not hypothetical: one event on this deployment reached **four** rows, and
        // its pointer named a fifth key that no longer existed.
        //
        // First is right in both orderings, because both put the key's sort value first and
        // both sort newest-first: the first entry for an event is its most recent, which is
        // the one the pointer would have named had everything gone to plan.
        if !seen.insert(entry.id.clone()) {
            stale.push(key);
            continue;
        }
        if !query.admits(&entry) {
            continue;
        }
        let Some(role) = visible(&entry) else { continue };
        if query.favourites.contains(&entry.id) {
            starred.push((entry, role));
        } else {
            rest.push((entry, role));
        }
    }
    // Reading a list is not the obvious place to write, and it is the right one: this is the
    // only pass that already holds every entry, so it is the only cheap chance to notice a
    // leftover at all. Deleting it costs one write for something that will otherwise be read
    // for ever, and a failure is swallowed — a list must not fail because a tidy-up did.
    if !stale.is_empty() {
        repair_duplicates(core, query.sort.namespace(), &stale).await;
    }

    // Earliest first is the date index read backwards — except that undated races stay at
    // the end, where they are in both directions, rather than leading the calendar.
    if query.sort == EventSort::DateAsc {
        let (mut dated, undated): (Vec<_>, Vec<_>) =
            rest.into_iter().partition(|(entry, _)| entry.date.as_deref().is_some_and(|d| !d.is_empty()));
        dated.reverse();
        dated.extend(undated);
        rest = dated;
    }

    let total = starred.len() + rest.len();
    starred.extend(rest);
    let entries = starred.into_iter().skip(query.offset).take(query.limit).collect();
    Ok(EventPage { entries, total })
}

/// Deletes index entries that a write left behind.
///
/// Only ever entries `page` has already decided are duplicates of one it is keeping, so the
/// worst a wrong call could do is take a row off a list that the next write puts back. Errors
/// are logged and swallowed: the caller is answering a request, and a list that failed because
/// a cleanup did would be a worse bug than the one being cleaned up.
async fn repair_duplicates(core: &Core, namespace: &str, keys: &[String]) {
    tracing::info!(
        namespace,
        count = keys.len(),
        "removing index entries left behind by an interrupted write"
    );
    for key in keys {
        if let Err(e) = core.delete_untracked(namespace, key).await {
            tracing::warn!("could not remove the stale index entry {key}: {e:#}");
        }
    }
}

/// Every entry that has an invitation pending for one of these addresses.
///
/// The other half of the deep-link case: somebody invited before they had an account signs
/// in, opens the list, and the race is on it. Answered off the index, so the usual answer
/// — nobody has invited this person to anything — costs no document reads.
pub async fn invited_to(core: &Core, emails: &[String]) -> Result<Vec<String>> {
    if emails.is_empty() {
        return Ok(Vec::new());
    }
    let all = core.get_by_prefix::<EventIndexEntry>(RECENT_NAMESPACE, "", "$").await?;
    Ok(all
        .into_iter()
        .filter(|(_, entry)| entry.invited.iter().any(|held| emails.contains(held)))
        .map(|(_, entry)| entry.id)
        .collect())
}

/// The touched-at time of every indexed event, keyed by id.
///
/// What [`crate::activity::all`] answers, off the index instead of its own namespace, for
/// the callers that already have a reason to be here.
pub async fn touched_times(core: &Core) -> Result<HashMap<String, String>> {
    let all = core.get_by_prefix::<EventIndexEntry>(RECENT_NAMESPACE, "", "$").await?;
    Ok(all.into_iter().map(|(_, entry)| (entry.id, entry.touched_at)).collect())
}

// ---- key construction -------------------------------------------------------------

/// The `recent` ordering's key: newest first.
///
/// Keys sort ascending and the list wants the newest at the top, so the timestamp goes in
/// complemented — a fixed width so that complementing is a lexical operation, and the id
/// on the end so two events touched in the same nanosecond are two keys rather than one
/// overwriting the other.
///
/// An unparseable or absent time complements to the largest key, which sorts it last. That
/// is right: an event nothing knows the age of is the oldest thing here.
fn recency_key(when: &str, id: &str) -> String {
    let nanos = chrono::DateTime::parse_from_rfc3339(when)
        .ok()
        .and_then(|t| t.timestamp_nanos_opt())
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(0);
    format!("{:020}:{id}", u64::MAX - nanos)
}

/// The `date` ordering's key: the most recent race day first, undated races last.
///
/// The leading flag is what puts undated last rather than at one end of the dates. It
/// cannot be done by the complement alone: "no date" is not a point on the line, and
/// treating it as one buries the races that have one under every race that has not.
fn date_key(date: Option<&str>, id: &str) -> String {
    let digits: Option<u32> = date
        .filter(|d| d.len() == 10)
        .and_then(|d| d.replace('-', "").parse::<u32>().ok())
        .filter(|n| *n <= 99_999_999);
    match digits {
        Some(n) => format!("0{:08}:{id}", 99_999_999 - n),
        None => format!("1:{id}"),
    }
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::audit::Actor;
    use crate::event::EventStore;

    async fn store() -> (EventStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (EventStore::new(core), dir)
    }

    fn query(limit: usize) -> EventQuery {
        EventQuery { limit, ..Default::default() }
    }

    /// Everything visible, so the closure is the identity on access and the test is about
    /// order alone.
    fn anyone(_: &EventIndexEntry) -> Option<Role> {
        Some(Role::Owner)
    }

    #[tokio::test]
    async fn the_most_recently_touched_comes_first() {
        let (store, _dir) = store().await;
        let first = store.create("First", &Actor::system()).await.unwrap();
        let second = store.create("Second", &Actor::system()).await.unwrap();
        let listed = page(store.core(), &query(10), anyone).await.unwrap();
        assert_eq!(listed.total, 2);
        assert_eq!(listed.entries[0].0.id, second.id, "newest first");
        assert_eq!(listed.entries[1].0.id, first.id);

        crate::activity::force_touch(store.core(), &first.id).await.unwrap();
        touched(store.core(), &first.id, &steel_core::now_ts()).await.unwrap();
        let listed = page(store.core(), &query(10), anyone).await.unwrap();
        assert_eq!(listed.entries[0].0.id, first.id, "touching it moved it to the top");
        assert_eq!(listed.total, 2, "and did not duplicate it");
    }

    /// A list asked without practice events leaves them out of the page and of `total`, and
    /// one that says nothing keeps them, as before.
    #[tokio::test]
    async fn practice_events_are_left_out_when_asked() {
        let (store, _dir) = store().await;
        let real = store.create("Real", &Actor::system()).await.unwrap();
        let demo = store.create("Demo", &Actor::system()).await.unwrap();
        store.set_demo(&demo.id, true, &Actor::system()).await.unwrap();
        let without = page(store.core(), &EventQuery { limit: 10, hide_demo: true, ..Default::default() }, anyone).await.unwrap();
        assert_eq!(without.total, 1);
        assert_eq!(without.entries[0].0.id, real.id);
        let with = page(store.core(), &query(10), anyone).await.unwrap();
        assert_eq!(with.total, 2);
    }

    /// The whole point of paging on the server: the page is the page, and `total` is the
    /// length of the list rather than of the answer.
    #[tokio::test]
    async fn a_page_is_a_window_onto_a_longer_list() {
        let (store, _dir) = store().await;
        for n in 0..7 {
            store.create(format!("Race {n}"), &Actor::system()).await.unwrap();
        }
        let listed = page(store.core(), &EventQuery { limit: 3, offset: 3, ..Default::default() }, anyone)
            .await
            .unwrap();
        assert_eq!(listed.entries.len(), 3);
        assert_eq!(listed.total, 7);
    }

    /// A starred race rises from a page nobody would have reached — which is the thing a
    /// browser-side favourite could not do once the server started paging.
    #[tokio::test]
    async fn a_favourite_rises_to_the_first_page() {
        let (store, _dir) = store().await;
        let mut ids = Vec::new();
        for n in 0..10 {
            ids.push(store.create(format!("Race {n}"), &Actor::system()).await.unwrap().id);
        }
        let oldest = ids[0].clone();
        let mut q = query(3);
        q.favourites.insert(oldest.clone());
        let listed = page(store.core(), &q, anyone).await.unwrap();
        assert_eq!(listed.entries[0].0.id, oldest, "starred first despite being the oldest");
        assert_eq!(listed.total, 10, "and it is not a filter");
    }

    /// Deleting an event takes it out of both orderings. A stale entry would be a race on
    /// somebody's list that 404s when they open it.
    #[tokio::test]
    async fn deleting_an_event_takes_it_out_of_the_list() {
        let (store, _dir) = store().await;
        let event = store.create("Gone", &Actor::system()).await.unwrap();
        store.delete(&event.id, &Actor::system()).await.unwrap();
        let listed = page(store.core(), &query(10), anyone).await.unwrap();
        assert_eq!(listed.total, 0);
        let by_date =
            page(store.core(), &EventQuery { sort: EventSort::Date, limit: 10, ..Default::default() }, anyone)
                .await
                .unwrap();
        assert_eq!(by_date.total, 0, "and out of the date ordering too");
    }

    /// Renaming has to reach the index or the list shows the old name until something
    /// else touches the race.
    #[tokio::test]
    async fn renaming_reaches_the_index() {
        let (store, _dir) = store().await;
        let event = store.create("Before", &Actor::system()).await.unwrap();
        store.rename(&event.id, "After", &Actor::system()).await.unwrap();
        let listed = page(store.core(), &query(10), anyone).await.unwrap();
        assert_eq!(listed.entries[0].0.name, "After");
    }

    /// **One event, listed once — however many entries it has left behind.**
    ///
    /// This is the bug it was written for. An event on the deployment reached four rows in
    /// the index and appeared four times on everybody's list, because writing an entry is
    /// several writes and nothing makes them one: stop in the middle, or write from two
    /// replicas at once, and an entry is left at a key the pointer no longer names. Nothing
    /// afterwards can find it, because the pointer is how anything finds it.
    #[tokio::test]
    async fn an_event_is_listed_once_however_many_entries_it_has() {
        let (store, _dir) = store().await;
        let event = store.create("Twice over", &Actor::system()).await.unwrap();
        let core = store.core();

        // Exactly the shape the deployment was in: the real entry, plus leftovers at keys
        // nothing points at.
        let entry = core
            .get_by_prefix::<EventIndexEntry>(RECENT_NAMESPACE, "", "$")
            .await
            .unwrap()
            .pop()
            .map(|(_, entry)| entry)
            .expect("the event should be indexed");
        for stale in ["16659750476779060637", "16659750436786819817"] {
            let key = format!("{stale}:{}", event.id);
            core.set_untracked(RECENT_NAMESPACE, &key, &entry).await.unwrap();
        }
        assert_eq!(
            core.get_by_prefix::<EventIndexEntry>(RECENT_NAMESPACE, "", "$").await.unwrap().len(),
            3,
            "three entries for one event, which is the state being repaired"
        );

        let listed = page(core, &query(10), anyone).await.unwrap();
        assert_eq!(listed.total, 1, "listed once");
        assert_eq!(listed.entries.len(), 1);
        assert_eq!(listed.entries[0].0.id, event.id);

        // And swept up, so the next reader does not have to do it again.
        assert_eq!(
            core.get_by_prefix::<EventIndexEntry>(RECENT_NAMESPACE, "", "$").await.unwrap().len(),
            1,
            "the leftovers were removed"
        );
        let again = page(core, &query(10), anyone).await.unwrap();
        assert_eq!(again.total, 1);
    }

    /// A write stopped half-way leaves the event **listed twice, never missing**.
    ///
    /// The ordering in `record` is the whole of this: the new entry is written before the old
    /// one is deleted. It used to be the other way round, and a process stopped in between
    /// took the race off every list — which is the failure worth avoiding, because a
    /// duplicate is a bad row on a screen and a disappearance is a race nobody can find.
    #[tokio::test]
    async fn an_interrupted_write_leaves_a_duplicate_rather_than_a_hole() {
        let (store, _dir) = store().await;
        let event = store.create("Interrupted", &Actor::system()).await.unwrap();
        let core = store.core();

        // What `record` does first, and only that: the new entry, with the old one still
        // there and the pointer not yet moved.
        let entry = EventIndexEntry::of(&event, &steel_core::now_ts());
        let half_written = recency_key(entry.recency(), &event.id);
        core.set_untracked(RECENT_NAMESPACE, &half_written, &entry).await.unwrap();

        let listed = page(core, &query(10), anyone).await.unwrap();
        assert_eq!(listed.total, 1, "still exactly one race, not none and not two");
        assert_eq!(listed.entries[0].0.id, event.id);
    }

    /// An undated race sorts last in the date ordering rather than at the beginning of
    /// time, where it would bury every race that has a date.
    #[test]
    fn undated_sorts_after_every_date() {
        assert!(date_key(None, "z") > date_key(Some("1970-01-01"), "a"));
        assert!(date_key(Some("2026-08-17"), "a") < date_key(Some("2025-01-01"), "a"));
    }

    /// A time nothing can parse sorts last, for the same reason.
    #[test]
    fn an_unknown_time_sorts_last() {
        assert!(recency_key("", "a") > recency_key("2026-08-17T10:00:00Z", "a"));
    }
}
