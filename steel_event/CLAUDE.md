# steel_event

Loaded when working under `steel_event/`. Event management on top of `steel_core`, with RBAC
(`rbac.rs` / `access.rs`) and the schemas the formats declare.

## Rules

**Every event-scoped tracked write takes an `Actor`** (`Actor::user(uid)` /
`Actor::from_claims(&claims)` / `Actor::system()`) — a required argument, not ambient state.

**Every mutator on `EventStore` ends in `indexed()`**, not `Ok(event)`, or the events index
goes stale.

**A format comes from the binary.** `steel_formats` is compiled in; `format_host.rs` is the
whole of how the host reaches one — `native(id)` finds it, `invoke` loads the declared
collections and hands them over as a `Request`, `FormatSummary` is what the browser reads
columns and stages off. Nothing to install, nothing to compile at start-up, no registry.

**The storage key still says `plugin`.** Every event ever created has its documents under
`{slug}:plugin:{pid}:{collection}`. A small embarrassment in a key is cheaper than migrating
everybody's data.

## Membership and identity

**Invitations (`event.rs`, `EventInvitation`).** Membership is keyed by uid, and a uid does
not exist until its owner has signed in once — so an event carries `invitations`, addressed by
lowercased email and claimed the first time somebody signs in holding that address. Claiming
happens in `authorize` and in the events list, both of which already hold the documents, so it
costs nothing when there is nothing to claim.

- **Verified addresses only.** Firebase does not verify one for an email-and-password sign-up,
  and an unverified claim would hand a race to whoever typed an organiser's address. An
  unverified invitee keeps the invitation pending rather than being refused.
- An invitation never lowers a role somebody already holds.
- The address is not validated beyond being non-empty: a correct address refused costs more
  than a wrong one revoked.
- The reply says whether steel already knows the account — "she will have it next time" versus
  "nobody has signed in with that address".

**Venue sign-in (`venue.rs` / `venue_http.rs`).** One shared passphrase per event, for helpers
with no account and no internet. **Mounted by steel_app only.** The master issues three random
digits with every sign-in, so the identity is event-scoped *and* tagged
(`venue:{event_id}:{name}#{tag}`, shown as `Anna#546`) — two people typing one name are two
members with two trails. Carried by ordinary event membership, so every authorization check
works unchanged; it can never be an owner and cannot change the terms of its own access. Roles
go by name (every tag under it); a single signed-in handle can also be given a role.

**API keys (`api_keys.rs`, `api_keys_http.rs`).** A key acts as the person who made it, capped
by a role it carries (viewer, timekeeper or manager — never owner), optionally limited to one
event and given an expiry. `docs/AI_ACCESS.md` has the rules; the short version:

- The cap and the event limit are applied in `access::role_from_parts`, so every role check on
  every route honours them. A key is never a super-administrator (`SuperAdmins::contains`).
- `api_keys::gate` refuses a key outright on anything no event role governs — making events,
  organisations, more keys — before the handler runs (`may_reach`).
- People make their own (`/api/me/api-keys`); administrators list and withdraw any.
- Secret shown once, stored as SHA-256, found by hash (`api_key_hashes`). Keys from before
  0.7.0 carry no role and open nothing.

**MCP (`mcp.rs`) and OpenAPI (`openapi.rs`).** `POST /api/mcp` is a stateless MCP server whose tools
are in-process requests to the ordinary routes with the caller's credential, so it decides
nothing about access. `GET /api/openapi.json` is a curated description, tested against the
router. Both in `docs/AI_ACCESS.md`.

**Competitor register (`registry.rs`).** People from a federation's database (MTFSZ only so
far), kept by source under `/api/super-admin/registry`, administrators only. An import
(`POST …/{source}/import`, the IOF `CompetitorList` or OE's competitor archive CSV as the
body, `registry_csv.rs`) **replaces the people that kind of file brought** — the XML and the
CSV each list people the other does not, and somebody in both is one person carrying the HOF id
and the MTFSZ code — and refuses an empty or truncated file. steel's own id is kept where one
key (the file's id, the IOF id, card and name, name and birth year — titles like `dr.` aside)
is unambiguous among the still-unpaired on both sides. `DELETE …/{source}` empties a source;
entries keep what was filled, and "Fill from the register" re-links a register id the register
no longer has.
Served through `grid_query` like any collection, cached per process until the import changes.
Entry forms reach it through the event, timekeeper and up: `GET {EVENTS_PATH}/{id}/registry?q=`
(each word starting a word of the name, club, card, year or source id, accents aside; a year, never
the date) and `POST …/registry/match` (one person per entry or none — the same name, narrowed by
club among several), which the entry dialog's search and "Fill from the register" use. A machine
holds no register and answers nothing.
The IOF exports name a club as OE does, the archive's code before its short name (`SDS
Salgótarjáni Dornyay SE`): a function declaring `register_clubs` is handed `club_names` by club
id (`format_host::with_register_clubs`), and with no register names clubs as the entries do.

## Events and addressing

**Slugs keep Europe's letters (`slugify`).** `Nyilvános tájfutó verseny` →
`nyilvanos-tajfuto-verseny-9c01a78e`. Folds to the **base letter** rather than applying a
national romanisation (German `ä`→`a`, not `ae`) because one rule beats guessing the language;
only letters with no base are expanded (`ß`→`ss`, `æ`→`ae`, `œ`→`oe`, `þ`→`th`). Combining
marks are skipped rather than treated as separators, which is what makes decomposed input
(macOS) and Turkish `İ` come out right. Greek and Cyrillic are deliberately not romanised — a
half-made attempt reads worse than the id. **Existing slugs never change.**

**A race is addressed by its slug (`event_handle.rs`)**, because that address is sent to a
club, printed beside a results board and read down a phone. Unique by construction (it ends in
the first eight characters of the id) and **never rebuilt** — `rename` writes `$.name` alone —
so last week's link still opens the race under a name it no longer has. The server takes
**either form** on all thirty-nine event routes. One middleware translates, mounted at the
serving edge (`http::serve_router_for`) rather than beside the routes, because it must run
*before* routing: `Router::layer` middleware runs after matchit has captured `{id}`, and a
`.fallback(...)` added later would replace a wrapper mounted earlier. Telling the two apart
costs no lookup (an id is 32 hex characters, a slug never is); resolving one costs a key-name
listing on the id prefix and is then cached for the process's life — safe only because both
halves are immutable.

**Demo events.** `Event::demo` is set at creation (`POST /api/events` with `demo: true`), and
an owner may switch it either way afterwards (`PUT {EVENTS_PATH}/{id}/demo`), confirmed in the
settings page and **refused while a machine holds the race's lease**. Both directions are real
changes: out of a demo makes whatever was invented in it part of a real race's results; into
one hands its data tools to everybody with a role. The confirmations say exactly that.

- A demo event **can be published, but never quietly** — `PublicEvent.demo` is a badge on every
  public listing plus a confirmation that spells it out, because an organiser demonstrating the
  software to a club has a real reason to publish one.
- **Demos delete themselves** after a week unchanged (`demo_expiry.rs`).
- The formats' invented-data tools are offered to **anybody with a role**, not to global
  administrators only. That is the point: the people who need to practise are exactly the ones
  who are not administrators. Every invented document still goes through the ordinary data
  routes, so the server checks the caller may write to that collection, and `invent_*` still
  declares the capability it needs.

**Settings (`settings_of` in `events_http.rs`)** — `docs/EVENT_VERSIONS.md`.

**The events list is paged by the server (`event_index.rs`).** A **public event is visible to
every signed-in user**, so "which events may this uid see" is very nearly "all of them" and a
per-uid index would be a per-uid copy of the lot with a fan-out over every member on every
write. Instead: **one** ordered index holding a compact entry per event — enough to decide
access (`members`, `org_grants`, `visibility`), filter (name, slug, date) and sort — so a page
is one ordered range over small entries plus an `mget` of the twenty documents returned.

- The sort key is **in the key name**; both backends range over ordered keys natively. Two
  orderings (last worked on, day run) are two indexes written in one pass.
- `access::role_from_parts` is the one rule both the index and the event document ask, so they
  cannot disagree about who may see a race.
- `total` means looking at every entry — one range over small documents rather than a fetch of
  every large one. Stated rather than hidden.
- Nothing to migrate: no index means a full scan builds one on first listing, and the proof it
  is complete is a **sentinel written only by that scan**, never the presence of an entry.
  Otherwise the first write to an un-indexed deployment leaves a one-entry index listing one
  race out of a thousand.

**The answer's shape follows the request (`EventsAnswer`), because the two ends are not
deployed together.** A desktop app updates on its own schedule and an Android one is installed
by hand, so the machine somebody is standing at is routinely a release behind the cloud, or
ahead of it. A caller sending **any** parameter gets `{items, total}` (the interface always
sends `limit`); a caller sending a bare query string gets what it always got — every event it
may see, as an array, at the old cost. The frontend covers the mirror case in `asAPage`, and
the events page falls back to paging in the browser when handed more rows than it asked for
(a pager over an unpaged list — "1–22 of 22" beside "Page 1 of 2" — is worse than either being
true). The compat path goes when no supported release asks for it: the condition, not a date.

**Favourites (`favourites.rs`).** A starred race rises to the top, which `localStorage` could
no longer do once the *server* chose the twenty rows. So: a per-uid document, carried up from
the old bucket on the next sign-in, following somebody from the club laptop to the phone.
Starring needs no role — it is a bookmark on the caller's own account and grants nothing, and
requiring one would leave an un-unstarrable row behind when somebody lost access.
**Switched off in the list for now** (0.4.34): the star is gone from the interface, so
`list_events` passes no favourites and nothing rises; the routes and the stored stars stay.
**steel_app is the one place still paging in the browser**, because its list is the union of
two servers and page two of one plus page two of the other is not page two of the two
together: it asks both for `MAX_LIMIT`, narrowed and ordered the same way, and merges.
Affordable exactly where the general case was not.

## The audit trail (`audit.rs`)

`GET /api/events/{id}/changes?limit&offset` (manager+) reads it back. One event's history spans
several namespaces — `events` (prefix `_change:{id}:`), `{slug}:si_readout`, and
`{slug}:plugin:{pid}:{collection}` per collection — so `event_changes` merges, sorts by commit
timestamp, then pages. Collections the caller may not `read` are excluded, because `prev_value`
is a verbatim copy of the document. Organisations and cached user profiles are not
event-scoped and are not in this trail.

**Operations are the history's commits.** An `Actor` carries an optional `Operation`
(`.during(op)`) whose id and label go into every entry's context, so a hundred writes made for
one reason read as one line. Established by the `Operation` extractor on writing routes: a
request that says nothing is its own operation, and a client joins several by sending
`X-Steel-Operation` / `X-Steel-Operation-Label` — only the client knows a regenerate was one
act. The frontend exposes `api.operation(label, work)`.

- `GET {EVENTS_PATH}/{id}/operations` — grouped (entries sampled to `ENTRIES_PER_OPERATION`,
  `changes` giving the true count). Both routes take `git log`-style filters: `actor`, `since`,
  `until`, `plugin`, `collection`, `target`, `operation`.
- `POST {EVENTS_PATH}/{id}/operations/{op_id}/revert` — **all of it or none**. Like git it
  refuses (409, `moved_on`) when any document it touched has been edited since, reverts
  newest-first, and records itself as a new operation, so an undo is undoable.
- `GET {EVENTS_PATH}/{id}/blame/{target}` — per top-level field, walking newest-first and
  taking the first entry that actually *moved* each field; a field nothing moved is
  unattributed rather than blamed on the last writer.
- `GET {EVENTS_PATH}/{id}/diff` — same filters, one line per document: `before` from the oldest
  `prev_value`, `after` from the newest write, plus the differing fields. Newest-touched first,
  paged by `limit`/`offset` (with `total`) when `limit` is given. `unchanged` means
  touched-and-back, not untouched.

## Race day: one master, many copies

`docs/RACE_DAY_SYNC.md` — read it before changing who may write. One steel_app claims the event
and is its single writer; everyone else, including steel_online, is a client of that machine.

| Module | What it is |
|---|---|
| `master.rs` / `master_http.rs` | the lease, its fencing `epoch`, claim/release/transfer |
| `session.rs` | one continuous period of mastership; a follower's cursor is `(session_id, seq)` and a new session invalidates it |
| `replication.rs` | the master's ordered log, appended by the write funnels (`write_doc`, `delete_doc_inner`, `record_readout`) and only while this process holds the live lease |
| `follower.rs` | who is copying and how far. steel_online follows its own event (`FollowerKind::Cloud`, written only by the master's push path); apps are `App` and register by pulling |
| `change_queue.rs` | changes clients ask for — applied on the spot by the master, held for collection by the cloud. Receipts say `applied` / `merged` / `rejected` / `conflicted` |
| `merge.rs` | three-way merge at top-level field granularity; disjoint fields merge, the same field changed differently conflicts and writes nothing. `POST queue/{iid}/decide` settles one from anywhere |
| `master_agent.rs` / `follower_agent.rs` / `sync.rs` | the loops, and deciding which to run by asking the cloud who holds the lease |
| `handover.rs` | what a machine taken off a race still holds that nobody received, beside what the new master has, and a selective send as ordinary queued changes (`GET`/`POST`/`DELETE {EVENTS_PATH}/{id}/handover`) |
| `join.rs` | `POST {EVENTS_PATH}/{id}/join` — the sync loop only works through events the local database already has |
| `format_check.rs` | replication carries documents, never code. A laptop that joined a race whose format it has never seen **cannot** open it and has nothing to download, so the answer names its own version and says to update it. `POST {EVENTS_PATH}/{id}/plugins/ensure`; joining, importing and the sync loop all ask |

Extra routes: `GET master/log`, `GET master/snapshot`, `POST master/ack`,
`GET master/followers`, `GET master/sessions`, `GET queue?status=conflicted`,
`POST queue/{iid}/decide`.

**Open or closed to the internet.** Changing a borrowed race from the cloud was frozen from
0.3.14 and **reopened at 0.5.0**; `docs/BORROWING_MASTER.md` records how (one door: during a
loan every write, the venue's too, is a queued change applied by the borrower; writes frozen
while the race changes hands; receipts the submitter sees; retry as a new change).

The lease carries `accepts_cloud_changes` and **a fresh claim is open**
(`master::accepts_by_default`, since 0.5.9). Closed means the cloud refuses every queued
change and conflict decision with `offline_only: true`, while the master and its own network
are unaffected and the cloud copy keeps updating as a read-only mirror.
`POST {EVENTS_PATH}/{id}/master/cloud_changes` (manager+, any server) throws the switch;
heartbeats preserve it and a handoff carries it, which is why it is not a field on the claim.
The frontend mirrors it: `writesAreBlocked` collapses the format host's `can` flags to
read-only and `WriteRouteBanner` says why.

**A borrow lasts a day without a heartbeat** (`BORROW_TTL_SECONDS`), because a venue with no
uplink is the ordinary case; the machine's own copy lapses with the cloud's.

Two tests drive three machines through all three states: `src/tests_race_day.rs` in one
process (separate databases, real agents, routers called directly) and `tests/three_machines.rs`
as three real processes over HTTP — `steel_online` plus two `steel_venue`, `#[ignore]`d, needing
no Firebase project because `FIREBASE_JWKS_CACHE` hands the servers the repo's test key.

A machine that claims an unmastered race seeds its copy from the cloud on its first tick
(`MasterAgent::seed_from_cloud`) — `join` brings only the event document and there is no master
to replicate from when you are the master. Only when it holds nothing, only once per session.

## TLS at a venue

**`tls.rs`.** `serve_router` serves TLS when this machine has a certificate and plain HTTP
otherwise, so steel_app and `steel_venue` cannot differ. `STEEL_TLS_CERT`/`STEEL_TLS_KEY` serve
supplied PEM; `STEEL_TLS_SELF_SIGNED=1` makes one (rcgen) covering the LAN address, `localhost`
and `STEEL_TLS_HOSTNAME`, stored under `STEEL_TLS_DIR` and **reused across restarts** — a
browser exception belongs to one certificate, and regenerating each boot teaches everybody to
click through warnings. The SHA-256 fingerprint is logged so an operator can read it out.
`served_scheme()` feeds the published `lan_url` and the page marker, so an address handed to the
venue can never name a scheme the machine is not serving. The hard part is trust, not TLS: a
public certificate needs a name that resolves with no internet, a private CA needs a root on
every phone, self-signed costs one warning per device. The module takes no position.

**A certificate the world already trusts (`venue_cert.rs`, `cert_issue.rs`).** The machine asks
steel_online for a name under a domain the deployment owns; the cloud publishes an A record in
Cloudflare pointing at the machine's **private** address and gets a certificate from Let's
Encrypt over DNS-01 — proving control of the *domain*, which the cloud has, rather than of the
machine, which is behind somebody's router. **The private key never leaves the machine**: it
generates the key and sends only a CSR, so a stolen laptop or a compromised cloud costs one
name rather than a wildcard for every machine ever issued.

- Guards: private addresses only (a name under our domain resolving to somebody else's public
  host, with a valid certificate, is a phishing kit wearing our envelope); names derived from
  the instance id with a hash tail, so none can be chosen or collide; the CSR passed through
  unchanged, so the authority decides what it covers.
- Renewal inside the last 30 days of 90, on a daily pass. Missing, expired and unreadable are
  one answer, and serving falls back rather than refusing.
- Cloud: `STEEL_CERT_DOMAIN`, `CLOUDFLARE_API_TOKEN`, `CLOUDFLARE_ZONE_ID`,
  `STEEL_ACME_DIRECTORY` (**staging by default**, so a first run cannot burn Let's Encrypt's
  50-per-domain-per-week limit), `STEEL_ACME_CONTACT`. Machine: `STEEL_VENUE_CERT=1`.
- **The limit worth knowing:** the name resolves through public DNS, so a venue with no uplink
  cannot look it up and falls back to plain HTTP by address.
- The ACME and Cloudflare exchange is the one part with no tests — it needs a real domain and
  token, and a mock would only prove the mock agrees with itself.

## The timing station (`station.rs`)

The station stays plugged into one machine and that machine offers it over HTTP. Venue machines
only.

- `GET /api/station/devices` — candidates (serial paths and `hid:{vid}:{pid}`) from
  `steel_si::candidates`: `/dev` scanned directly rather than via libudev, which this crate
  exists to avoid, and on Windows read out of the registry (`SERIALCOMM` plus the device tree)
  so the reader is the first line rather than one of thirty-two fabricated `COM` ports, with
  SPORTident's hardware id recognised. A device plugged in with **no driver bound** has no port
  at all and is listed `unavailable` with the reason, rather than leaving a screen saying
  nothing is plugged in.
- `GET|POST|DELETE /api/station` holds/opens/releases one; `POST /api/station/time` sets its
  clock.
- A station lost without being let go is **tried again for 10 s** (`StationHost::lost`,
  `reconnecting`), then given up (`disconnected_at`, red for 30 s); the ring is kept.
- **A card arriving is read, there and then.** An insert frame says only that a card is present
  and what its number is; punches come out of card memory a 128-byte block at a time and only
  when asked (`SiReader::read_card`, `ReaderEvent::CardRead`). The listener starts the read the
  moment the card lands, on its own task so the removal is still heard, for exactly the blocks
  the punch count reaches into.
- Layout is `SPORTident.Communication`'s: one header block for every family from SI8 on —
  number at 24, punch count at 22, check/start/finish at 8/12/16 — and controls wherever the
  family keeps them (SI9 eighteen in the header, SI10/11/SIAC four blocks of thirty-two).
  **SI6 has its own layout** (punches 1–64 in blocks 6–7, then 2–5), untried on hardware.
- The connection lives in a `StationHost` in the process (a serial port is exclusive;
  connecting twice replaces rather than fails), and events go into a 64-entry ring the frontend
  polls every 2s — a phone that walks out of range catches up instead of nursing a dropped
  stream. `StationCard` shows it on app-served pages only.
- **Not Web Serial/WebHID here:** both are secure-context-only, so a page on
  `http://192.168.1.9:1421` — how every helper reaches the venue machine — cannot use them, and
  they are Chromium-only.

**In the browser** (`steel_ui/src/lib/sportident.ts`, `api/browserStation.ts`) — the same
station driven by the page over Web Serial, for a cable in the computer somebody is looking at
with no app installed. Gated on `isSecureContext && navigator.serial`, and **deliberately
suppressed inside the Tauri window**, where the app's own reader holds the port and two openers
would fight. `sportident.ts` is a port of `steel_si`'s CRC, frame codec and card-insert
decoding; the two are pinned to the same bytes by `steel_si/tests/wire_vectors.rs` and
`steel_ui/scripts/check-sportident.mjs`, because two implementations of one wire format drift
silently — a station just stops answering one of them, at a venue, on a Saturday.

## Moving an event onto another format

**`migrate.rs` / `migrate_http.rs`.** A format's shape changes and the events that ran on the
old one are still there. The predecessor was a script talking to `redis-cli`, which writes
past the change tracker: no history, no follower, and a laptop mastering that event never
hears about it. So a migration is an ordinary act of the application — manager+,
`require_writable`, tracked, replicated.

Implementors live in `migrations.rs`, **not** beside their format: `steel_formats` does not
depend on this crate, and a format knows nothing about events, stores or operations. What a
format's shapes *mean* is written down in the plans there.

- **`Migration::plan` is pure.** Handed what the event holds, returns what should be written.
  That is why the dry run and the real run are one code path, and why a migration is testable
  against a fixture like a format's `compute`.
- **Additive, plus one flip.** New documents go into the new format's namespace; the old ones
  are left where they are and become invisible when the schema flips. Nothing is deleted, so a
  migration that was wrong left its evidence, and a second attempt starts from the same ground.
- **The way back is the operation.** Every write carries one, so `POST
  .../operations/{id}/revert` undoes the whole thing and refuses if anything moved since.
  There is no second undo.
- Ids are derived (`stable_id`), so running one twice writes the same documents rather than a
  second set.

`GET {EVENTS_PATH}/{id}/migrations` says what is offered; `POST .../migrations/{mid}` plans it,
and **only writes when the body says `dry_run: false`** — the default is the safe one.

**Versions, automatic migrations and an event's days** — `docs/EVENT_VERSIONS.md`, which also
keeps the changelog of every versioned migration.

## Copies, health, export

**Backups (`backup.rs`).** A venue machine writes the export file to its own disk on a timer —
`STEEL_BACKUP_DIR`, `STEEL_BACKUP_INTERVAL_MINUTES` (15), `STEEL_BACKUP_KEEP` (20, oldest
pruned) — because a button that needs a person is the wrong shape for a laptop that dies at
14:20. `STEEL_BACKUP_DIR` takes **several** paths (platform separator), and the second one is
the valuable part: a copy on the same disk survives a mistake, only a copy elsewhere survives
the disk. The first is what gets listed and read back, so an unplugged stick does not empty the
list, and failing to write anywhere but the first is a warning. Each copy is written to a
`.part`, `fsync`ed, renamed, the folder `fsync`ed, then **read back and parsed** — a copy that
cannot be read is not a copy, and the moment to find out is when it is taken.

**`GET /api/storage` answers by *writing*** (`storage_health`): an untracked probe key set and
read back, because a filesystem remounted read-only reports plenty of free space right up until
the write fails. Also reports free space (`fs4`), where copies go, and when the last one was
taken. The frontend polls it on app-served pages only and puts a banner above the outbox — a
machine that cannot write is a bigger problem than a change that has not been collected, and
from a distance they look alike. `GET|POST {EVENTS_PATH}/{id}/backups` and
`GET .../backups/{name}` list, take and download; venue machines only, since the cloud's copy is
redundant and race files on its disk would be a pile of competitor names nobody looks at.

**Export and import (`export_http.rs`).** `GET {EVENTS_PATH}/{id}/export` (manager+) is the
whole event as one file: the event document, the collections of its formats, every card read —
not the replication log, follower roll, change queue or audit trail.
`POST {EVENTS_PATH}/import?mode=`:

- `new` (default) creates it, refusing (409, `can_merge`) when it is already here.
- `merge` puts back only what is *missing* — a file is always older than what it is merged
  into, so it can honestly restore but never overrule.
- `merge_overwriting` lets the file win where documents differ.

A merge never touches the event document (membership, visibility and grants are this machine's
decisions), needs manage plus `require_writable`, and is one labelled operation — one line in
the history, one press to undo. The file's id and slug are kept so a restore stays addressable
by what already knew the event. Everything is checked before anything is written, so a refusal
leaves nothing behind; ids, slugs, format ids, collection names and document ids are all
charset-checked, because they end up inside `{namespace}:{key}` storage keys and a file is the
one place they arrive from outside. Membership is restored and the importer added as owner;
visibility is not (a file cannot republish an event), and org grants the importer could not make
by hand are dropped. Documents are written straight to the store — no format `validate` to
re-run, no replication to record on an event with no master — and `format_check` reports
afterwards whether this machine carries the format. Both are confirmed in the frontend: export
warns the file is readable personal data, import names the race and says nothing here changes.

## Multi-day, logging, mounting

**Multi-day.** `compute_overall`
takes `through_stage_id`, so "as it stands after day three" is answerable while days four and
five are still to come; an `NTP` status tells "entered four of five days" apart from "a card
nobody has read"; stage results record the class they were run in, so somebody changing class
mid-series is `CLASS_CHANGED` rather than having two classes' times silently added; the chase
takes `chase_scale_percent` (a 40-minute spread need not make a 40-minute last day), with a
largest-deficit of zero falling out as a start list seeded by the standings. Point scoring is
the known gap, with reasons recorded. Gaps left deliberately: who is
still in the forest, unknown cards, entry import.

**Logging.** `RUST_LOG` layers over a floor of `info` (`logging.rs`), so raising one target adds
detail instead of silencing everything else; every request gets a span with its method and path.
The replication log, follower roll and follow cursor are written with `Core::set_untracked`, so
the audit trail stays a record of the race rather than of the copying.

**Mounting.** The route list a venue machine serves is `http::attach_venue_machine_api` — the
desktop app and `steel_venue` (the same server without a window, for a machine with no display
and for the process test) both mount it, so neither can drift. steel_app has its own database and
mounts the whole event API over it; the sync loop starts when `STEEL_CLOUD_URL` is set
(`STEEL_INSTANCE_ID`, `STEEL_LAN_URL`, `STEEL_SYNC_INTERVAL_SECONDS`, `STEEL_APP_DB`).
