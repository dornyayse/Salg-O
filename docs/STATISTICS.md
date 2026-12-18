# Statistics

What the statistics pages (`/super-admin/stats`, one page per event for administrators, and the
event's own Statistics page for its managers) show, where each number comes from, and what is
deliberately not counted.

Two sources, because they answer different questions:

| | Recorded counters | The change trail |
|---|---|---|
| Module | `steel_event/src/stats.rs` | `audit::daily_changes` |
| Answers | requests, writes, card reads, people, errors, response time, format calls | how many changes each part of an event took, per day |
| Reaches back | to when this was deployed (0.4.47), at most 30 days | to the event's creation |
| Scope | the deployment, and each event | one event |

## Recorded counters

**Where they are counted.** A layer on every API route in steel_online (`stats::attach`,
mounted after every route is on the router) counts the request, its matched route template
(`GET /api/events/{id}/readouts`), its status and how long it took. The event is read from the
path after the slug has been translated, so `/api/events/{32-hex}/…` only. Writes are counted
where `activity::touch` already runs — `write_doc`, `delete_doc_inner` and the readout funnels —
because a POST is not a write (`/query`, `/recent`, `/values` are reads). A card read is counted
in `record_readout`, only when it is new. Format functions are counted through
`metrics::CallTimer::for_event`, beside the Prometheus histogram they always fed.

**A route, broken down.** Each route's tally carries the same counts again per *what was asked
for*: the route parameters that name a kind of thing — `collection`, `function`, `mid`,
`platform`, `schema_id`, and `pid` when it is the only one (`stats::VARIANT_PARAMS`). So
`GET …/data/{collection}` shows `collection=competitors` and `collection=start_list` beneath it,
and `POST …/call/{function}` each function. Ids — the event, a document, a card read, a person
— are never recorded. A route keeps at most 30 of these an hour and counts the rest as
`_other`, because a collection name is whatever a caller typed until the route refused it. The
statistics pages show them behind a toggle on the route's row.

**Which screen asked.** A page may name the screen a read is for in `X-Steel-View` (a slug
of at most 32 lower-case letters, digits and hyphens; anything else is ignored), and it becomes
part of the breakdown: `view=sync-dialog` beside `collection=…`. The history reads are named —
`changes-page`, `sync-dialog`, `change-details` — so the cost of one route several screens
read can be split between them: count, total and longest time, percentiles. The browser's own
timing of the same call carries it too, as `api.GET /api/events/{id}/operations
view:sync-dialog`, so what the server spent and what the page waited sit side by side.

**Who is a user.** A verified uid. The auth extractor fills a per-request `stats::Caller` slot
once the caller has verified (a Firebase token, a venue token or the machine's own operator);
the event journal (`docs/REPLAYING_AN_EVENT.md`) reads the same slot. Reading the uid off the token in the middleware would let anybody
inflate the count with a token that fails later. A user is somebody who made a request, so it
includes people who only looked.

**How they are stored.** Each process counts into memory and every 30 seconds writes its own
hourly documents, untracked, in the `stats` namespace: `{scope}:{hour}:{instance}`. Here
`scope` is `global` or `event:{id}`, `hour` is `2026-10-14T13` in UTC, and `instance` is
random per process start. No two replicas, and no process before and after a restart, write
one key. So there is no increment, no lock and no lost update, and a reader sums the
instances. Hours older than 30 days are deleted hourly. A statistics request flushes its own
replica first, so the page includes what it just did. Another replica's last half minute
arrives on its next flush.

**Response-time percentiles are upper bounds.** The histogram's slots are
5/10/25/50/100/250/500 ms, 1/2.5/10 s and over. "p95 250 ms" means 95% of requests finished
within 250 ms. Anything past 10 s reports as 10 s.

**What a request cost besides time** (`stats::Cost`), per route and per breakdown: storage
calls and the time in them (`steel_db::usage` — every `Database` call counted against the
request it runs in; work a request spawns is not), the request's and the answer's body sizes
(the answer before compression), and for a long poll the time it **waited on purpose**
(`stats::Waited`), which is taken out of its time rather than counted as work.

**The machines.** steel_app and steel_venue count too, into their own database. The agent
running a race sends that race's current and previous hour up every minute (`POST
{EVENTS_PATH}/{id}/stats/machine`, manager and up), the hours as they stand — this process's
from memory, earlier processes' from storage — and the cloud keeps them per machine
(`machine:{event}:{hour}:{machine}`), replacing what that machine sent for the hour before.
Never summed into the cloud's own: a report carries them as `machine`, a report of its own —
the race's for its page, every machine's for the deployment's. Only while a machine runs a
race; a machine's traffic for races it merely follows stays on it.

**Background work** (`stats::background`): server jobs as `job.{collection}`, the statistics'
own `stats.flush` and `stats.prune`, `admin_grants.refresh`; on a machine `push.send` and
`queue.apply`. Time and failures, no request.

**Measures** (`stats::measure`) — quantities that are not times, as count, sum and largest:
`queue.batch` (changes taken at each collection that found any), `queue.applied|merged|
rejected|conflicted`, `push.documents`, `push.readouts`, `master.lapsed` (a spell a new claim
closed without its machine giving the race back), `loan.minutes`.

**The machine protocol is not a command**: a lease's heartbeat (`PUT …/master`), a push, an
acknowledgement and a page's sync are routes, never "what people did".

**What is not counted.**
- The web interface's files (the fallback route), and requests matching no route.
- Requests to an event addressed by something other than its id or slug.

**Privacy.** An hour's document holds the uids that made requests in it, kept 30 days. The
page shows names and email addresses only to administrators, through the same profiles the
user list reads.

## The race travelling

A section of its own ("Synchronization"), recorded by the cloud as a machine's push lands
(`master_http::master_sync` → `stats::sync_delay`), per event and for the deployment:

| | From | To |
|---|---|---|
| `queued.collected` | a change asked for online (`submitted_at`) | the machine collecting it (`collected_at`) |
| `queued.confirmed` | the same | the push that reports it done arriving |
| `pushed.delay` | a change made at the machine (its origin's `at`) | the push carrying it arriving |

Against slots of 1, 2, 5, 10, 30 s, 1, 2, 5, 15 min and 1 h, because a change crosses in seconds
while both ends are online and in hours when the tent is not. A negative delay (the two clocks
apart) or one over a week is dropped. `pushed.delay` relies on the machine's clock as much as
the cloud's.

**Who runs the race** is counted among the commands: `master.take` when a claim starts a new
spell (a renewal is a heartbeat, not a take), `master.transfer`, and `master.return`, each with
who did it — `loans` decides which is new.

## What people did

Three more tallies in the same hourly documents, shown as "What people did" on every
statistics page, most done first.

| | Counted from | Named |
|---|---|---|
| **Commands** | every write, in `stats::record` | the `X-Steel-Command` the page sent, else what the write did: `competitors.update`, `call.draw`, `PUT visibility` |
| **Pressed** | the pages' journal reports (`POST …/journal`) | `"{screen} · {dialog} › {name}"`, the control's accessible name |
| **Screens opened** | the same reports | the route, ids taken out |

**A command is a stable name, not a label.** `api.operation(label, work, command)` and
`api.command(command, work)` in `formats/api.ts` send it: `start_check.change_card`,
`entries.import`, `start.tick`. The history's label is translated and may hold a runner's name,
so counting labels would split one button into one row per language and per runner. A write
nobody named still counts, by collection and verb, so naming is how a row becomes readable
rather than how it gets counted.

**One press is one command.** Writes carrying one operation id count once, in the hour it
started, and a failure among them once. Station cards count here too, by outcome:
`station.start.started`, `station.start.early`, `station.start.unknown`, and
`readout.received` for every read a page handed on.

**Presses are in the reader's language**, because the names are what was on the screen:
"Hozzáadás" and "Add" are two rows. Each map keeps 300 names an hour, the rest as `_other`;
a report shows the top 200. A user is counted per row as in the hourly users.

**Not counted:** a machine's own pages and writes, as everything else above, and pages about
no event, which send no journal.

## In the browser

Timings a page measures and sends (`steel_ui/src/lib/perf.ts`), shown as "In the browser" on
every statistics page. They answer what the server's own clock cannot: how long somebody
waited, including the network, the bundle, signing in and drawing.

| Metric | What it times |
|---|---|
| `load.ttfb`, `load.dom_ready`, `load.complete` | the first load, from the navigation timing |
| `load.fcp`, `load.lcp` | first and largest paint; the largest is final at the first touch or key |
| `screen.load:{path}` | opening the application on a screen until its route has resolved, no query is waiting for its first answer and the network has been quiet 500 ms — timed to the last answer, from the browser's start |
| `screen.nav:{path}` | the same after moving within the application, from the click |
| `api.{METHOD} {path}` | each axios request, from leaving (token attached) to its answer |
| `thread.long_task` | the main thread busy over 50 ms (Chromium only) |
| `thread.interaction` | a tap or key until the next frame, over 40 ms |

**Names.** A path's event and any segment that looks like an id (digits, six characters or
more) become `{id}`, so a screen is one metric whatever the race. A screen left before it was
ready, not ready in 30 s, or hidden while loading is not measured; a first load counts only
if the tab was never hidden before it. Network quiet rather than "nothing fetching" because
screens poll, and some load outside the query cache.

**Delivery.** Samples are kept per event and per metric, at most 50 per metric between
reports, and sent every minute and when the tab is hidden (`keepalive`), to
`POST /api/events/{id}/perf` — counted for the event and the deployment — or `POST /api/perf`
for a page about none. Only where `can.reportPerformance()`, which is online: the counters
are steel_online's. Anybody who may see the event may send, signed in or not, because the
public results page is the one most people load; a private event answers a stranger 404.
These two routes are not counted as requests.

**What the server keeps.** Per metric and hour, a count, a sum, a maximum and a histogram
over 50 ms … 30 s (`CLIENT_BOUNDS_MS`); the 75th and 95th percentiles are its slots' upper
edges, like the response times'. A bad name, a negative, non-finite or over-two-minute value
and anything past 60 metrics or 600 samples in one report is dropped, not refused, and an
hour keeps at most 300 names, the rest counted as `_other`. No uid is recorded with a timing.

**Not measured.** React render times (the profiler is not in the production build); pages on
a venue machine or in the app; requests made with `fetch` rather than the API client.

## The change trail

The per-event history chart is the event's audit trail, counted per UTC day and per part
(`event`, `readouts`, or a collection's name). It is read from the change **keys** alone, with
no entries fetched, because the key carries the timestamp (`audit` explains the key's shape).
Owner visibility, so every collection is included. This is why an event's history goes back
further than its recorded counters.

## Routes

| | |
|---|---|
| `GET /api/super-admin/stats?days=` | deployment snapshot, hourly report, the 50 busiest events |
| `GET /api/super-admin/events/{id}/stats?days=` | event snapshot, hourly report, daily history |
| `GET /api/events/{id}/stats?days=` | the same, for the event's own managers and owners |
| `POST /api/perf`, `POST /api/events/{id}/perf` | a browser's timings, answered 204 |

The first two are administrators only, 404 for everybody else, like the rest of
`super_admin_http`. The third answers a manager or owner of that event, and is the event's
Statistics page (`routes/events.$eventId.stats.tsx`), offered where `can.readUsageStatistics()`
— online, since a machine counts nothing. `days` is 1, 7 (the default) or 30. The frontend is
`steel_ui/src/routes/super-admin/stats/` and the event's page, both drawing
`components/stats/EventStatsView.tsx`. Recharts is imported only by these pages, so the rest
of the interface does not load it.

## Beside Prometheus

`GET /metrics` (`metrics.rs`) still exists for a collector. It is per process, in memory, and
format calls only. These pages are for a person, need no collector, and survive a restart.
