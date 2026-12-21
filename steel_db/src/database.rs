use anyhow::Result;
use serde::{de::DeserializeOwned, Serialize};
use tracing::instrument;

/// A single operation inside an atomic [`Database::execute_batch`] call.
/// One key as it is stored, whatever it is — what an archive carries (`export_prefix`,
/// `import_raw`). Redis holds two kinds: JSON documents, and the sorted sets that index a
/// namespace's keys; redb holds documents only.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum RawValue {
    Json { v: serde_json::Value },
    SortedSet { m: Vec<(String, f64)> },
}

#[derive(Debug)]
pub enum BatchOp {
    Set { key: String, value: serde_json::Value },
    Delete { key: String },
    SetPath { key: String, path: String, value: serde_json::Value },
    DeletePath { key: String, path: String },
}

/// A data write paired with the change-log entry that records it, for
/// [`Database::commit_change`] / [`Database::commit_changes`].
///
/// The pre-image of the data at `path` is captured into the log entry's
/// `prev_value` field, and the data write and the log write are committed in the
/// **same transaction** — so the recorded `prev_value` matches exactly what the
/// write overwrote, with no read-then-write window. A delete whose target is
/// already absent is a no-op: neither the data nor the log entry is written.
#[derive(Debug)]
pub struct ChangeWrite {
    pub key: String,
    /// `None` ⇒ the whole key (document root); `Some` ⇒ a JSONPath within it.
    pub path: Option<String>,
    /// `Some` ⇒ set the path to this value; `None` ⇒ delete the path.
    pub value: Option<serde_json::Value>,
    pub log_key: String,
    /// The change entry as a JSON object; its `prev_value` field is injected before writing.
    pub log_entry: serde_json::Value,
}

/// A read-modify-write mutation whose new value depends on the current value at the
/// path. Applied atomically with its change-log entry by [`Database::commit_rmw`].
#[derive(Debug, Clone)]
pub enum Mutation {
    ArrAppend { value: serde_json::Value },
    ArrInsert { index: i64, value: serde_json::Value },
    ArrPop { index: i64 },
    ArrTrim { start: i64, stop: i64 },
    NumIncr { delta: f64 },
    Toggle,
    Clear,
    StrAppend { suffix: String },
}

/// A read-modify-write paired with the change-log entry that records it, for
/// [`Database::commit_rmw`].
///
/// The mutation is computed from the current value at `path` and applied together
/// with the log entry **atomically** — on `local` inside one redb write transaction,
/// on `online` (Redis) via a server-side compare-and-set with retry — so concurrent
/// writers can never lose an update. The pre-image at `path` is captured into the log
/// entry's `prev_value`. A mutation against a missing/wrong-typed target is a no-op:
/// nothing is written and `commit_rmw` returns `None`.
#[derive(Debug)]
pub struct RmwWrite {
    pub key: String,
    /// JSONPath of the value to mutate (`"$"` for the whole document).
    pub path: String,
    pub mutation: Mutation,
    pub log_key: String,
    /// The change entry as a JSON object; its `prev_value` field is injected before writing.
    pub log_entry: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsonType {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Object,
    Array,
}

#[cfg(feature = "local")]
use crate::local;
#[cfg(feature = "redis")]
use crate::redis_backend;

#[derive(Clone)]
enum Inner {
    #[cfg(feature = "local")]
    Local(local::Database),
    #[cfg(feature = "redis")]
    Redis(redis_backend::Database),
}

/// One prefix listing, and what to leave out of it.
///
/// The `path` is the JSONPath each value is read at, as everywhere else in this API.
#[derive(Debug, Clone, Copy)]
pub struct Range<'a> {
    /// Every key returned starts with this.
    pub prefix: &'a str,
    /// A sub-prefix to skip, if any.
    ///
    /// A namespace holds documents and their change log under one prefix, so a listing of
    /// the documents has to exclude the log. Doing it here rather than in the caller is the
    /// whole point: what is excluded is never fetched, never sent and never parsed.
    pub without: Option<&'a str>,
    /// The JSONPath to read each value at. `"$"` is the whole document.
    pub path: &'a str,
}

impl<'a> Range<'a> {
    /// Everything under `prefix`, whole documents.
    pub fn new(prefix: &'a str) -> Self {
        Self { prefix, without: None, path: "$" }
    }

    /// Reads each value at `path` rather than whole.
    pub fn at(mut self, path: &'a str) -> Self {
        self.path = path;
        self
    }

    /// Skips the keys that start with `without`.
    pub fn without(mut self, without: &'a str) -> Self {
        self.without = Some(without);
        self
    }

    /// Whether `key` belongs to this range.
    pub fn admits(&self, key: &str) -> bool {
        key.starts_with(self.prefix) && !self.without.is_some_and(|w| key.starts_with(w))
    }
}

/// Cloning shares the same underlying backend handle — an `Arc` for redb, a
/// multiplexed connection for Redis — so clones address one database, not copies
/// of it. This is what lets several stores sit over a single database.
#[derive(Clone)]
pub struct Database {
    inner: Inner,
}

impl Database {
    #[cfg(feature = "local")]
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Self> {
        Ok(Self { inner: Inner::Local(local::Database::open(path)?) })
    }

    #[cfg(feature = "redis")]
    pub async fn connect(url: &str) -> Result<Self> {
        let _call = crate::usage::Call::start();
        Ok(Self { inner: Inner::Redis(redis_backend::Database::connect(url).await?) })
    }

    #[instrument(level = "trace", skip(self))]
    pub async fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let _call = crate::usage::Call::start();
        let result = match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.get(key).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.get(key).await,
        };
        if let Ok(ref v) = result {
            tracing::trace!(hit = v.is_some());
        }
        result
    }

    #[instrument(level = "debug", skip(self, value))]
    pub async fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.set(key, value).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.set(key, value).await,
        }
    }

    /// Gets the value at `path` within the JSON stored at `key`.
    /// `path` uses JSONPath notation, e.g. `"$"`, `"$.field"`, `"$.a[0].b"`.
    #[instrument(level = "trace", skip(self))]
    pub async fn get_path<T: DeserializeOwned>(&self, key: &str, path: &str) -> Result<Option<T>> {
        let _call = crate::usage::Call::start();
        let result = match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.get_path(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.get_path(key, path).await,
        };
        if let Ok(ref v) = result {
            tracing::trace!(hit = v.is_some());
        }
        result
    }

    /// Sets the value at `path` within the JSON stored at `key`.
    /// `path` uses JSONPath notation, e.g. `"$"`, `"$.field"`, `"$.a[0].b"`.
    /// For non-root paths the key must already exist.
    #[instrument(level = "debug", skip(self, value))]
    pub async fn set_path<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.set_path(key, path, value).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.set_path(key, path, value).await,
        }
    }

    /// Deletes the value stored at `key`.
    #[instrument(level = "info", skip(self))]
    pub async fn delete(&self, key: &str) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.delete(key).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.delete(key).await,
        }
    }

    /// Removes the node at `path` within the JSON stored at `key`.
    /// `path` uses JSONPath notation, e.g. `"$.field"`, `"$.a[0]"`.
    /// No-ops if the key or path does not exist.
    #[instrument(level = "info", skip(self))]
    pub async fn delete_path(&self, key: &str, path: &str) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.delete_path(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.delete_path(key, path).await,
        }
    }

    /// Appends `value` to the JSON array at `path` in `key`.
    /// Returns the new array length, or `None` if the key or path does not exist / is not an array.
    #[instrument(level = "debug", skip(self, value))]
    pub async fn arr_append<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.arr_append(key, path, value).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.arr_append(key, path, value).await,
        }
    }

    /// Inserts `value` before `index` in the JSON array at `path` in `key`.
    /// Returns the new array length, or `None` if the key or path does not exist / is not an array.
    /// Returns an error if `index` is out of bounds.
    #[instrument(level = "debug", skip(self, value))]
    pub async fn arr_insert<T: Serialize>(&self, key: &str, path: &str, index: i64, value: &T) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.arr_insert(key, path, index, value).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.arr_insert(key, path, index, value).await,
        }
    }

    /// Removes and returns the element at `index` from the JSON array at `path` in `key`.
    /// Supports negative indices (`-1` = last element).
    /// Returns `None` if the key/path does not exist or the array is empty.
    #[instrument(level = "debug", skip(self))]
    pub async fn arr_pop<T: DeserializeOwned>(&self, key: &str, path: &str, index: i64) -> Result<Option<T>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.arr_pop(key, path, index).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.arr_pop(key, path, index).await,
        }
    }

    /// Trims the JSON array at `path` in `key` to the inclusive range `[start, stop]`.
    /// Supports negative indices. Returns the new length, or `None` if key/path does not exist.
    #[instrument(level = "debug", skip(self))]
    pub async fn arr_trim(&self, key: &str, path: &str, start: i64, stop: i64) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.arr_trim(key, path, start, stop).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.arr_trim(key, path, start, stop).await,
        }
    }

    /// Returns the length of the JSON array at `path` in `key`,
    /// or `None` if the key/path does not exist or is not an array.
    #[instrument(level = "trace", skip(self))]
    pub async fn arr_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.arr_len(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.arr_len(key, path).await,
        }
    }

    /// Returns the index of the first occurrence of `value` in the JSON array at `path` in `key`.
    /// Returns `Some(-1)` if the value is not found, `None` if the key/path does not exist or is not an array.
    #[instrument(level = "trace", skip(self, value))]
    pub async fn arr_index<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<Option<i64>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.arr_index(key, path, value).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.arr_index(key, path, value).await,
        }
    }

    /// Increments the number at `path` in `key` by `delta`.
    /// Returns the new value, or `None` if the key does not exist.
    #[instrument(level = "debug", skip(self))]
    pub async fn num_incr(&self, key: &str, path: &str, delta: f64) -> Result<Option<f64>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.num_incr(key, path, delta).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.num_incr(key, path, delta).await,
        }
    }

    /// Toggles the boolean at `path` in `key`.
    /// Returns the new value, or `None` if the key does not exist or the value is not a boolean.
    #[instrument(level = "debug", skip(self))]
    pub async fn toggle(&self, key: &str, path: &str) -> Result<Option<bool>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.toggle(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.toggle(key, path).await,
        }
    }

    /// Clears the value at `path` in `key`: empties arrays/objects, sets numbers to 0.
    /// Returns the count of values that were actually changed (0 if already clear or key missing).
    #[instrument(level = "debug", skip(self))]
    pub async fn clear(&self, key: &str, path: &str) -> Result<usize> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.clear(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.clear(key, path).await,
        }
    }

    /// Appends `suffix` to the string at `path` in `key`.
    /// Returns the new string length, or `None` if the key does not exist or the value is not a string.
    #[instrument(level = "debug", skip(self))]
    pub async fn str_append(&self, key: &str, path: &str, suffix: &str) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.str_append(key, path, suffix).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.str_append(key, path, suffix).await,
        }
    }

    /// Returns the byte length of the string at `path` in `key`,
    /// or `None` if the key does not exist or the value is not a string.
    #[instrument(level = "trace", skip(self))]
    pub async fn str_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.str_len(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.str_len(key, path).await,
        }
    }

    /// Returns the keys of the object at `path` in `key`,
    /// or `None` if the key does not exist or the value is not an object.
    #[instrument(level = "trace", skip(self))]
    pub async fn obj_keys(&self, key: &str, path: &str) -> Result<Option<Vec<std::string::String>>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.obj_keys(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.obj_keys(key, path).await,
        }
    }

    /// Returns the number of keys in the object at `path` in `key`,
    /// or `None` if the key does not exist or the value is not an object.
    #[instrument(level = "trace", skip(self))]
    pub async fn obj_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.obj_len(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.obj_len(key, path).await,
        }
    }

    /// Returns the value at `path` for each key in `keys`.
    /// Missing keys produce `None` entries in the result.
    #[instrument(level = "trace", skip(self))]
    pub async fn mget<T: DeserializeOwned + Send + 'static>(&self, keys: &[&str], path: &str) -> Result<Vec<Option<T>>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.mget(keys, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.mget(keys, path).await,
        }
    }

    /// Returns all `(key, value)` pairs where the key starts with `prefix` and `path` resolves to `T`.
    /// Entries where the path does not exist or the value cannot be deserialized as `T` are omitted.
    #[instrument(level = "debug", skip(self))]
    pub async fn get_by_prefix<T: DeserializeOwned + Send + 'static>(&self, prefix: &str, path: &str) -> Result<Vec<(String, T)>> {
        let _call = crate::usage::Call::start();
        self.range(Range::new(prefix).at(path)).await
    }

    /// A prefix listing, with the parts of the range the caller does not want left unread.
    ///
    /// The reason this exists rather than a bare prefix: a namespace holds documents *and*
    /// the change-log entries that record them, under one prefix. Listing five hundred
    /// competitors matched a thousand keys, fetched all of them and threw half away —
    /// twice the bytes over the wire and twice the JSON parsed, for nothing. `Range::without`
    /// says so to the backend, which skips them before it reads.
    #[instrument(level = "debug", skip(self))]
    pub async fn range<T: DeserializeOwned + Send + 'static>(
        &self,
        range: Range<'_>,
    ) -> Result<Vec<(String, T)>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.range(range).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.range(range).await,
        }
    }

    /// The keys the range holds, in order, without reading the documents behind them.
    ///
    /// For the caller that has to see the whole of something to answer about a small part
    /// of it — the audit trail sorts and pages a race's entire history to return twenty
    /// rows. The sort key and most of the filters are in the key itself, so the documents
    /// only have to be fetched for the page that is actually returned. Reading all of them
    /// first meant every `prev_value` in the trail, each a verbatim copy of a competitor,
    /// over the wire and through serde, to be dropped.
    #[instrument(level = "debug", skip(self))]
    pub async fn keys(&self, range: Range<'_>) -> Result<Vec<String>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.keys(range).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.keys_in(range).await,
        }
    }

    /// How many keys the range holds, without reading any of them.
    ///
    /// A count is the cheapest question there is and it was being answered the most
    /// expensive way: `range().len()` fetched every document, sent it over the wire and
    /// parsed it, to produce a number. On the event overview's readiness checks that was
    /// 545 KB of competitor JSON to learn that a collection is not empty — 76 ms for a
    /// two-byte answer.
    ///
    /// Both backends now answer from the keys alone. Redis counts inside the index with
    /// `ZLEXCOUNT`, which is `O(log N)` and touches no document at all; redb walks the key
    /// range in one read transaction without deserialising a value.
    #[instrument(level = "debug", skip(self))]
    pub async fn count(&self, range: Range<'_>) -> Result<usize> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.count(range).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.count(range).await,
        }
    }

    /// The keys under `prefix` from the key `from` on (ascending), and how many keys are under
    /// `counted` — **both as of one instant** on Redis, where a namespace's listing and a
    /// count of it taken one after the other disagree whenever somebody writes in between.
    /// What tells exactly which changes a copy of a namespace has not seen
    /// ([`crate::time_index`]): the time-index keys since a moment, and the log's length.
    #[instrument(level = "debug", skip(self))]
    pub async fn keys_from_with_count(&self, prefix: &str, from: &str, counted: &str) -> Result<(Vec<String>, usize)> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => {
                // One process writes a local store, and its writers wait for this to return.
                let keys = db.keys(Range::new(prefix)).await?.into_iter().filter(|k| k.as_str() >= from).collect();
                Ok((keys, db.count(Range::new(counted)).await?))
            }
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.keys_from_with_count(prefix, from, counted).await,
        }
    }

    /// [`count`](Self::count) for several ranges at once — on Redis one pipelined round trip
    /// rather than one each. A snapshot's freshness check counts every change log of an event
    /// on every read, and one at a time that was ~30 round trips per request.
    #[instrument(level = "debug", skip(self, ranges))]
    pub async fn count_many(&self, ranges: &[Range<'_>]) -> Result<Vec<usize>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => {
                let mut out = Vec::with_capacity(ranges.len());
                for range in ranges {
                    out.push(db.count(*range).await?);
                }
                Ok(out)
            }
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.count_many(ranges).await,
        }
    }

    /// Sets multiple (key, path, value) triples in sequence. Not atomic.
    #[instrument(level = "debug", skip(self, triples))]
    pub async fn mset(&self, triples: &[(&str, &str, serde_json::Value)]) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.mset(triples).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.mset(triples).await,
        }
    }

    /// Returns the [`JsonType`] of the value at `path` in `key`,
    /// or `None` if the key does not exist.
    #[instrument(level = "trace", skip(self))]
    pub async fn type_of(&self, key: &str, path: &str) -> Result<Option<JsonType>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.type_of(key, path).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.type_of(key, path).await,
        }
    }

    /// Executes all `ops` as a single atomic unit — all succeed or all fail.
    ///
    /// `local`: single redb write transaction.
    /// `online` (Redis): `MULTI`/`EXEC` block.
    /// **Every key starting with `prefix`, as stored** — documents, key indexes, change logs,
    /// time indexes, markers: what one hash tag holds, for archiving a race whole
    /// (`docs/ARCHIVING.md`). Sorted by key. Below the change tracker on purpose: an archive is
    /// a copy of storage, and putting it back must give every log the length it had.
    pub async fn export_prefix(&self, prefix: &str) -> Result<Vec<(String, RawValue)>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.export_prefix(prefix).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.export_prefix(prefix).await,
        }
    }

    /// The names of every key starting with `prefix`, values unread — for finding what belongs
    /// to no race any more (`steel_event::bin`). On Redis a `SCAN` of the keyspace: rare, and
    /// never on a request.
    pub async fn key_names(&self, prefix: &str) -> Result<Vec<String>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => Ok(db.export_prefix(prefix).await?.into_iter().map(|(k, _)| k).collect()),
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.scan_keys(prefix).await,
        }
    }

    /// Writes keys back exactly as [`export_prefix`](Self::export_prefix) gave them, replacing
    /// whatever is there under those keys — no change entry, no index maintenance beyond the
    /// indexes the entries themselves carry.
    pub async fn import_raw(&self, entries: &[(String, RawValue)]) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.import_raw(entries).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.import_raw(entries).await,
        }
    }

    /// Removes keys outright, whatever they are — the last step of archiving a race.
    pub async fn delete_keys(&self, keys: &[String]) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.delete_keys(keys).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.delete_keys(keys).await,
        }
    }

    #[instrument(level = "debug", skip(self, ops))]
    pub async fn execute_batch(&self, ops: Vec<BatchOp>) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.execute_batch(ops).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.execute_batch(ops).await,
        }
    }

    /// Commits a data write together with its change-log entry (see [`ChangeWrite`]).
    #[instrument(level = "debug", skip(self, write))]
    pub async fn commit_change(&self, write: ChangeWrite) -> Result<()> {
        let _call = crate::usage::Call::start();
        self.commit_changes(vec![write]).await
    }

    /// Up to `limit` keys under `prefix`, greatest first and each strictly before `before`
    /// when given, with their whole values — a backwards page through an ordered range. What
    /// reads a namespace's changes newest first ([`crate::time_index`]).
    #[instrument(level = "debug", skip(self))]
    pub async fn newest(&self, prefix: &str, before: Option<&str>, limit: usize) -> Result<Vec<(String, serde_json::Value)>> {
        let _call = crate::usage::Call::start();
        let found = match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.newest(prefix, before, limit).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.newest(prefix, before, limit).await,
        }?;
        // A time-index entry is stored without what its key says ([`crate::time_index`]).
        if !prefix.contains(crate::time_index::MARKER) {
            return Ok(found);
        }
        Ok(found.into_iter().map(|(key, summary)| { let summary = crate::time_index::restored(&key, summary); (key, summary) }).collect())
    }

    /// Commits several [`ChangeWrite`]s atomically.
    ///
    /// On `local` the pre-image capture, the data writes and the log writes all
    /// happen in one redb transaction, so `prev_value` is exact even under concurrent
    /// writers. On `online` (Redis) the data + log writes are one `MULTI`/`EXEC`; the
    /// pre-image is read just before, so `prev_value` is best-effort under concurrency
    /// while the data write stays atomic.
    #[instrument(level = "debug", skip(self, writes))]
    pub async fn commit_changes(&self, writes: Vec<ChangeWrite>) -> Result<()> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.commit_changes(writes).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.commit_changes(writes).await,
        }
    }

    /// Atomically applies a read-modify-write and its change-log entry (see
    /// [`RmwWrite`]). Returns the operation's result (new length, popped element, new
    /// number, …), or `None` for a no-op.
    #[instrument(level = "debug", skip(self, write))]
    pub async fn commit_rmw(&self, write: RmwWrite) -> Result<Option<serde_json::Value>> {
        let _call = crate::usage::Call::start();
        match &self.inner {
            #[cfg(feature = "local")]
            Inner::Local(db) => db.commit_rmw(write).await,
            #[cfg(feature = "redis")]
            Inner::Redis(db) => db.commit_rmw(write).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug, Clone)]
    struct Point {
        x: f64,
        y: f64,
    }

    async fn run_tests(db: Database) {
        let absent: Option<String> = db.get("absent").await.unwrap();
        assert!(absent.is_none());

        // **An archive round trip** (`docs/ARCHIVING.md`): every key under a prefix out, gone,
        // and back exactly — documents and the namespace's key index alike — while a key that
        // only shares the first letters of the prefix is left alone.
        db.execute_batch(vec![
            BatchOp::Set { key: "{cup-1:competitors}:a".into(), value: serde_json::json!({ "id": "a", "name": "Anna" }) },
            BatchOp::Set { key: "{cup-1:competitors}:b".into(), value: serde_json::json!({ "id": "b", "n": 2.5 }) },
            BatchOp::Set { key: "{cup-1:si_readout}:r1".into(), value: serde_json::json!({ "punches": [1, 2] }) },
            BatchOp::Set { key: "{cup-10:competitors}:z".into(), value: serde_json::json!({ "id": "z" }) },
        ])
        .await
        .unwrap();
        let before = db.export_prefix("{cup-1:").await.unwrap();
        assert!(before.iter().any(|(k, _)| k == "{cup-1:competitors}:a"));
        assert!(before.iter().all(|(k, _)| k.starts_with("{cup-1:")), "{before:?}");
        let keys: Vec<String> = before.iter().map(|(k, _)| k.clone()).collect();
        db.delete_keys(&keys).await.unwrap();
        assert!(db.export_prefix("{cup-1:").await.unwrap().is_empty(), "gone");
        assert_eq!(db.get::<serde_json::Value>("{cup-10:competitors}:z").await.unwrap(), Some(serde_json::json!({ "id": "z" })));
        db.import_raw(&before).await.unwrap();
        assert_eq!(db.export_prefix("{cup-1:").await.unwrap(), before, "back exactly");
        let anna: Option<serde_json::Value> = db.get("{cup-1:competitors}:a").await.unwrap();
        assert_eq!(anna.unwrap()["name"], "Anna");

        db.set("num", &42i64).await.unwrap();
        let num: Option<i64> = db.get("num").await.unwrap();
        assert_eq!(num, Some(42));

        let point = Point { x: 1.5, y: -3.0 };
        db.set("pt", &point).await.unwrap();
        let result: Option<Point> = db.get("pt").await.unwrap();
        assert_eq!(result, Some(point));

        db.set("a", &"exists").await.unwrap();
        let absent: Option<String> = db.get("b").await.unwrap();
        assert!(absent.is_none());
    }

    async fn run_path_tests(db: Database) {
        let point = Point { x: 1.5, y: -3.0 };
        db.set("pt", &point).await.unwrap();

        // get_path at root is equivalent to get
        let root: Option<Point> = db.get_path("pt", "$").await.unwrap();
        assert_eq!(root, Some(point.clone()));

        // get_path reads a specific field
        let x: Option<f64> = db.get_path("pt", "$.x").await.unwrap();
        assert_eq!(x, Some(1.5));

        let y: Option<f64> = db.get_path("pt", "$.y").await.unwrap();
        assert_eq!(y, Some(-3.0));

        // get_path on missing field returns None
        let missing: Option<f64> = db.get_path("pt", "$.z").await.unwrap();
        assert!(missing.is_none());

        // get_path on missing key returns None
        let absent: Option<f64> = db.get_path("no_such_key", "$.x").await.unwrap();
        assert!(absent.is_none());

        // set_path updates a specific field
        db.set_path("pt", "$.x", &99.0f64).await.unwrap();
        let updated_x: Option<f64> = db.get_path("pt", "$.x").await.unwrap();
        assert_eq!(updated_x, Some(99.0));

        // other fields are unaffected
        let still_y: Option<f64> = db.get_path("pt", "$.y").await.unwrap();
        assert_eq!(still_y, Some(-3.0));

        // set_path at root replaces the whole value
        let new_point = Point { x: 0.0, y: 0.0 };
        db.set_path("pt", "$", &new_point).await.unwrap();
        let replaced: Option<Point> = db.get("pt").await.unwrap();
        assert_eq!(replaced, Some(new_point));

        // set_path + get on nested JSON
        db.set("obj", &serde_json::json!({"a": {"b": 42}})).await.unwrap();
        let nested: Option<i64> = db.get_path("obj", "$.a.b").await.unwrap();
        assert_eq!(nested, Some(42));
        db.set_path("obj", "$.a.b", &100i64).await.unwrap();
        let updated_nested: Option<i64> = db.get_path("obj", "$.a.b").await.unwrap();
        assert_eq!(updated_nested, Some(100));
    }

    async fn run_delete_tests(db: Database) {
        db.set("k", &42i64).await.unwrap();
        db.delete("k").await.unwrap();
        let gone: Option<i64> = db.get("k").await.unwrap();
        assert!(gone.is_none());

        // delete is a no-op on a missing key
        db.delete("no_such_key").await.unwrap();

        // delete_path removes a field from an object
        db.set("obj", &serde_json::json!({"a": 1, "b": 2})).await.unwrap();
        db.delete_path("obj", "$.a").await.unwrap();
        let b: Option<i64> = db.get_path("obj", "$.b").await.unwrap();
        assert_eq!(b, Some(2));
        let a: Option<i64> = db.get_path("obj", "$.a").await.unwrap();
        assert!(a.is_none());

        // delete_path on an array removes the element by index
        db.set("arr", &serde_json::json!([10, 20, 30])).await.unwrap();
        db.delete_path("arr", "$[1]").await.unwrap();
        let arr: Option<serde_json::Value> = db.get("arr").await.unwrap();
        assert_eq!(arr, Some(serde_json::json!([10, 30])));

        // delete_path is a no-op on missing key or path
        db.delete_path("no_such_key", "$.x").await.unwrap();
        db.set("obj2", &serde_json::json!({"x": 1})).await.unwrap();
        db.delete_path("obj2", "$.nonexistent").await.unwrap();
        let x: Option<i64> = db.get_path("obj2", "$.x").await.unwrap();
        assert_eq!(x, Some(1));
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_tests(db).await;
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_paths() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_path_tests(db).await;
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_delete() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_delete_tests(db).await;
    }

    async fn run_arr_tests(db: Database) {
        db.set("arr", &serde_json::json!([1, 2, 3])).await.unwrap();

        // arr_len
        assert_eq!(db.arr_len("arr", "$").await.unwrap(), Some(3));
        assert_eq!(db.arr_len("missing", "$").await.unwrap(), None);

        // arr_append
        let len = db.arr_append("arr", "$", &4i64).await.unwrap();
        assert_eq!(len, Some(4));
        let v: Option<serde_json::Value> = db.get("arr").await.unwrap();
        assert_eq!(v, Some(serde_json::json!([1, 2, 3, 4])));

        // arr_insert at index 0
        let len = db.arr_insert("arr", "$", 0, &0i64).await.unwrap();
        assert_eq!(len, Some(5));
        let v: Option<serde_json::Value> = db.get("arr").await.unwrap();
        assert_eq!(v, Some(serde_json::json!([0, 1, 2, 3, 4])));

        // arr_pop last element
        let popped: Option<i64> = db.arr_pop("arr", "$", -1).await.unwrap();
        assert_eq!(popped, Some(4));
        assert_eq!(db.arr_len("arr", "$").await.unwrap(), Some(4));

        // arr_pop first element
        let popped: Option<i64> = db.arr_pop("arr", "$", 0).await.unwrap();
        assert_eq!(popped, Some(0));
        let v: Option<serde_json::Value> = db.get("arr").await.unwrap();
        assert_eq!(v, Some(serde_json::json!([1, 2, 3])));

        // arr_index found and not found
        assert_eq!(db.arr_index("arr", "$", &2i64).await.unwrap(), Some(1));
        assert_eq!(db.arr_index("arr", "$", &99i64).await.unwrap(), Some(-1));
        assert_eq!(db.arr_index("missing", "$", &1i64).await.unwrap(), None);

        // arr_trim inclusive range
        let len = db.arr_trim("arr", "$", 0, 1).await.unwrap();
        assert_eq!(len, Some(2));
        let v: Option<serde_json::Value> = db.get("arr").await.unwrap();
        assert_eq!(v, Some(serde_json::json!([1, 2])));

        // arr_trim with negative stop
        db.set("arr2", &serde_json::json!([10, 20, 30, 40])).await.unwrap();
        db.arr_trim("arr2", "$", 0, -2).await.unwrap();
        let v: Option<serde_json::Value> = db.get("arr2").await.unwrap();
        assert_eq!(v, Some(serde_json::json!([10, 20, 30])));

        // operations on missing key/path return None
        assert_eq!(db.arr_append("missing", "$", &1i64).await.unwrap(), None);
        assert_eq!(db.arr_pop::<i64>("missing", "$", -1).await.unwrap(), None);
        assert_eq!(db.arr_trim("missing", "$", 0, 1).await.unwrap(), None);

        // nested array path
        db.set("obj", &serde_json::json!({"items": [10, 20, 30]})).await.unwrap();
        assert_eq!(db.arr_len("obj", "$.items").await.unwrap(), Some(3));
        db.arr_append("obj", "$.items", &40i64).await.unwrap();
        let v: Option<serde_json::Value> = db.get_path("obj", "$.items").await.unwrap();
        assert_eq!(v, Some(serde_json::json!([10, 20, 30, 40])));
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_arr() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_arr_tests(db).await;
    }

    async fn run_extra_tests(db: Database) {
        db.set("doc", &serde_json::json!({
            "num": 10, "flag": true, "str": "hello",
            "arr": [1, 2, 3], "obj": {"a": 1, "b": 2}
        })).await.unwrap();

        // type_of
        assert_eq!(db.type_of("doc", "$.num").await.unwrap(), Some(JsonType::Integer));
        assert_eq!(db.type_of("doc", "$.flag").await.unwrap(), Some(JsonType::Boolean));
        assert_eq!(db.type_of("doc", "$.str").await.unwrap(), Some(JsonType::String));
        assert_eq!(db.type_of("doc", "$.arr").await.unwrap(), Some(JsonType::Array));
        assert_eq!(db.type_of("doc", "$.obj").await.unwrap(), Some(JsonType::Object));
        assert_eq!(db.type_of("missing", "$").await.unwrap(), None);

        // num_incr
        let v = db.num_incr("doc", "$.num", 5.0).await.unwrap();
        assert_eq!(v, Some(15.0));
        let v = db.num_incr("doc", "$.num", -3.5).await.unwrap();
        assert!((v.unwrap() - 11.5).abs() < 1e-9);
        assert_eq!(db.num_incr("missing", "$.num", 1.0).await.unwrap(), None);

        // toggle
        assert_eq!(db.toggle("doc", "$.flag").await.unwrap(), Some(false));
        assert_eq!(db.toggle("doc", "$.flag").await.unwrap(), Some(true));
        assert_eq!(db.toggle("missing", "$.flag").await.unwrap(), None);

        // str_len / str_append
        assert_eq!(db.str_len("doc", "$.str").await.unwrap(), Some(5));
        let n = db.str_append("doc", "$.str", " world").await.unwrap();
        assert_eq!(n, Some(11));
        assert_eq!(db.str_len("doc", "$.str").await.unwrap(), Some(11));
        assert_eq!(db.str_len("missing", "$.str").await.unwrap(), None);

        // obj_keys / obj_len
        let mut keys = db.obj_keys("doc", "$.obj").await.unwrap().unwrap();
        keys.sort();
        assert_eq!(keys, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(db.obj_len("doc", "$.obj").await.unwrap(), Some(2));
        assert_eq!(db.obj_keys("missing", "$").await.unwrap(), None);
        assert_eq!(db.obj_len("missing", "$").await.unwrap(), None);

        // clear
        db.set("c_doc", &serde_json::json!({"arr": [1, 2, 3], "num": 42})).await.unwrap();
        assert_eq!(db.clear("c_doc", "$.arr").await.unwrap(), 1);
        let arr: Option<serde_json::Value> = db.get_path("c_doc", "$.arr").await.unwrap();
        assert_eq!(arr, Some(serde_json::json!([])));
        assert_eq!(db.clear("c_doc", "$.arr").await.unwrap(), 0); // already empty
        assert_eq!(db.clear("missing", "$").await.unwrap(), 0);

        // mset / mget
        db.set("m_a", &serde_json::json!({"v": 0})).await.unwrap();
        db.set("m_b", &serde_json::json!({"v": 0})).await.unwrap();
        db.mset(&[
            ("m_a", "$.v", serde_json::json!(10)),
            ("m_b", "$.v", serde_json::json!(20)),
        ]).await.unwrap();
        let vals: Vec<Option<i64>> = db.mget(&["m_a", "m_b", "missing"], "$.v").await.unwrap();
        assert_eq!(vals, vec![Some(10), Some(20), None]);
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_extra() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_extra_tests(db).await;
    }

    async fn run_prefix_scan_tests(db: Database) {
        db.set("user:1", &serde_json::json!({"name": "Alice", "age": 30})).await.unwrap();
        db.set("user:2", &serde_json::json!({"name": "Bob",   "age": 25})).await.unwrap();
        db.set("user:3", &serde_json::json!({"name": "Carol", "age": 35})).await.unwrap();
        db.set("product:1", &serde_json::json!({"name": "Widget"})).await.unwrap();

        // all matching keys, sorted for deterministic comparison
        let mut users: Vec<(String, String)> = db.get_by_prefix("user:", "$.name").await.unwrap();
        users.sort_by_key(|(k, _)| k.clone());
        assert_eq!(users, vec![
            ("user:1".to_string(), "Alice".to_string()),
            ("user:2".to_string(), "Bob".to_string()),
            ("user:3".to_string(), "Carol".to_string()),
        ]);

        // non-matching prefix returns empty
        let empty: Vec<(String, serde_json::Value)> = db.get_by_prefix("order:", "$").await.unwrap();
        assert!(empty.is_empty());

        // path that doesn't resolve is silently omitted
        let none: Vec<(String, String)> = db.get_by_prefix("product:", "$.missing").await.unwrap();
        assert!(none.is_empty());
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_prefix_scan() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_prefix_scan_tests(db).await;
    }

    /// A count that disagrees with the listing it counts is the whole risk of having one:
    /// nothing shows a wrong number as wrong. So every case is asserted against the listing
    /// rather than against a literal, and the suite runs on both backends — Redis answers
    /// from `ZLEXCOUNT` and redb from an ordered walk, and the two must not drift.
    async fn run_count_tests(db: Database) {
        // Namespaced keys, so Redis takes the indexed path. The `_change:` half is what a
        // real namespace holds beside its documents.
        db.set("{ns}:a", &serde_json::json!({"n": 1})).await.unwrap();
        db.set("{ns}:b", &serde_json::json!({"n": 2})).await.unwrap();
        db.set("{ns}:_change:a:1", &serde_json::json!({"op": "set"})).await.unwrap();
        db.set("{ns}:_change:a:2", &serde_json::json!({"op": "set"})).await.unwrap();
        db.set("{ns}:_change:b:1", &serde_json::json!({"op": "set"})).await.unwrap();
        // A second namespace, to prove a count stops at its own prefix.
        db.set("{other}:a", &serde_json::json!({"n": 3})).await.unwrap();
        // An untagged key, which Redis cannot index and must still count correctly.
        db.set("loose:1", &serde_json::json!({"n": 4})).await.unwrap();

        let agrees = async |range: Range<'_>, what: &str| {
            let listed = db.range::<serde_json::Value>(range).await.unwrap().len();
            let counted = db.count(range).await.unwrap();
            assert_eq!(counted, listed, "the count disagreed with the listing for {what}");
            counted
        };

        assert_eq!(agrees(Range::new("{ns}:"), "a whole namespace").await, 5);
        assert_eq!(
            agrees(Range::new("{ns}:").without("{ns}:_change:"), "documents only").await,
            2
        );
        assert_eq!(agrees(Range::new("{ns}:_change:"), "the log only").await, 3);
        assert_eq!(agrees(Range::new("{other}:"), "the neighbouring namespace").await, 1);
        assert_eq!(agrees(Range::new("loose:"), "an unindexable prefix").await, 1);
        assert_eq!(agrees(Range::new("{nothing}:"), "an empty namespace").await, 0);

        // Several at once — indexed, subtracted, unindexable and empty together — say what
        // each says alone.
        let ranges = [
            Range::new("{ns}:"),
            Range::new("{ns}:").without("{ns}:_change:"),
            Range::new("{ns}:_change:"),
            Range::new("loose:"),
            Range::new("{nothing}:"),
            Range::new("{other}:"),
        ];
        let mut one_by_one = Vec::new();
        for range in ranges {
            one_by_one.push(db.count(range).await.unwrap());
        }
        assert_eq!(db.count_many(&ranges).await.unwrap(), one_by_one);
        assert_eq!(db.count_many(&[]).await.unwrap(), Vec::<usize>::new());

        // A delete has to move the count, or it is reading something stale.
        db.delete("{ns}:a").await.unwrap();
        assert_eq!(
            agrees(Range::new("{ns}:").without("{ns}:_change:"), "after a delete").await,
            1
        );
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_count() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_count_tests(db).await;
    }

    /// Every change log entry gets a time-index entry in the same commit — blind writes,
    /// batches and read-modify-writes alike — and `newest` pages them backwards in time,
    /// across documents, never returning anything else in the namespace.
    async fn run_time_index_tests(db: Database) {
        use crate::database::{ChangeWrite, Mutation, RmwWrite};
        let ns = "{cup:plugin:multiday:competitors}:";
        let log = |doc: &str, ts: &str, seq: u32| format!("{ns}_change:{doc}:2026-12-02T10:00:{ts}.000000000Z:{seq:010}");
        let entry = |actor: &str| serde_json::json!({ "method": "set", "context": { "actor": actor }, "params": { "value": 1 } });
        db.commit_change(ChangeWrite {
            key: format!("{ns}b"), path: None, value: Some(serde_json::json!({ "n": 1 })),
            log_key: log("b", "01", 1), log_entry: entry("anna"),
        }).await.unwrap();
        db.commit_changes(vec![
            ChangeWrite { key: format!("{ns}a"), path: None, value: Some(serde_json::json!({ "n": 2 })), log_key: log("a", "03", 2), log_entry: entry("bea") },
            ChangeWrite { key: format!("{ns}c"), path: None, value: Some(serde_json::json!({ "n": 3 })), log_key: log("c", "02", 3), log_entry: entry("cili") },
        ]).await.unwrap();
        db.set(&format!("{ns}list"), &serde_json::json!({ "xs": [] })).await.unwrap();
        db.commit_rmw(RmwWrite {
            key: format!("{ns}list"), path: "$.xs".into(), mutation: Mutation::ArrAppend { value: serde_json::json!(1) },
            log_key: log("list", "04", 4), log_entry: entry("dora"),
        }).await.unwrap();

        let prefix = format!("{ns}{}", crate::time_index::MARKER);
        let all = db.newest(&prefix, None, 10).await.unwrap();
        let actors: Vec<_> = all.iter().map(|(_, v)| v["context"]["actor"].as_str().unwrap().to_owned()).collect();
        assert_eq!(actors, ["dora", "bea", "cili", "anna"], "newest first, across documents");
        assert!(all.iter().all(|(k, _)| k.starts_with(&prefix)), "only the time index");
        let page = db.newest(&prefix, Some(&all[1].0), 2).await.unwrap();
        let next: Vec<_> = page.iter().map(|(_, v)| v["context"]["actor"].as_str().unwrap().to_owned()).collect();
        assert_eq!(next, ["cili", "anna"], "a page strictly before the one given");
        assert_eq!(all[0].1["target"], "list");
        assert_eq!(all[0].1["change"].as_str().unwrap(), log("list", "04", 4).trim_start_matches(ns));
    }

    async fn run_change_write_tests(db: Database) {
        use crate::database::ChangeWrite;
        let entry = |method: &str| serde_json::json!({ "method": method });

        // New key: data written, log written, no prev_value injected.
        db.commit_change(ChangeWrite {
            key: "k".into(), path: None, value: Some(serde_json::json!({"v": 1})),
            log_key: "log:1".into(), log_entry: entry("set"),
        }).await.unwrap();
        assert_eq!(db.get::<serde_json::Value>("k").await.unwrap(), Some(serde_json::json!({"v": 1})));
        let l1: serde_json::Value = db.get("log:1").await.unwrap().unwrap();
        assert!(l1.get("prev_value").is_none());

        // Overwrite: prev_value captured = the previous document.
        db.commit_change(ChangeWrite {
            key: "k".into(), path: None, value: Some(serde_json::json!({"v": 2})),
            log_key: "log:2".into(), log_entry: entry("set"),
        }).await.unwrap();
        let l2: serde_json::Value = db.get("log:2").await.unwrap().unwrap();
        assert_eq!(l2.get("prev_value"), Some(&serde_json::json!({"v": 1})));

        // set_path: prev_value = the old value at the path.
        db.commit_change(ChangeWrite {
            key: "k".into(), path: Some("$.v".into()), value: Some(serde_json::json!(3)),
            log_key: "log:3".into(), log_entry: entry("set_path"),
        }).await.unwrap();
        assert_eq!(db.get_path::<i64>("k", "$.v").await.unwrap(), Some(3));
        let l3: serde_json::Value = db.get("log:3").await.unwrap().unwrap();
        assert_eq!(l3.get("prev_value"), Some(&serde_json::json!(2)));

        // set_path can create a missing field (matches RedisJSON; both backends agree).
        db.commit_change(ChangeWrite {
            key: "k".into(), path: Some("$.w".into()), value: Some(serde_json::json!(9)),
            log_key: "log:3b".into(), log_entry: entry("set_path"),
        }).await.unwrap();
        assert_eq!(db.get_path::<i64>("k", "$.w").await.unwrap(), Some(9));

        // delete: prev_value captured.
        db.commit_change(ChangeWrite {
            key: "k".into(), path: None, value: None,
            log_key: "log:4".into(), log_entry: entry("delete"),
        }).await.unwrap();
        assert!(db.get::<serde_json::Value>("k").await.unwrap().is_none());
        let l4: serde_json::Value = db.get("log:4").await.unwrap().unwrap();
        assert!(l4.get("prev_value").is_some());

        // No-op delete of an absent key: no log entry is written.
        db.commit_change(ChangeWrite {
            key: "gone".into(), path: None, value: None,
            log_key: "log:5".into(), log_entry: entry("delete"),
        }).await.unwrap();
        assert!(db.get::<serde_json::Value>("log:5").await.unwrap().is_none());
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_time_index() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_time_index_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    #[ignore]
    async fn test_redis_time_index() {
        let db = redis_db(11).await;
        run_time_index_tests(db).await;
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_change_writes() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_change_write_tests(db).await;
    }

    async fn run_rmw_tests(db: Database) {
        use crate::database::{Mutation, RmwWrite};
        let rmw = |path: &str, mutation: Mutation, log: &str| RmwWrite {
            key: "d".into(), path: path.into(), mutation,
            log_key: log.into(), log_entry: serde_json::json!({ "method": "rmw" }),
        };

        db.set("d", &serde_json::json!({"arr": [1, 2], "n": 10, "flag": true})).await.unwrap();

        // arr_append returns the new length; prev_value = the old array.
        let ret = db.commit_rmw(rmw("$.arr", Mutation::ArrAppend { value: serde_json::json!(3) }, "log:a")).await.unwrap();
        assert_eq!(ret, Some(serde_json::json!(3)));
        assert_eq!(db.get_path::<serde_json::Value>("d", "$.arr").await.unwrap(), Some(serde_json::json!([1, 2, 3])));
        let la: serde_json::Value = db.get("log:a").await.unwrap().unwrap();
        assert_eq!(la.get("prev_value"), Some(&serde_json::json!([1, 2])));

        // num_incr returns the new value; prev_value = the old number.
        let ret = db.commit_rmw(rmw("$.n", Mutation::NumIncr { delta: 5.0 }, "log:n")).await.unwrap();
        assert_eq!(ret, Some(serde_json::json!(15.0)));
        let ln: serde_json::Value = db.get("log:n").await.unwrap().unwrap();
        assert_eq!(ln.get("prev_value"), Some(&serde_json::json!(10)));

        // toggle.
        let ret = db.commit_rmw(rmw("$.flag", Mutation::Toggle, "log:t")).await.unwrap();
        assert_eq!(ret, Some(serde_json::json!(false)));

        // No-op: appending to a missing array writes nothing and returns None.
        let ret = db.commit_rmw(rmw("$.missing", Mutation::ArrAppend { value: serde_json::json!(1) }, "log:x")).await.unwrap();
        assert_eq!(ret, None);
        assert!(db.get::<serde_json::Value>("log:x").await.unwrap().is_none());
    }

    #[cfg(feature = "local")]
    #[tokio::test]
    async fn test_local_rmw() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(dir.path().join("test.db")).unwrap();
        run_rmw_tests(db).await;
    }

    /// Where the destructive Redis tests point.
    ///
    /// `STEEL_TEST_REDIS` names the server; the database number is appended per test. It
    /// exists because these tests **FLUSHDB**, and the machine that runs CI is also the
    /// machine running a steel_online with real races in it — one Redis on 6379 holding a
    /// deployment, another on 6380 for builds to destroy. The default keeps a developer's
    /// laptop working with no configuration.
    ///
    /// Database 0 is deliberately never used by any test here, which is the second half of
    /// the same protection: a deployment keeps its data there.
    #[cfg(feature = "redis")]
    fn test_redis_url(n: u8) -> String {
        let base = std::env::var("STEEL_TEST_REDIS")
            .unwrap_or_else(|_| "redis://localhost".to_owned());
        format!("{}/{n}", base.trim_end_matches('/'))
    }

    // Each test gets its own Redis database (1-15) so parallel runs don't interfere.
    #[cfg(feature = "redis")]
    async fn redis_db(n: u8) -> Database {
        let url = test_redis_url(n);
        let db = Database::connect(&url).await.unwrap();
        let client = redis::Client::open(url.as_str()).unwrap();
        let mut conn = client.get_multiplexed_async_connection().await.unwrap();
        redis::cmd("FLUSHDB").query_async::<()>(&mut conn).await.unwrap();
        db
    }

    /// A connection Redis has cut is reopened on the next request rather than answering
    /// "broken pipe" for the rest of the process's life (`steel_db::redis_reconnecting`).
    #[cfg(feature = "redis")]
    #[tokio::test]
    #[ignore = "needs a running Redis with RedisJSON"]
    async fn a_cut_connection_is_reopened() {
        let url = test_redis_url(12);
        let db = redis_db(12).await;
        db.set("k", &serde_json::json!({ "n": 1 })).await.unwrap();

        // Cut exactly this connection — not every client, since a dev server may share Redis.
        let mut mine = crate::redis_reconnecting(&url).await.unwrap();
        let id: i64 = redis::cmd("CLIENT").arg("ID").query_async(&mut mine).await.unwrap();
        let client = redis::Client::open(url.as_str()).unwrap();
        let mut killer = client.get_multiplexed_async_connection().await.unwrap();
        let killed: i64 = redis::cmd("CLIENT")
            .arg("KILL")
            .arg("ID")
            .arg(id)
            .query_async(&mut killer)
            .await
            .unwrap();
        assert_eq!(killed, 1);

        // The first request after the cut may fail; within a few it answers again.
        let mut answered = false;
        for _ in 0..20 {
            if redis::cmd("PING").query_async::<String>(&mut mine).await.is_ok() {
                answered = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        assert!(answered, "the connection never came back");
        let again: i64 = redis::cmd("CLIENT").arg("ID").query_async(&mut mine).await.unwrap();
        assert_ne!(again, id, "a new connection, not the old one");
        let read: Option<serde_json::Value> = db.get("k").await.unwrap();
        assert_eq!(read, Some(serde_json::json!({ "n": 1 })));
    }

    /// The archive's round trip on a **clustered** Redis, which refuses a transaction across hash
    /// slots — as Azure Managed Redis does, and a race spans one slot per namespace.
    /// `STEEL_TEST_REDIS_CLUSTER` names a cluster-mode server (database 0 only).
    #[cfg(feature = "redis")]
    #[tokio::test]
    #[ignore]
    async fn test_redis_cluster_archive_round_trip() {
        // CI runs the ignored tests against a plain Redis; this one needs a cluster.
        let Ok(url) = std::env::var("STEEL_TEST_REDIS_CLUSTER") else {
            eprintln!("STEEL_TEST_REDIS_CLUSTER is not set; skipped");
            return;
        };
        let db = Database::connect(&url).await.unwrap();
        let tag = format!("{{cl-{}:", std::process::id());
        db.execute_batch(vec![]).await.unwrap();
        for ns in ["competitors", "si_readout", "plugin:multiday:stages"] {
            for i in 0..3 {
                db.set(&format!("{tag}{ns}}}:k{i}"), &serde_json::json!({ "ns": ns, "i": i })).await.unwrap();
            }
        }
        let before = db.export_prefix(&tag).await.unwrap();
        assert!(before.len() >= 9, "{before:?}");
        let keys: Vec<String> = before.iter().map(|(k, _)| k.clone()).collect();
        db.delete_keys(&keys).await.unwrap();
        assert!(db.export_prefix(&tag).await.unwrap().is_empty());
        db.import_raw(&before).await.unwrap();
        assert_eq!(db.export_prefix(&tag).await.unwrap(), before, "back exactly, across slots");
        db.delete_keys(&keys).await.unwrap();
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis() {
        let db = redis_db(1).await;
        run_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis_paths() {
        let db = redis_db(2).await;
        run_path_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis_delete() {
        let db = redis_db(3).await;
        run_delete_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis_arr() {
        let db = redis_db(4).await;
        run_arr_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis_extra() {
        let db = redis_db(5).await;
        run_extra_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis_count() {
        let db = redis_db(14).await;
        run_count_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    async fn test_redis_prefix_scan() {
        let db = redis_db(6).await;
        run_prefix_scan_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    #[ignore]
    async fn test_redis_change_writes() {
        let db = redis_db(7).await;
        run_change_write_tests(db).await;
    }

    #[cfg(feature = "redis")]
    #[tokio::test]
    #[ignore]
    async fn test_redis_rmw() {
        let db = redis_db(8).await;
        run_rmw_tests(db).await;
    }
}
