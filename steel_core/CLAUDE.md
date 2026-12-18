# steel_core

Loaded when working under `steel_core/`. A thin, namespaced change tracker over `steel_db`. Every write is recorded as a
`ChangeEntry`, and the data write + the entry are committed **atomically with
`prev_value` captured in the same transaction**. Keys are namespaced
`{namespace}:{key}`; change entries live at `{namespace}:_change:{key}:{ts}:{seq}`.

**Two write families, both atomic.** Blind writes (`set`, `set_path`, `delete`,
`delete_path`, `mset`) — whose new value doesn't depend on the current value — and
read-modify-write ops (`arr_append`, `arr_insert`, `arr_pop`, `arr_trim`, `num_incr`,
`toggle`, `clear`, `str_append`) — whose new value does. Both record a `ChangeEntry`
and commit it atomically with the data; **neither can lose an update** under
concurrent writers.

**One write path → `commit_entry`.** Every write funnels through `Core::tracked` →
`commit_entry` (`core/write_ops.rs`), which dispatches on method: blind writes call
`steel_db::Database::commit_change`; RMW ops call `commit_rmw`. The backend captures
the pre-image at the path into the entry's `prev_value` as it commits. A delete of an
absent target is a no-op; an RMW against a missing/wrong-typed target is a no-op.
`set_path` creates a missing leaf field (matching RedisJSON) so both backends agree
and reverting a `delete_path` re-creates the field.

**Lost-update safety / where compute lives.** The RMW value is computed in Rust by
`steel_db::ops::compute_mutation`, shared by both backends so they can't diverge.
Local (redb) runs read→compute→write+log in **one write transaction**; Redis runs a
**Lua compare-and-set** (read the raw `JSON.GET` bytes, compute in Rust, then a script
applies the write only if the value is unchanged) with exponential-backoff retry.
Both are proven lost-update-safe by `tests/concurrency.rs` (64 concurrent single-key
mutations, on both backends).

**`prev_value` is uniform**: the value at the op's path before the change (whole
document when path is root), or `None` if absent. This drives a one-rule
`Core::revert` (`core/revert.rs`): restore `prev_value` at the path, else delete the
path. Reverts are themselves tracked, so undo/redo chains work — no per-method
inverse dispatch.

**Never prune a change log.** steel_event's snapshot cache uses the length of each namespace's
log as its revision; a shorter log could repeat one (`docs/PERFORMANCE.md`).

**Keys starting with `_` are the tracker's own** — the log, its time index (`_bytime:`,
`steel_db/CLAUDE.md`) and its marker — and a document listing leaves every one of them out.
`newest_changes` reads a namespace's history newest first; `ensure_time_index` fills it once
for a namespace written before the index; `set_untracked` of a `_change:` key indexes it too.

**Timestamps** come from `helpers::now_ts` — a strictly-monotonic RFC3339-nanos
clock — so change keys never collide and always sort in commit order; `seq` (a
per-process counter) guarantees uniqueness for backdated entries.

**Out-of-order application** (`core/apply.rs`): `stage_change` is the producer — it
writes a *pending* entry (no data) at a chosen past timestamp. `apply_change`
replays it via the same `commit_entry` path (so a staged `arr_append` is replayed as
a real append), capturing `prev_value` and stamping `applied_at` atomically. Conflict
detection is **path-aware**: a
conflict is a later, already-applied change whose path *overlaps* (an identical later
op is an idempotent duplicate). `Resolution` picks the outcome: `Abort` (default →
downcastable `ConflictError`), `RedateToNow` (re-apply as a fresh change at HEAD —
like cherry-pick), `ForceInPlace` (keep the past timestamp), `Discard`.

**Module layout** (`src/core/`): `mod.rs` (struct, re-exports `Core`/`ConflictError`/
`Resolution`), `write_ops.rs` (`tracked`/`commit_entry` + blind & RMW write methods),
`apply.rs` (`stage_change`/`apply_change`/conflicts/`Resolution`), `revert.rs`,
`read_ops.rs`, `helpers.rs`, `error.rs`, `tests/` (incl. `atomic.rs` for all-or-nothing,
`concurrency.rs` proving no lost updates on both backends, `rmw.rs`, and `shared.rs`
running one suite on both backends).
