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

use std::collections::HashMap;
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
pub struct Snapshot {
    revision: Vec<usize>,
    /// The parts of the event document a format is told, as text: a change to them changes
    /// every answer, and they live in a log shared by every event.
    event_key: String,
    pub data: Collections,
    pub readouts: Arc<Reads>,
    read_rows: tokio::sync::OnceCell<Arc<Vec<Value>>>,
    /// [`read_rows`](Snapshot::read_rows) as a grid lists them, without the detail.
    listed_rows: tokio::sync::OnceCell<Arc<Vec<Value>>>,
    /// What the format kept from annotating this snapshot's reads, for the next snapshot.
    kept: OnceLock<Option<steel_formats::reuse::Memo>>,
    /// The snapshot this one replaced, until this one's reads are annotated: what it kept is
    /// reused for whatever has not moved since ([`steel_formats::reuse`]). One step back only —
    /// let go of once used, so snapshots never chain.
    previous: Mutex<Option<Arc<Snapshot>>>,
    newest_reads: tokio::sync::OnceCell<Arc<HashMap<String, String>>>,
    answers: Mutex<HashMap<(String, String), Value>>,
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
            listed_rows: Default::default(),
            kept: Default::default(),
            previous: Mutex::new(None),
            newest_reads: Default::default(),
            answers: Default::default(),
        })
    }

    /// Documents handed to a format with this snapshot, for the call metrics.
    pub fn documents(&self, format: &dyn Format) -> usize {
        format.collections().iter().map(|spec| self.data.get(&spec.name).len()).sum::<usize>()
            + self.readouts.typed.len()
    }

    /// Every card read as a grid row, with the format's reading of each — worked out once.
    pub async fn read_rows(&self, event: &Event) -> Arc<Vec<Value>> {
        self.read_rows
            .get_or_init(|| async {
                let mut rows: Vec<Value> = self.readouts.typed.iter().map(crate::readout_http::row_of).collect();
                let previous = self.previous.lock().ok().and_then(|mut p| p.take());
                let earlier = previous.as_deref().and_then(|p| Some((p, p.kept.get()?.as_ref()?)));
                let kept = crate::format_host::annotate_readouts_with(event, self, earlier, &mut rows);
                let _ = self.kept.set(kept);
                Arc::new(rows)
            })
            .await
            .clone()
    }

    /// The card reads as a grid lists them — `list` applied to [`read_rows`](Snapshot::read_rows),
    /// once per snapshot rather than once per request.
    pub async fn listed_rows(&self, event: &Event, list: fn(&[Value]) -> Vec<Value>) -> Arc<Vec<Value>> {
        self.listed_rows
            .get_or_init(|| async { Arc::new(list(&self.read_rows(event).await)) })
            .await
            .clone()
    }

    /// When each card read was last written, by id, from its change log — for the newest-first
    /// list. Keys only.
    pub async fn newest_reads(&self, services: &Services, event: &Event) -> ApiResult<Arc<HashMap<String, String>>> {
        let ns = crate::readout::SiReadoutStore::namespace(&event.slug);
        let newest = self
            .newest_reads
            .get_or_try_init(|| async {
                let keys = services.events.core().keys_by_prefix(&ns, CHANGE_LOG).await?;
                Ok::<_, anyhow::Error>(Arc::new(crate::grid_query::newest_by_document(keys)))
            })
            .await?;
        Ok(newest.clone())
    }

    /// A read-only function's answer to `input`, worked out once per snapshot.
    pub fn answer(&self, function: &str, input: &Value, work: impl FnOnce() -> ApiResult<Value>) -> ApiResult<Value> {
        let key = (function.to_owned(), input.to_string());
        if let Some(known) = self.answers.lock().ok().and_then(|a| a.get(&key).cloned()) {
            return Ok(known);
        }
        let answer = work()?;
        if let Ok(mut answers) = self.answers.lock() {
            answers.insert(key, answer.clone());
        }
        Ok(answer)
    }
}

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

/// Every collection read, by namespace, with the length of its change log when it was read.
fn collections() -> &'static Cache<(usize, Arc<Vec<Value>>)> {
    static CACHE: OnceLock<Cache<(usize, Arc<Vec<Value>>)>> = OnceLock::new();
    CACHE.get_or_init(|| Cache::new(KEEP * 16))
}

/// Every event's card reads, by namespace, likewise.
fn reads() -> &'static Cache<(usize, Arc<Reads>)> {
    static CACHE: OnceLock<Cache<(usize, Arc<Reads>)>> = OnceLock::new();
    CACHE.get_or_init(|| Cache::new(KEEP))
}

/// An event's card reads, as the host keeps them and as a format reads them.
pub struct Reads {
    pub typed: Vec<crate::readout::SiReadout>,
    pub values: Vec<Value>,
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
    if let Some((held, docs)) = current.as_ref()
        && *held >= revision
    {
        return Ok((*held, docs.clone()));
    }
    let docs: Vec<Value> = services
        .events
        .core()
        .get_by_prefix::<Value>(ns, "", "$")
        .await?
        .into_iter()
        .map(|(_, v)| v)
        .collect();
    let docs = Arc::new(docs);
    *current = Some((revision, docs.clone()));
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
    if let Some((held, reads)) = current.as_ref()
        && *held >= revision
    {
        return Ok((*held, reads.clone()));
    }
    let typed = services.readouts.list(&event.slug).await?;
    // What a round reads: a start or finish given by hand in place of the card's.
    let values = typed.iter().map(|r| serde_json::to_value(r.as_run()).unwrap_or(Value::Null)).collect();
    let loaded = Arc::new(Reads { typed, values });
    *current = Some((revision, loaded.clone()));
    Ok((revision, loaded))
}

/// The fields of the event a format's answers depend on, as one comparable string.
fn event_key(event: &Event) -> String {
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
    let counts = services.events.core().count_many(&wanted).await?;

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

    let slot = snapshots().slot(&format!("{}:{}", event.id, format.id()));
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
    if let Some(held) = previous.as_ref()
        && let Ok(mut before) = held.previous.lock()
    {
        before.take();
    }
    let snapshot = Arc::new(Snapshot {
        revision,
        event_key,
        data,
        readouts,
        read_rows: Default::default(),
        listed_rows: Default::default(),
        kept: Default::default(),
        previous: Mutex::new(previous),
        newest_reads: Default::default(),
        answers: Default::default(),
    });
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
        let punches = snapshot.readouts.values[0]["punches"].as_array().unwrap().clone();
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
        *collections().slot(&ns).current.lock().await = Some((usize::MAX, marked.clone()));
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
                .unwrap();
        }
        assert_eq!(runs, 1);
    }
}

#[cfg(all(test, feature = "local"))]
mod bench {
    use super::*;
    use std::time::Instant;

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
        let template = of(&services, &event, format).await.unwrap().readouts.typed[0].clone();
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
