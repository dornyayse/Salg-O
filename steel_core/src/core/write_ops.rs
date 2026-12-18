use anyhow::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use steel_db::{ChangeWrite, Mutation, RmwWrite};

use crate::change::ChangeEntry;
use super::{
    Core,
    helpers::{change_rel_key, db_key, get_param_value, now_ts},
};

impl Core {
    /// The single write path for every tracked change.
    ///
    /// Builds the [`ChangeEntry`] at a fresh log key and commits it via
    /// [`commit_entry`](Self::commit_entry). Returns the operation's return value
    /// (a length / popped element / new number for read-modify-write ops; `None`
    /// otherwise).
    pub(super) async fn tracked(
        &self,
        namespace: &str,
        key: &str,
        method: &str,
        path: Option<&str>,
        params: Option<Value>,
        ctx: &Value,
    ) -> Result<Option<Value>> {
        let ts = now_ts();
        let entry = ChangeEntry {
            namespace: namespace.to_owned(),
            key: key.to_owned(),
            method: method.to_owned(),
            path: path.map(str::to_owned),
            timestamp: ts.clone(),
            context: ctx.clone(),
            params,
            prev_value: None, // captured transactionally by the backend
            applied_at: Some(ts.clone()),
            applied_context: None,
        };
        self.commit_entry(entry, super::helpers::db_key(namespace, &change_rel_key(key, &ts))).await
    }

    /// Commits a fully-built change entry and its data effect atomically, writing the
    /// entry at `log_key`.
    ///
    /// Dispatches on the method: read-modify-write operations go through
    /// [`steel_db::Database::commit_rmw`] (atomic compute-and-write, lost-update safe);
    /// blind writes go through [`steel_db::Database::commit_change`]. Either way the
    /// backend captures `prev_value` as it commits. Used both for fresh writes and to
    /// apply a staged entry in place (see [`Core::apply_change`]).
    #[tracing::instrument(
        level = "debug",
        skip_all,
        fields(ns = %entry.namespace, key = %entry.key, method = %entry.method, path = ?entry.path, %log_key)
    )]
    pub(super) async fn commit_entry(&self, entry: ChangeEntry, log_key: String) -> Result<Option<Value>> {
        let data_key = db_key(&entry.namespace, &entry.key);
        let log_entry = serde_json::to_value(&entry)?;

        if let Some(mutation) = rmw_mutation(&entry.method, entry.params.as_ref())? {
            tracing::trace!(?mutation, "committing read-modify-write");
            let ret = self
                .db
                .commit_rmw(RmwWrite {
                    key: data_key,
                    path: entry.path.clone().unwrap_or_else(|| "$".to_owned()),
                    mutation,
                    log_key,
                    log_entry,
                })
                .await?;
            tracing::debug!(no_op = ret.is_none(), ?ret, "read-modify-write committed");
            self.announce(&entry.namespace);
            Ok(ret)
        } else {
            let value = blind_value(&entry.method, entry.params.as_ref())?;
            tracing::trace!(delete = value.is_none(), "committing blind write");
            self.db
                .commit_change(ChangeWrite {
                    key: data_key,
                    path: entry.path.clone(),
                    value,
                    log_key,
                    log_entry,
                })
                .await?;
            tracing::debug!("blind write committed");
            self.announce(&entry.namespace);
            Ok(None)
        }
    }
}

/// The data value a blind-write method writes: `Some` to set, `None` to delete.
fn blind_value(method: &str, params: Option<&Value>) -> Result<Option<Value>> {
    match method {
        "set" | "set_path" | "mset" => Ok(Some(get_param_value(params, "value")?.clone())),
        "delete" | "delete_path" => Ok(None),
        m => anyhow::bail!("unknown change method '{m}'"),
    }
}

/// Reconstructs the [`Mutation`] for a read-modify-write method, or `None` if `method`
/// is a blind write.
fn rmw_mutation(method: &str, params: Option<&Value>) -> Result<Option<Mutation>> {
    let value = || -> Result<Value> { Ok(get_param_value(params, "value")?.clone()) };
    let i64p = |f| -> Result<i64> {
        get_param_value(params, f)?.as_i64().ok_or_else(|| anyhow::anyhow!("param '{f}' is not an integer"))
    };
    let m = match method {
        "arr_append" => Mutation::ArrAppend { value: value()? },
        "arr_insert" => Mutation::ArrInsert { index: i64p("index")?, value: value()? },
        "arr_pop" => Mutation::ArrPop { index: i64p("index")? },
        "arr_trim" => Mutation::ArrTrim { start: i64p("start")?, stop: i64p("stop")? },
        "num_incr" => Mutation::NumIncr {
            delta: get_param_value(params, "delta")?.as_f64().ok_or_else(|| anyhow::anyhow!("param 'delta' is not a number"))?,
        },
        "toggle" => Mutation::Toggle,
        "clear" => Mutation::Clear,
        "str_append" => Mutation::StrAppend {
            suffix: get_param_value(params, "suffix")?.as_str().ok_or_else(|| anyhow::anyhow!("param 'suffix' is not a string"))?.to_owned(),
        },
        _ => return Ok(None),
    };
    Ok(Some(m))
}

// ── public write operations ───────────────────────────────────────────────────
//
// Every change records `prev_value` = the value at its path before the change.
// Reverting any of them restores that value, or deletes the path if it was absent
// (see [`Core::revert`]).

impl Core {
    pub async fn set<T: Serialize>(&self, namespace: &str, key: &str, value: &T, ctx: Value) -> Result<()> {
        let value = serde_json::to_value(value)?;
        self.tracked(namespace, key, "set", None, Some(json!({ "value": value })), &ctx).await?;
        Ok(())
    }

    pub async fn set_path<T: Serialize>(&self, namespace: &str, key: &str, path: &str, value: &T, ctx: Value) -> Result<()> {
        let value = serde_json::to_value(value)?;
        self.tracked(namespace, key, "set_path", Some(path), Some(json!({ "value": value })), &ctx).await?;
        Ok(())
    }

    pub async fn delete(&self, namespace: &str, key: &str, ctx: Value) -> Result<()> {
        self.tracked(namespace, key, "delete", None, None, &ctx).await?;
        Ok(())
    }

    pub async fn delete_path(&self, namespace: &str, key: &str, path: &str, ctx: Value) -> Result<()> {
        self.tracked(namespace, key, "delete_path", Some(path), None, &ctx).await?;
        Ok(())
    }

    // Read-modify-write ops: applied atomically with their change entry, lost-update
    // safe under concurrent writers (see `steel_db::Database::commit_rmw`).

    /// Appends to the array at `path`. Returns the new length, or `None` if absent / not an array.
    pub async fn arr_append<T: Serialize>(&self, namespace: &str, key: &str, path: &str, value: &T, ctx: Value) -> Result<Option<usize>> {
        let value = serde_json::to_value(value)?;
        let ret = self.tracked(namespace, key, "arr_append", Some(path), Some(json!({ "value": value })), &ctx).await?;
        Ok(ret.and_then(|r| r.as_u64()).map(|n| n as usize))
    }

    /// Inserts `value` before `index` in the array at `path`. Returns the new length.
    pub async fn arr_insert<T: Serialize>(&self, namespace: &str, key: &str, path: &str, index: i64, value: &T, ctx: Value) -> Result<Option<usize>> {
        let value = serde_json::to_value(value)?;
        let ret = self.tracked(namespace, key, "arr_insert", Some(path), Some(json!({ "index": index, "value": value })), &ctx).await?;
        Ok(ret.and_then(|r| r.as_u64()).map(|n| n as usize))
    }

    /// Removes and returns the element at `index` in the array at `path`.
    pub async fn arr_pop<T: DeserializeOwned>(&self, namespace: &str, key: &str, path: &str, index: i64, ctx: Value) -> Result<Option<T>> {
        let ret = self.tracked(namespace, key, "arr_pop", Some(path), Some(json!({ "index": index })), &ctx).await?;
        match ret {
            Some(v) => Ok(Some(serde_json::from_value(v)?)),
            None => Ok(None),
        }
    }

    /// Trims the array at `path` to the inclusive range `[start, stop]`. Returns the new length.
    pub async fn arr_trim(&self, namespace: &str, key: &str, path: &str, start: i64, stop: i64, ctx: Value) -> Result<Option<usize>> {
        let ret = self.tracked(namespace, key, "arr_trim", Some(path), Some(json!({ "start": start, "stop": stop })), &ctx).await?;
        Ok(ret.and_then(|r| r.as_u64()).map(|n| n as usize))
    }

    /// Increments the number at `path` by `delta`. Returns the new value, or `None` if not a number.
    pub async fn num_incr(&self, namespace: &str, key: &str, path: &str, delta: f64, ctx: Value) -> Result<Option<f64>> {
        let ret = self.tracked(namespace, key, "num_incr", Some(path), Some(json!({ "delta": delta })), &ctx).await?;
        Ok(ret.and_then(|r| r.as_f64()))
    }

    /// Toggles the boolean at `path`. Returns the new value, or `None` if not a boolean.
    pub async fn toggle(&self, namespace: &str, key: &str, path: &str, ctx: Value) -> Result<Option<bool>> {
        let ret = self.tracked(namespace, key, "toggle", Some(path), None, &ctx).await?;
        Ok(ret.and_then(|r| r.as_bool()))
    }

    /// Clears the value at `path` (empties arrays/objects, zeroes numbers). Returns the count changed.
    pub async fn clear(&self, namespace: &str, key: &str, path: &str, ctx: Value) -> Result<usize> {
        let ret = self.tracked(namespace, key, "clear", Some(path), None, &ctx).await?;
        Ok(ret.and_then(|r| r.as_u64()).unwrap_or(0) as usize)
    }

    /// Appends `suffix` to the string at `path`. Returns the new length, or `None` if not a string.
    pub async fn str_append(&self, namespace: &str, key: &str, path: &str, suffix: &str, ctx: Value) -> Result<Option<usize>> {
        let ret = self.tracked(namespace, key, "str_append", Some(path), Some(json!({ "suffix": suffix })), &ctx).await?;
        Ok(ret.and_then(|r| r.as_u64()).map(|n| n as usize))
    }

    /// Each triple is `(relative_key, json_path, value)`. All data writes and their
    /// change entries are committed in a single atomic batch.
    #[tracing::instrument(level = "debug", skip_all, fields(ns = %namespace, n = triples.len()))]
    pub async fn mset(&self, namespace: &str, triples: &[(&str, &str, Value)], ctx: Value) -> Result<()> {
        if triples.is_empty() {
            return Ok(());
        }
        let mut writes = Vec::with_capacity(triples.len());
        for (key, path, value) in triples {
            let ts = now_ts();
            let entry = ChangeEntry {
                namespace: namespace.to_owned(),
                key: key.to_string(),
                method: "mset".to_owned(),
                path: Some(path.to_string()),
                timestamp: ts.clone(),
                context: ctx.clone(),
                params: Some(json!({ "value": value })),
                prev_value: None,
                applied_at: Some(ts.clone()),
                applied_context: None,
            };
            writes.push(ChangeWrite {
                key: db_key(namespace, key),
                path: Some(path.to_string()),
                value: Some(value.clone()),
                log_key: super::helpers::db_key(namespace, &change_rel_key(key, &ts)),
                log_entry: serde_json::to_value(&entry)?,
            });
        }
        let n = writes.len();
        self.db.commit_changes(writes).await?;
        tracing::debug!(n, "mset committed");
        self.announce(namespace);
        Ok(())
    }

    // ── untracked writes ──────────────────────────────────────────────────────
    //
    // Everything above records a `ChangeEntry` with the value it replaced, which is what
    // makes the history complete and every write revertible. These two do not, and are
    // for the data that is *machinery* rather than record: a delivery log a follower
    // reads and acknowledges, the cursor saying how far it has got, the roll of who is
    // copying. Tracking those would double their cost and, worse, bury the history of
    // the race under thousands of entries about the act of copying it — which is
    // precisely the trail somebody opens to find out what happened to a competitor.
    //
    // The test for whether a write belongs here: would anyone ever want to revert it, or
    // read it back as "who changed what"? If yes, it is a tracked write.

    /// Writes a value without recording a change entry. See the note above.
    pub async fn set_untracked<T: Serialize>(
        &self,
        namespace: &str,
        key: &str,
        value: &T,
    ) -> Result<()> {
        let full = db_key(namespace, key);
        // A change-log entry put back by hand — a history restored from a file — is put in
        // the time index too, or a namespace already marked complete would read without it.
        if key.starts_with("_change:") {
            let entry = serde_json::to_value(value)?;
            if let Some((time_key, summary)) = steel_db::time_index::entry_for(&full, &entry) {
                self.db.set(&time_key, &summary).await?;
            }
        }
        self.db.set(&full, value).await
    }

    /// Deletes a key without recording a change entry. See the note above.
    pub async fn delete_untracked(&self, namespace: &str, key: &str) -> Result<()> {
        self.db.delete(&db_key(namespace, key)).await
    }

    /// **Every key of a prefix, as stored** — a race's whole hash tag, for its archive
    /// (`docs/ARCHIVING.md`). Below the tracker on purpose: putting it back with
    /// [`import_raw`](Self::import_raw) gives every change log the length it had, which is
    /// what keeps the snapshot cache's revisions honest (a log is never shortened in place).
    pub async fn export_prefix(&self, prefix: &str) -> Result<Vec<(String, steel_db::RawValue)>> {
        self.db.export_prefix(prefix).await
    }

    /// The names of every key starting with `prefix`, values unread.
    pub async fn key_names(&self, prefix: &str) -> Result<Vec<String>> {
        self.db.key_names(prefix).await
    }

    /// Writes back what [`export_prefix`](Self::export_prefix) gave, exactly.
    pub async fn import_raw(&self, entries: &[(String, steel_db::RawValue)]) -> Result<()> {
        self.db.import_raw(entries).await
    }

    /// Removes whole keys, untracked — an archived race's, after its copy was verified.
    pub async fn delete_keys(&self, keys: &[String]) -> Result<()> {
        self.db.delete_keys(keys).await
    }

    /// Adds `delta` to the number at `path`, atomically, without recording a change entry —
    /// for a counter that is bookkeeping, not data (a replication session's position). The
    /// backend's own increment: `JSON.NUMINCRBY` on Redis, one transaction on redb. `None` when
    /// the key does not exist.
    pub async fn num_incr_untracked(&self, namespace: &str, key: &str, path: &str, delta: f64) -> Result<Option<f64>> {
        self.db.num_incr(&db_key(namespace, key), path, delta).await
    }
}

// `local` as well as `test`: these open a redb file by path, which is the local
// backend's constructor and does not exist in a Redis build. Without the gate the
// crate's tests would not *compile* against Redis — which is how this went unnoticed,
// since the default build has the feature on and nobody ran the other one until CI did.
#[cfg(all(test, feature = "local"))]
mod untracked_tests {
    use crate::Core;

    fn core() -> (Core, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("db.redb")).unwrap();
        (core, dir)
    }

    #[tokio::test]
    async fn an_untracked_write_stores_the_value_and_nothing_else() {
        let (core, _dir) = core();
        core.set_untracked("machinery", "cursor", &serde_json::json!({ "seq": 7 }))
            .await
            .unwrap();

        assert_eq!(
            core.get::<serde_json::Value>("machinery", "cursor").await.unwrap(),
            Some(serde_json::json!({ "seq": 7 }))
        );
        // The point of it: the history stays the history of the race.
        let log = core
            .get_by_prefix::<serde_json::Value>("machinery", "_change:", "$")
            .await
            .unwrap();
        assert!(log.is_empty(), "got {log:?}");
    }

    #[tokio::test]
    async fn an_untracked_delete_leaves_no_trace_either() {
        let (core, _dir) = core();
        core.set_untracked("machinery", "cursor", &serde_json::json!({ "seq": 7 }))
            .await
            .unwrap();
        core.delete_untracked("machinery", "cursor").await.unwrap();

        assert_eq!(
            core.get::<serde_json::Value>("machinery", "cursor").await.unwrap(),
            None
        );
        assert!(core
            .get_by_prefix::<serde_json::Value>("machinery", "_change:", "$")
            .await
            .unwrap()
            .is_empty());
    }
}
