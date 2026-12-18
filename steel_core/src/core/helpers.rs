use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use serde_json::Value;

/// The storage key for one document, with the namespace as a Redis **hash tag**.
///
/// The braces are not decoration. A clustered Redis hashes only what is inside `{...}`
/// when deciding which shard a key lives on, and every atomic write here touches *two*
/// keys — the document and its change-log entry — inside one transaction. Without the tag
/// those two hash to different slots and a clustered Redis refuses the transaction
/// outright: `CrossSlot: Keys in request don't hash to the same slot`. Azure Managed Redis
/// is clustered even on its smallest tier, so this is the difference between the audit
/// trail working and every write failing.
///
/// Tagging by *namespace* rather than by key is what makes it work: an event's documents
/// and their history share a namespace, so they share a slot, and the transaction is
/// legal. It also keeps a prefix scan on one shard, which is what makes listing cheap.
/// The cost is that one namespace cannot be spread across shards — fine here, where a
/// namespace is one race.
///
/// redb ignores all of this: to it a key is bytes.
pub(crate) fn db_key(namespace: &str, key: &str) -> String {
    format!("{{{namespace}}}:{key}")
}

/// The prefix every key of one namespace begins with, braces included.
pub(crate) fn db_namespace_prefix(namespace: &str) -> String {
    format!("{{{namespace}}}:")
}

// Last nanosecond timestamp handed out, so `now_ts` is strictly increasing even if
// the wall clock stalls or steps backwards. A monotonic timestamp guarantees that
// change-log keys never collide and always sort in commit order.
static LAST_NANOS: AtomicU64 = AtomicU64::new(0);
// Per-process sequence appended to every change-log key, guaranteeing uniqueness
// even for backdated entries that share an explicit timestamp.
static SEQ: AtomicU64 = AtomicU64::new(0);

/// A strictly-monotonic RFC3339 nanosecond timestamp (UTC, `Z`-suffixed, fixed width).
///
/// Two calls in the same nanosecond — or a clock stepped backwards by NTP — still
/// yield distinct, increasing values, so timestamped keys never overwrite each other.
/// Exposed so callers outside this crate can stamp their own records with the *same*
/// clock the change trail uses. Two timestamp sources would sort against each other
/// almost right, which is worse than sorting wrong.
pub fn now_ts() -> String {
    let now = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().max(0) as u64;
    let mut last = LAST_NANOS.load(Ordering::Relaxed);
    let chosen = loop {
        let candidate = now.max(last + 1);
        match LAST_NANOS.compare_exchange_weak(last, candidate, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => break candidate,
            Err(observed) => last = observed,
        }
    };
    format_nanos(chosen)
}

fn format_nanos(nanos: u64) -> String {
    let secs = (nanos / 1_000_000_000) as i64;
    let sub = (nanos % 1_000_000_000) as u32;
    chrono::DateTime::<chrono::Utc>::from_timestamp(secs, sub)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

/// Relative change-log key: `_change:{key}:{ts}:{seq}`.
///
/// `ts` (fixed-width RFC3339 nanos) is the primary sort component, so a prefix-scan
/// returns entries in commit order; the zero-padded `seq` makes the key unique and
/// breaks ties between entries sharing an explicit (backdated) timestamp.
pub(crate) fn change_rel_key(key: &str, ts: &str) -> String {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed) % 10_000_000_000;
    format!("_change:{key}:{ts}:{seq:010}")
}

/// Whether two operation paths touch overlapping regions of a document.
///
/// Disjoint sibling paths (`$.a` vs `$.b`) do not overlap; equal paths, or a path
/// that is an ancestor of the other (`$.a` vs `$.a.b`), do. The document root (`$`
/// or `None`) overlaps everything.
pub(crate) fn paths_overlap(a: Option<&str>, b: Option<&str>) -> bool {
    let pa = to_pointer(a.unwrap_or("$"));
    let pb = to_pointer(b.unwrap_or("$"));
    pa.is_empty()
        || pb.is_empty()
        || pa == pb
        || pa.starts_with(&format!("{pb}/"))
        || pb.starts_with(&format!("{pa}/"))
}

// Converts a JSONPath (`$.a[0].b`) to a JSON-Pointer-like string (`/a/0/b`); root → "".
fn to_pointer(path: &str) -> String {
    let s = path.strip_prefix('$').unwrap_or(path);
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '.' | '[' => out.push('/'),
            ']' => {}
            c => out.push(c),
        }
    }
    out
}

pub(super) fn get_param_value<'a>(params: Option<&'a Value>, field: &str) -> Result<&'a Value> {
    params
        .and_then(|p| p.get(field))
        .ok_or_else(|| anyhow::anyhow!("change entry missing required param '{field}'"))
}
