//! How much the deployment is used and how it is holding up, by the hour, for the
//! administrators' dashboard. See `docs/STATISTICS.md`.
//!
//! Each process counts into memory and writes its own hourly documents
//! (`{scope}:{hour}:{instance}`, untracked) every [`FLUSH`]; a reader sums the instances. No
//! two replicas ever write one key, so nothing here needs an increment or a lock in Redis.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use serde::{Deserialize, Serialize};
use steel_core::Core;

/// Where the hourly documents live.
pub const NAMESPACE: &str = "stats";

/// How long an hour is kept.
pub const RETENTION_DAYS: i64 = 30;

/// How often a process writes what it has counted.
const FLUSH: Duration = Duration::from_secs(30);

/// Upper bounds, in milliseconds, of the request-time histogram; one more slot past the last.
pub const LATENCY_BOUNDS_MS: [f64; 10] = [5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 10000.0];

/// One scope's hour, as one process counted it — or, once read back, as all of them did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    #[serde(default)]
    pub requests: u64,
    /// Documents written or deleted, card reads included.
    #[serde(default)]
    pub writes: u64,
    #[serde(default)]
    pub card_reads: u64,
    #[serde(default)]
    pub client_errors: u64,
    #[serde(default)]
    pub server_errors: u64,
    #[serde(default)]
    pub latency_ms_sum: f64,
    /// Counts per [`LATENCY_BOUNDS_MS`] slot, not cumulative.
    #[serde(default)]
    pub latency: Vec<u64>,
    /// Keyed `"{METHOD} {route template}"`.
    #[serde(default)]
    pub routes: BTreeMap<String, Tally>,
    /// Keyed `"{format}.{function}"`.
    #[serde(default)]
    pub formats: BTreeMap<String, Tally>,
    /// Verified uids that made a request.
    #[serde(default)]
    pub users: BTreeSet<String>,
    /// Timings a browser measured and sent (`POST …/perf`), keyed by metric — `load.lcp`,
    /// `screen./events/$eventId/stage/$stageId`, `api.GET /api/events/{id}/…`.
    #[serde(default)]
    pub client: BTreeMap<String, ClientTally>,
    /// How long the race took to travel between the cloud and the machine running it, as the
    /// cloud saw a push land ([`sync_delay`]): `queued.collected`, `queued.confirmed`,
    /// `pushed.delay`. Against [`SYNC_BOUNDS_MS`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sync: BTreeMap<String, ClientTally>,
    /// Quantities that are not times — a queue's depth when collected, documents in a push,
    /// a loan's length in minutes, outcomes counted — by name ([`measure`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub measures: BTreeMap<String, Measure>,
    /// Work no request waits for — a server job, a housekeeping pass — by name ([`background`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub background: BTreeMap<String, Tally>,
    /// Writes by what was pressed: the `X-Steel-Command` a page named, or the collection and
    /// verb when it named none; one operation counts once. Station cards too, by outcome.
    #[serde(default)]
    pub commands: BTreeMap<String, Usage>,
    /// Controls pressed, `"{screen} · {dialog} › {name}"`, from the pages' journal reports.
    #[serde(default)]
    pub presses: BTreeMap<String, Usage>,
    /// Screens opened, by route with ids taken out.
    #[serde(default)]
    pub screens: BTreeMap<String, Usage>,
}

/// Names one usage map keeps per hour; past it, new ones count as [`CLIENT_OTHER`].
const USAGE_NAMES_PER_HOUR: usize = 300;

/// How often one thing was done, how often it failed, and by whom.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub failed: u64,
    #[serde(default)]
    pub users: BTreeSet<String>,
}

impl Usage {
    fn merge(&mut self, other: &Usage) {
        self.count += other.count;
        self.failed += other.failed;
        self.users.extend(other.users.iter().cloned());
    }
}

/// The entry for `name`, or [`CLIENT_OTHER`] once the hour holds enough names.
fn usage<'a>(map: &'a mut BTreeMap<String, Usage>, name: &str) -> &'a mut Usage {
    let name = if map.contains_key(name) || map.len() < USAGE_NAMES_PER_HOUR { name } else { CLIENT_OTHER };
    map.entry(name.to_owned()).or_default()
}

/// Upper bounds, in milliseconds, of a browser timing's histogram; one more slot past the last.
/// Coarser and longer than [`LATENCY_BOUNDS_MS`]: a page load is seconds, not milliseconds.
pub const CLIENT_BOUNDS_MS: [f64; 10] = [50.0, 100.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 15000.0, 30000.0];

/// Upper bounds, in milliseconds, of the sync section's histogram: a change travels between the
/// cloud and a tent in seconds when both are online and in hours when the tent is not.
pub const SYNC_BOUNDS_MS: [f64; 10] =
    [1_000.0, 2_000.0, 5_000.0, 10_000.0, 30_000.0, 60_000.0, 120_000.0, 300_000.0, 900_000.0, 3_600_000.0];

/// The sync section's names, closed: nothing a caller sends picks one.
pub const SYNC_METRICS: [&str; 3] = ["queued.collected", "queued.confirmed", "pushed.delay"];

/// Records one delay of the race travelling between the cloud and a machine, for the event and
/// the deployment. Negative (clocks apart) or absurd (over a week) delays are dropped.
pub fn sync_delay(event_id: &str, metric: &str, ms: f64) {
    if !SYNC_METRICS.contains(&metric) || !(0.0..=7.0 * 86_400_000.0).contains(&ms) {
        return;
    }
    count(Some(event_id), |b| b.sync.entry(metric.to_owned()).or_default().observe_in(ms, &SYNC_BOUNDS_MS));
}

/// A quantity seen several times: how often, its sum and its largest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub sum: f64,
    #[serde(default)]
    pub max: f64,
}

impl Measure {
    fn observe(&mut self, value: f64) {
        self.count += 1;
        self.sum += value;
        self.max = self.max.max(value);
    }

    fn merge(&mut self, other: &Measure) {
        self.count += other.count;
        self.sum += other.sum;
        self.max = self.max.max(other.max);
    }
}

/// Names one scope's hour keeps in [`Bucket::measures`] and [`Bucket::background`]; past it,
/// new names count as [`CLIENT_OTHER`]. The names are the code's own, so this is a guard, not
/// a limit anything should reach.
const NAMES_PER_HOUR: usize = 200;

/// Records one value of `name` — `queue.depth`, `push.documents`, `queue.rejected` (1) — for
/// the event and the deployment.
pub fn measure(event_id: Option<&str>, name: &str, value: f64) {
    if !value.is_finite() {
        return;
    }
    count(event_id, |b| {
        let known = b.measures.contains_key(name) || b.measures.len() < NAMES_PER_HOUR;
        b.measures.entry(if known { name } else { CLIENT_OTHER }.to_owned()).or_default().observe(value);
    });
}

/// Records one run of background work — `job.competitors`, `stats.flush` — its time and
/// whether it failed, for the event (when it has one) and the deployment.
pub fn background(event_id: Option<&str>, name: &str, ms: f64, failed: bool) {
    count(event_id, |b| {
        let known = b.background.contains_key(name) || b.background.len() < NAMES_PER_HOUR;
        b.background.entry(if known { name } else { CLIENT_OTHER }.to_owned()).or_default().observe(ms, failed, 0);
    });
}

/// Records a change of who runs the race — `master.take`, `master.transfer`, `master.return`
/// — among the commands, as a press of its own by whoever did it.
pub fn lease_event(event_id: &str, what: &str, uid: Option<&str>) {
    commanded(Some(event_id), what, None, false, uid);
}

/// Distinct browser metrics one scope's hour keeps; past it, new names count as [`CLIENT_OTHER`].
const CLIENT_METRICS_PER_HOUR: usize = 300;
pub const CLIENT_OTHER: &str = "_other";

/// One browser timing, as many pages measured it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClientTally {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub ms_sum: f64,
    #[serde(default)]
    pub ms_max: f64,
    /// Counts per [`CLIENT_BOUNDS_MS`] slot, not cumulative.
    #[serde(default)]
    pub slots: Vec<u64>,
}

impl ClientTally {
    fn observe(&mut self, ms: f64) {
        self.observe_in(ms, &CLIENT_BOUNDS_MS);
    }

    /// The same, against another set of slots — [`SYNC_BOUNDS_MS`] for the sync section.
    fn observe_in(&mut self, ms: f64, bounds: &[f64]) {
        if self.slots.len() != bounds.len() + 1 {
            self.slots.resize(bounds.len() + 1, 0);
        }
        let slot = bounds.iter().position(|bound| ms <= *bound).unwrap_or(bounds.len());
        self.slots[slot] += 1;
        self.count += 1;
        self.ms_sum += ms;
        self.ms_max = self.ms_max.max(ms);
    }

    fn merge(&mut self, other: &ClientTally) {
        self.count += other.count;
        self.ms_sum += other.ms_sum;
        self.ms_max = self.ms_max.max(other.ms_max);
        if self.slots.len() < other.slots.len() {
            self.slots.resize(other.slots.len(), 0);
        }
        for (mine, theirs) in self.slots.iter_mut().zip(&other.slots) {
            *mine += theirs;
        }
    }

    pub fn quantile_ms(&self, quantile: f64) -> Option<f64> {
        quantile_of(&self.slots, &CLIENT_BOUNDS_MS, quantile)
    }

    fn quantile_in(&self, bounds: &[f64], quantile: f64) -> Option<f64> {
        quantile_of(&self.slots, bounds, quantile)
    }
}

/// The bound below which `quantile` of a histogram's counts fall — an upper estimate, as
/// precise as its slots; past the last bound, the last bound. `None` with nothing counted.
fn quantile_of(slots: &[u64], bounds: &[f64], quantile: f64) -> Option<f64> {
    let total: u64 = slots.iter().sum();
    if total == 0 {
        return None;
    }
    let wanted = (total as f64 * quantile).ceil() as u64;
    let mut seen = 0;
    for (slot, count) in slots.iter().enumerate() {
        seen += count;
        if seen >= wanted {
            return Some(bounds[slot.min(bounds.len() - 1)]);
        }
    }
    bounds.last().copied()
}

/// What a request cost beyond its time: the store, the bytes, and how much of its time it
/// spent waiting on purpose (a long poll) rather than working.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    #[serde(default)]
    pub storage_calls: u64,
    #[serde(default)]
    pub storage_ms: f64,
    /// The request's body, as its `Content-Length` said.
    #[serde(default)]
    pub bytes_in: u64,
    /// The answer's body before compression, where its size was known.
    #[serde(default)]
    pub bytes_out: u64,
    /// Time a long poll held the request with nothing to do — taken out of `ms`.
    #[serde(default)]
    pub waited_ms: f64,
}

impl Cost {
    fn add(&mut self, other: &Cost) {
        self.storage_calls += other.storage_calls;
        self.storage_ms += other.storage_ms;
        self.bytes_in += other.bytes_in;
        self.bytes_out += other.bytes_out;
        self.waited_ms += other.waited_ms;
    }
}

/// Calls to one route or one format function.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tally {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub errors: u64,
    #[serde(default)]
    pub ms_sum: f64,
    #[serde(default)]
    pub ms_max: f64,
    /// Documents a format function was handed, summed. Zero for routes.
    #[serde(default)]
    pub documents: u64,
    /// Summed over the calls. Zero for format functions and background work.
    #[serde(default)]
    pub cost: Cost,
    /// A route's calls again, by the parameters that say *what* was asked for —
    /// `collection=competitors`, `function=still_out` — never by an id. See [`variant_of`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variants: BTreeMap<String, Tally>,
}

impl Tally {
    fn observe(&mut self, ms: f64, failed: bool, documents: u64) {
        self.count += 1;
        self.errors += u64::from(failed);
        self.ms_sum += ms;
        self.ms_max = self.ms_max.max(ms);
        self.documents += documents;
    }

    fn merge(&mut self, other: &Tally) {
        self.count += other.count;
        self.errors += other.errors;
        self.ms_sum += other.ms_sum;
        self.ms_max = self.ms_max.max(other.ms_max);
        self.documents += other.documents;
        self.cost.add(&other.cost);
        for (name, tally) in &other.variants {
            self.variants.entry(name.clone()).or_default().merge(tally);
        }
    }

    /// One call of a route, under its variant too when it has one.
    fn observe_variant(&mut self, variant: Option<&str>, ms: f64, failed: bool, cost: &Cost) {
        self.observe(ms, failed, 0);
        self.cost.add(cost);
        if let Some(variant) = variant {
            let known = self.variants.contains_key(variant) || self.variants.len() < VARIANTS_PER_ROUTE;
            let name = if known { variant } else { OTHER_VARIANT };
            let tally = self.variants.entry(name.to_owned()).or_default();
            tally.observe(ms, failed, 0);
            tally.cost.add(cost);
        }
    }
}

/// The route parameters a breakdown is made of: each names a kind of thing, from a small set a
/// format or the application declares. Everything else in a path is an id — an event, a
/// document, a person — and is never recorded: it would make one row per runner, and some of
/// them say who somebody is.
const VARIANT_PARAMS: [&str; 6] = ["pid", "collection", "function", "mid", "platform", "schema_id"];

/// Variants one route keeps per hour; past it, new ones count as [`OTHER_VARIANT`]. A
/// collection name is whatever a caller typed until the route refuses it, so the set is not
/// closed.
const VARIANTS_PER_ROUTE: usize = 30;
const OTHER_VARIANT: &str = "_other";

/// `collection=competitors` for `/api/events/{eid}/plugins/{pid}/data/{collection}` called
/// on `…/plugins/multiday/data/competitors` — the [`VARIANT_PARAMS`] in the template, in its
/// order, with the values the path gave them. `None` for a route that has none.
fn variant_of(template: &str, path: &str) -> Option<String> {
    let parts: Vec<String> = template
        .split('/')
        .zip(path.split('/'))
        .filter_map(|(slot, value)| {
            let name = slot.strip_prefix('{')?.strip_suffix('}')?;
            // `pid` is one format on almost every event; it says something only beside another.
            VARIANT_PARAMS.contains(&name).then(|| {
                let value: String = value.chars().take(40).collect();
                format!("{name}={value}")
            })
        })
        .collect();
    let parts: Vec<String> = if parts.len() > 1 {
        parts.into_iter().filter(|p| !p.starts_with("pid=")).collect()
    } else {
        parts
    };
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl Bucket {
    pub fn merge(&mut self, other: &Bucket) {
        self.requests += other.requests;
        self.writes += other.writes;
        self.card_reads += other.card_reads;
        self.client_errors += other.client_errors;
        self.server_errors += other.server_errors;
        self.latency_ms_sum += other.latency_ms_sum;
        if self.latency.len() < other.latency.len() {
            self.latency.resize(other.latency.len(), 0);
        }
        for (mine, theirs) in self.latency.iter_mut().zip(&other.latency) {
            *mine += theirs;
        }
        for (name, tally) in &other.routes {
            self.routes.entry(name.clone()).or_default().merge(tally);
        }
        for (name, tally) in &other.formats {
            self.formats.entry(name.clone()).or_default().merge(tally);
        }
        self.users.extend(other.users.iter().cloned());
        for (name, tally) in &other.sync {
            self.sync.entry(name.clone()).or_default().merge(tally);
        }
        for (name, measure) in &other.measures {
            self.measures.entry(name.clone()).or_default().merge(measure);
        }
        for (name, tally) in &other.background {
            self.background.entry(name.clone()).or_default().merge(tally);
        }
        for (name, tally) in &other.client {
            self.client.entry(name.clone()).or_default().merge(tally);
        }
        for (mine, theirs) in [
            (&mut self.commands, &other.commands),
            (&mut self.presses, &other.presses),
            (&mut self.screens, &other.screens),
        ] {
            for (name, u) in theirs {
                mine.entry(name.clone()).or_default().merge(u);
            }
        }
    }

    fn observe_latency(&mut self, ms: f64) {
        if self.latency.len() != LATENCY_BOUNDS_MS.len() + 1 {
            self.latency.resize(LATENCY_BOUNDS_MS.len() + 1, 0);
        }
        let slot = LATENCY_BOUNDS_MS.iter().position(|bound| ms <= *bound).unwrap_or(LATENCY_BOUNDS_MS.len());
        self.latency[slot] += 1;
        self.latency_ms_sum += ms;
    }

    /// The bound below which `quantile` of the requests finished — an upper estimate, as
    /// precise as the histogram's slots. `None` with nothing counted.
    pub fn latency_quantile_ms(&self, quantile: f64) -> Option<f64> {
        quantile_of(&self.latency, &LATENCY_BOUNDS_MS, quantile)
    }
}

// ---- recording --------------------------------------------------------------

#[derive(Default)]
struct Recorder {
    buckets: HashMap<(String, String), Bucket>,
    dirty: HashSet<(String, String)>,
    /// Operations already counted as a command, with the hour they started in and whether one
    /// of their requests has failed — so four hundred writes of one press count once.
    ops: HashMap<String, (String, bool)>,
}

/// Off until [`attach`] runs, so a process that serves no dashboard counts nothing.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Held by every test that counts into, reads or flushes [`recorder`]: it is one per process, and
/// a flush drains what every test counted into the database of whichever test called it.
#[cfg(test)]
pub(crate) static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn recorder() -> &'static Mutex<Recorder> {
    static RECORDER: OnceLock<Mutex<Recorder>> = OnceLock::new();
    RECORDER.get_or_init(|| Mutex::new(Recorder::default()))
}

/// This process, for the key: two replicas, or one before and after a restart, never share one.
fn instance() -> &'static str {
    static INSTANCE: OnceLock<String> = OnceLock::new();
    INSTANCE.get_or_init(|| uuid::Uuid::new_v4().simple().to_string()[..12].to_owned())
}

/// `2026-10-14T13`, in UTC — ordered as text, which is what lets keys be ranged by hour.
pub fn hour_of(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%Y-%m-%dT%H").to_string()
}

const GLOBAL: &str = "global";

fn event_scope(event_id: &str) -> String {
    format!("event:{event_id}")
}

/// Applies `count` to the deployment's hour and, when there is one, the event's.
fn count(event_id: Option<&str>, count: impl Fn(&mut Bucket)) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut recorder) = recorder().lock() else { return };
    let hour = hour_of(chrono::Utc::now());
    let scopes = std::iter::once(GLOBAL.to_owned()).chain(event_id.map(event_scope));
    for scope in scopes {
        let key = (scope, hour.clone());
        count(recorder.buckets.entry(key.clone()).or_default());
        recorder.dirty.insert(key);
    }
}

/// A document of an event was written or deleted.
pub fn wrote(event_id: &str) {
    count(Some(event_id), |b| b.writes += 1);
}

/// A card read was recorded for the first time. Also a write.
pub fn card_read(event_id: &str) {
    count(Some(event_id), |b| {
        b.card_reads += 1;
        b.writes += 1;
    });
}

/// A format function ran for an event.
pub fn format_call(event_id: &str, format: &str, function: &str, ms: f64, documents: usize, failed: bool) {
    let name = format!("{format}.{function}");
    count(Some(event_id), |b| {
        b.formats.entry(name.clone()).or_default().observe(ms, failed, documents as u64);
    });
}

/// The most a browser may send at once, and the longest timing taken as one.
pub const CLIENT_MAX_METRICS: usize = 60;
pub const CLIENT_MAX_SAMPLES: usize = 600;
const CLIENT_MAX_MS: f64 = 120_000.0;

/// A metric name a browser may send: short, printable, and nothing that could be markup.
fn client_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b" _.:/{}$-".contains(&b))
}

/// Timings a browser measured, for the deployment and, when there is one, its event. What is
/// not a timing — a bad name, a negative or absurd value, more than the caps — is dropped
/// rather than refused: a page should never learn to retry its telemetry.
pub fn client_timings(event_id: Option<&str>, metrics: &BTreeMap<String, Vec<f64>>) -> usize {
    let mut taken: Vec<(&str, Vec<f64>)> = Vec::new();
    let mut budget = CLIENT_MAX_SAMPLES;
    for (name, samples) in metrics.iter().take(CLIENT_MAX_METRICS) {
        if !client_name_ok(name) || budget == 0 {
            continue;
        }
        let good: Vec<f64> = samples
            .iter()
            .copied()
            .filter(|ms| ms.is_finite() && *ms >= 0.0 && *ms <= CLIENT_MAX_MS)
            .take(budget)
            .collect();
        budget -= good.len();
        if !good.is_empty() {
            taken.push((name, good));
        }
    }
    let counted = taken.iter().map(|(_, s)| s.len()).sum();
    count(event_id, |b| {
        for (name, samples) in &taken {
            let known = b.client.contains_key(*name) || b.client.len() < CLIENT_METRICS_PER_HOUR;
            let tally = b.client.entry(if known { (*name).to_owned() } else { CLIENT_OTHER.to_owned() }).or_default();
            for ms in samples {
                tally.observe(*ms);
            }
        }
    });
    counted
}

/// Who a request turned out to be, filled in by the auth extractor once it has verified them.
///
/// A slot rather than a re-read of the token: the middleware runs before anything has been
/// verified, and an uid taken from an unverified token would let anybody inflate the count.
#[derive(Clone, Default)]
pub struct Caller(Arc<Mutex<Option<String>>>, Arc<Mutex<Option<crate::acting::Acting>>>);

impl Caller {
    pub fn set(&self, uid: &str) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(uid.to_owned());
        }
    }

    pub(crate) fn get(&self) -> Option<String> {
        self.0.lock().ok().and_then(|slot| slot.clone())
    }

    /// The organisation the request acts as, for the journal and the organisation's activity.
    pub fn set_acting(&self, acting: &crate::acting::Acting) {
        if let Ok(mut slot) = self.1.lock() {
            *slot = Some(acting.clone());
        }
    }

    pub(crate) fn acting(&self) -> Option<crate::acting::Acting> {
        self.1.lock().ok().and_then(|slot| slot.clone())
    }
}

/// The event an `/api/events/{id}/…` path is about, once its slug has been translated.
fn event_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/api/events/")?;
    let id = rest.split('/').next()?;
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
}

async fn record(mut request: Request, next: Next) -> Response {
    let Some(route) = request.extensions().get::<MatchedPath>().map(|p| p.as_str().to_owned()) else {
        return next.run(request).await;
    };
    // A page's timings are about other requests; counting their delivery would put a request
    // a minute per open tab into every number they are meant to explain.
    if route == crate::api::PERF_PATH || route == crate::api::EVENT_PERF_PATH {
        return next.run(request).await;
    }
    let name = format!("{} {route}", request.method());
    let variant = breakdown_of(&route, request.uri().path(), header_of(request.headers(), VIEW_HEADER));
    let method = request.method().clone();
    let writes = !crate::journal::is_read(&method, &route);
    let named = header_of(request.headers(), COMMAND_HEADER).filter(|c| command_ok(c));
    let operation = header_of(request.headers(), crate::audit::OPERATION_HEADER);
    let event = event_of(request.uri().path()).map(str::to_owned);
    // Shared with the journal's layer when it is outside this one: one slot, filled once.
    let caller = request.extensions().get::<Caller>().cloned().unwrap_or_default();
    request.extensions_mut().insert(caller.clone());

    let bytes_in = request
        .headers()
        .get(axum::http::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    // A long poll says how long it held the request with nothing to do (`Waited`): waiting is
    // not work, and counted as work it made the queue look like the costliest route there is.
    let waited = Waited::default();
    request.extensions_mut().insert(waited.clone());

    let started = Instant::now();
    let (response, storage) = steel_core::storage_usage::counted(next.run(request)).await;
    let waited_ms = waited.ms();
    let ms = (started.elapsed().as_secs_f64() * 1000.0 - waited_ms).max(0.0);
    let status = response.status();
    let uid = caller.get();
    let cost = Cost {
        storage_calls: storage.calls,
        storage_ms: storage.ms,
        bytes_in,
        bytes_out: axum::body::HttpBody::size_hint(response.body()).exact().unwrap_or(0),
        waited_ms,
    };

    count(event.as_deref(), |b| {
        b.requests += 1;
        b.client_errors += u64::from(status.is_client_error());
        b.server_errors += u64::from(status.is_server_error());
        b.observe_latency(ms);
        b.routes
            .entry(name.clone())
            .or_default()
            .observe_variant(variant.as_deref(), ms, status.is_server_error(), &cost);
        if let Some(uid) = &uid {
            b.users.insert(uid.clone());
        }
    });
    // The machine protocol — a lease's heartbeat, a push, an acknowledgement, a page keeping
    // its copy in step — is traffic, not something a person did; it stays a route. Taking,
    // handing over and returning the race are counted where they happen (`lease_event`).
    if writes && !machine_protocol(&method, &route) {
        let command = named.unwrap_or_else(|| implied_command(&method, &route, variant.as_deref()));
        commanded(event.as_deref(), &command, operation.as_deref(), !status.is_success(), uid.as_deref());
    }
    response
}

fn header_of(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(|v| v.chars().take(120).collect())
}

/// The command a page names a write by (`api.command`, `api.operation` in `steel_ui`).
pub const COMMAND_HEADER: &str = "x-steel-command";

/// A request's breakdown of its route: what was asked for ([`variant_of`]) and, when the page
/// named it, the screen that asked — the same route read for different screens is a breakdown
/// of its own (`view=sync-dialog`), so what each costs can be told apart.
fn breakdown_of(route: &str, path: &str, view: Option<String>) -> Option<String> {
    match (variant_of(route, path), view.filter(|v| view_ok(v))) {
        (Some(variant), Some(view)) => Some(format!("{variant} view={view}")),
        (variant, view) => variant.or(view.map(|view| format!("view={view}"))),
    }
}

/// Writes that are a machine or a page keeping in step, not a person's act.
fn machine_protocol(method: &axum::http::Method, route: &str) -> bool {
    let tail = route.rsplit_once("/{eid}/").map_or(route, |(_, tail)| tail);
    (method == axum::http::Method::PUT && tail == "master")
        || ["master/sync", "master/ack", "master/borrowed", "sync"].contains(&tail)
}

/// How long a request waited on purpose — a long poll with nothing yet to hand over — for the
/// statistics to take out of its time. Put on every request; a handler that waits adds to it.
#[derive(Debug, Clone, Default)]
pub struct Waited(std::sync::Arc<std::sync::atomic::AtomicU64>);

impl Waited {
    /// Adds a wait, in milliseconds.
    pub fn add(&self, ms: f64) {
        self.0.fetch_add((ms * 1000.0) as u64, Ordering::Relaxed);
    }

    fn ms(&self) -> f64 {
        self.0.load(Ordering::Relaxed) as f64 / 1000.0
    }
}

/// Which screen a read was made for — `sync-dialog`, `changes-page` — as the page names it.
pub const VIEW_HEADER: &str = "x-steel-view";

/// A screen's name: a short slug, so a caller cannot write arbitrary text into the tallies.
fn view_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 32 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A command's name: short and plain — `start_check.change_card`.
fn command_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// What a write is called when the page named nothing: the collection and what was done to
/// it (`competitors.update`), the format function (`call.draw`), or the route.
fn implied_command(method: &axum::http::Method, route: &str, variant: Option<&str>) -> String {
    let verb = match method.as_str() {
        "POST" => "create",
        "PUT" | "PATCH" => "update",
        "DELETE" => "delete",
        other => other,
    };
    for part in variant.unwrap_or_default().split(' ') {
        if let Some(collection) = part.strip_prefix("collection=") {
            return format!("{collection}.{verb}");
        }
        if let Some(function) = part.strip_prefix("function=") {
            return format!("call.{function}");
        }
    }
    let tail = route
        .strip_prefix("/api/events/{")
        .and_then(|rest| rest.split_once("}/"))
        .map_or(route, |(_, tail)| tail);
    format!("{method} {tail}")
}

/// One write of `command`. A write that is part of an operation counts only with the first of
/// its operation's requests, and its failure only once.
fn commanded(event_id: Option<&str>, command: &str, operation: Option<&str>, failed: bool, uid: Option<&str>) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut recorder) = recorder().lock() else { return };
    let hour = hour_of(chrono::Utc::now());
    let (counted, failure) = match operation {
        Some(op) => match recorder.ops.get_mut(op) {
            Some((_, already)) => {
                let failure = failed && !*already;
                *already |= failed;
                (false, failure)
            }
            None => {
                recorder.ops.insert(op.to_owned(), (hour.clone(), failed));
                (true, failed)
            }
        },
        None => (true, failed),
    };
    if !counted && !failure {
        return;
    }
    let scopes = std::iter::once(GLOBAL.to_owned()).chain(event_id.map(event_scope));
    for scope in scopes {
        let key = (scope, hour.clone());
        let tally = usage(&mut recorder.buckets.entry(key.clone()).or_default().commands, command);
        tally.count += u64::from(counted);
        tally.failed += u64::from(failure);
        if let Some(uid) = uid {
            tally.users.insert(uid.to_owned());
        }
        recorder.dirty.insert(key);
    }
}

/// A screen as a name: the event and anything that looks like an id taken out, as
/// `steel_ui/src/lib/perf.ts` names one.
fn screen_of(path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let mut segments: Vec<String> = path.split('/').map(str::to_owned).collect();
    if segments.get(1).is_some_and(|s| s == "events") && segments.len() > 2 && segments[2] != "public" {
        segments[2] = "{id}".to_owned();
    }
    segments
        .into_iter()
        .map(|s| if s.len() >= 6 && s.bytes().any(|b| b.is_ascii_digit()) { "{id}".to_owned() } else { s })
        .collect::<Vec<_>>()
        .join("/")
        .chars()
        .filter(|c| !c.is_control())
        .take(90)
        .collect()
}

/// A control's name as one line of at most sixty characters.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(60).collect()
}

/// What a page's journal report says was done: screens opened, controls pressed, and cards a
/// station handed it, counted for the event and the deployment.
pub fn page_usage(event_id: &str, uid: Option<&str>, entries: &[serde_json::Map<String, serde_json::Value>]) {
    let text = |e: &serde_json::Map<String, serde_json::Value>, k: &str| {
        e.get(k).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned()
    };
    count(Some(event_id), |b| {
        for e in entries {
            let (map, name) = match text(e, "kind").as_str() {
                "nav" => (&mut b.screens, screen_of(&text(e, "to"))),
                "click" => {
                    let name = plain(&text(e, "name"));
                    if name.is_empty() {
                        continue;
                    }
                    let screen = screen_of(&text(e, "path"));
                    let dialog = plain(&text(e, "dialog"));
                    let press = if dialog.is_empty() {
                        format!("{screen} · {name}")
                    } else {
                        format!("{screen} · {dialog} › {name}")
                    };
                    (&mut b.presses, press)
                }
                "station" => {
                    let outcome = text(e, "outcome");
                    if !outcome.is_empty() && command_ok(&outcome) {
                        (&mut b.commands, format!("station.{}.{outcome}", if text(e, "mode") == "start" { "start" } else { "readout" }))
                    } else if e.contains_key("readout_id") {
                        (&mut b.commands, "readout.received".to_owned())
                    } else {
                        continue;
                    }
                }
                _ => continue,
            };
            let tally = usage(map, &name);
            tally.count += 1;
            if let Some(uid) = uid {
                tally.users.insert(uid.to_owned());
            }
        }
    });
}

/// Starts counting: the request layer on every route already on `router`, and the task that
/// writes the counts out and drops hours past [`RETENTION_DAYS`].
pub fn attach(router: Router, core: Core) -> Router {
    ENABLED.store(true, Ordering::Relaxed);
    tokio::spawn(async move {
        let mut pruned: Option<Instant> = None;
        loop {
            tokio::time::sleep(FLUSH).await;
            // Its own cost too: writing the hour is work every replica does every half minute.
            let started = Instant::now();
            let flushed = flush(&core).await;
            background(None, "stats.flush", started.elapsed().as_secs_f64() * 1000.0, flushed.is_err());
            if let Err(e) = flushed {
                tracing::warn!("could not write the usage statistics: {e:#}");
            }
            if pruned.is_none_or(|at| at.elapsed() >= Duration::from_secs(3600)) {
                pruned = Some(Instant::now());
                let started = Instant::now();
                let done = prune(&core, chrono::Utc::now()).await;
                background(None, "stats.prune", started.elapsed().as_secs_f64() * 1000.0, done.is_err());
                if let Err(e) = done {
                    tracing::warn!("could not drop old usage statistics: {e:#}");
                }
                let started = Instant::now();
                let done = compact(&core, chrono::Utc::now()).await;
                background(None, "stats.compact", started.elapsed().as_secs_f64() * 1000.0, done.is_err());
                if let Err(e) = done {
                    tracing::warn!("could not merge old usage statistics: {e:#}");
                }
            }
        }
    });
    router.layer(axum::middleware::from_fn(record))
}

/// Writes every hour counted into since the last flush, and forgets finished hours already written.
pub async fn flush(core: &Core) -> Result<()> {
    let current = hour_of(chrono::Utc::now());
    let writes: Vec<(String, Bucket)> = {
        let Ok(mut recorder) = recorder().lock() else { return Ok(()) };
        let dirty = std::mem::take(&mut recorder.dirty);
        let writes = dirty
            .iter()
            .filter_map(|key| recorder.buckets.get(key).map(|b| (storage_key(&key.0, &key.1), b.clone())))
            .collect();
        recorder.buckets.retain(|key, _| key.1 >= current || dirty.contains(key));
        // An operation runs seconds, an import a minute or two; the hour before is plenty.
        let previous = hour_of(chrono::Utc::now() - chrono::Duration::hours(1));
        recorder.ops.retain(|_, (hour, _)| *hour >= previous);
        writes
    };
    for (key, bucket) in writes {
        core.set_untracked(NAMESPACE, &key, &bucket).await?;
    }
    Ok(())
}

fn storage_key(scope: &str, hour: &str) -> String {
    format!("{scope}:{hour}:{}", instance())
}

/// The scope and hour a stored key names.
fn key_parts(key: &str) -> Option<(&str, &str)> {
    let (head, _instance) = key.rsplit_once(':')?;
    head.rsplit_once(':')
}

/// The instance name a compacted hour is stored under.
const MERGED: &str = "merged";

/// Merges each finished hour's documents — one per process that counted in it, and a server
/// restarting writes a new one — into one, so reading a month is thirty documents a day
/// rather than one per process start. Only hours two or more back, which no running process
/// writes any more; never a machine's, which it may send again within two days. Says how many
/// documents were folded away.
async fn compact(core: &Core, now: chrono::DateTime<chrono::Utc>) -> Result<usize> {
    let before = hour_of(now - chrono::Duration::hours(2));
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for key in core.keys_by_prefix(NAMESPACE, "").await? {
        let Some((scope, hour)) = key_parts(&key) else { continue };
        if hour < before.as_str() && !scope.starts_with("machine:") {
            groups.entry((scope.to_owned(), hour.to_owned())).or_default().push(key);
        }
    }
    let mut folded = 0;
    for ((scope, hour), keys) in groups {
        if keys.len() < 2 {
            continue;
        }
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        let mut merged = Bucket::default();
        for bucket in core.mget::<Bucket>(NAMESPACE, &refs, "$").await?.into_iter().flatten() {
            merged.merge(&bucket);
        }
        let target = format!("{scope}:{hour}:{MERGED}");
        core.set_untracked(NAMESPACE, &target, &merged).await?;
        for key in keys.iter().filter(|k| **k != target) {
            core.delete_untracked(NAMESPACE, key).await?;
            folded += 1;
        }
    }
    Ok(folded)
}

async fn prune(core: &Core, now: chrono::DateTime<chrono::Utc>) -> Result<usize> {
    let cutoff = hour_of(now - chrono::Duration::days(RETENTION_DAYS));
    let mut dropped = 0;
    for key in core.keys_by_prefix(NAMESPACE, "").await? {
        if key_parts(&key).is_some_and(|(_, hour)| hour < cutoff.as_str()) {
            core.delete_untracked(NAMESPACE, &key).await?;
            dropped += 1;
        }
    }
    Ok(dropped)
}

// ---- reading ----------------------------------------------------------------

/// The deployment's hours from `since` on, every instance summed.
pub async fn global_hours(core: &Core, since: &str) -> Result<BTreeMap<String, Bucket>> {
    hours(core, GLOBAL, since).await
}

/// One event's hours from `since` on, every instance summed.
pub async fn event_hours(core: &Core, event_id: &str, since: &str) -> Result<BTreeMap<String, Bucket>> {
    hours(core, &event_scope(event_id), since).await
}

/// The hourly documents under `prefix` that `keep` wants, by their names — read without
/// opening the rest. Names come first (one cheap listing), and only the documents of the
/// window asked for are fetched: a day's page used to read and parse thirty days.
async fn documents(core: &Core, prefix: &str, keep: impl Fn(&str, &str, &str) -> bool) -> Result<Vec<(String, Bucket)>> {
    let names: Vec<String> = core
        .keys_by_prefix(NAMESPACE, prefix)
        .await?
        .into_iter()
        .filter(|key| key_parts(key).is_some_and(|(scope, hour)| keep(scope, hour, key)))
        .collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let found: Vec<Option<Bucket>> = core.mget(NAMESPACE, &refs, "$").await?;
    Ok(names.into_iter().zip(found).filter_map(|(key, bucket)| bucket.map(|b| (key, b))).collect())
}

async fn hours(core: &Core, scope: &str, since: &str) -> Result<BTreeMap<String, Bucket>> {
    let mut out: BTreeMap<String, Bucket> = BTreeMap::new();
    for (key, bucket) in documents(core, &format!("{scope}:"), |found, hour, _| found == scope && hour >= since).await? {
        let Some((_, hour)) = key_parts(&key) else { continue };
        out.entry(hour.to_owned()).or_default().merge(&bucket);
    }
    Ok(out)
}

/// Every event's hours from `since` on, summed into one bucket per event.
pub async fn per_event(core: &Core, since: &str) -> Result<HashMap<String, Bucket>> {
    let mut out: HashMap<String, Bucket> = HashMap::new();
    for (key, bucket) in documents(core, "event:", |_, hour, _| hour >= since).await? {
        let Some((scope, _)) = key_parts(&key) else { continue };
        let Some(event_id) = scope.strip_prefix("event:") else { continue };
        out.entry(event_id.to_owned()).or_default().merge(&bucket);
    }
    Ok(out)
}

// ---- the machines running races ---------------------------------------------

/// The machines' own figures for one event, kept beside the cloud's and never summed into
/// them: `machine:{event}:{hour}:{machine}`, one machine's hour as it last sent it.
fn machine_scope(event_id: &str) -> String {
    format!("machine:{event_id}")
}

/// How many hours one upload may carry, and how far back.
const MACHINE_UPLOAD_HOURS: usize = 6;
const MACHINE_UPLOAD_REACH_HOURS: i64 = 48;

/// Stores what a machine counted for an event, hour by hour, replacing what it sent before for
/// each — an upload is the hour so far, so sending it again is not counting it twice. Hours
/// out of reach and names that are not hours are dropped; says how many were kept.
pub async fn store_machine_hours(core: &Core, event_id: &str, machine: &str, hours: &BTreeMap<String, Bucket>) -> Result<usize> {
    let machine: String = machine.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
    if machine.is_empty() {
        return Ok(0);
    }
    let oldest = hour_of(chrono::Utc::now() - chrono::Duration::hours(MACHINE_UPLOAD_REACH_HOURS));
    let newest = hour_of(chrono::Utc::now() + chrono::Duration::hours(1));
    let mut kept = 0;
    for (hour, bucket) in hours.iter().take(MACHINE_UPLOAD_HOURS) {
        let shaped = hour.len() == 13 && chrono::NaiveDateTime::parse_from_str(&format!("{hour}:00"), "%Y-%m-%dT%H:%M").is_ok();
        if !shaped || hour.as_str() < oldest.as_str() || hour.as_str() > newest.as_str() {
            continue;
        }
        let key = format!("{}:{hour}:{machine}", machine_scope(event_id));
        core.set_untracked(NAMESPACE, &key, bucket).await?;
        kept += 1;
    }
    Ok(kept)
}

/// The machines' hours for one event, or for every event with `None`, every machine summed.
pub async fn machine_hours(core: &Core, event_id: Option<&str>, since: &str) -> Result<BTreeMap<String, Bucket>> {
    let prefix = event_id.map_or_else(|| "machine:".to_owned(), |id| format!("{}:", machine_scope(id)));
    let mut out: BTreeMap<String, Bucket> = BTreeMap::new();
    for (key, bucket) in documents(core, &prefix, |_, hour, _| hour >= since).await? {
        let Some((_, hour)) = key_parts(&key) else { continue };
        out.entry(hour.to_owned()).or_default().merge(&bucket);
    }
    Ok(out)
}

/// What this machine counted for an event in the given hours, every process it ran summed —
/// what it sends up ([`store_machine_hours`]). This process's own hours come from memory, as
/// they stand now; earlier processes' from what they stored. Nothing is flushed: the recorder
/// is the process's, and emptying it into one database would take another's counts with it.
pub async fn local_event_hours(core: &Core, event_id: &str, hours: &[String]) -> Result<BTreeMap<String, Bucket>> {
    let scope = event_scope(event_id);
    let own = instance();
    let mut out: BTreeMap<String, Bucket> = BTreeMap::new();
    let wanted = |_: &str, hour: &str, key: &str| {
        let ours = key.rsplit_once(':').is_some_and(|(_, instance)| instance == own);
        !ours && hours.iter().any(|h| h == hour)
    };
    for (key, bucket) in documents(core, &format!("{scope}:"), wanted).await? {
        let Some((_, hour)) = key_parts(&key) else { continue };
        out.entry(hour.to_owned()).or_default().merge(&bucket);
    }
    if let Ok(recorder) = recorder().lock() {
        for hour in hours {
            if let Some(bucket) = recorder.buckets.get(&(scope.clone(), hour.clone())) {
                out.entry(hour.clone()).or_default().merge(bucket);
            }
        }
    }
    Ok(out)
}

/// The current hour and the one before — what a machine sends each time.
pub fn upload_hours() -> Vec<String> {
    let now = chrono::Utc::now();
    vec![hour_of(now - chrono::Duration::hours(1)), hour_of(now)]
}

// ---- the report -------------------------------------------------------------

/// The first hour of a window reaching `days` back from `now`.
pub fn since(now: chrono::DateTime<chrono::Utc>, days: i64) -> String {
    hour_of(now - chrono::Duration::days(days) + chrono::Duration::hours(1))
}

/// A window's hours — every one of them, an empty hour as zeros so a chart has no gaps — and
/// what they add up to. Users are left as uids, with the hours each was seen in.
pub fn report(
    hours: &BTreeMap<String, Bucket>,
    since: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> (crate::api::StatsReport, Vec<(String, usize)>) {
    use crate::api::{StatsHour, StatsReport, StatsTotals};

    let empty = Bucket::default();
    let mut series = Vec::new();
    let mut at = chrono::NaiveDateTime::parse_from_str(&format!("{since}:00:00"), "%Y-%m-%dT%H:%M:%S")
        .map(|t| t.and_utc())
        .unwrap_or(now);
    let last = hour_of(now);
    while hour_of(at) <= last {
        let hour = hour_of(at);
        let b = hours.get(&hour).unwrap_or(&empty);
        series.push(StatsHour {
            requests: b.requests,
            writes: b.writes,
            card_reads: b.card_reads,
            client_errors: b.client_errors,
            server_errors: b.server_errors,
            users: b.users.len(),
            latency_ms_avg: average(b),
            latency_ms_p95: b.latency_quantile_ms(0.95),
            hour,
        });
        at += chrono::Duration::hours(1);
    }

    let mut total = Bucket::default();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (hour, bucket) in hours {
        if hour.as_str() < since {
            continue;
        }
        total.merge(bucket);
        for uid in &bucket.users {
            *seen.entry(uid.clone()).or_default() += 1;
        }
    }
    let mut users: Vec<(String, usize)> = seen.into_iter().collect();
    users.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let report = StatsReport {
        since: since.to_owned(),
        hours: series,
        totals: StatsTotals {
            requests: total.requests,
            writes: total.writes,
            card_reads: total.card_reads,
            client_errors: total.client_errors,
            server_errors: total.server_errors,
            users: total.users.len(),
            latency_ms_avg: average(&total),
            latency_ms_p50: total.latency_quantile_ms(0.5),
            latency_ms_p95: total.latency_quantile_ms(0.95),
            latency_ms_p99: total.latency_quantile_ms(0.99),
        },
        routes: tallies(&total.routes),
        formats: tallies(&total.formats),
        client: client_metrics(&total.client),
        sync: sync_metrics(&total.sync),
        measures: measures(&total.measures),
        background: tallies(&total.background),
        machine: None,
        commands: usages(&total.commands),
        presses: usages(&total.presses),
        screens: usages(&total.screens),
        users: Vec::new(),
    };
    (report, users)
}

fn average(bucket: &Bucket) -> Option<f64> {
    (bucket.requests > 0).then(|| bucket.latency_ms_sum / bucket.requests as f64)
}

fn tallies(from: &BTreeMap<String, Tally>) -> Vec<crate::api::StatsTally> {
    let mut out: Vec<crate::api::StatsTally> = from
        .iter()
        .map(|(name, t)| {
            let per = |sum: f64| if t.count > 0 { sum / t.count as f64 } else { 0.0 };
            crate::api::StatsTally {
            name: name.clone(),
            count: t.count,
            errors: t.errors,
            ms_avg: if t.count > 0 { t.ms_sum / t.count as f64 } else { 0.0 },
            ms_max: t.ms_max,
            ms_sum: t.ms_sum,
            documents_avg: if t.count > 0 { t.documents as f64 / t.count as f64 } else { 0.0 },
            storage_calls_avg: per(t.cost.storage_calls as f64),
            storage_ms_avg: per(t.cost.storage_ms),
            bytes_in_avg: per(t.cost.bytes_in as f64),
            bytes_out_avg: per(t.cost.bytes_out as f64),
            waited_ms_sum: t.cost.waited_ms,
            variants: tallies(&t.variants),
        }})
        .collect();
    out.sort_by(|a, b| b.ms_sum.total_cmp(&a.ms_sum));
    out
}

/// The most done first, at most [`REPORTED_USAGES`].
fn usages(from: &BTreeMap<String, Usage>) -> Vec<crate::api::StatsUsage> {
    let mut out: Vec<crate::api::StatsUsage> = from
        .iter()
        .map(|(name, u)| crate::api::StatsUsage {
            name: name.clone(),
            count: u.count,
            failed: u.failed,
            users: u.users.len(),
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    out.truncate(REPORTED_USAGES);
    out
}

const REPORTED_USAGES: usize = 200;

fn measures(from: &BTreeMap<String, Measure>) -> Vec<crate::api::StatsMeasure> {
    from.iter()
        .filter(|(_, m)| m.count > 0)
        .map(|(name, m)| crate::api::StatsMeasure {
            name: name.clone(),
            count: m.count,
            sum: m.sum,
            avg: m.sum / m.count as f64,
            max: m.max,
        })
        .collect()
}

fn sync_metrics(from: &BTreeMap<String, ClientTally>) -> Vec<crate::api::StatsClientMetric> {
    from.iter()
        .filter(|(_, t)| t.count > 0)
        .map(|(name, t)| crate::api::StatsClientMetric {
            name: name.clone(),
            count: t.count,
            ms_avg: t.ms_sum / t.count as f64,
            ms_p75: t.quantile_in(&SYNC_BOUNDS_MS, 0.75),
            ms_p95: t.quantile_in(&SYNC_BOUNDS_MS, 0.95),
            ms_max: t.ms_max,
        })
        .collect()
}

fn client_metrics(from: &BTreeMap<String, ClientTally>) -> Vec<crate::api::StatsClientMetric> {
    let mut out: Vec<crate::api::StatsClientMetric> = from
        .iter()
        .filter(|(_, t)| t.count > 0)
        .map(|(name, t)| crate::api::StatsClientMetric {
            name: name.clone(),
            count: t.count,
            ms_avg: t.ms_sum / t.count as f64,
            ms_p75: t.quantile_ms(0.75),
            ms_p95: t.quantile_ms(0.95),
            ms_max: t.ms_max,
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_path_names_its_event_only_by_id() {
        let id = "23190e8c4c914370b84e5cfc90395286";
        assert_eq!(event_of(&format!("/api/events/{id}/readouts")), Some(id));
        assert_eq!(event_of(&format!("/api/events/{id}")), Some(id));
        assert_eq!(event_of("/api/events/public"), None);
        assert_eq!(event_of("/api/events/teszt-23190e8c/readouts"), None);
    }

    #[test]
    fn a_route_is_broken_down_by_what_was_asked_for_and_never_by_an_id() {
        let data = "/api/events/{eid}/plugins/{pid}/data/{collection}";
        let id = "23190e8c4c914370b84e5cfc90395286";
        assert_eq!(
            variant_of(data, &format!("/api/events/{id}/plugins/multiday/data/competitors")).as_deref(),
            Some("collection=competitors"),
            "the format is implied; the event never appears"
        );
        let doc = "/api/events/{eid}/plugins/{pid}/data/{collection}/{doc}";
        assert_eq!(
            variant_of(doc, &format!("/api/events/{id}/plugins/multiday/data/competitors/{id}")).as_deref(),
            Some("collection=competitors")
        );
        assert_eq!(
            variant_of("/api/events/{eid}/plugins/{pid}/call/{function}", "/api/events/x/plugins/multiday/call/still_out")
                .as_deref(),
            Some("function=still_out")
        );
        assert_eq!(variant_of("/api/events/{eid}/readouts/{rid}", &format!("/api/events/{id}/readouts/{id}")), None);

        let mut route = Tally::default();
        for n in 0..VARIANTS_PER_ROUTE + 5 {
            route.observe_variant(Some(&format!("collection=c{n}")), 1.0, false, &Cost::default());
        }
        assert_eq!(route.count, VARIANTS_PER_ROUTE as u64 + 5);
        assert_eq!(route.variants.len(), VARIANTS_PER_ROUTE + 1);
        assert_eq!(route.variants[OTHER_VARIANT].count, 5, "a made-up name cannot grow the hour without end");
    }

    #[test]
    fn a_write_the_page_did_not_name_is_named_by_what_it_did() {
        use axum::http::Method;
        let data = "/api/events/{eid}/plugins/{pid}/data/{collection}/{doc}";
        assert_eq!(implied_command(&Method::PUT, data, Some("collection=start_checks")), "start_checks.update");
        assert_eq!(implied_command(&Method::DELETE, data, Some("collection=competitors")), "competitors.delete");
        assert_eq!(implied_command(&Method::POST, "/x", Some("function=draw")), "call.draw");
        assert_eq!(implied_command(&Method::PUT, "/api/events/{id}/visibility", None), "PUT visibility");
        assert!(command_ok("start_check.change_card"));
        assert!(!command_ok("Kártya csere"), "a label is not a command");
    }

    /// Through the layer itself: what a request cost the store and in bytes, a long poll's
    /// wait taken out of its time, and a lease heartbeat kept out of the commands.
    #[tokio::test]
    async fn a_request_is_counted_with_its_cost_and_without_its_waiting() {
        let _recorder = TEST_LOCK.lock().await;
        use axum::routing::{get, put};
        use tower::ServiceExt;
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let store = core.clone();
        let app = Router::new()
            .route(
                "/api/events/{eid}/data",
                get(move || {
                    let store = store.clone();
                    async move {
                        let _: Option<serde_json::Value> = store.get("t", "a").await.unwrap();
                        let _: Option<serde_json::Value> = store.get("t", "b").await.unwrap();
                        "0123456789"
                    }
                }),
            )
            .route(
                "/api/events/{eid}/queue",
                get(|axum::Extension(waited): axum::Extension<Waited>| async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    waited.add(300.0);
                    "[]"
                }),
            )
            .route("/api/events/{eid}/master", put(|| async { "{}" }));
        let app = attach(app, core);
        let event = "abcabcabcabcabcabcabcabcabcabc99";
        let call = |method: &str, path: &str| {
            axum::http::Request::builder().method(method).uri(format!("/api/events/{event}/{path}")).body(axum::body::Body::empty()).unwrap()
        };
        app.clone().oneshot(call("GET", "data")).await.unwrap();
        app.clone().oneshot(call("GET", "queue")).await.unwrap();
        app.clone().oneshot(call("PUT", "master")).await.unwrap();

        let recorder = recorder().lock().unwrap();
        let bucket = &recorder.buckets[&(event_scope(event), hour_of(chrono::Utc::now()))];
        let data = &bucket.routes["GET /api/events/{eid}/data"];
        assert_eq!(data.cost.storage_calls, 2, "two reads of the store");
        assert_eq!(data.cost.bytes_out, 10);
        let queue = &bucket.routes["GET /api/events/{eid}/queue"];
        assert!(queue.cost.waited_ms >= 300.0 && queue.ms_sum < 250.0, "waiting is not work: {queue:?}");
        assert!(bucket.routes.contains_key("PUT /api/events/{eid}/master"), "still a route");
        assert!(!bucket.commands.keys().any(|c| c.contains("master")), "a heartbeat is not a command: {:?}", bucket.commands.keys());
    }

    /// An old hour counted by several processes becomes one document with the same totals; a
    /// recent hour and a machine's upload are left as they are; and a reader sees the same
    /// numbers before and after.
    #[tokio::test]
    async fn old_hours_are_merged_into_one_document_without_changing_a_number() {
        let _recorder = TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let now = chrono::Utc::now();
        let old = hour_of(now - chrono::Duration::hours(5));
        let recent = hour_of(now);
        let hour_with = |requests: u64| Bucket { requests, ..Default::default() };
        for (instance, n) in [("p1", 3), ("p2", 4), ("p3", 5)] {
            core.set_untracked(NAMESPACE, &format!("global:{old}:{instance}"), &hour_with(n)).await.unwrap();
            core.set_untracked(NAMESPACE, &format!("global:{recent}:{instance}"), &hour_with(1)).await.unwrap();
        }
        core.set_untracked(NAMESPACE, &format!("machine:ev:{old}:laptop"), &hour_with(7)).await.unwrap();
        core.set_untracked(NAMESPACE, &format!("machine:ev:{old}:phone"), &hour_with(2)).await.unwrap();
        let since = hour_of(now - chrono::Duration::days(1));
        let before = global_hours(&core, &since).await.unwrap();

        assert_eq!(compact(&core, now).await.unwrap(), 3, "three documents folded into one");
        let keys = core.keys_by_prefix(NAMESPACE, "").await.unwrap();
        assert_eq!(keys.iter().filter(|k| k.contains(&old) && k.starts_with("global:")).count(), 1);
        assert_eq!(keys.iter().filter(|k| k.contains(&recent)).count(), 3, "a recent hour may still be written");
        assert_eq!(keys.iter().filter(|k| k.starts_with("machine:")).count(), 2, "a machine may send its hour again");
        let after = global_hours(&core, &since).await.unwrap();
        assert_eq!(before[&old].requests, 12);
        assert_eq!(after[&old].requests, 12);
        assert_eq!(after[&recent].requests, before[&recent].requests);
        assert_eq!(compact(&core, now).await.unwrap(), 0, "and nothing to do the second time");
    }

    #[test]
    fn the_race_travelling_and_changing_hands_is_counted() {
        ENABLED.store(true, Ordering::Relaxed);
        let event = "0123456789abcdef0123456789abcdef";
        sync_delay(event, "queued.collected", 1_500.0);
        sync_delay(event, "queued.confirmed", 4_000.0);
        sync_delay(event, "queued.confirmed", 45.0 * 60_000.0);
        sync_delay(event, "pushed.delay", -20.0);
        sync_delay(event, "made.up", 10.0);
        lease_event(event, "master.take", Some("zali"));
        lease_event(event, "master.return", Some("zali"));
        let recorder = recorder().lock().unwrap();
        let bucket = &recorder.buckets[&(event_scope(event), hour_of(chrono::Utc::now()))];
        let confirmed = &bucket.sync["queued.confirmed"];
        assert_eq!(confirmed.count, 2);
        assert_eq!(confirmed.quantile_in(&SYNC_BOUNDS_MS, 0.95), Some(3_600_000.0), "an hour's slot holds 45 minutes");
        assert_eq!(bucket.sync["queued.collected"].count, 1);
        assert!(!bucket.sync.contains_key("pushed.delay"), "clocks apart are not a delay");
        assert!(!bucket.sync.contains_key("made.up"), "the names are closed");
        assert_eq!(bucket.commands["master.take"].count, 1);
        assert_eq!(bucket.commands["master.return"].count, 1);
    }

    #[test]
    fn the_screen_that_asked_is_a_breakdown_of_its_own() {
        let ops = "/api/events/{eid}/operations";
        let path = "/api/events/fedcba9876543210fedcba9876543210/operations";
        assert_eq!(breakdown_of(ops, path, Some("sync-dialog".into())).as_deref(), Some("view=sync-dialog"));
        assert_eq!(breakdown_of(ops, path, None), None);
        assert_eq!(breakdown_of(ops, path, Some("Kiss Anna".into())), None, "a screen's name, not anything typed");
        let data = "/api/events/{eid}/plugins/{pid}/data/{collection}";
        let path = "/api/events/x/plugins/multiday/data/competitors";
        assert_eq!(
            breakdown_of(data, path, Some("changes-page".into())).as_deref(),
            Some("collection=competitors view=changes-page"),
        );
    }

    #[test]
    fn a_screen_is_named_without_its_event_or_ids() {
        assert_eq!(screen_of("/events/salgo-kupa-fd2d6544/stage/start_check?x=1"), "/events/{id}/stage/start_check");
        assert_eq!(screen_of("/events/x/stage/results/f543bd12"), "/events/{id}/stage/results/{id}");
        assert_eq!(screen_of("/events/public"), "/events/public");
    }

    #[test]
    fn one_operation_is_one_command_however_many_writes_it_took() {
        ENABLED.store(true, Ordering::Relaxed);
        let event = "fedcba9876543210fedcba9876543210";
        for n in 0..5 {
            commanded(Some(event), "entries.import", Some("op-import-1"), n == 3, Some("alice"));
        }
        commanded(Some(event), "start_check.mark_started", None, false, Some("bob"));
        commanded(Some(event), "start_check.mark_started", None, false, Some("bob"));
        let recorder = recorder().lock().unwrap();
        let bucket = &recorder.buckets[&(event_scope(event), hour_of(chrono::Utc::now()))];
        let import = &bucket.commands["entries.import"];
        assert_eq!((import.count, import.failed), (1, 1), "five writes, one press, one of them failed");
        let started = &bucket.commands["start_check.mark_started"];
        assert_eq!((started.count, started.users.len()), (2, 1));
    }

    #[test]
    fn a_pages_report_counts_screens_presses_and_cards() {
        ENABLED.store(true, Ordering::Relaxed);
        let event = "abcdefabcdefabcdefabcdefabcdef12";
        let entries: Vec<serde_json::Map<String, serde_json::Value>> = [
            serde_json::json!({ "kind": "nav", "to": "/events/cup-abc12345/stage/start_check" }),
            serde_json::json!({ "kind": "click", "name": "Kié?", "path": "/events/cup-abc12345/stage/start_check" }),
            serde_json::json!({ "kind": "click", "name": "Mentés", "dialog": "Hozzáadás", "path": "/events/cup/stage/competitors" }),
            serde_json::json!({ "kind": "click", "name": "  ", "path": "/events/cup/stage/competitors" }),
            serde_json::json!({ "kind": "station", "mode": "start", "card": "1", "outcome": "early" }),
            serde_json::json!({ "kind": "station", "mode": "start", "card": "1", "source": "station" }),
            serde_json::json!({ "kind": "station", "mode": "readout", "card": "1", "readout_id": "r1" }),
        ]
        .into_iter()
        .map(|v| v.as_object().unwrap().clone())
        .collect();
        page_usage(event, Some("anna"), &entries);
        let recorder = recorder().lock().unwrap();
        let bucket = &recorder.buckets[&(event_scope(event), hour_of(chrono::Utc::now()))];
        assert_eq!(bucket.screens["/events/{id}/stage/start_check"].count, 1);
        assert_eq!(bucket.presses["/events/{id}/stage/start_check · Kié?"].count, 1);
        assert_eq!(bucket.presses["/events/{id}/stage/competitors · Hozzáadás › Mentés"].count, 1);
        assert_eq!(bucket.presses.len(), 2, "a control with no name is not counted");
        assert_eq!(bucket.commands["station.start.early"].count, 1);
        assert_eq!(bucket.commands["readout.received"].count, 1);
        assert_eq!(bucket.commands.len(), 2, "the card's arrival is counted once, by its outcome");
    }

    #[test]
    fn a_key_reads_back_as_its_scope_and_hour() {
        assert_eq!(key_parts("global:2026-10-14T13:abc"), Some(("global", "2026-10-14T13")));
        assert_eq!(key_parts("event:ff:2026-10-14T13:abc"), Some(("event:ff", "2026-10-14T13")));
    }

    #[test]
    fn instances_sum_and_the_quantile_is_an_upper_bound() {
        let mut a = Bucket::default();
        for ms in [3.0, 4.0, 40.0, 900.0] {
            a.observe_latency(ms);
        }
        a.users.insert("u1".into());
        let mut b = Bucket::default();
        b.observe_latency(20000.0);
        b.users.insert("u1".into());
        b.users.insert("u2".into());
        a.merge(&b);
        assert_eq!(a.latency.iter().sum::<u64>(), 5);
        assert_eq!(a.users.len(), 2);
        assert_eq!(a.latency_quantile_ms(0.5), Some(50.0));
        // Past the last bound: reported as the last bound, not invented.
        assert_eq!(a.latency_quantile_ms(1.0), Some(10000.0));
        assert_eq!(Bucket::default().latency_quantile_ms(0.5), None);
    }

    #[test]
    fn a_browser_timing_is_kept_only_when_it_is_one() {
        ENABLED.store(true, Ordering::Relaxed);
        let event = "0123456789abcdef0123456789abcdef";
        let mut metrics = BTreeMap::new();
        metrics.insert("load.lcp".to_owned(), vec![800.0, 1800.0, f64::NAN, -1.0, 1e9]);
        metrics.insert("<script>".to_owned(), vec![10.0]);
        assert_eq!(client_timings(Some(event), &metrics), 2, "only the two real timings");
        let recorder = recorder().lock().unwrap();
        let bucket = &recorder.buckets[&(event_scope(event), hour_of(chrono::Utc::now()))];
        let lcp = &bucket.client["load.lcp"];
        assert_eq!(lcp.count, 2);
        assert_eq!(lcp.quantile_ms(0.5), Some(1000.0));
        assert_eq!(lcp.quantile_ms(1.0), Some(2000.0));
        assert!(!bucket.client.contains_key("<script>"));
    }

    #[test]
    fn a_report_has_every_hour_and_counts_a_person_once() {
        let now = chrono::Utc::now();
        let since = since(now, 1);
        let mut hours = BTreeMap::new();
        let mut b = Bucket { requests: 4, ..Bucket::default() };
        b.users.insert("u1".into());
        hours.insert(hour_of(now), b.clone());
        hours.insert(hour_of(now - chrono::Duration::hours(2)), b);
        let (report, users) = report(&hours, &since, now);
        assert_eq!(report.hours.len(), 24, "a day is twenty-four hours, empty ones included");
        assert_eq!(report.totals.requests, 8);
        assert_eq!(report.totals.users, 1);
        assert_eq!(users, vec![("u1".to_owned(), 2)]);
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn counts_are_written_summed_and_dropped_after_a_month() {
        let _recorder = TEST_LOCK.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let now = chrono::Utc::now();
        let hour = hour_of(now);
        let old = hour_of(now - chrono::Duration::days(RETENTION_DAYS + 1));
        let one = Bucket { requests: 2, ..Bucket::default() };
        let two = Bucket { requests: 3, ..Bucket::default() };
        core.set_untracked(NAMESPACE, &format!("global:{hour}:aaa"), &one).await.unwrap();
        core.set_untracked(NAMESPACE, &format!("global:{hour}:bbb"), &two).await.unwrap();
        core.set_untracked(NAMESPACE, &format!("global:{old}:aaa"), &one).await.unwrap();
        core.set_untracked(NAMESPACE, &format!("event:e1:{hour}:aaa"), &two).await.unwrap();

        let read = global_hours(&core, &old).await.unwrap();
        assert_eq!(read[&hour].requests, 5, "two instances of one hour are one hour");
        assert_eq!(read.len(), 2, "the event's hours are not the deployment's");
        assert_eq!(per_event(&core, &hour).await.unwrap()["e1"].requests, 3);

        assert_eq!(prune(&core, now).await.unwrap(), 1);
        assert_eq!(global_hours(&core, &old).await.unwrap().len(), 1);
    }
}
