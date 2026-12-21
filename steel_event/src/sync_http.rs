//! One request that brings a browser's copy of an event up to date.
//!
//! The operating screens used to each poll what they showed — every collection, the card reads,
//! the event, its stages, its readiness — on a shared clock, whole, changed or not: at Salgó
//! Kupa 2026 that was 77,605 requests in the busiest hour from five people. This replaces it
//! with one: the client says how far it has got in each collection, and the answer is what
//! changed since, plus the small things that only change with the data.
//!
//! **A cursor is a change log's size and the newest commit time seen.** Every tracked write
//! appends to its namespace's log (`snapshot.rs`), so a size that has not moved is "nothing
//! changed" and costs one count. When it has moved, the log's keys — `_change:{doc}:{ts}:{seq}`,
//! keys only — name the documents written since that time, and their current state comes from
//! the per-process copy `snapshot::collection` already keeps. A small overlap absorbs replicas'
//! clocks disagreeing; a log that grew by more than the entries found (a backdated write)
//! answers with the whole collection, so a cursor can be early but never skip anything.
//! `docs/SYNC.md`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::EVENTS_PATH;
use crate::auth::AuthUser;
use crate::events_http::authorize;
use crate::http_error::{ApiError, ApiResult};
use crate::services::Services;

/// The collection name the card reads travel under.
pub const READOUTS: &str = "@readouts";
/// How far before the cursor's time a change is still sent: replicas' clocks are not one clock.
#[cfg(not(test))]
const OVERLAP_SECONDS: i64 = 5;
/// None in tests, which write faster than any overlap and would see every write as recent.
#[cfg(test)]
const OVERLAP_SECONDS: i64 = 0;
const CHANGE_LOG: &str = "_change:";

/// How far a client has got in one collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    /// The change log's size when it was last answered.
    pub n: usize,
    /// The newest commit time in it then, RFC3339 with nanoseconds.
    #[serde(default)]
    pub at: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct SyncRequest {
    /// Collection (or [`READOUTS`]) → cursor. A collection not named is sent whole.
    #[serde(default)]
    pub cursors: BTreeMap<String, Cursor>,
    /// The tag of the event summary and stage list the client holds; a different one sends them.
    #[serde(default)]
    pub event_tag: Option<String>,
    /// The tag of who runs the race as the client last heard it; a different one sends the
    /// state itself (`master`), saving the request the page made for it after every move.
    #[serde(default)]
    pub master_tag: Option<String>,
}

fn shared<S: serde::Serializer>(docs: &Option<Docs>, s: S) -> Result<S::Ok, S::Error> {
    match docs {
        Some(Docs::Plain(docs)) => docs.as_slice().serialize(s),
        // Straight from the typed reads to the response: no tree of every punch in between.
        Some(Docs::Reads(reads)) => s.collect_seq(reads.typed.iter().map(|read| read.as_run())),
        None => s.serialize_none(),
    }
}

/// Every document of a collection, shared with whoever else is being sent it.
#[derive(Clone)]
pub enum Docs {
    Plain(Arc<Vec<Value>>),
    /// The card reads, sent as a page holds them ([`crate::snapshot::as_a_browser_has_it`]).
    Reads(Arc<crate::snapshot::Reads>),
}

impl std::fmt::Debug for Docs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} documents", self.len())
    }
}

impl Docs {
    /// How many documents.
    pub fn len(&self) -> usize {
        match self {
            Docs::Plain(docs) => docs.len(),
            Docs::Reads(reads) => reads.typed.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The documents as JSON values, made for the asking — for a test, or a small collection.
    pub fn to_values(&self) -> Vec<Value> {
        match self {
            Docs::Plain(docs) => docs.to_vec(),
            Docs::Reads(reads) => reads.typed.iter().map(|read| crate::snapshot::as_a_browser_has_it(read)).collect(),
        }
    }
}

/// What changed in one collection.
#[derive(Debug, Default, Serialize)]
pub struct CollectionChange {
    pub cursor: Cursor,
    /// Every document, replacing what the client holds.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "shared")]
    pub full: Option<Docs>,
    /// Documents written since the cursor, whole.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub upserts: Vec<Value>,
    /// Ids no longer there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deletes: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct SyncResponse {
    /// Only the collections that changed, or were not asked about yet.
    pub collections: BTreeMap<String, CollectionChange>,
    /// The tag of what follows; sent every time.
    pub event_tag: String,
    /// The formats' sources this server runs (`steel_formats::SOURCES_HASH`). A browser computes
    /// with its own copy only when that copy's is the same.
    pub formats: &'static str,
    /// The event's summary and its formats as it has them, when the tag moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<crate::api::EventSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugins: Option<Vec<crate::format_host::FormatSummary>>,
    /// Fingerprints of what the page asks for on its own route — who runs the race (`master`),
    /// the job queue (`jobs`) — so it asks only when one moved, rather than on a timer.
    /// Who runs the race, when its tag moved from the one asked with (`master_tag`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master: Option<Value>,
    pub tags: BTreeMap<&'static str, String>,
    /// The readiness checks, whenever anything changed (or the event did).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Vec<crate::readiness::ReadinessItem>>,
}

/// Mount **before** [`attach_auth`](crate::http::attach_auth), like the others.
pub fn attach_sync(router: Router, services: Arc<Services>) -> Router {
    let routes = Router::new()
        .route(&format!("{EVENTS_PATH}/{{eid}}/sync"), post(sync))
        .with_state(services);
    router.merge(routes)
}

/// `POST {EVENTS_PATH}/{eid}/sync` — what changed since the client's cursors.
async fn sync(
    State(services): State<Arc<Services>>,
    AuthUser(claims): AuthUser,
    Path(eid): Path<String>,
    Json(body): Json<SyncRequest>,
) -> ApiResult<Json<SyncResponse>> {
    let (event, role) = authorize(&services, &eid, &claims).await?;
    let mut out = SyncResponse { formats: steel_formats::SOURCES_HASH, ..Default::default() };

    // Every collection of the event's format the caller may read, and the card reads.
    let mut wanted: Vec<(String, String)> = Vec::new();
    if let Some(format) = crate::format_host::of_event(&event) {
        for spec in format.collections() {
            if spec.read.satisfied_by(role) {
                wanted.push((spec.name.clone(), crate::format_host::data_namespace(&event.slug, format.id(), &spec.name)));
            }
        }
    }
    wanted.push((READOUTS.to_owned(), crate::readout::SiReadoutStore::namespace(&event.slug)));

    // Every log counted in one storage call: a page asks about twenty of them each time, and
    // on most of them nothing has moved.
    let logs: Vec<(&str, &str)> = wanted.iter().map(|(_, ns)| (ns.as_str(), CHANGE_LOG)).collect();
    let sizes = services.events.core().count_many(&logs).await.map_err(ApiError::Internal)?;
    // **What is worked out comes first, the documents last.** Working out can wait — for the
    // race's answers to be made, on a server that is behind — and a sync that had already
    // taken its copy of the card reads held on to it for as long: with every organiser's page
    // doing so through a mass finish, two dozen copies of the race at once.
    let mut summary = crate::events_http::summarise(event.clone(), role);
    summary.as_super_admin = crate::events_http::reached_only_as_admin(&services, &event, &claims).await?;
    // **What the race's state decides is worked out once for that state**, not once a sync:
    // the formats as this event has them and the readiness checks read the event and its
    // collections and nothing else, and every organiser's page asks after every change —
    // the checks alone were a dozen questions of the store each time.
    //
    // Held while it is worked out: after a change every organiser's page syncs in the same
    // instant, and without the wait each of them found nothing kept and worked it out for
    // itself — which is to say the keeping kept nothing.
    let state = format!("{}|{role:?}|{sizes:?}", crate::snapshot::event_key(&event));
    let slot = {
        let mut held = worked_out().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if held.len() >= 64 && !held.contains_key(&event.id) {
            held.clear();
        }
        held.entry(event.id.clone()).or_default().clone()
    };
    let worked = {
        let mut held = slot.lock().await;
        match held.as_ref().filter(|w| w.state == state) {
            Some(worked) => worked.clone(),
            None => {
                let worked = Arc::new(WorkedOut {
                    state,
                    plugins: crate::plugin_http::event_plugins(&services, &event).await?,
                    readiness: crate::readiness::evaluate(&services, &event, role).await?,
                });
                *held = Some(worked.clone());
                worked
            }
        }
    };
    // Side by side: a page opening asks for every collection whole, and one after another
    // was twenty waits on the store in a row — two seconds for the first organiser of a
    // morning. Each is its own namespace and its own slot, so nothing is shared between them.
    let deltas = futures_util::future::try_join_all(wanted.iter().zip(&sizes).map(|((name, ns), size)| {
        let reads = (name == READOUTS).then_some(&event);
        delta(&services, ns, reads, body.cursors.get(name), *size)
    }))
    .await?;
    for ((name, _), change) in wanted.iter().zip(deltas) {
        if let Some(change) = change {
            out.collections.insert(name.clone(), change);
        }
    }

    out.event_tag = tag(&(&summary, &worked.plugins));
    let event_moved = body.event_tag.as_deref() != Some(out.event_tag.as_str());
    if event_moved {
        out.event = Some(summary);
        out.plugins = Some(worked.plugins.clone());
    }
    let lease = services.master.live(&event.slug).await?;
    let master = crate::master_http::master_state(&services, &event, lease).await?;
    let master_tag = tag(&master);
    if body.master_tag.as_deref() != Some(master_tag.as_str()) {
        out.master = Some(serde_json::to_value(&master).map_err(|e| ApiError::Internal(e.into()))?);
    }
    out.tags.insert("master", master_tag);
    let jobs: Vec<_> = services.jobs.list(&event.slug).await?.into_iter().map(crate::jobs_http::for_the_browser).collect();
    out.tags.insert("jobs", tag(&jobs));
    if event_moved || !out.collections.is_empty() {
        out.readiness = Some(worked.readiness.clone());
    }
    Ok(Json(out))
}

/// What one state of a race decides, for one role: see `sync`.
struct WorkedOut {
    state: String,
    plugins: Vec<crate::format_host::FormatSummary>,
    readiness: Vec<crate::readiness::ReadinessItem>,
}

/// The last state worked out for each race, by its id. One a race: a different role or a
/// change replaces it, which on a race morning is the change every organiser then shares.
fn worked_out() -> &'static std::sync::Mutex<std::collections::HashMap<String, WorkedSlot>> {
    static HELD: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, WorkedSlot>>> = std::sync::OnceLock::new();
    HELD.get_or_init(Default::default)
}

type WorkedSlot = Arc<tokio::sync::Mutex<Option<Arc<WorkedOut>>>>;

/// A short fingerprint of a value's JSON.
fn tag<T: Serialize>(value: &T) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(value).unwrap_or_default().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// What changed in one namespace since `cursor`, or `None` when nothing did.
/// `event` is given for the card reads, which come typed.
async fn delta(
    services: &Services,
    ns: &str,
    event: Option<&crate::event::Event>,
    cursor: Option<&Cursor>,
    size: usize,
) -> ApiResult<Option<CollectionChange>> {
    let core = services.events.core();
    if cursor.is_some_and(|c| c.n == size) {
        return Ok(None);
    }
    // The card reads as a page holds them — the run, from the typed read — not as stored, and
    // not as the server holds them for its own formats (packed).
    let docs = match event {
        Some(event) => Docs::Reads(crate::snapshot::reads_of(services, event).await.map_err(ApiError::Internal)?.1),
        None => Docs::Plain(crate::snapshot::collection(services, ns).await.map_err(ApiError::Internal)?.1),
    };
    // Newest first through the namespace's time index, back to the cursor and no further —
    // not the whole log, which for the card reads grows by one every few seconds all day.
    core.ensure_time_index(ns).await.map_err(ApiError::Internal)?;
    // The newest page of the index, read once for a state of the log and shared: after a
    // change every organiser's page asks what moved, and each read the same entries.
    let latest = newest_page(core, ns, size).await?;
    let newest = latest
        .first()
        .and_then(|(_, summary)| summary.get("ts").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    let next = Cursor { n: size, at: newest };

    let whole = || CollectionChange { cursor: next.clone(), full: Some(docs.clone()), ..Default::default() };
    let Some(cursor) = cursor.filter(|c| c.n < size && !c.at.is_empty()) else {
        return Ok(Some(whole()));
    };
    let from = earlier(&cursor.at, OVERLAP_SECONDS);
    let mut since: Vec<(String, String)> = Vec::new();
    let mut before: Option<String> = None;
    'pages: loop {
        let page = match &before {
            None => latest.clone(),
            Some(before) => Arc::new(core.newest_changes(ns, Some(before), SINCE_PAGE).await.map_err(ApiError::Internal)?),
        };
        let full = page.len() == SINCE_PAGE;
        for (key, summary) in page.iter() {
            let (Some(doc), Some(ts)) = (
                summary.get("target").and_then(Value::as_str),
                summary.get("ts").and_then(Value::as_str),
            ) else {
                continue;
            };
            if ts < from.as_str() {
                break 'pages;
            }
            since.push((doc.to_owned(), ts.to_owned()));
            before = Some(key.clone());
        }
        if !full {
            break;
        }
    }
    // Fewer entries than the log grew by: one was written with an older time than ours. The
    // whole collection is the only answer that cannot miss it.
    if since.len() < size - cursor.n {
        return Ok(Some(whole()));
    }
    let changed: HashSet<&str> = since.iter().map(|(doc, _)| doc.as_str()).collect();
    // **Many at once is the whole collection.** The whole is shared between everybody being
    // sent it and written straight out; changed documents are made one by one for each
    // asker. After thousands arrive together — a tent's push, an import — every open page
    // asked for those thousands, each its own copy: over a gigabyte for a moment, with
    // fifteen pages open on a large race.
    if changed.len() > UPSERTS_AT_MOST {
        return Ok(Some(whole()));
    }
    let mut upserts = Vec::new();
    let mut present = HashSet::new();
    match &docs {
        Docs::Plain(docs) => {
            for doc in docs.iter() {
                let id = doc.get("id").and_then(Value::as_str).unwrap_or_default();
                if changed.contains(id) {
                    present.insert(id.to_owned());
                    upserts.push(doc.clone());
                }
            }
        }
        Docs::Reads(reads) => {
            for read in reads.typed.iter().filter(|read| changed.contains(read.id.as_str())) {
                present.insert(read.id.clone());
                upserts.push(crate::snapshot::as_a_browser_has_it(read));
            }
        }
    }
    let deletes = changed.iter().filter(|id| !present.contains(**id)).map(|id| (*id).to_owned()).collect();
    Ok(Some(CollectionChange { cursor: next, full: None, upserts, deletes }))
}

type Page = Arc<Vec<(String, Value)>>;

/// The newest [`SINCE_PAGE`] entries of a namespace's time index, kept for the log's size.
async fn newest_page(core: &steel_core::Core, ns: &str, size: usize) -> ApiResult<Page> {
    static PAGES: std::sync::OnceLock<std::sync::Mutex<HashMap<String, (usize, Page)>>> = std::sync::OnceLock::new();
    let pages = PAGES.get_or_init(Default::default);
    if let Some(page) = pages.lock().ok().and_then(|held| held.get(ns).filter(|(at, _)| *at == size).map(|(_, page)| page.clone())) {
        return Ok(page);
    }
    let page: Page = Arc::new(core.newest_changes(ns, None, SINCE_PAGE).await.map_err(ApiError::Internal)?);
    if let Ok(mut held) = pages.lock() {
        // Bounded by forgetting: a deployment's namespaces come and go with its races.
        if held.len() >= 4_096 {
            held.clear();
        }
        held.insert(ns.to_owned(), (size, page.clone()));
    }
    Ok(page)
}

/// More changed documents than this are sent as the whole collection.
const UPSERTS_AT_MOST: usize = 1_000;

/// How many changes one step back through the time index reads.
const SINCE_PAGE: usize = 256;


/// An RFC3339 time `seconds` earlier, in the same fixed-width form; the original if unreadable.
fn earlier(ts: &str, seconds: i64) -> String {
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|t| {
            (t.with_timezone(&chrono::Utc) - chrono::Duration::seconds(seconds))
                .to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
        })
        .unwrap_or_else(|_| ts.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser builds a slip's row from a read as JSON (`steel_formats_wasm::row_of`); it
    /// must be the row this server builds from the same read, with and without the optional
    /// fields.
    #[test]
    fn a_read_row_here_is_the_servers() {
        use crate::readout::{ReadoutPunch, SiReadout};
        let mut read = SiReadout::new(
            Some("8123456".into()),
            vec![
                ReadoutPunch { timestamp: 36000, control: "START".into() },
                ReadoutPunch { timestamp: 36100, control: "31".into() },
                ReadoutPunch { timestamp: 36900, control: "FINISH".into() },
            ],
        );
        let bare = serde_json::to_value(&read).unwrap();
        assert_eq!(steel_formats_wasm::row_of(&bare), crate::readout_http::row_of(&read));
        read.stage_id = Some("s1".into());
        read.competitor_id = Some("c1".into());
        read.in_results = Some(true);
        read.read_at = Some("2026-11-22T10:15:00Z".into());
        let full = serde_json::to_value(&read).unwrap();
        assert_eq!(steel_formats_wasm::row_of(&full), crate::readout_http::row_of(&read));
        // A start given by hand: both put it in place of the card's, and say it was.
        read.added_punches = vec![ReadoutPunch { timestamp: 35990, control: "START".into() }];
        let hand = serde_json::to_value(&read).unwrap();
        let row = crate::readout_http::row_of(&read);
        assert_eq!(steel_formats_wasm::row_of(&hand), row);
        assert_eq!(row["started_at"], 35990);
    }

    #[test]
    fn a_cursor_reaches_back_by_the_overlap() {
        assert_eq!(earlier("2026-11-24T20:50:43.980123456Z", 5), "2026-11-24T20:50:38.980123456Z");
    }
}
