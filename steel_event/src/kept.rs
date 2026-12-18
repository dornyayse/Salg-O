//! A namespace's documents, read again only when something has been written to it.
//!
//! The same revision `crate::snapshot` uses — the length of the namespace's change log, which
//! every tracked write lengthens (`docs/PERFORMANCE.md`) — for stores that are polled and
//! filtered rather than computed over: the change queue, which every open tab of a borrowed
//! race asks about and which holds every change the venue has made all day.
//!
//! No single-flight, unlike the snapshot, so it needs no runtime: two callers arriving together
//! after a write may both read, and either answer is current.
//!
//! **A namespace written untracked** — the queue, since `docs/ARCHIVING.md`'s *Part 1* — moves no
//! log, so its writer stamps [`REVISION_KEY`] with a fresh token after every write, and the
//! revision is the log's length and that token together. Stamped *after* the data, so a reader
//! that sees the new token sees the new data; one that sees the old token at worst reads twice.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::Result;
use serde::de::DeserializeOwned;
use steel_core::Core;

/// Namespaces kept per process. Past it, the oldest read is dropped.
const KEEP: usize = 64;

/// The token an untracked namespace's writer stamps after each write — see the module header.
/// Starts with `_`, so no document listing returns it.
pub const REVISION_KEY: &str = "_revision";

/// Marks `namespace` written, for a namespace written untracked. Call after the write.
pub async fn stamp(core: &Core, namespace: &str) -> Result<()> {
    core.set_untracked(namespace, REVISION_KEY, &uuid::Uuid::new_v4().simple().to_string()).await
}

type Held = ((usize, Option<String>), u64, Arc<dyn Any + Send + Sync>);

fn kept() -> &'static Mutex<HashMap<(String, TypeId), Held>> {
    static KEPT: OnceLock<Mutex<HashMap<(String, TypeId), Held>>> = OnceLock::new();
    KEPT.get_or_init(Default::default)
}

fn tick() -> u64 {
    static CLOCK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    CLOCK.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Every document in `namespace` as `T`, with its key — `Core::get_by_prefix(ns, "", "$")` —
/// from this process's copy while the namespace's change log is the length it was.
pub async fn listing<T>(core: &Core, namespace: &str) -> Result<Arc<Vec<(String, T)>>>
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    // Counted before reading, so data newer than its label is the worst case, never older.
    let revision = (
        core.count(namespace, "_change:").await?,
        core.get::<String>(namespace, REVISION_KEY).await?,
    );
    let key = (namespace.to_owned(), TypeId::of::<T>());
    if let Ok(mut kept) = kept().lock()
        && let Some((held, used, docs)) = kept.get_mut(&key)
        && *held == revision
        && let Ok(docs) = docs.clone().downcast::<Vec<(String, T)>>()
    {
        *used = tick();
        return Ok(docs);
    }
    let docs = Arc::new(core.get_by_prefix::<T>(namespace, "", "$").await?);
    if let Ok(mut kept) = kept().lock() {
        if kept.len() >= KEEP
            && !kept.contains_key(&key)
            && let Some(oldest) = kept.iter().min_by_key(|(_, (_, used, _))| *used).map(|(k, _)| k.clone())
        {
            kept.remove(&oldest);
        }
        kept.insert(key, (revision, tick(), docs.clone()));
    }
    Ok(docs)
}
