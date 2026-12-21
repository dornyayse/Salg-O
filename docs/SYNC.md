# An event in the browser

Why the operating screens keep their own copy of an event, how it is kept current with one
request, and what is worked out in the browser instead of asked of the server.

## Why

Salgó Kupa 2026, from the event's own statistics: **382,502 requests** over the weekend from
seven people, **77,605 in the busiest hour** from five — about 21 a second while 113 cards were
read. The server answered fast (a card read stored in 22 ms, a results computation in 3 ms); the
browsers waited: the same calls took 120–200 ms on average, p95 500 ms, with outliers up to
100 s, and the page's main thread was blocked 1,066 times for an average of 346 ms. Card read to
slip sat behind all of it.

Where the requests went:

| | Requests | Why |
|---|---|---|
| `GET …/data/{collection}` | 210,109 | every screen re-read every collection it showed on every refresh tick, changed or not |
| `POST …/readouts/recent` | 35,139 | the finish list, polled |
| `POST …/call/still_out`, `public_view` | 24,077 | results and still-out recomputed on the server per tick |
| `GET …/queue`, `readouts/count`, `readiness`, `master`, `plugins`, `jobs`, `{id}` | ~100,000 | small questions, each on its own timer |

## One request: `POST {EVENTS_PATH}/{id}/sync`

`steel_event/src/sync_http.rs`. The client sends a cursor per collection (and `@readouts`) and the
tag of the event it holds; the answer is only what moved:

- per changed collection, `full` (first time, or when a delta cannot be trusted) or `upserts` and
  `deletes`, with the new cursor;
- the event summary and its formats (stages, columns as this event has them) when their tag moved;
- the readiness checks whenever anything moved;
- who runs the race (`master`) whenever its fingerprint moved from the one the page sent
  (`master_tag`) — taken straight into the page's lease query rather than asked for again.

A moved collection's delta reads its time index back to the cursor (`steel_core::Core::
newest_changes`), not the whole change log. A screen opening with the page waits for the first
sync and reads the copy it brings (`settledDocs`), rather than asking for its collection beside
it.

**A cursor is a change log's size and the newest commit time seen.** Every tracked write appends
to its namespace's change log (see `snapshot.rs`), so an unchanged size is "nothing changed" for
the price of one count. A moved size lists the log's keys — `_change:{doc}:{ts}:{seq}`, keys only
— and sends the current state of every document written since the cursor's time, from the copy
`snapshot::collection` already keeps per revision. A five-second overlap absorbs replicas'
clocks; a log that grew by more entries than were found (a write stamped earlier than the
cursor) is answered with the whole collection, so a client can receive a document twice but
never miss one.

Mounted with the plugin routes, so the cloud and every venue machine serve it.

## Told, rather than asking: the race's stream (`steel_ui/src/api/raceLive.ts`)

The tent and the cloud were already close to a stream: the tent's long poll answers the moment a
change is queued, and a write at the tent ends its wait so it pushes at once. Measured with a card
read every half second at the tent and the production ten-second interval
(`steel_event/tests/three_machines.rs`, `sync_latency_during_a_busy_finish`): **home → tent
p50 313 ms, max 573 ms; tent → cloud p50 280 ms, max 298 ms.** A WebSocket between them would
save a fraction of that. What a person saw was the *page*: it asked again on its refresh clock,
every thirty seconds by default.

So every page of a race now listens to the race's change stream (`GET {EVENTS_PATH}/{id}/live`,
`steel_event::live`, relayed between cloud servers through Redis) — **one connection per race
per page**, shared by everything on it. The operating screens' copy syncs on a notice
(`EventSync`); a page without a copy — the public results — reloads (`useOnRefresh`). Bursts are
merged to one ask a second, and a card read reached the public board in about 0.2 s on the test
system. The refresh clock keeps running behind it for the stretch a connection is down; the
control shows **élő** in place of the countdown while the stream is up.

**A results page is not live unless an organiser chooses it** (`LiveKind`: `results`, off by
default, offered only to somebody who organises the race): read by a crowd, it follows the clock
and holds no connection. What follows is the screens a race is run from, and a hall's screen.

**Live is a choice**, on by default and kept per device (*Élő frissítés: be/ki* in the refresh
picker). Off is the page as it was: the clock alone. The cost of on: during a busy finish each
open page syncs at most once a second instead of every thirty — one delta request each.

## What a page asks, measured

A race of 300 runners on the built pages (2026-12-19), bytes as they travel (compressed):
opening a race page is 27 requests and 40 kB, of which the first sync is 18 kB; an idle minute
is 7 requests and under a kilobyte; a change elsewhere is a delta and the list's rows again,
about 2.5 kB; another page of the same race is 4 requests. Four things had been asked twice
and are not: the race and its formats under both of its names (slug in the address, id under
it), a collection beside the sync that brings it (`settledDocs` in `useCollection` and the
grid), the list's rows when the copy first arrives, and everything again when the stream first
connects. The person's own details and their organisation's are off the refresh clock.

## The page's copy (`steel_ui/src/api/eventSync.ts`)

`EventSync`, mounted in the event shell, starts one sync per open event and runs it on each
tick of the refresh clock, after a write (`invalidateEventData` asks the sync instead of
invalidating), and whenever a screen calls for it. What it receives lands **in the same query
cache entries the screens already read** — `plugin-data` per collection, the readouts' `all`, the
event, its formats, readiness — so no screen changed how it reads. A collection hook mounting
later is served from the copy without asking.

Everything else that is worked out *from* the data (grids, the format's own functions, the
finish list, the audit views — `EVENT_DATA`) is refreshed when a sync says something moved, and
not otherwise: the refresh clock leaves a synced event's queries alone (`syncedQuery`), and
`useOnRefresh(reload, eventId)` follows the data instead of the clock. A quiet tick is one
request of about fifty bytes.

## The formats in the page (`steel_formats_wasm`, `lib/formatsWorker.ts`)

`steel_formats` is pure, so it is built to WebAssembly unchanged (`npm run build:formats-wasm`,
committed like the card decoder, `check:formats-wasm` in CI) and runs in a **worker** that holds
each synced event's documents, sorted by id as the server hands them over. `api.call` answers a
function there when:

- it only reads (`capability` `read` or `public`), is not `volatile`, and is not handed the
  register's club names (which the page does not hold);
- every collection its format declares and the card reads are in the copy — a caller who may not
  read one gets the server's answer, which is computed on everything;
- **the page's formats are the server's**: `steel_formats/build.rs` fingerprints the crate's
  sources as `SOURCES_HASH`, the sync sends the server's, the wasm exports its own, and the two
  must be equal. A stale wasm cannot give a different answer; it only sends the call to the
  server.

Anything else, or any error, goes to the server as before. Answers are cached in the worker
until the data moves. A read-only call no longer triggers a sync behind it.

`localStorage["steel.formats.verify"] = "1"` asks the server as well and logs `[formats] …: same
as the server` or the difference — how parity was checked on the Salgó Kupa copy (`still_out`,
`public_view`).

## Writes, before and after the server answers

**A card read is in the copy before it is sent** (`addReadsHere`, from the station's
`useSyncReadouts` and the invented station). It is stamped as the server will stamp it — the
active round unless the format files by run order, and `read_at`, which is set on the read
itself before sending so the server keeps the same instant — and a read whose punches the copy
already holds for that card is left out, as the server keeps the first. The finish list, the
still-out count and the results move at once; a sync after the send replaces it with the server's
copy, and until then a sync cannot drop it (`pending`). Such a change is marked `local`: screens
reading the copy follow it, queries that ask the server wait for the sync.

**The slip is worked out in the page.** `rowForRead` and `fullReadoutRow` ask the worker for
`@read_rows` — `steel_formats_wasm::row_of` plus the format's `annotate_readouts`, the row
`POST …/readouts/query` would answer — and the server only when that cannot run.
`steel_event`'s `a_read_row_here_is_the_servers` holds the two `row_of`s together; verify mode
compares the rows.

**Other writes** — a document created, updated or deleted, a read assigned — go into the copy
when the server answers them (`acceptHere`), not at the next sync. Only an answer from the
server itself: a change queued for a master answers with what was asked for, which may never
happen, and the copy has no way to take it back.
