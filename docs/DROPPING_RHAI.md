# The formats are Rust

Rhai, the manifests, the bundles and everything that carried them are gone. This file is what
replaced them and what to be careful about; the plan and its six stages are finished and
recorded in [HISTORY.md](HISTORY.md).

**Why it was done:** `public_view` on the demo race cost **94 seconds and 3,793 documents per
call** to draw fifty rows. Not a slow script — the shape of the contract: every call
materialised the whole event as Rhai values, the script walked all of it, and the answer was
converted back. The thing that bought was a format installable without a release, which nobody
but us ever used. The same computation in Rust, with the reads indexed by card number, entries
by id and the course by class, is **52 ms in release** over a race half again as large.

**Nothing a race can see changed.** Same formats, same screens, same routes, same stored
documents — the data did not move, only the code that reads it. The version went to 0.2.0.

## The shape

```
steel_formats/                     # no HTTP, no storage
  src/
    lib.rs                         # `Format` trait + registry of the five
    orienteering/{mod,results,start_list,iof,invent}.rs
    mikrosprint/{mod,rounds,overall,invent}.rs
    multiday/…  qualfinal/…  relay/…
```

The trait is the old manifest, in types:

```rust
pub trait Format: Send + Sync {
    fn id(&self) -> &'static str;
    fn collections(&self) -> &[CollectionSpec];   // same shape, now a const
    fn stages(&self) -> &[StageSpec];
    fn validate(&self, collection: &str, doc: &mut Value) -> Result<(), String>;
    fn compute(&self, request: Compute<'_>) -> Result<Value>;   // was `call_function`
    fn public_view(&self, request: PublicView<'_>) -> Result<Value>;
}
```

Per-column RBAC works unchanged because the server always enforced it; only the source of the
declaration changed from a JSON document to a `const`.

The UI mirrors it — ordinary components importing `DataGrid`, `useGridPage` and the pickers
directly, where the plugin kit used to hand them across a boundary. A stage route renders
`formats[event.schema.plugin_id].screens[stageId]`.

```
steel_ui/src/formats/
  index.ts                         # id -> { stages, screens }
  orienteering/{Entries,StartList,Finish,Results,Exchange}.tsx
  mikrosprint/{RoundReads,ResultsBoard}.tsx
```

## What this cost, deliberately

- **Third-party bundles.** The door is closed: a club wanting its own format opens a pull
  request.
- **A machine cannot download a format it lacks.** `format_check.rs` answers the same
  `plugins/ensure` route in the same shape — so joining, importing, the sync loop and the
  frontend are unchanged — but from the binary, and a format that is not there comes back as
  *"This machine is running steel 0.1.56, which does not have the trail_o format. Update it to
  open this race — there is nothing to download for it."*
- **A schema is compulsory.** The rule was always "choose one if any is on offer", and with
  the formats compiled in there is always one. An event with no format is an event with no
  screens.
- **`event.plugins` is read and never written.** An event runs the one format its schema names;
  the field stays so events created under the plugin system open unchanged.

**No result cache, on purpose.** It would be keyed on how far the event's change trail has got,
and every available token is wrong in a way that matters at a race: `touched_at` is coalesced,
so a board could be tens of seconds stale while the card that changed it was read minutes ago;
an in-process counter is exact on one machine and silently wrong on a second cloud replica.
Reading a true position costs a query per call — most of what the cache would save. At 52 ms it
buys nothing. The measurement stayed: `CallTimer` around `format_host::invoke` keeps the
`steel_plugin_call_seconds` series alive under its old name, because renaming a metric empties
every graph that reads it.

## What to be careful about

- **`validate` normalises.** It returns the document (composing `name` from its two halves),
  which is why the signature takes `&mut Value`. Every write path goes through it — the row
  dialog, a single-cell `PATCH`, an import, a job.
- **Storage keys.** `{slug}:plugin:{pid}:{collection}` stays, `pid` included, or every event in
  the world moves.
- **Demo data.** `invent_entries`, `invent_categories`, `invent_readout` and `invent_punches`
  are part of each format, not a system kept separately. The invented station calls the last of
  them on every card.
- **The public view is a contract.** `public_view`'s shape is what the public results page and
  the published-fields whitelist are built on.
- **The format tests are the specification** — the worked penalty examples, the chase starts,
  the class-change rules. If a test has to be weakened to make a change pass, the change is
  wrong.
- **Two host paths have no shipped user**: a collection published to somebody with no account,
  and columns that narrow a collection's write policy. They live in `steel_formats::testing`,
  behind a feature only a dev-dependency turns on.
