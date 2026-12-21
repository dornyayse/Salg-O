use anyhow::Result;
use serde_json::Value;
use serde::{Serialize, de::DeserializeOwned};
use steel_db::JsonType;

use super::{Core, helpers::db_key};

impl Core {
    pub async fn get<T: DeserializeOwned>(&self, namespace: &str, key: &str) -> Result<Option<T>> {
        self.db.get(&db_key(namespace, key)).await
    }

    pub async fn get_path<T: DeserializeOwned>(
        &self,
        namespace: &str,
        key: &str,
        path: &str,
    ) -> Result<Option<T>> {
        self.db.get_path(&db_key(namespace, key), path).await
    }

    pub async fn arr_len(&self, namespace: &str, key: &str, path: &str) -> Result<Option<usize>> {
        self.db.arr_len(&db_key(namespace, key), path).await
    }

    pub async fn arr_index<T: Serialize>(
        &self,
        namespace: &str,
        key: &str,
        path: &str,
        value: &T,
    ) -> Result<Option<i64>> {
        self.db.arr_index(&db_key(namespace, key), path, value).await
    }

    pub async fn str_len(&self, namespace: &str, key: &str, path: &str) -> Result<Option<usize>> {
        self.db.str_len(&db_key(namespace, key), path).await
    }

    pub async fn obj_keys(
        &self,
        namespace: &str,
        key: &str,
        path: &str,
    ) -> Result<Option<Vec<String>>> {
        self.db.obj_keys(&db_key(namespace, key), path).await
    }

    pub async fn obj_len(&self, namespace: &str, key: &str, path: &str) -> Result<Option<usize>> {
        self.db.obj_len(&db_key(namespace, key), path).await
    }

    pub async fn type_of(
        &self,
        namespace: &str,
        key: &str,
        path: &str,
    ) -> Result<Option<JsonType>> {
        self.db.type_of(&db_key(namespace, key), path).await
    }

    pub async fn mget<T: DeserializeOwned + Send + 'static>(
        &self,
        namespace: &str,
        keys: &[&str],
        path: &str,
    ) -> Result<Vec<Option<T>>> {
        let full: Vec<String> = keys.iter().map(|k| db_key(namespace, k)).collect();
        let refs: Vec<&str> = full.iter().map(String::as_str).collect();
        self.db.mget(&refs, path).await
    }

    /// Returns `(relative_key, value)` pairs for every key in `namespace` whose
    /// relative key starts with `prefix`. Pass `prefix = ""` to list everything.
    pub async fn get_by_prefix<T: DeserializeOwned + Send + 'static>(
        &self,
        namespace: &str,
        prefix: &str,
        path: &str,
    ) -> Result<Vec<(String, T)>> {
        let listing = Listing::of(namespace, prefix);
        let raw = self.db.range::<T>(listing.range().at(path)).await?;
        Ok(raw.into_iter().map(|(full, val)| (listing.relative(full), val)).collect())
    }

    /// The keys [`get_by_prefix`](Self::get_by_prefix) would return, relative to the
    /// namespace, without reading the documents behind them.
    ///
    /// For a caller that has to look at all of something to answer about a little of it.
    /// The audit trail sorts and pages a race's whole history to return twenty rows, and
    /// its sort key is inside the change key — so it can page on keys and fetch only the
    /// documents it is going to return.
    pub async fn keys_by_prefix(&self, namespace: &str, prefix: &str) -> Result<Vec<String>> {
        let listing = Listing::of(namespace, prefix);
        let keys = self.db.keys(listing.range()).await?;
        Ok(keys.into_iter().map(|full| listing.relative(full)).collect())
    }

    /// How many documents [`get_by_prefix`](Self::get_by_prefix) would return, without
    /// reading any of them.
    ///
    /// The same range, the same exclusion of the change log — only the answer is a number,
    /// so neither backend fetches a document to produce it. Worth its own method because
    /// `get_by_prefix(..).len()` is the expensive way to ask a cheap question, and the
    /// readiness checks on the event overview were asking it of a collection holding seven
    /// thousand competitors.
    pub async fn count(&self, namespace: &str, prefix: &str) -> Result<usize> {
        self.db.count(Listing::of(namespace, prefix).range()).await
    }

    /// [`count`](Self::count) for several `(namespace, prefix)` pairs in one storage call.
    pub async fn count_many(&self, wanted: &[(&str, &str)]) -> Result<Vec<usize>> {
        let listings: Vec<Listing> = wanted.iter().map(|(ns, prefix)| Listing::of(ns, prefix)).collect();
        let ranges: Vec<_> = listings.iter().map(Listing::range).collect();
        self.db.count_many(&ranges).await
    }
}

/// The storage range one namespace-relative prefix names.
///
/// Owns its strings because [`steel_db::Range`] borrows, and exists so that listing a
/// namespace, counting it and taking its keys cannot come to different conclusions about
/// which keys are in it.
struct Listing {
    /// Namespace prefix, stripped back off the keys that come out.
    ns_strip: String,
    /// The full storage prefix being listed.
    db_prefix: String,
    /// The tracker's own keys' prefix, when they are to be left out.
    log_prefix: Option<String>,
}

impl Listing {
    /// What every key the tracker keeps beside the documents begins with.
    const RESERVED: &'static str = "_";

    fn of(namespace: &str, prefix: &str) -> Self {
        let ns_strip = super::helpers::db_namespace_prefix(namespace);
        let db_prefix = format!("{ns_strip}{prefix}");
        // The change log shares the namespace prefix, so a listing of the data would
        // otherwise hand back audit entries as if they were documents. Typed callers were
        // only accidentally safe — a `ChangeEntry` fails to deserialize as their `T` — but
        // anything reading as `serde_json::Value` accepts them happily.
        //
        // Asking for the log explicitly still works: conflict detection and revert scan with
        // a `_change:` prefix, and must keep getting entries back.
        //
        // Not only the log: every key beginning with `_` is the tracker's own — the log, its
        // time index (`_bytime:`) and that index's marker — and no document key starts with
        // one, so a listing of documents leaves all of them out. A caller asking for one of
        // them by its prefix gets it.
        let log_prefix = (!prefix.starts_with(Self::RESERVED)).then(|| format!("{ns_strip}{}", Self::RESERVED));
        Self { ns_strip, db_prefix, log_prefix }
    }

    /// Said to the *backend* rather than filtered afterwards, because filtering afterwards
    /// still pays for them: listing five hundred competitors matched a thousand keys and
    /// fetched, sent and parsed all of them to throw half away.
    fn range(&self) -> steel_db::Range<'_> {
        let range = steel_db::Range::new(&self.db_prefix);
        match &self.log_prefix {
            Some(log) => range.without(log),
            None => range,
        }
    }

    fn relative(&self, full: String) -> String {
        full.strip_prefix(&self.ns_strip).map(str::to_owned).unwrap_or(full)
    }
}

// ── the history in time order ─────────────────────────────────────────────────

/// How many change-log entries a fill of the time index reads at once.
const FILL_PAGE: usize = 500;

/// Namespaces this process has seen a complete time index for, so the marker is read once.
fn indexed() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static INDEXED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    INDEXED.get_or_init(Default::default)
}

impl Core {
    /// Up to `limit` of a namespace's changes, newest first and each strictly before the
    /// time-index key `before` when given: `(key, summary)`, the key relative to the namespace
    /// (`_bytime:{ts}:{seq}:{target}`), the summary as [`steel_db::time_index`] writes it —
    /// `change` (the entry's own key), `ts`, `target`, `method`, `path`, `context`.
    ///
    /// Call [`ensure_time_index`](Self::ensure_time_index) first for a namespace that may
    /// hold changes from before the index existed.
    pub async fn newest_changes(
        &self,
        namespace: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, Value)>> {
        let ns = super::helpers::db_namespace_prefix(namespace);
        let prefix = format!("{ns}{}", steel_db::time_index::MARKER);
        let before = before.map(|b| format!("{ns}{b}"));
        let found = self.db.newest(&prefix, before.as_deref(), limit).await?;
        Ok(found
            .into_iter()
            .map(|(key, value)| (key.strip_prefix(&ns).map(str::to_owned).unwrap_or(key), value))
            .collect())
    }

    /// A namespace's changes stamped `from` or later, oldest first — `(time-index key relative
    /// to the namespace, document, time)` — **and the length of its change log at that same
    /// instant**. From the index's keys alone, which hold all three; no entry is read.
    pub async fn changes_from_with_count(&self, namespace: &str, from: &str) -> Result<(Vec<(String, String, String)>, usize)> {
        let ns = super::helpers::db_namespace_prefix(namespace);
        let prefix = format!("{ns}{}", steel_db::time_index::MARKER);
        let (keys, count) = self.db.keys_from_with_count(&prefix, &format!("{prefix}{from}"), &format!("{ns}_change:")).await?;
        let listed = keys
            .into_iter()
            .filter_map(|key| {
                let rel = key.strip_prefix(&ns)?.to_owned();
                let (ts, target) = steel_db::time_index::parts_of(&rel)?;
                Some((rel.clone(), target.to_owned(), ts.to_owned()))
            })
            .collect();
        Ok((listed, count))
    }

    /// Makes sure every change in `namespace` has its time-index entry: a namespace written
    /// before the index existed gets one from its entries, once, and is then marked complete
    /// (`steel_db::time_index::COMPLETE`). Writes made meanwhile index themselves, and writing
    /// an entry that exists writes the same thing again, so a fill racing a write is harmless.
    pub async fn ensure_time_index(&self, namespace: &str) -> Result<()> {
        if indexed().lock().map(|known| known.contains(namespace)).unwrap_or(false) {
            return Ok(());
        }
        // One filling at a time: a race opened by fifteen organisers in one second is still
        // one namespace to look at, and a fill is a namespace's whole change log read.
        static FILLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _one = FILLING.lock().await;
        if indexed().lock().map(|known| known.contains(namespace)).unwrap_or(false) {
            return Ok(());
        }
        let ns = super::helpers::db_namespace_prefix(namespace);
        let marker = format!("{ns}{}", steel_db::time_index::COMPLETE);
        if self.db.get::<Value>(&marker).await?.is_none() {
            // **Counted before it is read.** Every write since the index existed wrote its
            // entry in the same transaction, so a namespace made since then is complete and
            // only unmarked — and reading a large race's whole log to find that out was a
            // quarter of a gigabyte on the first request after it arrived.
            let counts = self.count_many(&[(namespace, "_change:"), (namespace, steel_db::time_index::MARKER)]).await?;
            let mut filled = 0;
            if counts[0] != counts[1] {
                let keys = self.db.key_names(&format!("{ns}_change:")).await?;
                for page in keys.chunks(FILL_PAGE) {
                    let page: Vec<&str> = page.iter().map(String::as_str).collect();
                    let entries: Vec<Option<Value>> = self.db.mget(&page, "$").await?;
                    let made: Vec<(String, Value)> = page
                        .iter()
                        .zip(entries)
                        .filter_map(|(key, entry)| steel_db::time_index::entry_for(key, &entry?))
                        .collect();
                    filled += made.len();
                    let triples: Vec<(&str, &str, Value)> = made.iter().map(|(key, summary)| (key.as_str(), "$", summary.clone())).collect();
                    self.db.mset(&triples).await?;
                }
                tracing::info!(namespace, filled, "filled the time index of a namespace's changes");
            }
            self.db.set(&marker, &serde_json::json!({ "filled": filled, "at": super::helpers::now_ts() })).await?;
        }
        if let Ok(mut known) = indexed().lock() {
            known.insert(namespace.to_owned());
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "local"))]
mod time_index_tests {
    use super::*;

    /// Tracked writes are read back newest first across documents, a page at a time; and a
    /// namespace holding only entries from before the index gets one the first time it is
    /// asked for, after which it reads the same way.
    #[tokio::test]
    async fn changes_read_back_in_time_order_old_ones_included() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        let ctx = serde_json::json!({ "actor": "zali" });
        for doc in ["b", "a", "c"] {
            core.set("ns", doc, &serde_json::json!({ "doc": doc }), ctx.clone()).await.unwrap();
        }
        core.ensure_time_index("ns").await.unwrap();
        let newest = core.newest_changes("ns", None, 2).await.unwrap();
        let targets: Vec<_> = newest.iter().map(|(_, v)| v["target"].as_str().unwrap().to_owned()).collect();
        assert_eq!(targets, ["c", "a"]);
        let rest = core.newest_changes("ns", Some(&newest[1].0), 5).await.unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].1["target"], "b");

        // An old namespace: a change entry with no time-index entry beside it.
        let old = "{old}:_change:x:2026-01-01T10:00:00.000000000Z:0000000001";
        core.db.set(old, &serde_json::json!({ "method": "set", "context": { "actor": "anna" } })).await.unwrap();
        assert!(core.newest_changes("old", None, 5).await.unwrap().is_empty());
        core.ensure_time_index("old").await.unwrap();
        let filled = core.newest_changes("old", None, 5).await.unwrap();
        assert_eq!(filled.len(), 1);
        assert_eq!(filled[0].1["context"]["actor"], "anna");
    }
}
