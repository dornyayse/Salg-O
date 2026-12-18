# Performance

How the server avoids doing the same work twice, and the rules that keep that safe. Measured
numbers, and how to measure them again, are at the end.

## The shape of the cost

The expensive requests are the ones that show something *worked out*: the card reads with whose
run each was, results, the still-out list, the public results page, the start times on the
entries grid. Each needs the whole event — every entry, start, course and card — and the format's
computation over it. The screens poll. So without care, every open tab re-reads and re-computes
the same unchanged event every few seconds, and the cost grows with the event rather than with
the page.

## Snapshots: once per change, not once per request

`steel_event/src/snapshot.rs`, in two layers.

**Collections.** `snapshot::collection` holds one namespace's documents until its own change
log moves. Every *read* of a format's collection goes through it: lists, grid pages, the
counted and looked-up columns, group order, conditional stages, readiness. Saving an entry
reloads the entries and nothing else. The checks a *write* makes do not use it — they load
exactly the collections the format named, and a cache that every write invalidates would only
add a reload per row of a job.

**Snapshots.** A `Snapshot` is one event's data for one format, assembled from those shared
collections (`Collections::insert_shared`, no copy) and held until any of them changes. What is
derived from it is kept on it:

- `read_rows` — every card read as a grid row, annotated by the format (the read log, its
  newest-first list, its column values).
- `newest_reads` — when each read was last written, from the change log's keys.
- `answer` — the result of a `Read` or `Public` format function for one input (results,
  still out, the public view). A function whose answer depends on more than the data says so
  with `FunctionSpec::volatile` (the IOF exports, which carry the time they were made) and runs
  every time; so does anything needing more than read access (`invent_*` is random).

- `listed_rows` — `read_rows` without the punches and legs, which a grid never shows: made
  once per snapshot rather than copied for every request.

A grid page, a filter, a sort and a search then work on rows already in memory.

**Reusing the snapshot before** (`steel_formats::reuse`). A card read is a new snapshot, but it
moves one runner's result and the places of one class. So a snapshot remembers the one it
replaced until its own reads are annotated, and the format is handed that snapshot's request and
what it kept (`Format::annotate_readouts_reusing`). `reuse::dirty` compares the two — a
collection the host did not reload is the same shared `Arc`, a reloaded one is compared by
document `id` — and collects the **groups** the changed documents feed, by the format's
`Scoping`. A change it cannot place (a course, a round, a setting, more than 64 documents)
touches everything. The rule is the format's: multiday's `ByClass` puts each document in its
runner's class (both classes, for a runner moved between them, and the class an entered-by-hand
result names), keeps every other class's ranked results and works out only those. A team
competition is a different `Scoping` over the same comparison — a member's run touching the
team's group as well. One step back only, and never for a snapshot of different event settings.
The guarantee is a test: after each kind of change, kept plus recomputed equals computed whole
(`reusing_last_answer_gives_the_whole_answer`).

**The revision.** A snapshot is current while each of its namespaces' change logs is the same
length. Every write to event data is a tracked write; a tracked write appends its log entry in
the same transaction as the data; so the lengths grow on every write, by any path, on any
replica — a save, a follower applying the master's log, an undo, an import, a migration, a job.
Counting is `ZLEXCOUNT` on Redis and an ordered walk of keys on redb; no document is read to ask.
The parts of the event document a format is told (`schema`, `active_stage`, name) are compared
directly, because the event log is shared by every event.

The revision is read **before** the data: a write landing between the two leaves data newer than
its label, which costs one extra load, never older, which would be served until the next write.
Concurrent requests for one event wait for one load rather than each doing it — and a request
that waited takes the copy it finds when that copy is **at least as new** as the revision it
read, which it always is unless nothing has loaded since. Requiring the same revision made every
waiter in a burst of writes reload in turn: the overnight rehearsals saw the per-card query
of the finish screen queue for 35 seconds while cards were arriving.

**Rules this rests on.**

1. **A change log is never pruned or compacted.** A shorter log could repeat a length the cache
   has seen. Anything that wants to trim one must first give the cache another revision — an
   explicit counter in the same transaction.
2. **Event data is never written untracked.** An untracked write moves no log, and the cache
   would serve the old data until somebody else wrote. `snapshot`'s tests write, delete, undo
   and read a card and assert the revision moves each time. `steel_core`'s staged changes are
   the one tracked write that does not lengthen the log when its data lands (`stage_change`
   writes the entry, `apply_change` the data); nothing in `steel_event` uses them, and anything
   that starts to must bump the revision itself.
3. **A `Read`/`Public` format function is a function of the event's data**, or is marked
   `volatile`.

**Memory.** Sixteen snapshots and 256 collections per process, least recently used first, and
none idle for more than ten minutes. A 2,000-runner five-day event is roughly 7 MB of JSON,
several times that parsed.

**The change queue** (`steel_event/src/kept.rs`) is cached the same way, without the runtime
the snapshot needs: a borrowed race queues every write the venue makes, and every open tab and
the borrower poll the whole list.

## Smaller answers

- **ETag.** Every JSON `GET` carries a weak ETag of its body; a client holding the same version is
  answered `304` with no body (`steel_event/src/etag.rs`). The browser revalidates on its own.
- **Refreshing an open race writes nothing.** `GET /api/events/{id}` records that somebody
  opened the race, so it rises in their list — two writes. The shell asks again on the refresh
  clock and after every write, so it sends `?refresh=true` then and nothing is recorded; an
  older client sends nothing and is treated as opening it, as before.
- **An assistant's reads write nothing and build nothing twice** (`mcp.rs`). `describe_event`
  asks for the race with `?refresh=true`, as the open shell does; a tool needing the event's
  format reads it off the event document instead of building every format's manifest to learn
  one id; event slugs and names it has resolved are kept for the process. Measured per call
  against a 400-document event (release, `mcp::tests::bench_read_tools`): a collection query
  2.2 → 0.6 ms, `describe_event` 2.1 → 1.3 ms and no longer two writes.
- **Authorising an event reads only the organisations it grants access to**
  (`OrgMemberships::for_event`) — none for most events. Every event request authorises, and
  it used to read every organisation in the deployment to learn the caller's memberships, which
  a role consults only through the event's grants. The events list still loads them all, once
  per page, because there they decide which events show.
- **The events page fetches a period a month at a time** (`useEventsInPeriod`): each month of
  a bounded period is its own cached `all=true` request, assembled into one suspending query,
  so loading the month before or after fetches that month alone and the rows already shown stay
  where they are.
- **The administrators' lists are grids, paged on the server**: users, organisations and races
  are the shared grid over `/api/super-admin/grid/{list}/query` — searched, filtered, ordered and
  cut to a page by `grid_query`, like every other grid. Their rows are what the plain lists answer
  (`AdminListParams`, which still pages for a caller that asks and gives the whole array to the
  add-a-person picker). The events list is read off the events index — no event document — and
  memberships come from the index entries rather than every event document, which the users list
  used to read in full; the grid counts them for every user, which is a few hundred at club scale.
- **An organisation is found by its slug through the id the slug ends in** (`OrgStore::find`),
  not by reading every organisation — which every organisation page and file request was.
- **A job is listed without its operations** (`jobs_http::for_the_browser`). They are one per
  written document — a drawn start list is one per runner — and the queue is polled every two
  seconds while a job runs.
- **A read log row carries no punches and no splits.** They are most of a row and no grid shows
  them; `POST …/readouts/query` returns them with `full: true`, which is how a slip, a punch list
  and the arrival prompts get the row they need (`readoutRowsForCard`).

## Measured

A copy of a real event multiplied to 2,000 runners × 5 days — 22,000 documents, 6.9 MB of JSON,
10,000 card reads — in a release build:

| | |
|---|---|
| Parse every document | 105 ms |
| Annotate every read (results of all five days) | 460 ms, 4,400 ms before 0.6.6 |
| One day | 57 ms, 226 ms before 0.6.6 |

Every multiday function at the same size, 0.6.8:

| | |
|---|---|
| One day's results (`compute_stage`) | 51 ms |
| Public standings | 258 ms, 461 ms before — every day was worked out twice |
| Overall standings | 273 ms |
| Chase start times | 223 ms |
| Read log annotation | 415 ms |
| Public day results / start list | 61 / 6 ms |
| IOF exports, results / start list | 45 / 36 ms |
| Still out, unknown cards, a draw, start rows | 2–10 ms |

All linear in the field. What the five-day ones share is computing each day, and they do it
separately; sharing a day's results between them would need care, because a function's input
can override a round's options (`stage::option`).

The 0.6.6 change was a per-runner walk of the whole start list (every day) to find one start
minute — a hundred million comparisons a stage — replaced by one map per stage.

The browsers' side of the same question — how long a screen takes to show its data — is on every
statistics page, under *In the browser* (`docs/STATISTICS.md`).

One more card read on the race-day simulation (600 runners, 567 reads, one round, release
build, `snapshot::bench`), 0.8.97: the finish list's annotation 26 ms → 19 ms, of which 9.5 ms is
copying each result's legs onto its row; the grid's slimming once per snapshot instead of per
request. Reloading every read on each new one (~8 ms) is still whole.

## What a page downloads

The bundle is split so a visitor fetches what they look at (sizes at 0.8.24, raw / gzip):

- **Every page:** the entry (170 / 54 KB) and the shared chunk — React, the router, the app shell
  (567 / 176 KB, was 1,110 / 343 KB) — plus **one** language's catalogue (`hu` 147 / 48 KB).
- **Format screens are lazy** (`formats/lazy.tsx`). The formats registry is read by nearly every
  route, so each format's `index.tsx` keeps its facts eager and imports each screen through
  `lazyScreen`, rendered under `ScreenSuspense`; `publishedScreens` loads the results board the
  same way. A screen imported eagerly into a format's `index.tsx` lands in every visitor's
  download again.
- **Catalogues are per language** (`i18n.ts`): each is its own chunk. The default is awaited
  before the first render — by the root route's loader for the prerender, and by
  `src/client.tsx` before hydrating, since on the client that loader's answer comes from the
  shell. Hydrating without it renders ids where the shell has words.
- Charts (`recharts`, the statistics pages) and the formats' WebAssembly load only where used.
