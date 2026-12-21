//! One event's data, read once per change rather than once per request.
//!
//! Every screen that shows something worked out — the card reads with whose run each was, the
//! results, the still-out list, the public page — needs the whole event: every entry, every
//! start, every course and every card. Loading and parsing it is most of what those requests
//! cost, and the screens poll, so the same unchanged event was being read again by every open
//! tab every few seconds. See `docs/PERFORMANCE.md`.
//!
//! A [`Snapshot`] is that load, held by this process and handed to every request until the
//! event's **revision** moves. The revision is the size of each of the event's change logs:
//! every write to event data is tracked, a tracked write appends to its namespace's log in the
//! same transaction as the data, and nothing prunes a log — so the counts only grow, and they
//! grow on every write by any path on any replica (a save, a follower applying the master's
//! log, an undo, an import, a migration, a job). Counting is `ZLEXCOUNT` on Redis, an ordered
//! walk of keys on redb; no document is read to ask.
//!
//! Two layers: [`collection`] keeps one namespace's documents until its own log moves, and a
//! snapshot is assembled from those without copying and kept until any of them moves. What is
//! derived from a snapshot — the annotated card reads, a read-only function's answer — is kept
//! on it, so it is worked out once per change and shared by every caller.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use steel_formats::{Collections, Format};

use crate::event::Event;
use crate::http_error::ApiResult;
use crate::services::Services;

/// Events whose snapshot a process keeps; the least recently used goes first.
const KEEP: usize = 16;
/// A snapshot nobody asked for this long is dropped, whatever the count.
const IDLE: Duration = Duration::from_secs(10 * 60);

/// The change log's prefix inside a namespace — see `steel_core`'s listing.
const CHANGE_LOG: &str = "_change:";

/// One event's data at one revision, and what has been worked out from it.
/// Rows shared one by one.
pub type Rows = Arc<Vec<Arc<Value>>>;

pub struct Snapshot {
    revision: Vec<usize>,
    /// The parts of the event document a format is told, as text: a change to them changes
    /// every answer, and they live in a log shared by every event.
    event_key: String,
    pub data: Collections,
    pub readouts: Arc<Reads>,
    /// Every card read as a list shows it: the format's reading of each, without a card's
    /// punches and legs (`rows_in_full` makes those for the reads somebody opens). Shared row
    /// by row: a read nothing touched has the very row the snapshot before had
    /// (`Format::annotate_readouts_shared`), so a card read on a race with thousands behind it
    /// makes the rows of one class and takes the rest as they are.
    read_rows: tokio::sync::OnceCell<Rows>,
    /// When it was put together, and how long has been spent working things out on it
    /// (microseconds): what [`of`] paces the next one by.
    born: Instant,
    spent: std::sync::atomic::AtomicU64,
    /// How many things are being worked out on it this moment.
    working: std::sync::atomic::AtomicUsize,
    /// What the format kept from annotating this snapshot's reads, for the next snapshot.
    kept: OnceLock<Option<steel_formats::reuse::Memo>>,
    /// The snapshot this one replaced, until this one's reads are annotated: what it kept is
    /// reused for whatever has not moved since ([`steel_formats::reuse`]). One step back only —
    /// let go of once used, so snapshots never chain.
    previous: Mutex<Option<Arc<Snapshot>>>,
    answers: Mutex<HashMap<(String, String), Arc<tokio::sync::OnceCell<Arc<Value>>>>>,
}

impl Snapshot {
    /// A snapshot of data that is not in the store — an archived race's, read from its file
    /// (`crate::archive`). Cached by its caller, so it carries no revision.
    pub fn from_parts(event: &Event, data: Collections, readouts: Arc<Reads>) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            revision: Vec::new(),
            event_key: event_key(event),
            data,
            readouts,
            read_rows: Default::default(),
            born: Instant::now(),
            spent: Default::default(),
            working: Default::default(),
            kept: Default::default(),
            previous: Mutex::new(None),
            answers: Default::default(),
        })
    }

    /// Documents handed to a format with this snapshot, for the call metrics.
    pub fn documents(&self, format: &dyn Format) -> usize {
        format.collections().iter().map(|spec| self.data.get(&spec.name).len()).sum::<usize>()
            + self.readouts.typed.len()
    }

    /// Every card read as a grid row, with the format's reading of each — worked out once.
    pub async fn read_rows(&self, event: &Event) -> Rows {
        self.read_rows
            .get_or_init(|| async {
                let previous = self.previous.lock().ok().and_then(|mut p| p.take());
                // The one before, annotated first where it is not yet: it is being worked on,
                // or has one before it to reuse from — either way cheaper than starting over.
                if let Some(before) = previous.as_deref()
                    && !before.read_rows.initialized()
                {
                    Box::pin(before.read_rows(event)).await;
                }
                let earlier = previous.as_deref().and_then(|p| Some((p, p.kept.get()?.as_ref()?)));
                let (rows, kept) = heavy(|| self.timed(|| crate::format_host::annotate_readouts_with(event, self, earlier))).await;
                let _ = self.kept.set(kept);
                Arc::new(rows)
            })
            .await
            .clone()
    }

    /// A few reads with everything on them — punches, legs — for the ones somebody opens:
    /// `listed` are their rows of [`read_rows`](Snapshot::read_rows).
    pub async fn rows_in_full(&self, event: &Event, listed: &[&Value]) -> Vec<Value> {
        // Annotated first, so the classes' results are there to be read off.
        self.read_rows(event).await;
        let kept = self.kept.get().and_then(Option::as_ref);
        crate::format_host::annotate_readouts_in_full(event, self, kept, listed)
    }

    /// `work`, with the time it took counted against this snapshot ([`of`]).
    fn timed<T>(&self, work: impl FnOnce() -> T) -> T {
        use std::sync::atomic::Ordering::Relaxed;
        struct Working<'a>(&'a Snapshot, Instant);
        impl Drop for Working<'_> {
            fn drop(&mut self) {
                self.0.spent.fetch_add(self.1.elapsed().as_micros() as u64, Relaxed);
                self.0.working.fetch_sub(1, Relaxed);
            }
        }
        self.working.fetch_add(1, Relaxed);
        let _working = Working(self, Instant::now());
        work()
    }

    /// How much longer this snapshot should stand before another is worked on: as long again
    /// as was spent working on it, and never past [`STANDS_AT_MOST`].
    fn stands_for(&self) -> std::time::Duration {
        let spent = std::time::Duration::from_micros(self.spent.load(std::sync::atomic::Ordering::Relaxed));
        let left = (spent * 2).min(STANDS_AT_MOST).saturating_sub(self.born.elapsed());
        // **And while it is being worked on**: what that costs is not known until it is done,
        // and a server that is behind made the next one, and the one after, while the first
        // was still being worked out — a dozen races' worth of copies held at once, which on
        // a small server was all the memory it had.
        if left.is_zero() && self.working.load(std::sync::atomic::Ordering::Relaxed) > 0 && self.born.elapsed() < WORKED_ON_AT_MOST {
            return STILL_WORKING;
        }
        left
    }

    /// What the read log kept of the classes' results, once [`read_rows`](Self::read_rows)
    /// has made it.
    pub fn kept(&self) -> Option<&steel_formats::reuse::Memo> {
        self.kept.get().and_then(Option::as_ref)
    }

    /// When each card read was last written, by id, from its change log — for the newest-first
    /// list. Keys only.
    pub async fn newest_reads(&self, services: &Services, event: &Event) -> ApiResult<Arc<HashMap<String, String>>> {
        let ns = crate::readout::SiReadoutStore::namespace(&event.slug);
        let held = self.readouts.newest.lock().ok().and_then(|newest| newest.clone());
        if let Some(newest) = held {
            return Ok(newest);
        }
        let keys = services.events.core().keys_by_prefix(&ns, CHANGE_LOG).await.map_err(crate::http_error::ApiError::Internal)?;
        let newest = Arc::new(crate::grid_query::newest_by_document(keys));
        if let Ok(mut held) = self.readouts.newest.lock() {
            // Whoever got here first: theirs is no older than these reads either.
            return Ok(held.get_or_insert_with(|| newest.clone()).clone());
        }
        Ok(newest)
    }

    /// A read-only function's answer to `input`, worked out once per snapshot.
    pub async fn answer(&self, function: &str, input: &Value, work: impl FnOnce() -> ApiResult<Value>) -> ApiResult<Value> {
        Ok((*self.answer_shared(function, input, work).await?).clone())
    }

    /// The same, without a copy: for an answer something else is made from — a large board,
    /// whose classes are cut out of it one at a time (`steel_formats::board`).
    ///
    /// **Once, however many ask at once.** Whoever asks while it is being worked out waits for
    /// that one answer — waits as a task, not as a thread: a lock that parked the server's
    /// worker threads stopped everything else with them (measured: slower), and nobody waiting
    /// at all had every spectator of a large race work the whole standings out for
    /// themselves after each card, which is what took a server past two gigabytes.
    pub async fn answer_shared(&self, function: &str, input: &Value, work: impl FnOnce() -> ApiResult<Value>) -> ApiResult<Arc<Value>> {
        let key = (function.to_owned(), input.to_string());
        let cell = match self.answers.lock() {
            Ok(mut answers) => answers.entry(key).or_default().clone(),
            Err(_) => Default::default(),
        };
        // An answer that fails is not kept: the next to ask tries again.
        cell.get_or_try_init(|| async { heavy(|| self.timed(work)).await.map(Arc::new) }).await.cloned()
    }
}

/// Runs a long computation — a read log, a board — **without standing in every other
/// request's way**. A server on one core or less has one worker thread, and a format working
/// for a fifth of a second on it was a fifth of a second added to every card read and every
/// cached answer waiting behind; told this is coming, the runtime moves the others to another
/// thread first. On a runtime with one thread and no others to move to (the tests') it runs
/// where it stands.
///
/// **Two at a time, in the whole server** ([`HEAVY_AT_ONCE`]). Each one moved aside is a
/// thread of its own, and a server already behind — a mass finish on half a core — had
/// dozens of them at once, each holding the board it was making: it was killed for memory
/// where, slower, it had lived. The rest wait their turn as tasks, which cost nothing.
pub(crate) async fn heavy<T>(work: impl FnOnce() -> T) -> T {
    static TURNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(HEAVY_AT_ONCE);
    let _turn = TURNS.acquire().await;
    match tokio::runtime::Handle::try_current().map(|handle| handle.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// How many long computations run at once ([`heavy`]).
const HEAVY_AT_ONCE: usize = 2;

/// Things kept by key, at most `keep` of them and none idle past [`IDLE`].
///
/// A slot's async lock is what makes a change cost one load however many callers ask at once:
/// the first loads, the rest wait for it and share it.
struct Cache<V> {
    slots: Mutex<HashMap<String, Arc<Slot<V>>>>,
    keep: usize,
}

struct Slot<V> {
    current: tokio::sync::Mutex<Option<V>>,
    used: Mutex<Option<Instant>>,
}

impl<V> Cache<V> {
    fn new(keep: usize) -> Self {
        Self { slots: Mutex::new(HashMap::new()), keep }
    }

    /// The slot for `key`, dropping the idle and the least recently used.
    fn slot(&self, key: &str) -> Arc<Slot<V>> {
        let mut slots = self.slots.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let last_used = |slot: &Slot<V>| slot.used.lock().ok().and_then(|u| *u);
        slots.retain(|_, slot| last_used(slot).is_none_or(|at| at.elapsed() < IDLE));
        if !slots.contains_key(key) && slots.len() >= self.keep {
            if let Some(oldest) = slots
                .iter()
                .min_by_key(|(_, slot)| last_used(slot))
                .map(|(key, _)| key.clone())
            {
                slots.remove(&oldest);
            }
        }
        let slot = slots
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(Slot { current: Default::default(), used: Default::default() }))
            .clone();
        if let Ok(mut used) = slot.used.lock() {
            *used = Some(Instant::now());
        }
        slot
    }
}

/// Every snapshot, by event and format.
fn snapshots() -> &'static Cache<Arc<Snapshot>> {
    static CACHE: OnceLock<Cache<Arc<Snapshot>>> = OnceLock::new();
    CACHE.get_or_init(|| Cache::new(KEEP))
}

/// One namespace as this process holds it: the documents, the length of the change log they
/// were read at, and what lets the next read be of the few that moved ([`Trail`]).
struct Held<T> {
    revision: usize,
    data: T,
    /// The documents' keys, in the order the documents are held in: the store's.
    keys: Vec<String>,
    /// `None` where nothing may be patched onto this copy: a test's stand-in.
    trail: Option<Trail>,
    /// How many times it has been patched since it was read whole.
    patched: usize,
}

/// Every collection read, by namespace, with the length of its change log when it was read.
fn collections() -> &'static Cache<Held<Arc<Vec<Value>>>> {
    static CACHE: OnceLock<Cache<Held<Arc<Vec<Value>>>>> = OnceLock::new();
    CACHE.get_or_init(|| Cache::new(KEEP * 16))
}

/// Every event's card reads, by namespace, likewise.
fn reads() -> &'static Cache<Held<Arc<Reads>>> {
    static CACHE: OnceLock<Cache<Held<Arc<Reads>>>> = OnceLock::new();
    CACHE.get_or_init(|| Cache::new(KEEP))
}

// ---- reading only what moved -----------------------------------------------------------
//
// A card read used to cost every card read: the log of a namespace having moved, the whole
// namespace was read from the store and parsed again — three thousand reads for the one that
// arrived, and the same for the start's ticks, about once a second on a race morning. The
// change log says *which* documents moved, so those are read and put into the copy held.
//
// **Exact, or not at all.** The copy is what results are worked out from, so a patch is taken
// only when it provably covers every change since the copy: the log's newest entries are
// listed back past the newest one already seen, those already seen are set aside, and what is
// left must be exactly as many as the log grew by — with the log the same length afterwards
// as before, so nothing landed in between. An entry stamped earlier than the stretch looked
// at (a follower applying a master's backlog), a burst, a namespace never read: the whole
// namespace is read, as it always was.
//
// **Reading writes nothing.** The log is listed through its time index as it stands, never
// filled in first (`ensure_time_index`): a write indexes itself, so the changes since the copy
// are in it, and one that is not is a count that does not add up — read whole. A race just
// brought back from its archive is then exactly what was put away.

/// How often a patch is tried before the namespace is read whole.
const PATCH_TRIES: usize = 4;
/// How long whoever wants a newer snapshot waits before looking again at one being worked on.
const STILL_WORKING: std::time::Duration = std::time::Duration::from_millis(25);
/// Past this a snapshot still being worked on is no longer waited for.
const WORKED_ON_AT_MOST: std::time::Duration = std::time::Duration::from_secs(8);
/// The longest a snapshot stands while newer ones are asked for ([`of`]).
const STANDS_AT_MOST: std::time::Duration = std::time::Duration::from_millis(1_500);

/// The most documents patched in; past it reading the namespace whole is no dearer.
const PATCH_AT_MOST: usize = 1_000;
/// How far back past the newest change seen the log is listed, for one stamped a little late.
const LOOK_BACK_SECONDS: i64 = 10;
/// How many changes one step back through a namespace's time index reads.
const TRAIL_PAGE: usize = 128;

/// The newest changes of a namespace this copy has seen: when the newest was, and the keys of
/// every one within [`LOOK_BACK_SECONDS`] of it.
#[derive(Clone, Default)]
struct Trail {
    newest: String,
    seen: HashSet<String>,
}

/// An RFC3339 time `seconds` earlier, in the same fixed-width form.
fn earlier(ts: &str, seconds: i64) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(ts).ok().map(|t| {
        (t.with_timezone(&chrono::Utc) - chrono::Duration::seconds(seconds))
            .to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
    })
}

/// The trail of a namespace **about to be** read whole, and the length of its log at that
/// same instant — which is the revision the copy is then held at.
///
/// Before the data, and the two as of one instant, because of what the other order did under
/// writes: a change landing between the read and a trail taken after it was in the trail
/// ("seen") and not in the data, the next look counted one more than it could account for and
/// read the namespace whole again — during which another landed. With a second server writing
/// through a mass finish that never ended: sixteen whole reads of a race's cards a second.
/// This way round a change landing in between is in the data and not in the trail, and is
/// simply patched in again.
async fn trail_before(services: &Services, ns: &str, asked: usize) -> anyhow::Result<(Option<Trail>, usize)> {
    let core = services.events.core();
    let newest = core
        .newest_changes(ns, None, 1)
        .await?
        .first()
        .and_then(|(_, summary)| summary.get("ts").and_then(Value::as_str).map(str::to_owned));
    let Some(newest) = newest else {
        // Nothing was ever written here: nothing to have seen.
        return Ok((Some(Trail::default()), asked));
    };
    let Some(from) = earlier(&newest, LOOK_BACK_SECONDS) else { return Ok((None, asked)) };
    let (listed, counted) = core.changes_from_with_count(ns, &from).await?;
    if listed.len() > 16 * TRAIL_PAGE {
        return Ok((None, asked));
    }
    let newest = listed.iter().map(|(_, _, ts)| ts.as_str()).max().unwrap_or(newest.as_str()).to_owned();
    Ok((Some(Trail { newest, seen: listed.into_iter().map(|(key, ..)| key).collect() }), counted))
}

/// The documents that moved between a copy read at `held` and the log at `asked`, and the
/// trail after them — or `None` where only reading the namespace whole is certain.
async fn moved_since(services: &Services, ns: &str, trail: &Trail, held: usize, asked: usize) -> anyhow::Result<Option<(Vec<(String, String)>, Trail, usize)>> {
    if asked <= held || asked - held > PATCH_AT_MOST {
        return Ok(None);
    }
    // A namespace with no change before: everything in it is new, from the beginning of time.
    let from = if trail.newest.is_empty() { Some(String::new()) } else { earlier(&trail.newest, LOOK_BACK_SECONDS) };
    let Some(from) = from else { return Ok(None) };
    // **Listed and counted as of one instant**, and both must say the same — as many new
    // entries as the log grew by. One after the other they disagreed whenever a write landed
    // in between, and with a second server writing through a mass finish one always did:
    // every look was then a whole race's reads read from the store again. What is reached is
    // the log as it was counted, which may be past what was asked for. Tried again only for
    // a store that cannot answer both at once.
    for _ in 0..PATCH_TRIES {
        // Both as of one instant: off the index's keys, in one call to the store.
        let (listed, reached) = services.events.core().changes_from_with_count(ns, &from).await?;
        let fresh: Vec<&(String, String, String)> = listed.iter().filter(|(key, ..)| !trail.seen.contains(key)).collect();
        if reached < asked || reached - held > PATCH_AT_MOST {
            return Ok(None);
        }
        if fresh.len() != reached - held {
            continue;
        }
        // Each document once, with the time of its newest change.
        let mut moved: Vec<(String, String)> = Vec::new();
        for (_, doc, ts) in &fresh {
            match moved.iter_mut().find(|(held, _)| held == doc) {
                Some((_, newest)) if ts > newest => *newest = ts.clone(),
                Some(_) => {}
                None => moved.push((doc.clone(), ts.clone())),
            }
        }
        let newest = listed.iter().map(|(_, _, ts)| ts.as_str()).max().unwrap_or(trail.newest.as_str()).to_owned();
        let Some(keep_from) = earlier(&newest, LOOK_BACK_SECONDS) else { return Ok(None) };
        let seen = listed.into_iter().filter(|(_, _, ts)| ts.as_str() >= keep_from.as_str()).map(|(key, ..)| key).collect();
        return Ok(Some((moved, Trail { newest, seen }, reached)));
    }
    Ok(None)
}

/// `key`'s place in `keys`, which are in the store's order: where it is, or where it goes.
fn place(keys: &[String], key: &str) -> Result<usize, usize> {
    keys.binary_search_by(|held| held.as_str().cmp(key))
}

/// A card read as a format is handed it by a server: the run ([`SiReadout::as_run`]) with its
/// punches **packed** (`steel_formats::helpers::PACKED`) — a tenth of the memory, for the one
/// thing held of every read all day. [`as_a_browser_has_it`] is the same read for a page.
pub(crate) fn as_a_round_reads_it(read: &crate::readout::SiReadout) -> Value {
    steel_formats::helpers::pack(as_a_browser_has_it(read))
}

/// A card read as a page holds it and a format in the browser reads it: the run, punches as
/// an array.
pub(crate) fn as_a_browser_has_it(read: &crate::readout::SiReadout) -> Value {
    serde_json::to_value(read.as_run()).unwrap_or(Value::Null)
}

/// An event's card reads, as the host keeps them and as a format reads them.
#[derive(Default)]
pub struct Reads {
    /// Shared one by one: a copy with one card changed is that card and seven thousand
    /// pointers, not seven thousand cards.
    pub typed: Vec<Arc<crate::readout::SiReadout>>,
    /// Shared, not copied: every organiser's sync hands the same ones out (`sync_http`).
    pub values: Arc<Vec<Value>>,
    /// When each read was last written, by id — what the newest-first list is ordered by.
    /// Read off the whole change log the first time it is asked for, and from then on kept up
    /// with the reads themselves: the few that moved carry their times in with them
    /// (`moved_since`). Listing every key of the log again after every card was a few
    /// thousand keys from the store, once a card.
    pub(crate) newest: Mutex<Option<Arc<HashMap<String, String>>>>,
}

/// How many changes a namespace has seen. Asked **before** the data is read: a write landing
/// in between then leaves data newer than its label, which costs one extra load, rather than
/// older, which would be served until the next write. Asked before waiting for the slot, too,
/// so a dozen tabs polling an unchanged event do not queue behind each other.
async fn revision_of(services: &Services, ns: &str) -> anyhow::Result<usize> {
    Ok(services.events.core().count(ns, CHANGE_LOG).await?)
}

/// One collection's documents, read only if it changed since this process last read it.
///
/// For every read of a format's collection — a grid, a list, a count, a lookup — but not for
/// the checks a write makes, which want exactly the collections they named and nothing kept.
pub async fn collection(services: &Services, ns: &str) -> anyhow::Result<(usize, Arc<Vec<Value>>)> {
    let revision = revision_of(services, ns).await?;
    collection_at(services, ns, revision).await
}

/// [`collection`], its revision already counted — by [`of`], which counts every collection's
/// log in one storage call.
async fn collection_at(services: &Services, ns: &str, revision: usize) -> anyhow::Result<(usize, Arc<Vec<Value>>)> {
    let slot = collections().slot(ns);
    let mut current = slot.current.lock().await;
    // At least as new as asked for: a request that waited here behind others counted before
    // they loaded, and the copy they left is newer than its count, never older — counts only
    // grow. Reloading instead made every waiter in a burst of writes load again in turn, and
    // could put an older copy back over a newer one.
    if let Some(held) = current.as_ref()
        && held.revision >= revision
    {
        return Ok((held.revision, held.data.clone()));
    }
    let core = services.events.core();
    // Only what moved, where that is certain (above).
    if let Some(held) = current.as_ref()
        && let Some(trail) = held.trail.as_ref()
        && let Some((moved, trail, revision)) = moved_since(services, ns, trail, held.revision, revision).await?
    {
        let mut docs = (*held.data).clone();
        let mut keys = held.keys.clone();
        for (key, _) in moved {
            let now = core.get::<Value>(ns, &key).await?;
            match (place(&keys, &key), now) {
                (Ok(at), Some(doc)) => docs[at] = doc,
                (Ok(at), None) => {
                    docs.remove(at);
                    keys.remove(at);
                }
                (Err(at), Some(doc)) => {
                    docs.insert(at, doc);
                    keys.insert(at, key);
                }
                (Err(_), None) => {}
            }
        }
        let docs = Arc::new(docs);
        let patched = held.patched + 1;
        *current = Some(Held { revision, data: docs.clone(), keys, trail: Some(trail), patched });
        return Ok((revision, docs));
    }
    // The trail and the log's length first, then the data (`trail_before`).
    let (trail, revision) = trail_before(services, ns, revision).await?;
    let (keys, docs): (Vec<String>, Vec<Value>) = core.get_by_prefix::<Value>(ns, "", "$").await?.into_iter().unzip();
    let docs = Arc::new(docs);
    *current = Some(Held { revision, data: docs.clone(), keys, trail, patched: 0 });
    Ok((revision, docs))
}

/// The event's card reads, likewise.
pub async fn reads_of(services: &Services, event: &Event) -> anyhow::Result<(usize, Arc<Reads>)> {
    let ns = crate::readout::SiReadoutStore::namespace(&event.slug);
    let revision = revision_of(services, &ns).await?;
    reads_at(services, event, &ns, revision).await
}

/// [`reads_of`], its revision already counted.
async fn reads_at(services: &Services, event: &Event, ns: &str, revision: usize) -> anyhow::Result<(usize, Arc<Reads>)> {
    let slot = reads().slot(ns);
    let mut current = slot.current.lock().await;
    // As for a collection: a copy at least as new as asked for is the answer.
    if let Some(held) = current.as_ref()
        && held.revision >= revision
    {
        return Ok((held.revision, held.data.clone()));
    }
    // What a round reads: a start or finish given by hand in place of the card's.
    let as_value = as_a_round_reads_it;
    // Only the cards that moved, where that is certain — as for a collection.
    if let Some(held) = current.as_ref()
        && let Some(trail) = held.trail.as_ref()
        && let Some((moved, trail, revision)) = moved_since(services, ns, trail, held.revision, revision).await?
    {
        let mut typed = held.data.typed.clone();
        let mut values = (*held.data.values).clone();
        let mut keys = held.keys.clone();
        // The times kept up too, where somebody has asked for them.
        let newest = held.data.newest.lock().ok().and_then(|newest| newest.clone()).map(|newest| {
            let mut newest = (*newest).clone();
            for (key, ts) in &moved {
                if newest.get(key).is_none_or(|held| ts > held) {
                    newest.insert(key.clone(), ts.clone());
                }
            }
            Arc::new(newest)
        });
        for (key, _) in moved {
            let now = services.readouts.get(&event.slug, &key).await?;
            match (place(&keys, &key), now) {
                (Ok(at), Some(read)) => {
                    values[at] = as_value(&read);
                    typed[at] = Arc::new(read);
                }
                (Ok(at), None) => {
                    typed.remove(at);
                    values.remove(at);
                    keys.remove(at);
                }
                (Err(at), Some(read)) => {
                    values.insert(at, as_value(&read));
                    typed.insert(at, Arc::new(read));
                    keys.insert(at, key);
                }
                (Err(_), None) => {}
            }
        }
        let loaded = Arc::new(Reads { typed, values: Arc::new(values), newest: Mutex::new(newest) });
        let patched = held.patched + 1;
        *current = Some(Held { revision, data: loaded.clone(), keys, trail: Some(trail), patched });
        return Ok((revision, loaded));
    }
    let (trail, revision) = trail_before(services, ns, revision).await?;
    let (keys, typed): (Vec<String>, Vec<crate::readout::SiReadout>) = services
        .events
        .core()
        .get_by_prefix::<crate::readout::SiReadout>(ns, "", "$")
        .await?
        .into_iter()
        .unzip();
    let values = Arc::new(typed.iter().map(as_value).collect());
    let typed = typed.into_iter().map(Arc::new).collect();
    let loaded = Arc::new(Reads { typed, values, ..Default::default() });
    *current = Some(Held { revision, data: loaded.clone(), keys, trail, patched: 0 });
    Ok((revision, loaded))
}

/// The fields of the event a format's answers depend on, as one comparable string.
pub(crate) fn event_key(event: &Event) -> String {
    serde_json::json!([event.id, event.slug, event.name, event.schema, event.active_stage]).to_string()
}

/// The event's data for `format`: each collection read only if it changed, and what is derived
/// from them kept until any of them does.
pub async fn of(services: &Services, event: &Event, format: &'static dyn Format) -> ApiResult<Arc<Snapshot>> {
    // Every log counted in one storage call — one round trip on Redis rather than one per
    // collection, which was most of what a polled screen's request cost.
    let namespaces: Vec<String> = format
        .collections()
        .iter()
        .map(|spec| crate::format_host::data_namespace(&event.slug, format.id(), &spec.name))
        .collect();
    let reads_ns = crate::readout::SiReadoutStore::namespace(&event.slug);
    let wanted: Vec<(&str, &str)> = namespaces
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(reads_ns.as_str()))
        .map(|ns| (ns, CHANGE_LOG))
        .collect();
    let mut counts = services.events.core().count_many(&wanted).await?;

    // **A race is worked on for at most half of the time.** When changes come faster than a
    // snapshot's answers can be worked out — a mass finish, ten cards a second — every one of
    // them asked for its own read log and boards, each was out of date before it was done,
    // and the queue behind them grew without end (a desk waited thirteen seconds). So a
    // snapshot that cost something stands for twice what it cost: whoever asks for a newer
    // one meanwhile waits for that moment, then all of them share one made from the race as
    // it is by then. Waits, rather than being handed the old one: the page was told of a
    // change and nothing would tell it again. A quiet race never notices — its answers cost
    // milliseconds.
    let slot = snapshots().slot(&format!("{}:{}", event.id, format.id()));
    loop {
        let wait = {
            let current = slot.current.lock().await;
            current
                .as_ref()
                .filter(|held| !(held.revision.len() == counts.len() && held.revision.iter().zip(&counts).all(|(held, asked)| held >= asked)))
                .map(|held| held.stands_for())
                .unwrap_or_default()
        };
        if wait.is_zero() {
            break;
        }
        tokio::time::sleep(wait).await;
        counts = services.events.core().count_many(&wanted).await?;
    }

    let mut revision = Vec::with_capacity(counts.len());
    let mut data = Collections::new();
    for ((spec, ns), counted) in format.collections().iter().zip(&namespaces).zip(&counts) {
        let (count, docs) = collection_at(services, ns, *counted).await?;
        revision.push(count);
        data.insert_shared(spec.name.clone(), docs);
    }
    let (count, readouts) = reads_at(services, event, &reads_ns, *counts.last().unwrap_or(&0)).await?;
    revision.push(count);
    let event_key = event_key(event);

    let mut current = slot.current.lock().await;
    // At least as new in every part, as for a collection — and never replaced by an older one.
    if let Some(held) = current.as_ref()
        && held.event_key == event_key
        && held.revision.len() == revision.len()
        && held.revision.iter().zip(&revision).all(|(held, asked)| held >= asked)
    {
        return Ok(held.clone());
    }
    // Only a snapshot of the same event settings is worth reusing from.
    let previous = current.take().filter(|held| held.event_key == event_key);
    // And never further back: one nobody annotated lets go of its own, or snapshots nobody
    // reads the finish list of would hold every one before them.
    let before_that = previous.as_ref().and_then(|held| held.previous.lock().ok().and_then(|mut before| before.take()));
    let snapshot = Snapshot {
        revision,
        event_key,
        data,
        readouts,
        read_rows: Default::default(),
        born: Instant::now(),
        spent: Default::default(),
        working: Default::default(),
        kept: Default::default(),
        previous: Mutex::new(None),
        answers: Default::default(),
    };
    // **A change no result reads keeps what was worked out** — a runner ticked off at the
    // start is half of a race morning's writes and moves no place and no time. The annotated
    // reads and the boards cut by class are then the previous snapshot's own, not made again.
    // Other answers are not carried: who is still out is exactly what a tick changes.
    let unmoved = previous.as_deref().is_some_and(|was| crate::format_host::results_unmoved(event, was, &snapshot));
    let snapshot = match (unmoved, previous) {
        (true, Some(was)) => {
            let boards: Vec<&str> = format.functions().iter().filter(|f| f.by_class).map(|f| f.name.as_str()).collect();
            let answers = was
                .answers
                .lock()
                .map(|held| {
                    held.iter()
                        .filter(|((function, _), _)| boards.iter().any(|b| function == b || function.strip_suffix("@class") == Some(b)))
                        .map(|(key, answer)| (key.clone(), answer.clone()))
                        .collect()
                })
                .unwrap_or_default();
            Snapshot {
                read_rows: tokio::sync::OnceCell::new_with(was.read_rows.get().cloned()),
                kept: was.kept.get().cloned().map(OnceLock::from).unwrap_or_default(),
                // Nobody had read its card reads: the one before it is still the one to reuse from.
                previous: Mutex::new(if was.read_rows.initialized() { None } else { before_that.or_else(|| Some(was.clone())) }),
                answers: Mutex::new(answers),
                ..snapshot
            }
        }
        // **Reused from the last one whose reads were annotated**, not from the one just
        // replaced if nobody had asked it: that one kept nothing, and handing it on made the
        // next read log a whole race worked out again — every time two changes came between
        // two looks, which in a mass finish is every time. One it is still being worked out
        // on (it has let go of its own and has nothing yet) is waited for in `read_rows`.
        (_, previous) => {
            let from = match previous {
                Some(was) if !was.read_rows.initialized() && before_that.is_some() => before_that,
                other => other,
            };
            Snapshot { previous: Mutex::new(from), ..snapshot }
        }
    };
    let snapshot = Arc::new(snapshot);
    *current = Some(snapshot.clone());
    Ok(snapshot)
}

#[cfg(all(test, feature = "local"))]
mod tests {
    use super::*;
    use crate::audit::Actor;
    use serde_json::json;
    use steel_core::Core;
    use steel_formats::multiday::MULTIDAY;

    fn services() -> (Arc<Services>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (Arc::new(Services::new(core)), dir)
    }

    /// **What moved is patched in, and the copy is still the store** — after writes, rewrites,
    /// deletes, an undo, several at once and a burst too large to patch, in a namespace that
    /// began empty; and likewise the card reads. Each step is compared with the namespace read
    /// whole from the store, which is what a patch must never differ from.
    #[tokio::test]
    async fn only_what_moved_is_read_and_the_copy_is_still_the_store() {
        let (services, _dir) = services();
        let event = services.events.create("Cup", &Actor::system()).await.unwrap();
        let core = services.events.core();
        let ns = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
        let whole = || async { core.get_by_prefix::<Value>(&ns, "", "$").await.unwrap().into_iter().map(|(_, v)| v).collect::<Vec<_>>() };
        let held = || async { collection(&services, &ns).await.unwrap().1 };
        let patched = || async { collections().slot(&ns).current.lock().await.as_ref().map(|h| (h.keys.len(), h.patched)) };

        assert!(held().await.is_empty());
        for (id, name) in [("c3", "Cili"), ("c1", "Anna"), ("c2", "Bea")] {
            core.set(&ns, id, &json!({ "id": id, "name": name }), json!({})).await.unwrap();
            assert_eq!(*held().await, whole().await, "after adding {id}");
        }
        assert_eq!(held().await.iter().map(|d| d["id"].as_str().unwrap()).collect::<Vec<_>>(), ["c1", "c2", "c3"], "in the store's order");
        core.set(&ns, "c2", &json!({ "id": "c2", "name": "Bea B." }), json!({})).await.unwrap();
        assert_eq!(*held().await, whole().await, "a rewrite");
        core.delete(&ns, "c1", json!({})).await.unwrap();
        assert_eq!(*held().await, whole().await, "a delete");
        // Several between two reads, one of them twice and one gone again.
        core.set(&ns, "c4", &json!({ "id": "c4", "name": "Dia" }), json!({})).await.unwrap();
        core.set(&ns, "c4", &json!({ "id": "c4", "name": "Dia D." }), json!({})).await.unwrap();
        core.set(&ns, "c0", &json!({ "id": "c0", "name": "Zero" }), json!({})).await.unwrap();
        core.delete(&ns, "c0", json!({})).await.unwrap();
        assert_eq!(*held().await, whole().await, "several at once");
        // An undo: the deletion of c1 taken back.
        let deletion = core.keys_by_prefix(&ns, CHANGE_LOG).await.unwrap().into_iter().filter(|k| k.contains(":c1:")).max().unwrap();
        core.revert(&ns, &deletion, json!({})).await.unwrap();
        assert_eq!(*held().await, whole().await, "an undo");
        assert_eq!(patched().await, Some((4, 7)), "four entries held, and every step so far patched in — none read whole");
        // More than a patch takes: read whole, and patched again from there.
        for n in 0..(PATCH_AT_MOST + 5) {
            core.set(&ns, &format!("d{n:03}"), &json!({ "id": format!("d{n:03}"), "name": "Many" }), json!({})).await.unwrap();
        }
        assert_eq!(*held().await, whole().await, "a burst");
        assert_eq!(patched().await.map(|(_, n)| n), Some(0), "read whole");
        core.set(&ns, "c9", &json!({ "id": "c9", "name": "Last" }), json!({})).await.unwrap();
        assert_eq!(*held().await, whole().await, "and one after the burst");
        assert_eq!(patched().await.map(|(_, n)| n), Some(1));

        // The card reads, the same way.
        let listed = || async {
            let mut all = services.readouts.list(&event.slug).await.unwrap();
            all.sort_by(|a, b| a.id.cmp(&b.id));
            all.into_iter().map(|r| r.id).collect::<Vec<_>>()
        };
        let kept = || async { reads_of(&services, &event).await.unwrap().1.typed.iter().map(|r| r.id.clone()).collect::<Vec<_>>() };
        assert!(kept().await.is_empty());
        let mut made = Vec::new();
        for card in ["101", "102", "103"] {
            let read = crate::readout::SiReadout::new(Some(card.into()), Vec::new());
            made.push(services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap().id);
            assert_eq!(kept().await, listed().await, "after card {card}");
        }
        services.readouts.delete(&event.slug, &made[1], &Actor::system()).await.unwrap();
        assert_eq!(kept().await, listed().await, "a read deleted");
        let reads_ns = crate::readout::SiReadoutStore::namespace(&event.slug);
        assert_eq!(reads().slot(&reads_ns).current.lock().await.as_ref().map(|h| h.patched), Some(4), "each card patched in");
        // **The times a patch carries in are the log's own**: asked once of the whole log, then
        // kept up, and after more cards still what the log would say.
        let snapshot = of(&services, &event, &MULTIDAY).await.unwrap();
        snapshot.newest_reads(&services, &event).await.unwrap();
        for card in ["104", "105"] {
            let read = crate::readout::SiReadout::new(Some(card.into()), Vec::new());
            made.push(services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap().id);
        }
        let later = of(&services, &event, &MULTIDAY).await.unwrap();
        assert!(later.readouts.newest.lock().unwrap().is_some(), "kept up, not asked for again");
        let kept_up = later.newest_reads(&services, &event).await.unwrap();
        let logged = crate::grid_query::newest_by_document(core.keys_by_prefix(&reads_ns, CHANGE_LOG).await.unwrap());
        for id in [&made[3], &made[4], &made[0]] {
            assert_eq!(kept_up.get(id), logged.get(id), "{id}");
        }
        let reads = reads_of(&services, &event).await.unwrap().1;
        assert_eq!(reads.typed.len(), reads.values.len());
        assert!(reads.typed.iter().zip(reads.values.iter()).all(|(t, v)| v["id"] == json!(t.id)), "a read and what a round reads of it, side by side");
    }

    /// The promise the cache rests on: an unchanged event is one load, and **any** write moves
    /// it — to a collection, a delete, a card read, an undo, and a write that changes nothing.
    #[tokio::test]
    async fn the_same_revision_is_one_load_and_every_write_is_another() {
        let (services, _dir) = services();
        let event = services.events.create("Cup", &Actor::system()).await.unwrap();
        let core = services.events.core();
        let ns = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
        let load = || of(&services, &event, &MULTIDAY);

        let first = load().await.unwrap();
        assert!(Arc::ptr_eq(&first, &load().await.unwrap()), "nothing changed, nothing was read");

        core.set(&ns, "c1", &json!({ "id": "c1", "name": "Anna" }), json!({})).await.unwrap();
        let written = load().await.unwrap();
        assert!(!Arc::ptr_eq(&first, &written));
        assert_eq!(written.data.get("competitors").len(), 1);

        core.set(&ns, "c1", &json!({ "id": "c1", "name": "Anna" }), json!({})).await.unwrap();
        let again = load().await.unwrap();
        assert!(!Arc::ptr_eq(&written, &again), "a write of the same value is still a write");

        let change = core
            .keys_by_prefix(&ns, CHANGE_LOG)
            .await
            .unwrap()
            .into_iter()
            .max()
            .unwrap();
        core.delete(&ns, "c1", json!({})).await.unwrap();
        let deleted = load().await.unwrap();
        assert_eq!(deleted.data.get("competitors").len(), 0);

        // An undo puts the entry back: a write like any other.
        let deletion = core
            .keys_by_prefix(&ns, CHANGE_LOG)
            .await
            .unwrap()
            .into_iter()
            .filter(|k| *k != change)
            .max()
            .unwrap();
        core.revert(&ns, &deletion, json!({})).await.unwrap();
        assert_eq!(load().await.unwrap().data.get("competitors").len(), 1);

        let read = crate::readout::SiReadout::new(Some("123".into()), Vec::new());
        services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap();
        let read = load().await.unwrap();
        assert_eq!(read.readouts.typed.len(), 1);
        assert_eq!(read.read_rows(&event).await.len(), 1);
    }

    /// A start given by hand is the start a round reads, ahead of the card's punches, and the
    /// card's own punches are left as the card said.
    #[tokio::test]
    async fn a_round_reads_a_start_given_by_hand() {
        let (services, _dir) = services();
        let event = services.events.create("Cup", &Actor::system()).await.unwrap();
        let read = crate::readout::SiReadout::new(Some("5".into()), vec![
            crate::readout::ReadoutPunch { timestamp: 36_300, control: "31".into() },
            crate::readout::ReadoutPunch { timestamp: 36_600, control: "FINISH".into() },
        ]);
        let rid = read.id.clone();
        services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap();
        services.readouts.set_added_punch(&event.slug, &rid, "START", Some(36_000), &Actor::system()).await.unwrap();
        let snapshot = of(&services, &event, &MULTIDAY).await.unwrap();
        let punches = steel_formats::helpers::punches(&snapshot.readouts.values[0]).into_owned();
        assert_eq!(punches[0], json!({ "timestamp": 36_000, "control": "START" }));
        assert_eq!(punches.len(), 3);
        assert_eq!(snapshot.readouts.typed[0].punches.len(), 2);
    }

    /// A copy newer than the revision a request counted is that request's answer: nothing is
    /// read again, and nothing older is put back over it.
    #[tokio::test]
    async fn a_copy_newer_than_asked_for_is_the_answer() {
        let (services, _dir) = services();
        let event = services.events.create("Cup", &Actor::system()).await.unwrap();
        let ns = crate::format_host::data_namespace(&event.slug, "multiday", "competitors");
        let marked = Arc::new(vec![json!({ "id": "held" })]);
        *collections().slot(&ns).current.lock().await = Some(Held { revision: usize::MAX, data: marked.clone(), keys: Vec::new(), trail: None, patched: 0 });
        let (revision, docs) = collection(&services, &ns).await.unwrap();
        assert_eq!(revision, usize::MAX);
        assert!(Arc::ptr_eq(&docs, &marked), "the newer copy, not a reload");
    }

    #[tokio::test]
    async fn a_change_to_the_event_itself_is_a_new_snapshot() {
        let (services, _dir) = services();
        let mut event = services.events.create("Cup", &Actor::system()).await.unwrap();
        let first = of(&services, &event, &MULTIDAY).await.unwrap();
        event.active_stage = Some("day-2".into());
        let moved = of(&services, &event, &MULTIDAY).await.unwrap();
        assert!(!Arc::ptr_eq(&first, &moved), "which day is on decides answers too");
    }

    /// **A runner ticked off at the start keeps what was worked out**: the annotated reads are
    /// the very ones the snapshot before held, and a board's answer is not made again — while
    /// "did not start", which is a result, makes both anew, and who is still out is asked
    /// again either way.
    #[tokio::test]
    async fn a_tick_at_the_start_keeps_the_reads_and_the_boards() {
        let (services, _dir) = services();
        let schema = crate::event::EventSchemaBinding { plugin_id: "multiday".into(), schema_id: "individual".into(), config: json!({}) };
        let event = services.events.create_owned_by_with_schema("Cup", "alice", Some(schema), &Actor::system()).await.unwrap();
        assert!(crate::format_host::of_event(&event).is_some());
        let core = services.events.core();
        let ns = |collection: &str| crate::format_host::data_namespace(&event.slug, "multiday", collection);
        core.set(&ns("stages"), "s", &json!({ "id": "s", "name": "Day", "day": 1 }), json!({})).await.unwrap();
        core.set(&ns("categories"), "c", &json!({ "id": "c", "name": "M21" }), json!({})).await.unwrap();
        core.set(&ns("competitors"), "p", &json!({ "id": "p", "name": "Anna", "category_id": "c", "si_card": "123" }), json!({})).await.unwrap();
        let read = crate::readout::SiReadout::new(Some("123".into()), Vec::new());
        services.readouts.create(&event.slug, read, &Actor::system()).await.unwrap();
        let load = || of(&services, &event, &MULTIDAY);
        let asked = std::sync::atomic::AtomicUsize::new(0);
        // An answer nobody else is working out is there without waiting.
        fn at_once<T>(answer: impl std::future::Future<Output = T>) -> T {
            let mut answer = std::pin::pin!(answer);
            match answer.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
                std::task::Poll::Ready(answer) => answer,
                std::task::Poll::Pending => panic!("an answer with nobody ahead of it waited"),
            }
        }
        let board = |snapshot: &Snapshot| {
            at_once(snapshot.answer_shared("public_view", &json!({ "stage": "stage_results" }), || {
                asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(json!({ "rows": [] }))
            }))
            .unwrap()
        };
        let still_out = |snapshot: &Snapshot| {
            let mut made = false;
            at_once(snapshot.answer("still_out", &json!({}), || { made = true; Ok(json!([])) })).unwrap();
            made
        };

        let first = load().await.unwrap();
        let rows = first.read_rows(&event).await;
        board(&first);
        assert!(still_out(&first));

        let tick = |status: &str| json!({ "id": "s-p", "stage_id": "s", "competitor_id": "p", "status": status, "at": "2026-08-15T09:00:00Z" });
        core.set(&ns("start_checks"), "s-p", &tick("started"), json!({})).await.unwrap();
        let ticked = load().await.unwrap();
        assert!(!Arc::ptr_eq(&first, &ticked), "a write is a new snapshot");
        assert!(Arc::ptr_eq(&rows, &ticked.read_rows(&event).await), "the reads as they were worked out");
        board(&ticked);
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 1, "the board was not made again");
        assert!(still_out(&ticked), "who is still out is what a tick changes");

        core.set(&ns("start_checks"), "s-p", &tick("dns"), json!({})).await.unwrap();
        let absent = load().await.unwrap();
        assert!(!Arc::ptr_eq(&rows, &absent.read_rows(&event).await), "did not start is a result");
        board(&absent);
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn a_readable_answer_is_worked_out_once_per_snapshot() {
        let (services, _dir) = services();
        let event = services.events.create("Cup", &Actor::system()).await.unwrap();
        let snapshot = of(&services, &event, &MULTIDAY).await.unwrap();
        let mut runs = 0;
        for _ in 0..3 {
            snapshot
                .answer("still_out", &json!({ "stage_id": "s" }), || {
                    runs += 1;
                    Ok(json!([]))
                })
                .await.unwrap();
        }
        assert_eq!(runs, 1);
    }
}

#[cfg(all(test, feature = "local"))]
mod bench {
    use super::*;
    use std::time::Instant;

    /// Counts what is allocated and not yet freed, for [`where_the_memory_goes`]. The test
    /// binary's allocator only; a few atomic additions a call.
    struct Counting;
    static LIVE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static PEAK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            let now = LIVE.fetch_add(layout.size() as isize, std::sync::atomic::Ordering::Relaxed) + layout.size() as isize;
            PEAK.fetch_max(now, std::sync::atomic::Ordering::Relaxed);
            unsafe { std::alloc::System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
            LIVE.fetch_sub(layout.size() as isize, std::sync::atomic::Ordering::Relaxed);
            unsafe { std::alloc::System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
            let now = LIVE.fetch_add(new_size as isize - layout.size() as isize, std::sync::atomic::Ordering::Relaxed) + new_size as isize - layout.size() as isize;
            PEAK.fetch_max(now, std::sync::atomic::Ordering::Relaxed);
            unsafe { std::alloc::System.realloc(ptr, layout, new_size) }
        }
    }
    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    fn live_mb() -> f64 {
        LIVE.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0
    }

    /// **Where a race's memory goes**, structure by structure, on a real store:
    /// `STEEL_BENCH_REDIS=redis://127.0.0.1:16390 STEEL_BENCH_EVENT=<id> cargo test -p steel_event
    /// --all-features --release snapshot::bench::where_the_memory_goes -- --ignored --nocapture`
    /// (the benchmark's own Redis, `bench/stack.sh up … <snapshot.rdb>`). Each line is what
    /// stays allocated after a step, and the most that was allocated during it.
    #[tokio::test]
    #[ignore]
    async fn where_the_memory_goes() {
        let url = std::env::var("STEEL_BENCH_REDIS").unwrap();
        let id = std::env::var("STEEL_BENCH_EVENT").unwrap();
        let services = Arc::new(Services::new(steel_core::Core::connect(&url).await.unwrap()));
        let event = services.events.get(&id).await.unwrap().unwrap();
        let format = crate::format_host::of_event(&event).unwrap();
        let mut before = live_mb();
        let mut step = |what: &str| {
            let now = live_mb();
            let peak = PEAK.swap(LIVE.load(std::sync::atomic::Ordering::Relaxed), std::sync::atomic::Ordering::Relaxed) as f64 / 1_048_576.0;
            println!("{what:58} +{:7.1} MB   (most during: {:7.1} MB above)   live {now:7.1} MB", now - before, peak - before);
            before = now;
        };
        step("connected");
        // Each collection as the snapshot holds it, and as the store holds it (its JSON).
        let mut held = Vec::new();
        for spec in format.collections() {
            let ns = crate::format_host::data_namespace(&event.slug, format.id(), &spec.name);
            let (_, docs) = collection(&services, &ns).await.unwrap();
            let json: usize = docs.iter().map(|d| d.to_string().len()).sum();
            if !docs.is_empty() {
                step(&format!("  {} — {} documents, {:.1} MB as JSON", spec.name, docs.len(), json as f64 / 1_048_576.0));
            }
            held.push(docs);
        }
        let (_, reads) = reads_of(&services, &event).await.unwrap();
        let json: usize = reads.values.iter().map(|d| d.to_string().len()).sum();
        step(&format!("  card reads — {} of them, {:.1} MB as JSON (typed and as values)", reads.typed.len(), json as f64 / 1_048_576.0));
        let typed = reads.typed.clone();
        step("    of which the typed reads alone (a copy of them)");
        drop(typed);
        let values = (*reads.values).clone();
        step("    (dropped) then the values alone (a copy of them)");
        drop(values);
        step("    (dropped)");
        let snapshot = of(&services, &event, format).await.unwrap();
        step("the snapshot put together");
        let rows = snapshot.read_rows(&event).await;
        step(&format!("the read log — {} rows, with what is kept to redo it cheaply", rows.len()));
        let copy: Vec<Value> = rows.iter().map(|row| (**row).clone()).collect();
        step("    of which the rows themselves (a copy of them)");
        drop(copy);
        step("    (dropped)");
        for (what, input) in [
            ("the day's results, whole", serde_json::json!({ "stage": "stage_results" })),
            ("the standings, whole", serde_json::json!({ "stage": "overall" })),
            ("the start list, whole", serde_json::json!({ "stage": "start_list" })),
        ] {
            let answer = crate::format_host::invoke(&services, format, &event, "public_view", input).await.unwrap();
            let size = answer.to_string().len() as f64 / 1_048_576.0;
            drop(answer);
            step(&format!("{what} — {size:.1} MB as JSON, kept on the snapshot"));
        }
        drop(held);
        drop(reads);
        let _ = rows;
    }

    /// Where the time of one card read's finish-list refresh goes, on a **copy** of a real race's
    /// database (it adds reads to it).
    /// `STEEL_BENCH_DB=/path/steel.redb STEEL_BENCH_EVENT=<id> cargo test --release -p steel_event
    /// snapshot::bench -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn finish_list_refresh() {
        let path = std::env::var("STEEL_BENCH_DB").unwrap();
        let id = std::env::var("STEEL_BENCH_EVENT").unwrap();
        let services = Arc::new(Services::new(steel_core::Core::open(path).unwrap()));
        let event = services.events.get(&id).await.unwrap().unwrap();
        let format = crate::format_host::of_event(&event).unwrap();
        for round in 0..3 {
            // Every cache dropped, as a write does to the parts it touches.
            snapshots().slots.lock().unwrap().clear();
            reads().slots.lock().unwrap().clear();
            if round == 0 {
                collections().slots.lock().unwrap().clear();
            }
            let t = Instant::now();
            let ns = crate::readout::SiReadoutStore::namespace(&event.slug);
            let _ = reads_of(&services, &event).await.unwrap();
            let reads_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let snapshot = of(&services, &event, format).await.unwrap();
            let rest_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let rows = snapshot.read_rows(&event).await;
            let annotate_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let _ = snapshot.newest_reads(&services, &event).await.unwrap();
            let newest_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let stage = steel_formats::Request {
                event: &crate::format_host::event_ref(&event),
                config: &crate::format_host::schema_config(&event, format.id()),
                input: &Value::Null,
                data: &snapshot.data,
                readouts: &snapshot.readouts.values,
            };
            let stages = snapshot.data.get("stages");
            for s in stages.iter() {
                let _ = steel_formats::multiday::stage::compute_stage_rows(&stage, s);
            }
            let results_ms = t.elapsed().as_secs_f64() * 1e3;
            let _ = ns;
            let _ = rows;
            println!(
                "round {round}: reads {reads_ms:.1} ms, collections {rest_ms:.1} ms, annotate {annotate_ms:.1} ms ({} rows; of it stage results {results_ms:.1} ms), newest {newest_ms:.1} ms",
                rows.len()
            );
        }
        // One more card read, on the snapshot just annotated: the reusing path.
        let template = (*of(&services, &event, format).await.unwrap().readouts.typed[0]).clone();
        for n in 0..6 {
            let mut read = template.clone();
            read.id = format!("bench-extra-{n}");
            read.card_number = Some(format!("99999{n}"));
            services.readouts.create(&event.slug, read, &crate::audit::Actor::system()).await.unwrap();
            let t = Instant::now();
            let snapshot = of(&services, &event, format).await.unwrap();
            let load_ms = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let rows = snapshot.read_rows(&event).await;
            println!("one more read: load {load_ms:.1} ms, annotate reusing {:.1} ms ({} rows)", t.elapsed().as_secs_f64() * 1e3, rows.len());
        }
    }
}
