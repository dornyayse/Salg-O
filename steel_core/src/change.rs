use serde::{Deserialize, Serialize};

/// A single recorded mutation. Stored as JSON in the database at a timestamped key.
///
/// # `prev_value` — the snapshot used to revert
///
/// `prev_value` is uniform across every method: it is the value at the operation's
/// `path` immediately **before** the mutation (the whole document when `path` is
/// `None`/root), or `None` if that path did not exist yet. The backend captures it
/// transactionally as it applies the write, so it matches exactly what was overwritten.
///
/// This single rule drives [`Core::revert`]: restore `prev_value` at the path, or
/// delete the path if `prev_value` is `None`. Because it restores an explicit
/// snapshot, a revert stays correct even when other paths of the document changed in
/// the meantime.
///
/// | method                              | `prev_value`                            |
/// |-------------------------------------|-----------------------------------------|
/// | `set` / `delete`                    | full document before the change (or `None`) |
/// | `set_path` / `delete_path` / `mset` | value at `path` before (or `None`)      |
/// | `arr_*` / `clear`                   | the array/value at `path` before        |
/// | `num_incr` / `toggle` / `str_append`| the scalar at `path` before             |
///
/// Read-modify-write methods (`arr_*`, `num_incr`, `toggle`, `clear`, `str_append`)
/// are applied atomically with their change entry by the backend and are lost-update
/// safe under concurrent writers (the value is computed and written in one
/// transaction / via a compare-and-set); see `steel_db::Database::commit_rmw`.
///
/// # Change-entry DB key
///
/// Keys are stored as `{namespace}:_change:{data_key}:{ts}:{seq}`, where `ts` is a
/// strictly-monotonic RFC3339 nanosecond timestamp and `seq` a per-process counter.
/// `ts` is fixed-width and the primary sort component, so a prefix-scan for a data
/// key returns entries in commit order; `seq` guarantees uniqueness (and orders
/// backdated entries that share a `ts`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeEntry {
    pub namespace: String,
    pub key: String,
    pub method: String,
    /// Present for path-scoped operations (`set_path`, `delete_path`, `mset`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub timestamp: String,
    /// Caller-supplied context — any JSON object (actor, reason, session, …).
    pub context: serde_json::Value,
    /// Parameters needed to replay this change:
    ///
    /// | method                              | params fields      |
    /// |-------------------------------------|--------------------|
    /// | `set` / `set_path` / `mset`         | `{value}`          |
    /// | `arr_append`                        | `{value}`          |
    /// | `arr_insert`                        | `{index, value}`   |
    /// | `arr_pop`                           | `{index}`          |
    /// | `arr_trim`                          | `{start, stop}`    |
    /// | `num_incr`                          | `{delta}`          |
    /// | `str_append`                        | `{suffix}`         |
    /// | `delete` / `delete_path` / `toggle` / `clear` | *(none)* |
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<serde_json::Value>,
    /// Snapshot of the value at `path` captured *before* the mutation.
    /// See the `prev_value` table in the struct-level docs for exact semantics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prev_value: Option<serde_json::Value>,
    /// Set to an ISO timestamp when this entry was applied.
    /// `None` means the entry is pending and can be passed to `Core::apply_change`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<String>,
    /// Context provided to `Core::apply_change`; absent until the entry is applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_context: Option<serde_json::Value>,
}
