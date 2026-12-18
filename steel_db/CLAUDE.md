# steel_db

Loaded when working under `steel_db/`. A JSON key-value database layer with two compile-time backends selected via Cargo features:

**Durability.** redb commits with `Durability::Immediate` (its default): an `fsync` per
commit, and self-repair after an unclean shutdown, so a flat battery costs the transaction
in flight and nothing else. Two-phase commit is deliberately left off — redb documents it
as mitigating an *attacker-controlled* torn write, not power loss, and it costs a second
fsync on every commit. On the Redis side, `connect` asks `CONFIG GET appendonly`/`save` and
**warns loudly** when both are off, because that configuration loses every event on restart
while looking perfectly healthy, and it is the default in several distributions. A managed
Redis that refuses `CONFIG GET` is left alone rather than guessed at.

All values are stored as JSON strings; errors are `anyhow::Result`, re-exported from the crate
root.

The change tracker uses two commit primitives:
- `commit_change` / `commit_changes` (`ChangeWrite`): a blind write
  (`set`/`set_path`/`delete`/`delete_path`) **and** its log entry in one transaction,
  capturing the data's pre-image into the entry's `prev_value`. A delete of an absent
  target is a no-op; `set_path` creates a missing leaf (matching RedisJSON).
- `commit_rmw` (`RmwWrite`, `Mutation`): an atomic read-modify-write (append, incr,
  toggle, …) committed with its log entry. The new value is computed in Rust by the
  shared `ops::compute_mutation` (so backends agree); local does it in one redb write
  txn, Redis via a Lua compare-and-set with backoff retry. **Lost-update safe.**

**Source layout:**
- `src/database.rs` — public `Database` struct with an internal `Inner` enum dispatching to the active backend; contains all tests
- `src/local.rs` — redb backend (`pub(crate)`); stores `Arc<RedbDatabase>`; `get`/`set` are async via `tokio::task::spawn_blocking`, returning the raw JSON string across the thread boundary so `T` only needs `DeserializeOwned`
- `src/redis_backend.rs` — Redis backend (`pub(crate)`); stores a `MultiplexedConnection` (Clone per call); `conn.set` requires `set::<_, _, ()>` due to Rust 2024 never-type fallback; `commit_rmw` uses a Lua compare-and-set with backoff
- `src/ops.rs` — shared, backend-independent `compute_mutation` (+ index/clear helpers) used by both backends so RMW semantics can't diverge

**Listing a namespace.** `Range { prefix, without, path }` rather than a bare prefix, and
both backends answer it natively. redb always could: its keys are ordered, so a listing is a
range with an early break, costing the size of the *answer*. Redis could not — `SCAN MATCH`
walks the whole keyspace — so it keeps an ordered index per namespace at `{ns}:__keys` and
reads it with `ZRANGEBYLEX`. Measured on a real 10,814-key deployment the scan was 117-145 ms
*whatever it matched*, against 1-15 ms from the index.

The index is inside the same hash tag as its data, so a clustered Redis puts it on the same
shard and every write updates it in the same transaction — a crash between the two is not a
state that exists. A namespace with **no** index means "not indexed yet", not "empty": it
falls back to the scan and builds one, so a deployment migrates itself with no step to run.
`tests/index_matches_the_keyspace.rs` drives every write in the API and compares the listing
against a real scan, because a key missing from the index is a competitor missing from a
start list and nothing about that failure is loud.

`without` exists because a namespace holds documents *and* their change log under one prefix.
Telling the backend means the log is never read: listing 500 competitors used to fetch and
parse 1,004 keys and throw half away.

Beside the listing, both backends answer the two cheaper questions about the same range
without opening a document: `count` (Redis `ZLEXCOUNT`, redb an ordered walk) and `keys`
(`ZRANGEBYLEX`, the same walk). They exist because the expensive way to ask them was being
used — the event overview's readiness checks fetched 545 KB of competitors to learn a
collection is not empty, and the audit trail read a race's entire history, `prev_value`
included, to return twenty rows. **The proof of a complete index is a member, not the key.**
Every write adds its own key to the index, so an index key existing means only that somebody
wrote there; a namespace nobody had listed yet would otherwise get a one-member index from
the next write and list one competitor out of a thousand. Only a full scan writes the
sentinel. It doubles as the reason an *empty* namespace counts as indexed — a sorted set with
no members does not exist, so without it an empty namespace rescanned the keyspace on every
listing, for ever.

**The change log in time order** (`time_index.rs`). A log entry is keyed by its document
first (`{ns}:_change:{target}:{ts}:{seq}`), the wrong order for "what happened lately". So
both backends write `{ns}:_bytime:{ts}:{seq}:{target}` beside every entry, in the same
transaction (the redb txn, the `MULTI`, the RMW Lua script), holding a summary — time,
document, method, path, context, never a value. `Database::newest` pages it backwards
(redb a reverse walk, Redis `ZREVRANGEBYLEX`). Old namespaces are filled by
`steel_core::Core::ensure_time_index`, once, marked by `_bytime_complete`.

**redb note:** `redb::ReadableDatabase` trait must be in scope for `begin_read` in redb 4.x.

**Tests** share `run_tests(db: Database)` in `database.rs`. The Redis test is `#[ignore]` and
needs a live instance.
