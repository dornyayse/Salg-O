//! A race archived out of Redis into blob storage, and brought back — `docs/ARCHIVING.md`.
//!
//! Three days after anybody holding a role on a race last touched it, every key of it goes, whole,
//! into one gzipped file; the event document stays, marked, so it is still listed, its address
//! still works and its access is still decided. Its results are answered from the file. The next
//! request from somebody holding a role brings it back — a second or two, once.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use axum::body::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use steel_core::RawValue;

use crate::audit::Actor;
use crate::event::Event;
use crate::http_error::{ApiError, ApiResult};
use crate::org_files::FileStore;
use crate::services::Services;

pub use crate::event::Archived;

/// Days nobody holding a role touched a race before it is archived (`STEEL_ARCHIVE_IDLE_DAYS`).
pub const IDLE_DAYS: i64 = 3;
const FILE_VERSION: u32 = 1;
/// How many archived races' contents one process keeps in memory for reading.
const KEEP_OPEN: usize = 16;
/// How long a race is frozen before it is copied: every replica re-reads the marks within
/// [`REFRESH`], so after this nobody anywhere is still writing to it.
#[cfg(not(test))]
const FREEZE: Duration = Duration::from_secs(20);
#[cfg(test)]
const FREEZE: Duration = Duration::ZERO;
/// How long a holder may keep a race's lock before a waiting request takes it over — longer than
/// an archive takes with its freeze and a large race's copy.
const LOCK_STALE: Duration = Duration::from_secs(180);

/// The first line of an archive file.
#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    v: u32,
    event_id: String,
    slug: String,
    keys: usize,
    steel: String,
}

/// One key on a line of its own.
#[derive(Debug, Serialize, Deserialize)]
struct Line {
    k: String,
    #[serde(flatten)]
    value: RawValue,
}

// ---- where the files go ----------------------------------------------------------------

static STORE: OnceLock<FileStore> = OnceLock::new();

/// The archive store, from the environment: the files account's `STEEL_ARCHIVE_AZURE_CONTAINER`
/// (default `archive`) on the deployment, `STEEL_ARCHIVE_DIR` — or an `archive` folder beside
/// `STEEL_FILES_DIR` — elsewhere.
pub fn store_from_env() -> Option<FileStore> {
    if let Ok(account) = std::env::var("STEEL_FILES_AZURE_ACCOUNT")
        && !account.trim().is_empty()
    {
        let container = std::env::var("STEEL_ARCHIVE_AZURE_CONTAINER").unwrap_or_else(|_| "archive".into());
        return Some(FileStore::Azure(Arc::new(crate::org_files::AzureBlob::new(account.trim(), container.trim()))));
    }
    if let Ok(dir) = std::env::var("STEEL_ARCHIVE_DIR")
        && !dir.trim().is_empty()
    {
        return Some(FileStore::Dir(dir.into()));
    }
    std::env::var("STEEL_FILES_DIR")
        .ok()
        .filter(|d| !d.trim().is_empty())
        .map(|d| FileStore::Dir(std::path::Path::new(&d).join("archive")))
}

/// Sets the store this process archives into and reads from. Once; later calls are ignored.
pub fn install(store: FileStore) {
    let _ = STORE.set(store);
}

/// The archive store every test in this process shares — set once, as the real one is — and
/// its folder, so a test can look at the files.
#[cfg(test)]
pub(crate) fn test_store() -> std::path::PathBuf {
    static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    let dir = DIR.get_or_init(|| tempfile::tempdir().unwrap().keep()).clone();
    install(FileStore::Dir(dir.clone()));
    dir
}

pub(crate) fn store() -> Result<&'static FileStore> {
    STORE.get().context("no archive store on this server")
}

/// Whether this server archives at all — steel_online with a store.
pub(crate) fn enabled() -> bool {
    STORE.get().is_some()
}

// ---- which races are archived, in memory -----------------------------------------------

/// Where a race stands, as the marks say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Frozen while it is copied: reads answer, writes wait.
    Archiving,
    /// In the file.
    Archived,
}

fn phases() -> &'static RwLock<HashMap<String, Phase>> {
    static PHASES: OnceLock<RwLock<HashMap<String, Phase>>> = OnceLock::new();
    PHASES.get_or_init(Default::default)
}

/// What this process believes of `id` — the gate's cheap first question.
pub fn believed(id: &str) -> Option<Phase> {
    phases().read().ok().and_then(|p| p.get(id).copied())
}

fn note(id: &str, phase: Option<Phase>) {
    if let Ok(mut held) = phases().write() {
        match phase {
            Some(phase) => held.insert(id.to_owned(), phase),
            None => held.remove(id),
        };
    }
}

/// One small key per race being archived or archived, which every replica re-reads every
/// [`REFRESH`] — so a freeze on one replica holds on the others before anything is copied.
const MARKS: &str = "archived_events";
/// One counter per race that was ever archived or binned: [`locked`].
pub(crate) const LOCKS: &str = "archive_locks";
/// How often a replica re-reads [`MARKS`] — as `admin_grants::REFRESH`.
const REFRESH: Duration = Duration::from_secs(15);

#[derive(Debug, Serialize, Deserialize)]
struct Mark {
    #[serde(default = "archived_phase")]
    phase: Phase,
    #[serde(default)]
    at: String,
}

fn archived_phase() -> Phase {
    Phase::Archived
}

pub(crate) async fn mark(services: &Services, id: &str, phase: Option<Phase>) -> Result<()> {
    let core = services.events.core();
    match phase {
        Some(phase) => core.set_untracked(MARKS, id, &Mark { phase, at: steel_core::now_ts() }).await?,
        None => core.delete_untracked(MARKS, id).await?,
    }
    note(id, phase);
    Ok(())
}

/// Which races are archived: the marks, and with `documents` every event document as well (at
/// start-up and on each sweep, which also mends a mark lost to a crash).
pub async fn refresh(services: &Services, documents: bool) -> Result<()> {
    let core = services.events.core();
    let mut held: HashMap<String, Phase> =
        core.get_by_prefix::<Mark>(MARKS, "", "$").await?.into_iter().map(|(id, m)| (id, m.phase)).collect();
    if documents {
        for event in services.events.list().await? {
            if event.archived.is_some() && held.get(&event.id) != Some(&Phase::Archived) {
                core.set_untracked(MARKS, &event.id, &Mark { phase: Phase::Archived, at: steel_core::now_ts() }).await?;
                held.insert(event.id, Phase::Archived);
            }
        }
        // A freeze left by a process that stopped mid-copy is lifted: the race is still whole.
        let stale: Vec<String> = held.iter().filter(|(_, p)| **p == Phase::Archiving).map(|(id, _)| id.clone()).collect();
        for id in stale {
            let still: Option<Mark> = core.get(MARKS, &id).await?;
            let since = still.and_then(|m| chrono::DateTime::parse_from_rfc3339(&m.at).ok());
            if since.is_some_and(|t| chrono::Utc::now() - t.with_timezone(&chrono::Utc) > chrono::Duration::minutes(10)) {
                core.delete_untracked(MARKS, &id).await?;
                held.remove(&id);
            }
        }
    }
    if let Ok(mut phases) = phases().write() {
        *phases = held;
    }
    Ok(())
}

// ---- the file --------------------------------------------------------------------------

/// Every key of a race starts with this: its hash tag is `{slug:namespace}`.
pub(crate) fn prefix(slug: &str) -> String {
    format!("{{{slug}:")
}

fn encode(event: &Event, entries: &[(String, RawValue)]) -> Result<Vec<u8>> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let manifest = Manifest {
        v: FILE_VERSION,
        event_id: event.id.clone(),
        slug: event.slug.clone(),
        keys: entries.len(),
        steel: env!("CARGO_PKG_VERSION").to_owned(),
    };
    serde_json::to_writer(&mut gz, &manifest)?;
    gz.write_all(b"\n")?;
    for (k, value) in entries {
        serde_json::to_writer(&mut gz, &Line { k: k.clone(), value: value.clone() })?;
        gz.write_all(b"\n")?;
    }
    Ok(gz.finish()?)
}

fn decode(bytes: &[u8]) -> Result<(String, Vec<(String, RawValue)>)> {
    let reader = std::io::BufReader::new(flate2::read::GzDecoder::new(bytes));
    let mut lines = reader.lines();
    let manifest: Manifest = serde_json::from_str(&lines.next().context("an empty archive")??)?;
    if manifest.v != FILE_VERSION {
        bail!("archive version {} is not one this server reads", manifest.v);
    }
    let mut entries = Vec::with_capacity(manifest.keys);
    for line in lines {
        let line: Line = serde_json::from_str(&line?)?;
        entries.push((line.k, line.value));
    }
    if entries.len() != manifest.keys {
        bail!("the archive says {} keys and holds {}", manifest.keys, entries.len());
    }
    Ok((manifest.event_id, entries))
}

/// Packing a 600-runner race is about two seconds of CPU: on a blocking thread, so the requests
/// beside it are not held up (`docs/ARCHIVING.md`, *How long it takes*).
async fn off_the_runtime<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await?
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>()
}

/// Copies every key of `event` into a file and proves the file holds them: written, read back,
/// hashed, parsed, compared. Deletes nothing. The keys copied are returned with the record.
pub(crate) async fn copy_out(services: &Services, event: &Event, by: &str) -> Result<(Archived, Vec<String>)> {
    let store = store()?;
    let entries = services.events.core().export_prefix(&prefix(&event.slug)).await?;
    if entries.is_empty() {
        bail!("nothing of this race is in the store");
    }
    let entries = Arc::new(entries);
    let bytes = off_the_runtime({
        let (event, entries) = (event.clone(), entries.clone());
        move || encode(&event, &entries)
    })
    .await?;
    let sha = sha256(&bytes);
    let at = chrono::Utc::now();
    // A name nobody else can arrive at: two replicas copying the same race in the same second
    // once wrote one file, and the one that stood down deleted it (`docs/HISTORY.md`).
    let blob = format!("{}/{}-{}.jsonl.gz", event.id, at.format("%Y%m%dT%H%M%SZ"), &uuid::Uuid::new_v4().simple().to_string()[..8]);
    let size = bytes.len();
    store.put(&blob, Bytes::from(bytes)).await?;

    // A copy that cannot be read back is not a copy.
    let back = store.get(&blob).await?;
    if sha256(&back) != sha {
        bail!("the archive read back is not the one written");
    }
    let (id, read) = off_the_runtime(move || decode(&back)).await?;
    if id != event.id || read != *entries {
        let _ = store.delete(&blob).await;
        bail!("the archive read back does not hold the race");
    }
    let keys = entries.iter().map(|(k, _)| k.clone()).collect();
    let record = Archived { at: at.to_rfc3339(), blob, sha256: sha, keys: entries.len(), bytes: size, by: by.to_owned() };
    Ok((record, keys))
}

/// Reads an archive back, checked against what was recorded of it.
async fn read_file(archived: &Archived) -> Result<Vec<(String, RawValue)>> {
    let bytes = store()?.get(&archived.blob).await?;
    if sha256(&bytes) != archived.sha256 {
        bail!("the archive of this race does not match what was recorded");
    }
    Ok(off_the_runtime(move || decode(&bytes)).await?.1)
}

/// Puts a race's keys back exactly as `archived` holds them, after removing whatever appeared
/// under it meanwhile — a listing leaves a key index behind, "indexed, and empty", which kept
/// would hide every document of that namespace the file brings back.
pub(crate) async fn put_back(services: &Services, slug: &str, archived: &Archived) -> Result<usize> {
    let entries = read_file(archived).await?;
    let core = services.events.core();
    let meanwhile: Vec<String> = core.export_prefix(&prefix(slug)).await?.into_iter().map(|(k, _)| k).collect();
    core.delete_keys(&meanwhile).await?;
    core.import_raw(&entries).await?;
    Ok(entries.len())
}

// ---- archiving and bringing back -------------------------------------------------------

/// When somebody holding a role last touched `id` (`crate::activity`), or the race's creation.
async fn last_touched(services: &Services, event: &Event) -> Option<chrono::DateTime<chrono::Utc>> {
    let touched = crate::activity::of(services.events.core_handle_ref(), &event.id).await.unwrap_or_default();
    let at = if touched.is_empty() { &event.created_at } else { &touched };
    chrono::DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&chrono::Utc))
}

/// Archives `event` — `docs/ARCHIVING.md`, *The order*: frozen, so nobody anywhere writes while
/// it is copied; given up if anybody touched it meanwhile; copied and proven; the document
/// marked; the keys removed.
///
/// Under the race's lock: every replica sweeps, and two archiving one race at once is what the
/// lock is for — the second finds it archived and stands down.
pub async fn archive(services: &Services, event: &Event, by: &str) -> Result<Event> {
    if event.archived.is_some() {
        return Ok(event.clone());
    }
    store()?;
    locked(services, &event.id, || async {
        let event = services.events.get(&event.id).await?.context("the race was deleted")?;
        if event.archived.is_some() {
            return Ok(event);
        }
        if services.master.live(&event.slug).await?.is_some() {
            bail!("a machine is running this race");
        }
        let frozen_at = chrono::Utc::now();
        mark(services, &event.id, Some(Phase::Archiving)).await?;
        let outcome = archive_frozen(services, &event, by, frozen_at).await;
        if outcome.is_err() {
            let _ = mark(services, &event.id, None).await;
        }
        outcome
    })
    .await
}

async fn archive_frozen(services: &Services, event: &Event, by: &str, frozen_at: chrono::DateTime<chrono::Utc>) -> Result<Event> {
    tokio::time::sleep(FREEZE).await;
    if last_touched(services, event).await.is_some_and(|t| t > frozen_at) {
        bail!("somebody opened it while it was being archived");
    }
    if services.master.live(&event.slug).await?.is_some() {
        bail!("a machine took it while it was being archived");
    }
    let (record, keys) = copy_out(services, event, by).await?;
    // Two replicas sweeping at once: the other may have marked it and begun deleting since this
    // one read it, and a copy taken after that would be part of the race. Marking always comes
    // before deleting, so the document says so — and this copy is dropped.
    let now = services.events.get(&event.id).await?.context("the race was deleted")?;
    if now.archived.is_some() {
        let _ = store()?.delete(&record.blob).await;
        return Ok(now);
    }
    let (size, count) = (record.bytes, keys.len());
    let mut marked = now;
    marked.archived = Some(record);
    let marked = services.events.put(marked, Actor::user(by).context("archive_event")).await?;
    mark(services, &event.id, Some(Phase::Archived)).await?;
    services.events.core().delete_keys(&keys).await?;
    tracing::info!(event = %event.slug, keys = count, bytes = size, "archived a race");
    Ok(marked)
}

/// Runs `work` holding `id`'s lock — one restore, copy into the bin or final deletion of a race at
/// a time, across every replica. The lock is a counter: whoever raises it to one holds it,
/// everybody else puts it back and waits. A holder that stopped is taken over after
/// [`LOCK_STALE`].
pub(crate) async fn locked<T, F>(services: &Services, id: &str, work: impl FnOnce() -> F) -> Result<T>
where
    F: std::future::Future<Output = Result<T>>,
{
    let core = services.events.core();
    let started = Instant::now();
    let mut took_over = false;
    loop {
        if core.get::<Value>(LOCKS, id).await?.is_none() {
            core.set_untracked(LOCKS, id, &serde_json::json!({ "n": 0 })).await?;
            // Two arriving at a race never locked before both make the counter, and the later making
            // would undo a count already taken: it is left to settle before anybody counts.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        match core.num_incr_untracked(LOCKS, id, "$.n", 1.0).await {
            Ok(Some(n)) if n <= 1.0 => break,
            Ok(Some(_)) => {
                let _ = core.num_incr_untracked(LOCKS, id, "$.n", -1.0).await;
            }
            _ => {}
        }
        if !took_over && started.elapsed() > LOCK_STALE {
            core.set_untracked(LOCKS, id, &serde_json::json!({ "n": 0 })).await?;
            took_over = true;
            continue;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let outcome = work().await;
    let _ = core.set_untracked(LOCKS, id, &serde_json::json!({ "n": 0 })).await;
    outcome
}

/// Brings an archived race back if it is archived, and answers it as it now stands. Under the
/// race's lock, so two requests arriving together restore it once: the second finds it back.
pub async fn ensure_live(services: &Services, event: &Event, by: &str) -> Result<Event> {
    if event.archived.is_none() {
        return Ok(event.clone());
    }
    locked(services, &event.id, || async {
        let current = services.events.get(&event.id).await?.context("the race was deleted")?;
        if current.archived.is_none() {
            return Ok(current);
        }
        bring_back(services, &current, by).await
    })
    .await
}

/// The restore itself, under the lock: every key back, the mark cleared, the file removed — the
/// race is whole in the store again, and the next archive writes a new one. The window starts
/// again from now.
pub(crate) async fn bring_back(services: &Services, event: &Event, by: &str) -> Result<Event> {
    let Some(archived) = event.archived.clone() else { return Ok(event.clone()) };
    let keys = put_back(services, &event.slug, &archived).await?;
    let mut back = event.clone();
    back.archived = None;
    back.returned_at = Some(chrono::Utc::now().to_rfc3339());
    let back = services.events.put(back, Actor::user(by).context("bring_back_event")).await?;
    mark(services, &event.id, None).await?;
    let _ = crate::activity::force_touch(services.events.core_handle_ref(), &event.id).await;
    if let Err(e) = store()?.delete(&archived.blob).await {
        tracing::warn!(event = %event.slug, "a race brought back left its file behind: {e:#}");
    }
    forget_open(&event.id);
    tracing::info!(event = %event.slug, keys, by, "brought a race back from the archive");
    Ok(back)
}

// ---- at the door: who brings a race back, and what an archived race still answers -------

tokio::task_local! {
    /// Set by [`gate`] for every request about one race: whether what it asks for is answered
    /// while the race is archived (`open_while_archived`).
    static OPEN_WHILE_ARCHIVED: bool;
}

/// Decides what a request may do with an archived race, once its caller is known — called by
/// `events_http::authorize` and `authorize_public`.
///
/// What the archive answers — the race itself, its page, its results ([`open_while_archived`]) —
/// is answered from it to everybody, its organisers included: reading a finished race's results
/// is not organising it. Anything else is organisers' work: somebody who *holds* a role (a member,
/// a club's grant, an administrator, a key acting as one — not a signed-in visitor of a public
/// race) brings it back and carries on; anybody else is told it is archived.
pub(crate) async fn admit(services: &Services, event: Event, holder: Option<&str>) -> ApiResult<Event> {
    if event.archived.is_none() || !organising() {
        return Ok(event);
    }
    if let Some(uid) = holder {
        match ensure_live(services, &event, uid).await {
            Ok(event) => return Ok(event),
            // Answered as archived, and the next request tries again.
            Err(e) => tracing::error!(event = %event.slug, "could not bring a race back from the archive: {e:#}"),
        }
    }
    Err(archived_conflict())
}

/// Whether this request is organisers' work rather than something the archive answers — what
/// brings a race back, and what keeps one out of the archive (`used`). A request that did not
/// come through [`gate`] — an internal call, a test's own router — counts as organising.
pub(crate) fn organising() -> bool {
    !OPEN_WHILE_ARCHIVED.try_with(|open| *open).unwrap_or(false)
}

fn archived_conflict() -> ApiError {
    ApiError::Conflict(serde_json::json!({
        "error": "this race is archived; an organiser opening it brings it back",
        "archived": true,
    }))
}

/// Notes that somebody holding a role used `id`, at most once an hour per process — what keeps a
/// race somebody is looking at, through a person, a key or a machine, out of the archive.
pub(crate) fn used(services: &Services, id: &str) {
    static SEEN: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let fresh = SEEN.get_or_init(Default::default).lock().map(|mut seen| {
        let stale = seen.get(id).is_none_or(|at| at.elapsed() > Duration::from_secs(3600));
        if stale {
            seen.insert(id.to_owned(), Instant::now());
        }
        stale
    });
    if fresh.unwrap_or(false) {
        let core = services.events.core_handle_ref().clone();
        let id = id.to_owned();
        tokio::spawn(async move {
            let _ = crate::activity::touch(&core, &id).await;
        });
    }
}

// ---- reading an archived race ----------------------------------------------------------

type Open = (Instant, Arc<Vec<(String, RawValue)>>, HashMap<String, Arc<crate::snapshot::Snapshot>>);

fn open_races() -> &'static Mutex<HashMap<String, Open>> {
    static OPEN: OnceLock<Mutex<HashMap<String, Open>>> = OnceLock::new();
    OPEN.get_or_init(Default::default)
}

fn forget_open(id: &str) {
    if let Ok(mut open) = open_races().lock() {
        open.retain(|k, _| !k.starts_with(&format!("{id}:")));
    }
}

/// What a format reads of an archived race — its collections and card reads — from the file,
/// kept in memory for the next ask. The same functions answer from it as from a live race, so
/// its results read exactly as they did.
pub async fn snapshot(
    event: &Event,
    format: &'static dyn steel_formats::Format,
) -> Result<Arc<crate::snapshot::Snapshot>> {
    let archived = event.archived.as_ref().context("not archived")?;
    let cache_key = format!("{}:{}", event.id, archived.sha256);
    if let Ok(mut open) = open_races().lock()
        && let Some((used, _, snapshots)) = open.get_mut(&cache_key)
        && let Some(snapshot) = snapshots.get(format.id())
    {
        *used = Instant::now();
        return Ok(snapshot.clone());
    }
    let held = open_races().lock().ok().and_then(|open| open.get(&cache_key).map(|(_, e, _)| e.clone()));
    let entries = match held {
        Some(entries) => entries,
        None => Arc::new(read_file(archived).await?),
    };

    let documents = |namespace: &str| -> Vec<Value> {
        let start = format!("{{{namespace}}}:");
        entries
            .iter()
            .filter(|(k, _)| k.strip_prefix(&start).is_some_and(|rest| !rest.starts_with('_')))
            .filter_map(|(_, value)| match value {
                RawValue::Json { v } => Some(v.clone()),
                RawValue::SortedSet { .. } => None,
            })
            .collect()
    };
    let mut data = steel_formats::Collections::new();
    for spec in format.collections() {
        let ns = crate::format_host::data_namespace(&event.slug, format.id(), &spec.name);
        data.insert_shared(spec.name.clone(), Arc::new(documents(&ns)));
    }
    let typed: Vec<crate::readout::SiReadout> = documents(&crate::readout::SiReadoutStore::namespace(&event.slug))
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect();
    let values = Arc::new(typed.iter().map(crate::snapshot::as_a_round_reads_it).collect::<Vec<_>>());
    let typed = typed.into_iter().map(Arc::new).collect();
    let snapshot = crate::snapshot::Snapshot::from_parts(event, data, Arc::new(crate::snapshot::Reads { typed, values, ..Default::default() }));

    if let Ok(mut open) = open_races().lock() {
        if open.len() >= KEEP_OPEN
            && !open.contains_key(&cache_key)
            && let Some(oldest) = open.iter().min_by_key(|(_, (used, _, _))| *used).map(|(k, _)| k.clone())
        {
            open.remove(&oldest);
        }
        let entry = open.entry(cache_key).or_insert_with(|| (Instant::now(), entries.clone(), HashMap::new()));
        entry.0 = Instant::now();
        entry.2.insert(format.id().to_owned(), snapshot.clone());
    }
    Ok(snapshot)
}

// ---- when races go -----------------------------------------------------------------------

fn idle_days() -> i64 {
    std::env::var("STEEL_ARCHIVE_IDLE_DAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(IDLE_DAYS)
}

/// Whether `event`, last touched at `touched`, is due for the archive at `now`: nobody holding a
/// role has touched it for [`idle_days`], and it is not a demo (demos delete themselves), a
/// machine's own race, or archived already. A machine running it is checked when it is archived.
pub fn due(event: &Event, touched: Option<chrono::DateTime<chrono::Utc>>, now: chrono::DateTime<chrono::Utc>) -> bool {
    if event.archived.is_some() || event.demo || event.local_only {
        return false;
    }
    touched.is_some_and(|t| now >= t + chrono::Duration::days(idle_days()))
}

/// One pass: every race due goes, a few at a time. Says how many went.
pub async fn sweep(services: &Services) -> Result<usize> {
    const AT_MOST: usize = 20;
    let now = chrono::Utc::now();
    let touched = crate::activity::all(services.events.core_handle_ref()).await?;
    let mut done = 0;
    for event in services.events.list().await? {
        if done >= AT_MOST {
            break;
        }
        let at = touched.get(&event.id).map_or(event.created_at.as_str(), String::as_str);
        let at = chrono::DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&chrono::Utc));
        if !due(&event, at, now) {
            continue;
        }
        match archive(services, &event, "system").await {
            Ok(_) => done += 1,
            Err(e) => tracing::warn!(event = %event.slug, "did not archive a race: {e:#}"),
        }
    }
    Ok(done)
}

/// Starts archiving on this server: the store, which races are archived, an hourly sweep, and
/// the bin's (`crate::bin`). steel_online alone — a machine's database is its own.
pub fn start(services: Arc<Services>, store: FileStore) {
    install(store);
    let marks = services.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(REFRESH);
        tick.tick().await;
        loop {
            tick.tick().await;
            if let Err(e) = refresh(&marks, false).await {
                tracing::warn!("could not read which races are archived: {e:#}");
            }
        }
    });
    tokio::spawn(async move {
        match crate::bin::adopt_orphans(&services).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(races = n, "races deleted before the bin, put in it"),
            Err(e) => tracing::warn!("could not take in races deleted before the bin: {e:#}"),
        }
        let mut tick = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tick.tick().await;
            if let Err(e) = refresh(&services, true).await {
                tracing::warn!("could not read which races are archived: {e:#}");
            }
            match sweep(&services).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(archived = n, "archived races nobody touched for {} days", idle_days()),
                Err(e) => tracing::warn!("the archive sweep failed: {e:#}"),
            }
            match crate::bin::sweep(&services).await {
                Ok(0) => {}
                Ok(n) => tracing::info!(deleted = n, "deleted races out of the bin for good"),
                Err(e) => tracing::warn!("the bin's sweep failed: {e:#}"),
            }
        }
    });
}

// ---- the routes, and the gate ------------------------------------------------------------

/// `POST {EVENTS_PATH}/{id}/archive` — archive it now (an administrator), and
/// `POST {EVENTS_PATH}/{id}/archive/return` — bring it back. steel_online only, beside [`start`].
pub fn attach(router: axum::Router, services: Arc<Services>) -> axum::Router {
    use axum::routing::post;
    router.merge(
        axum::Router::new()
            .route(&format!("{}/{{id}}/archive", crate::api::EVENTS_PATH), post(archive_now))
            .route(&format!("{}/{{id}}/archive/return", crate::api::EVENTS_PATH), post(bring_back_now))
            .with_state(services),
    )
}

async fn archive_now(
    axum::extract::State(services): axum::extract::State<Arc<Services>>,
    crate::auth::AuthUser(claims): crate::auth::AuthUser,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> ApiResult<axum::Json<crate::api::EventSummary>> {
    let (event, role) = crate::events_http::authorize_as_it_is(&services, &id, &claims).await?;
    if !services.super_admins.contains(&claims) {
        return Err(ApiError::Forbidden);
    }
    let event = archive(&services, &event, &claims.sub)
        .await
        .map_err(|e| ApiError::Conflict(serde_json::json!({ "error": format!("{e:#}") })))?;
    Ok(axum::Json(crate::events_http::summarise(event, role)))
}

/// Brought back by [`admit`] on the way in, as every request from somebody holding a role is.
async fn bring_back_now(
    axum::extract::State(services): axum::extract::State<Arc<Services>>,
    crate::auth::AuthUser(claims): crate::auth::AuthUser,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> ApiResult<axum::Json<crate::api::EventSummary>> {
    let (event, role) = crate::events_http::authorize(&services, &id, &claims).await?;
    Ok(axum::Json(crate::events_http::summarise(event, role)))
}

fn is_read(method: &axum::http::Method) -> bool {
    use axum::http::Method;
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// What somebody who holds no role may still ask of an archived race, by the path after
/// `{EVENTS_PATH}/{id}`.
///
/// Reads, except those of the data that is now in the file — a collection, the card reads, the
/// history, an export, the sync's logs — which would answer *empty* rather than *archived*.
/// Writes, only the format's functions (its results, answered from the file by
/// `format_host::invoke`). Somebody holding a role is not asked: they bring it back (`admit`).
fn open_while_archived(method: &axum::http::Method, rest: &str) -> bool {
    use axum::http::Method;
    let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
    if is_read(method) {
        return !matches!(
            parts.as_slice(),
            ["plugins", _, "data", ..]
                | ["readouts", ..]
                | ["changes" | "operations" | "blame" | "diff" | "export" | "handover" | "queue" | "backups" | "jobs", ..]
                | ["master", "log" | "snapshot" | "followers" | "sessions"]
        );
    }
    matches!((method, parts.as_slice()), (&Method::POST, ["plugins", _, "call", _]))
}

/// The gate in front of every route of a race, at the serving edge inside the slug's translation
/// (`event_handle`), so it sees ids and covers routes merged later:
///
/// - a race being archived takes no writes — `503`, try again in a moment;
/// - a request with no credentials, for something an archived race does not answer, is told so
///   here, since no handler would ask who it is;
/// - every request about a race carries [`OPEN_WHILE_ARCHIVED`] on to [`admit`].
pub fn guard(router: axum::Router, services: Arc<Services>) -> axum::Router {
    axum::Router::new()
        .fallback_service(router)
        .layer(axum::middleware::from_fn_with_state(services, gate))
}

async fn gate(
    axum::extract::State(services): axum::extract::State<Arc<Services>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(rest) = request.uri().path().strip_prefix(crate::api::EVENTS_PATH).and_then(|r| r.strip_prefix('/')) else {
        return next.run(request).await;
    };
    let (id, after) = rest.split_once('/').unwrap_or((rest, ""));
    let (id, open) = (id.to_owned(), open_while_archived(request.method(), after));
    match believed(&id) {
        Some(Phase::Archiving) if !is_read(request.method()) => {
            return (
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                [(axum::http::header::RETRY_AFTER, "30")],
                axum::Json(serde_json::json!({ "error": "this race is being archived; try again in a moment", "archiving": true })),
            )
                .into_response();
        }
        Some(Phase::Archived) if !open && !request.headers().contains_key(axum::http::header::AUTHORIZATION) => {
            // Confirmed against the document: another replica may have brought it back.
            match services.events.get(&id).await {
                Ok(Some(event)) if event.archived.is_some() => return archived_conflict().into_response(),
                Ok(_) => note(&id, None),
                Err(_) => {}
            }
        }
        _ => {}
    }
    OPEN_WHILE_ARCHIVED.scope(open, next.run(request)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;

    /// How long archiving and bringing back take on a real race. Reads `STEEL_ARCHIVE_TIMING_SLUG`
    /// from the Redis at `STEEL_TEST_REDIS` and never writes there: the putting back and the
    /// deleting happen in database 14 of the same server, emptied first.
    #[cfg(feature = "online")]
    #[tokio::test]
    #[ignore]
    async fn archive_timing() {
        let base = std::env::var("STEEL_TEST_REDIS").expect("STEEL_TEST_REDIS");
        let slug = std::env::var("STEEL_ARCHIVE_TIMING_SLUG").expect("STEEL_ARCHIVE_TIMING_SLUG");
        let live = steel_core::Core::connect(&base).await.unwrap();
        let scratch = steel_core::Core::connect(&format!("{}/14", base.trim_end_matches('/'))).await.unwrap();
        let event = Event { slug: slug.clone(), ..crate::event::Event::new("timing") };
        let t = Instant::now();
        let entries = live.export_prefix(&prefix(&slug)).await.unwrap();
        let read = t.elapsed();
        let raw: usize = entries.iter().map(|(k, v)| k.len() + serde_json::to_string(v).unwrap().len()).sum();
        let t = Instant::now();
        let bytes = encode(&event, &entries).unwrap();
        let packed = t.elapsed();
        let dir = tempfile::tempdir().unwrap();
        let t = Instant::now();
        std::fs::write(dir.path().join("a.gz"), &bytes).unwrap();
        let back = std::fs::read(dir.path().join("a.gz")).unwrap();
        let sum = sha256(&back);
        let (_, decoded) = decode(&back).unwrap();
        assert_eq!(decoded, entries);
        let verified = t.elapsed();
        let stale = scratch.export_prefix("{").await.unwrap();
        scratch.delete_keys(&stale.into_iter().map(|(k, _)| k).collect::<Vec<_>>()).await.unwrap();
        let t = Instant::now();
        scratch.import_raw(&decoded).await.unwrap();
        let restored = t.elapsed();
        assert_eq!(scratch.export_prefix(&prefix(&slug)).await.unwrap(), entries, "back exactly");
        let keys: Vec<String> = entries.iter().map(|(k, _)| k.clone()).collect();
        let t = Instant::now();
        scratch.delete_keys(&keys).await.unwrap();
        let deleted = t.elapsed();
        println!(
            "{slug}: {} keys, {:.1} MB as JSON, {:.2} MB gzipped ({sum:.8})\n  read {read:?}, pack {packed:?}, write+read back+verify {verified:?}, delete {deleted:?}\n  restore {restored:?}",
            entries.len(),
            raw as f64 / 1e6,
            bytes.len() as f64 / 1e6,
        );
    }

    #[tokio::test]
    async fn a_race_falls_due_three_days_after_anybody_holding_a_role_last_touched_it() {
        let dir = tempfile::tempdir().unwrap();
        let services = Services::shared(steel_core::Core::open(dir.path().join("db.redb")).unwrap());
        let race = services.events.create_owned_by("Autumn Cup", "anna", &Actor::user("anna")).await.unwrap();
        let now = chrono::Utc::now();
        let ago = |hours: i64| Some(now - chrono::Duration::hours(hours));
        assert!(!due(&race, ago(71), now), "two days and 23 hours");
        assert!(due(&race, ago(72), now), "three days");
        assert!(!due(&race, None, now), "a race nothing dates stays");
        let demo = Event { demo: true, ..race.clone() };
        assert!(!due(&demo, ago(24 * 30), now), "a demo deletes itself instead");
        let local = Event { local_only: true, ..race.clone() };
        assert!(!due(&local, ago(24 * 30), now), "a machine's own race is its own");
    }

    #[test]
    fn an_archived_race_answers_its_results_and_refuses_what_is_in_the_file() {
        assert!(open_while_archived(&Method::GET, ""));
        assert!(open_while_archived(&Method::GET, "info"));
        assert!(open_while_archived(&Method::GET, "plugins"));
        assert!(open_while_archived(&Method::GET, "master"));
        assert!(open_while_archived(&Method::POST, "plugins/multiday/call/public_view"));
        assert!(!open_while_archived(&Method::GET, "plugins/multiday/data/competitors"));
        assert!(!open_while_archived(&Method::GET, "readouts"));
        assert!(!open_while_archived(&Method::GET, "changes"));
        assert!(!open_while_archived(&Method::GET, "export"));
        assert!(!open_while_archived(&Method::GET, "jobs"));
        assert!(!open_while_archived(&Method::POST, "plugins/multiday/data/competitors"));
        assert!(!open_while_archived(&Method::POST, "plugins/multiday/data/competitors/query"));
        assert!(!open_while_archived(&Method::PUT, "info"));
        assert!(!open_while_archived(&Method::DELETE, ""));
        assert!(!open_while_archived(&Method::PUT, "master"));
    }
}
