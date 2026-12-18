# Race-day sync: one master, many clients, changes divided per session

Away from race day an event is authoritative in the cloud: everyone writes to steel_online
and that is the record. On race day that is the wrong shape — the machine at the finish has
the SI stations plugged into it, produces most of the writes, and has to keep working when
the venue's connection does not. So for the duration one steel_app **borrows** the race: it
claims mastership and becomes the source of truth, and everyone else, including steel_online,
becomes a client of that machine. When the race is over it **returns** it; a machine that goes
quiet past the lease's TTL lets the loan **lapse**. In code these are claim, release and
lapse, and the borrower is the *master*.

Changing a borrowed race from far away is being built from 0.5.0 —
[BORROWING_MASTER.md](BORROWING_MASTER.md) is the plan, and folds into this file phase by phase.

Writes always travel *towards* the master. State always travels *away* from it. Nothing
travels sideways.

## Where a change goes, in each state

The authority for the whole design. Everything below is machinery for making these rows true.

### 1. The cloud is the record — no machine has claimed the event

| Who | What happens |
|---|---|
| steel_app with internet | Writes **straight to steel_online**, as themselves, checked by their role there. No queue, no master, no local authority. |
| A browser on steel_online | The same. |
| steel_app with no internet | Cannot reach the service at all, and nothing pretends otherwise. There is no offline record to write into, because the record is in the cloud — and the race cannot be taken without it either, so in the two days before its date the race-machine card says to take it while the laptop still has internet. |
| Anyone | May move the race onto a steel_app by claiming it there — state 2 or 3. |

### 2. A steel_app has borrowed the race and takes changes from anywhere

> **Reopened at 0.5.0** after being frozen from 0.3.14: a change queued from the cloud looked
> exactly like one that had been made (`HISTORY.md`). The receipts, *My changes* and the frozen
> hand-overs of [BORROWING_MASTER.md](BORROWING_MASTER.md) are what it waited for, and since
> 0.5.9 this is the default again.

`accepts_cloud_changes: true` — **a fresh claim is open** (`master::accepts_by_default`). The
switch to close it is on the race-machine card, on the borrower's screen and in a manager's
browser, and names who took the race.

| Who | What happens |
|---|---|
| A browser on steel_online | Queues its change at the cloud and **does not wait**. It gets a receipt id at once and follows it; the outbox banner says how many are in flight. Identity and role checked by the cloud on the way in. |
| steel_online itself | A follower: the master pushes, so the cloud copy is the race a few seconds ago rather than a second authority. |
| steel_app on the venue network | Submits to the **master's own queue** over its published `lan_url`, checked against that person's role, and the master applies it inside the same request — `applied` comes back at the speed a direct write had. The fast path, and the one the day is built around. |
| A browser served by the master, or its own window | Identical — the queue on the server answering it. Not a direct write: see *One door* below. |
| steel_app with internet but no route to the master | Queues at the cloud like a remote browser, non-blocking, with a receipt. `WriteRouteBanner` says so: working-but-slower is a different situation from working normally, and the person typing has to be told which one they are in. |

Transport is chosen per change, not per session: `submitIntent` tries the LAN address first
and falls back to the cloud queue with the same client-generated id, so the same change sent
both ways is still one change.

### 3. A steel_app has borrowed the race and takes changes from the venue only

`accepts_cloud_changes: false`. A manager sets it (`POST {EVENTS_PATH}/{id}/master/cloud_changes`)
from anywhere; the master's heartbeat preserves it and a handoff carries it.

| Who | What happens |
|---|---|
| A browser on steel_online | **Nothing**, and is shown a read-only view rather than buttons that will fail. The cloud refuses every queued change and conflict decision with a 409 carrying `offline_only: true`. |
| steel_app or a browser on the venue network | Unaffected: changes to the master's own queue, applied at once, offline-authenticated helpers included. This is the point of the setting — the people entitled to change the race are the ones standing at it. |
| steel_online | Still replicated to. The cloud copy stays worth reading as a **read-only mirror**, and says so. |

A switch rather than a consequence: a connection that drops is a fault and the outbox answers
it; a race closed to the internet is a *decision*, so it has to be made deliberately, be
visible, and be reversible in one press.

**Enforced** in `refuse_if_closed_to_the_cloud`, at the two routes that write race data on
behalf of somebody not at the venue — queue submission and conflict decision. The master is
never refused by it. The frontend's read-only rendering is a courtesy on top, never instead:
`writesAreBlocked` collapses the format host's `can` flags so a closed race draws no forms,
and the host API refuses a write in flight when the switch is thrown mid-entry.

**Changing hands.** A loan has a phase (`LeasePhase` on the lease, `phase` on `GET master`):
`lending` from the claim until the borrower has its copy, `borrowed` while it runs the race,
`returning` from `POST master/return` until it has sent everything up. **Only `borrowed` takes
writes.** In the other two every server refuses a direct write, the borrower included, with a
409 carrying `frozen` and `retry: true`; the borrower refuses queued changes the same way, since
one accepted there could be stranded on a machine that is about to stop being collected from;
the cloud keeps taking them into the queue. The screens go read-only and say why for the few
seconds it lasts.

- **Lending.** `POST take` claims and then copies the race down **inside the same request**
  (`MasterAgent::finish_lending`: `seed_from_cloud`, then `POST master/borrowed`, fenced by
  instance and epoch). The seed takes only what this machine is missing, so a restart cannot
  pull a staler copy over a fresher one. A seed that fails leaves the lease `lending` and the
  sync loop retries it; the borrower never runs the race on an empty copy, which it would
  then push up as the truth. A transfer starts the incoming machine at `lending` too, so it
  copies what the outgoing one pushed before handing on.
- **Returning.** Asked for from anywhere by a manager. The borrower's next pass collects
  nothing new, pushes everything, checks the cloud's ack covers its head, and only then
  releases (`MasterAgent::give_back`); the release applies what is still queued, through the
  same merge (`apply_leftovers`). **The next pass is at once** (since 0.9.0): the borrower's
  long poll on the queue answers the moment the lease moves, and a wait that ended early — a
  change, or the lease moving — makes the loop wait again at once rather than an interval later
  (`TickReport::again`), so the borrower is always waiting at the cloud: a hand-back takes a
  second or two, not ten. A change made on the borrower ends the wait too
  (`replication::written_here`), so a card read at the finish is pushed in that pass and
  reaches the public results in about a second, not at the end of the wait. A push that fails or falls short leaves it
  `returning` and the next pass tries again. A return asked for mid-copy stands: the copy
  finishing does not start the race. `DELETE master?force=true` stays for a machine that
  cannot answer and lets go at once; its unsent work is the handover offer's.
- **Card reads are held, not refused** (`held_reads`). A station does not stop for a
  hand-over, and its page does not post a refused read again, so the borrower answers a read
  offered while it is `lending` or `returning`, or after the race went back from it, with
  `held` and keeps it, filed under the round the finish is on. The agent hands it on: into
  its own copy once borrowed, in the give-back's first push, or — once the race is somebody
  else's — to the cloud's queue as one `readout_sync` under an id made from the reads, so a
  retry is the same change.
- **Leftovers.** Whoever is the race's single writer when a change is decided applies it.
  With no live lease that is the cloud (`apply_leftovers`, steel_online only): it applies
  what is still queued, in order, after a release or a forced return, and — since a lapse
  announces itself to nobody — whenever the queue or a receipt is next asked about. A change
  queued at the cloud with nobody borrowing is applied at once rather than left for a master
  that does not exist.

**One door.** While a race is borrowed nobody writes its documents directly, the borrower
included: the data routes answer 409 with `use_queue: true` on the machine running the race
(`require_queued_write`), and with `queue_path` everywhere else. The format host sends every
write of a borrowed race through the queue (`MasterRoute.here` when this page is answered by
the borrower) and resends a direct write that meets a loan as the same change, without
troubling the person. So every change, from anywhere, gets one ordering, the merge against its
base, a receipt and a role check — two helpers at the venue editing one competitor used to
overwrite each other, because only queued changes were merged. Bulk work — a draw, invented
entries, a selection removed — is a job, and a client far away queues the job itself
(`IntentOp::Job`): the borrower plans it against its own current data under the role stamped on
the change where it was submitted (`submitted_role`), runs it to its end, and the receipt
carries how it went. On the borrower jobs, readout routing and imports still run directly. A card read from
anywhere else — a station on the second laptop, whose page talks to the cloud, or one typed in
far away — goes in as a queued `readout_sync` when posting it directly meets a loan or gets no
answer (`useSyncReadouts`), so a station page, which never posts a read twice, does not drop it.
What the desk then says about that read — whose run it was, whether it counts, a start or finish
given by hand — queues behind it the same way (`readout_assign`, `readout_decide`,
`readout_punch`; `answerAboutRead`), and so does deleting it (`readout_delete`, a manager's), since 0.9.0: with cards not tied to runners every read
needs its runner named, and a page far from the machine could read a card but not say whose.
A deletion is a replicated change of its own (`ReplicatedOp::ReadoutDelete`), carried up in the
push as `deleted_readouts`: before it, a read deleted at the machine stayed in the cloud's results.
A whole-race re-send still only adds what the cloud lacks.
The writes of one act in a format (`api.operation`) — a flow that is not a job — go together
as one `POST queue/batch` (`submitIntents`), sent before the flow reads anything and when the
act ends, so re-drawing a start list is a request or two rather than one per row; each change
in it still gets its own receipt.

- **A queued create keeps the id its submitter chose** (`doc.id`), so a client can edit or link
  to a document whose create is still waiting. An id already taken is refused, unless what is
  there already says everything the create says — the same create applied once before — which
  answers `applied` rather than making a second document.
- **An edit of a create that never happened is refused naming it** — `depends on a refused
  change: <id>` (`change_queue::refused_create`), for a document that does not exist where the
  edit is applied and whose create was refused or withdrawn, unless another create of the same
  id (a retry) is in or still waiting. Asked where the change waited and again on the borrower,
  which remembers the creates it refused before the cloud hears of them.
- **The role is asked again before applying**, where the change waited: the cloud filters what
  it hands a collecting borrower, and asks again before applying leftovers. A change whose
  submitter lost the role meanwhile is `rejected` with that reason. A change submitted to the
  borrower itself is applied at once, so its one check is the one on submission.

**What the deployment refuses while a lease is live** (`require_writable`): everything
belonging to the race — format data, readouts, readout routing, jobs, an import — and deleting
the event. Administration of the event *document* still works: renaming, visibility,
membership, organisation grants. Those flow one way, down: every machine following or running
the race takes the cloud's name, visibility, members, invitations and grants once a minute
(`MasterAgent::refresh_access`), leaving the venue's own fields — the round the finish is on,
whether it takes cards — alone, and the members only this machine knows: helpers signed in on
the race's phrase and its own operator. The push never carries the event, so there is no conflict to
prevent, and locking membership would be a deadlock rather than an inconvenience: a helper
needs a role before they can reach the machine at all.

**Where the app's own screens send their writes.** `EventPlacement` in
`steel_ui/src/api/client.ts` names three placements and one request interceptor applies them,
so every request about an event obeys the same rule rather than eighty call sites deciding:

| Placement | Which server answers | When |
|---|---|---|
| `local` | this machine | made here with "keep it on this machine" ticked (`local_only`), never existed anywhere else |
| `cloud` | the deployment | the cloud's event, nothing here is running it — state 1 |
| `cloud_local_master` | this machine | the cloud's event, and **this machine holds the lease** — states 2 and 3 |

The third is what makes the rows above true from inside the app. A machine running a race that
sent its own operator's writes to the deployment would be sending them where `require_writable`
refuses them, over an uplink the whole arrangement exists to survive without.

`local_only` never changes, so it is remembered for the life of the page; which of the other
two applies changes the moment a lease moves, so it is cached for twenty seconds and thrown
away explicitly by the claim and release calls. The `/master` poll every event page already
runs feeds the answer in.

## Terms

| Term | Meaning |
|------|---------|
| **master** | The one steel_app holding the live lease — the **borrower**. Single writer for that event's race data. |
| **borrow / return / lapse** | Claim, release, and a lease that ran out — the words people see. |
| **epoch** | Fencing token. Increments on every claim/transfer, so a returning ex-master is refused. |
| **session** | One continuous period of mastership: opened by a claim, closed by release, handoff or lapse. |
| **seq** | Position within a session's log. Dense, starts at 1, allocated atomically. |
| **follower** | A client copying the master's state: another steel_app, or steel_online. |
| **cursor** | `(session_id, seq)` — how far a follower has copied. |
| **intent** | A change a client asks the master to make. Followed by its **receipt**. |

## Topology

```
                  ┌───────────────────────────────┐
                  │  steel_online (cloud)         │
                  │  • holds the queue for remote │
                  │    clients                    │
                  │  • is a FOLLOWER of the master│
                  └───────────────────────────────┘
                     ▲   ▲                     │
       push state +  │   │ queued intents      │ read
       outcomes,     │   │ (master polls)      │ (remote clients)
       cloud acks    │   │                     ▼
                  ┌───────────────────────────────┐        ┌──────────────┐
                  │  steel_app  (MASTER)          │◀──────▶│ web / phone  │
                  │  • single writer              │ intents└──────────────┘
                  │  • session + replication log  │
                  └───────────────────────────────┘
                     ▲                        │
        intents (LAN)│                        │ log pull + snapshot (LAN)
                     │                        ▼
                  ┌───────────────────────────────┐
                  │  steel_app (FOLLOWER, LAN)    │
                  │  • copies latest from master  │
                  │  • falls back to cloud queue  │
                  └───────────────────────────────┘
```

## Sessions

Minted with a fresh uuid, carrying the epoch, recorded on the lease so every client learns it
from the call it already makes. **A uuid rather than the epoch alone**, because the epoch is a
number in a document and a database restored from backup — or an event copied between
deployments — can hand out one that has been used before. A follower comparing session ids
finds out it is looking at a different run of the race rather than silently continuing a
cursor into an unrelated log. The epoch stays as the fencing token.

What the division buys:

- **Dense, restarting sequence numbers.** A follower's cursor is one integer and "how far
  behind am I" is subtraction, not a timestamp merge across namespaces.
- **A self-invalidating cursor.** A follower presents `(session_id, seq)`; if that is not the
  current session the master says so and the follower snapshots. Making the client *ask* with
  its session id is what makes this automatic rather than something every client must remember.
- **Audit in periods.** "What happened while the finish laptop was in charge" is a prefix scan.
- **A pruning boundary.** A closed session's log can be dropped once every follower on it has
  moved on; the record survives as the summary (`opened_at`, `closed_at`, instance, epoch,
  high-water `last_seq`).

## The replication log

Append-only per session, one entry per race-data write the master made:

```
{event_slug}:oplog       key: {session_id}:{seq:012}
```

Each entry carries the session, seq, epoch, when, what it did (document upsert, document
delete, readout) and — where one exists — the intent id it came from and the uid it was made
for, which is what lets a follower relate what it copies back to the change *it* submitted.

**Why not steel_core's change log?** Wrong index for the job: spread over one namespace per
collection, keyed by time, so "everything after cursor X" means merging every namespace and
sorting — fine for a paged audit screen, not for a poll every two seconds. The oplog is a
second index over the same events, dense and ordered, holds no `prev_value`, and is prunable.

**Where the append happens:** the funnels every race-data write already goes through —
`plugin_http::write_doc`, `plugin_http::delete_doc_inner`, and one for readouts — and only when
this process holds the live lease. Intents replayed by the master go through the same
functions, so nothing has to remember to log. A follower applying a pulled entry is not the
master, so the guard skips it: no loop.

Sequence allocation is `num_incr` on the session's `last_seq`, atomic on both backends, so two
concurrent writes cannot be handed the same seq.

## Two kinds of client, kept apart

- **App followers** register themselves: pulling the log records the puller and its cursor.
  They come and go, several exist at once, records are keyed by instance id and expire.
- **The cloud follower** is one per event and never self-registered. The master *pushes* and
  writes the cloud's cursor from the ack that push returns. The pull/ack routes refuse
  `kind=cloud`, so no app can pretend to be it.

Not tidiness: the cloud is the one follower whose lag is a *service problem* — everybody off
the venue network reads through it, so "the cloud is 400 changes behind" is an alarm, while "a
phone at the start is 400 behind" is a phone in somebody's pocket. Merged into one list, the
number that matters would be one row among many, and "the cloud has acknowledged everything"
would not be expressible. It is directional too: the master must keep the cloud fresh whether
or not anyone is watching, while an app that is switched off should cost the master nothing.

## Concurrent edits: merge, or ask

Applying changes one at a time means nothing is ever *written* concurrently. It does not mean
nobody edits concurrently: the start tent opened a competitor, registration opened the same
one, both pressed save. Left alone the second save wins in full and takes the first person's
edit with it, silently — the worst failure in this design, because there is no error, just a
start time that was entered and is not there.

So a change carries the document **as its submitter last saw it**:

| | outcome | receipt says |
|---|---|---|
| nothing moved underneath | write it | `applied` |
| different fields moved | write the combination | `merged`, naming whose edit came along |
| same field, same value | agreement | `merged` |
| same field, different values | **write nothing** | `conflicted`, with both versions |
| the format refused it | write nothing | `rejected`, with why |

Field granularity, not whole documents, because that is the shape of real collisions: two
operators editing one competitor are nearly always editing different things about them.
Whole-document comparison raises a dialogue people click through all day and stop reading. Not
deeper than the top level either — a nested merge has to guess what a list means, and a
top-level field is something a form has a box for, so "you both changed the finish time" is a
sentence an operator can act on.

The base is collected by the frontend host, not by each format: it remembers the last version
of every document it handed over and attaches it to the next edit, so every format gets the
protection without knowing the mechanism exists and none can forget it. A change submitted
without a base is applied as it stands and *says so* on the receipt, because it may have
overwritten somebody.

**Settling one.** `POST queue/{iid}/decide` with `take: mine | theirs | merged | edited`,
answerable from anywhere: carried out at once on the master, *recorded* elsewhere and collected
on the next pass — race data keeps one writer either way. Every branch ends with a sentence for
the submitter ("your version was used", "the version already entered was kept", "combined with
somebody else's edit; theirs kept: name"), because a conflict that resolves silently is the
same failure in a different coat. Conflicts are counted in the master's tick report, logged at
`warn` — the one thing on that loop a machine cannot settle by itself — and listed separately
from queue depth, because a queue drains on its own and this one never will.

## Taken off the race with work in hand

Refusing a demoted machine's push is right; losing the work is not. So the machine keeps it
and offers it back. `GET /api/events/{id}/handover` lists what it wrote after the position the
cloud last acknowledged, **one item per document** — the state it ended at, not the typing
history — each beside what the machine now in charge holds, flagged when sending would replace
something different. `POST` sends the ticked ones as ordinary queued changes, applied in the
new master's order with its validation, attributed to whoever originally made them; intent ids
are derived from session and position, so pressing send twice cannot enter a competitor twice.
`DELETE` gives up on the rest and touches nothing in the audit trail.

**Why a person chooses and not a merge:** these changes have no common ancestor left. The state
both machines last agreed on is what the cloud acknowledged, and the new master has been running
the race since — possibly re-entering the very competitors this list is about. A three-way merge
needs a base that no longer exists anywhere.

Both ways of getting here look the same to the machine: an owner forces the claim away
(`DELETE master?force=true`, or `POST master/transfer` with `force`), or the lease lapses while
the laptop is in a car park. Its next pass finds another machine in charge, it stands down
locally, and the offer appears.

## What the cloud's history records of a loan

A push carries, beside each document and card read, **where its last change came from**
(`replication::ChangeOrigin`): who made it, the act it was part of (id, label, device — the
`Operation` the master's log entry now keeps), the queued change it carried out, and when. The
cloud writes each change under that act and author, marked `synced` with the push's id and the
machine's name (`master_http::master_sync`), so its history lists the race day as it happened
rather than as "copied". A queued change keeps the act it was submitted as
(`ChangeIntent::operation`), so a phone's change applied on the laptop is still the phone's.
A push with no origins — a whole-race re-send — is one act of its own.

The cloud also keeps **each spell a machine held the race** (`loans`: taken, given back, by
whom, which machine), opened by a claim at a new epoch and closed by a release or a transfer.
`GET {EVENTS_PATH}/{id}/master/loans`. The history graph draws the race leaving and coming
back from it, and puts each synced change on the machine's lane or, if it was queued online,
on the synced lane, with an arrow per push.

## Acknowledgement

Nothing is delivered until the far side says so.

1. **Intent → receipt.** A client submits with an id it generated and follows it. Status is
   `applied` / `merged` / `rejected` / `conflicted`, stamped by the master, carrying the session
   and seq it landed at — so a client can say "it is at position 412 of session X", directly
   comparable with any follower's cursor.
2. **Log → follower ack.** A follower posts back the last seq it durably stored. A follower that
   reads and crashes has not acked, and is handed the same entries again.
3. **Decision → receipt.** A conflict settled by a person updates the receipt the submitter is
   already watching, with who decided and what they chose.
4. **Push → cloud ack.** The push carries `(session_id, seq)`; steel_online applies and answers
   with the seq it stored, which the master records as the cloud follower's cursor. A push whose
   response is lost is retried and is idempotent.

**What the submitter sees.** A receipt also says when the borrower collected the change
(`collected_at`, stamped as the cloud hands it out), which tells a borrower that is offline
from one that is busy. Until then its submitter may take it back
(`POST queue/{iid}/withdraw`, `withdrawn`); afterwards the answer is coming, and a withdrawal
that loses the race against a collection is overwritten by the outcome. A refused change is
sent again as a **new** change carrying `retry_of`, never retried by a machine — as it was,
or corrected first in the fields its format declares for that collection
(`FormatDefinition.correctable`, `components/CorrectChange.tsx`); an answered
one is put away with `POST queue/{iid}/dismiss`. `GET queue?mine&open` is a person's list:
waiting, to settle, refused and not put away, or applied in the last quarter of an hour. In
the browser (`components/OutboxBanner.tsx`) that list is a banner on every screen of the
event and a drawer behind it. A queued write is never reported as saved, and an applied change
refreshes the screens only once the copy they read holds its position (`head_seq` on `GET
master` reaching `applied_position`). A change no server has answered is kept in the browser
(`api/outbox.ts`) and sent again under the same id, backing off from one second to thirty, so a
reload with bad signal loses nothing.

Everything is at-least-once and everything applied is idempotent by construction: documents are
addressed by id and written whole, readouts inserted only when absent, intents resolved once and
never restamped.

**The push sends only what changed.** `MasterAgent::only_what_the_cloud_is_missing` reads the log
from the cursor the cloud last confirmed, folds the page by document so a competitor edited nine
times travels once, and claims the seq of the **last entry it actually included** — not the
master's head, which is the one mistake in this direction that loses data silently, since a page
cut short by the 2,000-entry cap would otherwise report being up to date.

It falls back to pushing every collection whenever there is no honest incremental answer: no live
session, no acknowledgement yet, a cursor from a previous session, or a log pruned past it. The
last two are `Log::read`'s own `reset` answer rather than a second copy of the rule. A watermark
is a thing that can be wrong, and being wrong here means a change that silently never reaches the
cloud; what makes the incremental path safe to prefer is that it does not invent the watermark —
the cloud says where it is, and every way of not knowing lands on "send everything".

## The interface

```
GET    /api/events/{id}/master              who is running this event
PUT    /api/events/{id}/master              claim / heartbeat
DELETE /api/events/{id}/master              release
POST   /api/events/{id}/master/transfer     hand on, one step
POST   /api/events/{id}/master/borrowed     the borrower has its copy (fenced)
POST   /api/events/{id}/master/return       ask for the race back; the borrower drains, then releases
POST   /api/events/{id}/master/sync         the master's push to the cloud
GET    /api/events/{id}/queue               what is waiting
POST   /api/events/{id}/queue               submit an intent
GET    /api/events/{id}/queue/{iid}         the receipt
POST   /api/events/{id}/queue/{iid}/withdraw   take it back, its submitter, until collected
POST   /api/events/{id}/queue/{iid}/dismiss    put an answered change away
POST   /api/events/{id}/queue/outcomes      the master reports what it did

GET    /api/events/{id}/master/log?session_id=&after_seq=&limit=&client_id=&client_name=
           entries after the cursor, in order. A cursor naming another session comes back
           `reset: true` with no entries, and the client snapshots. No cursor is also a
           reset: the log covers one session, so a machine holding nothing would otherwise
           be handed only this session's entries and miss everything entered before the race.
GET    /api/events/{id}/master/snapshot
           everything the master holds, with the session and seq it is consistent as of.
POST   /api/events/{id}/master/ack
           {client_id, client_name, session_id, seq}
GET    /api/events/{id}/master/followers
           app followers and, separately, the cloud, each with its lag. Manager+.
GET    /api/events/{id}/master/sessions
           periods of mastership, newest first.
POST   /api/events/{id}/master/cloud_changes
           {accepts} — manager+, any server. The setting lives on the lease; the heartbeat
           preserves it (a claim that carried it would undo a person's decision every few
           seconds) and a handoff keeps it.
```

`master/sync` carries `session_id` and `seq` and returns the cloud's acknowledged seq. `GET
master` carries the current session id and the master's high-water seq, so one poll says both
who is in charge and whether this client is behind.

## Who does what

**Collecting is a long poll.** The agent asks for queued changes with `wait`, and the cloud
holds the answer until something is queued, the race is asked back or handed on, or the wait
(at most 25 s, the sync interval by default) runs out. The loop's ticker delays rather than
bursts, so a pass that waited is followed at once by the next and the heartbeat keeps to about
one interval. A change made far away lands in a second or two, not at the next pass.

**Master agent** (`master_agent.rs`): heartbeat → collect queued intents from the cloud → apply
them locally through the ordinary write path → push documents, readouts and outcomes up →
record the cloud's ack. Every step fenced by the epoch, so a tick that starts while we hold the
race and ends after we lose it writes nothing.

**Follower agent** (`follower_agent.rs`): find the master (the lease's `lan_url`, or the cloud
when there is no route) → snapshot if the cursor is empty or reset → pull → apply → ack. Its own
writes go out as intents: LAN first, cloud queue on failure, same id either way. With no cloud to
ask, it goes on following the machine it last followed, remembered across a restart
(`{slug}:followed`), and says so on its own `GET master` (`follows`), so its screens — which
read a race it does not run from the cloud, and fail with no uplink — offer that machine's page
instead (`RaceElsewhere`). It signs in to that machine with its operator's account, which lapses
within the hour with no uplink to renew it, so the machine is also **signed in with the race's
phrase** (`venue_pass.rs`, *Sign this machine in* on the event card, the machine's own keyboard
only): an ordinary venue session on the master, held in the machine's own database and sent in
place of the account once that lapses — to the master's LAN address only, never the cloud.

**steel_online**: serves the queue for clients that cannot reach the venue, holds the lease of
record, applies the push, answers with its ack. It never writes race data of its own while a
lease is live — `require_writable` refuses that.

**A machine adopts its own lease.** The claim is registered in the cloud, but every local write
asks the *local* store whether this process is the master, so each heartbeat copies the granted
lease into the machine's own database under the same session id. Without it the machine actually
running the race answers "no" to itself: queueing LAN clients' changes instead of applying them,
and logging nothing for anyone to copy.

## The link

**One WebSocket, HTTP behind it** (`machine_socket.rs`). A machine running a race opens one
socket to the cloud — shared by every race it runs, signed in, through `http_client`'s
compiled-in roots — and every call above travels over it as a message: the cloud runs each
through **its own router**, auth layers and fencing included, so the socket changes the wire and
nothing about who may write. Down, dropped or unanswered, the same call goes over HTTP; that is
safe because every one of them already was (fenced, idempotent, or carrying its id).
`STEEL_SYNC_SOCKET=off` keeps a machine on HTTP alone.

**A queued change wakes the held collection** (`live::queue_waiter`): a write to the race's
queue or lease ends the wait at once, on the server that took it or — through the Redis relay —
another; the one-second re-check is only the fallback.

**A write at the tent never costs the collection** (since the socket): a local write ends the
wait so it is pushed in this pass, and the pass then still asks the cloud once without waiting.
Before, a finish reading cards faster than the passes came round ended every wait before the
cloud answered, and a change made at home was never collected.

**A pass that got no answer is tried again in a second**, backing off to three, never to the
interval (`sync.rs`). **And the next one catches up** (`MasterAgent::catching_up`): when the last
push went unanswered and more than one change is waiting here — cards read through a drop-out — the
pass skips asking who holds the race (the heartbeat answers that too), sends the backlog *beside*
the heartbeat instead of after it and the collection, and collects without waiting. The push carries
the epoch like any other, so a race that moved meanwhile refuses it. Only then: an ordinary pass
keeps its order. `STEEL_SYNC_CATCH_UP=off` turns it off.

**The machine running the race says when it cannot reach the cloud** (`CloudLinkBanner`): after a
minute, on every page of the race, that it carries on and what it records goes up when the link
is back — a finish looked exactly as usual through ten minutes with no uplink.

Measured (`three_machines`, `sync_latency_during_a_busy_finish`, ten-second interval, a card
every half second; debug builds on one machine): home → tent p50 ≈ 0.2 s, max ≈ 0.37 s; tent →
cloud p50 ≈ 0.3 s. The socket and HTTP measure alike there — what the socket buys is one held
connection on a venue's uplink rather than its transport speed.

## Failure cases

| What happens | What the design does |
|---|---|
| Master's internet dies | LAN clients keep writing to it; the cloud copy goes stale and the card says when the machine was last heard from — and so does the public results page after two minutes (`PublicEvent::venue_quiet_seconds`), so a spectator does not read an hour-old table as the race. A borrow outlives a day of silence (`BORROW_TTL_SECONDS`), the laptop's copy of it as long as the cloud's, so a race run with no uplink stays borrowed on both sides and goes up when the signal comes back. Nothing is lost. |
| Master dies | Once it has been silent for five minutes (`TAKEOVER_AFTER_SECONDS`) a manager may take the race over onto another machine (*Run it here instead*, `take_over` on the claim) or back to the cloud (`DELETE master?force=true`; an owner may at any time). Either opens a *new session*, so every cursor resets and followers snapshot, and the cloud applies what was left queued or the new borrower collects it. Left alone, the loan lapses a day after the last heartbeat. The race's phrase lives on the machine it was set on and never leaves it, so helpers sign in again once it is set on the new one. Taking over needs the cloud; with none, the race waits for the machine that died — [OFFLINE_TAKEOVER.md](OFFLINE_TAKEOVER.md) is the design that ends that. |
| Asked back | `returning`: frozen, the borrower pushes through its head, the cloud acks, the borrower releases, the cloud applies the queue. |
| Seed fails on a claim | The lease stays `lending`; nobody writes; the loop retries. |
| Ex-master returns | Stale epoch; every write, push and log read refused. Its unpushed work is kept and offered back. |
| Handoff | One atomic write moves the epoch and closes the old session; the outgoing machine pushes everything up first, and the incoming one starts `lending` and copies it down. |
| Follower crashes mid-apply | It never acked, so it is handed the same entries again; every entry is idempotent. |
| Follower far behind / log pruned | `after_seq` below the retained window → `reset: true` → snapshot. |
| Two clients edit one document, different fields | Merged. Both edits survive, both receipts say so. |
| Two clients edit the same field | Nothing written; both told; it waits for a person. |
| A client sends no base | Applied as it stands, and the receipt says it was not checked. |
| Client submits over LAN and cloud both | One id, so the second finds the first and returns its outcome. |

## A phone running the race

A phone holding a race is a server, and Android pauses an app that is not in front and lets the
processor sleep with the screen off — its venue clients then get errors, nothing goes up to the
cloud and a USB station goes unread, until the app is opened again (the lease survives; nothing
is lost). So while the APK holds a race it runs a **foreground service**
(`tauri-plugin-keep-running`): an ongoing notification naming the race, a partial wake lock, a
Wi-Fi lock, and the screen kept on while the app is in front. Started and stopped by
`steel_app/src/keep_running.rs` from the lease itself, every ten seconds, not by the page — the
page is what Android pauses, and a race can be taken over from elsewhere while nobody looks at
the phone.

- Type `connectedDevice`: no daily time limit (unlike `dataSync`'s six hours on Android 15),
  and its precondition is a network permission granted on install.
- Android 12+ refuses to start one from the background, so a race taken while the app is not in
  front is covered the next time it is.
- The notification is on a silent default-importance channel (`race_running`): a low one shows
  no status-bar icon and folds under "Silent", which read as no notification at all. Shown again
  every minute while held, since Android 14 lets a foreground service's be swiped away; the same
  call renews the wake lock.
- Asks once for notifications (Android 13+; refused, it runs with the notification hidden) and
  once to be left out of battery optimisation. A refusal is put right from the race card, which
  asks `keep_running_status` and offers Android's question again, or its settings once it may
  not be asked (`can.seeThePhoneServing()`). Some makers (Xiaomi, Huawei, Samsung) kill
  background apps anyway unless "allow background activity" is switched on by hand.
- Not sticky: steel's server starts with the app's activity, so a service brought back alone
  would be a notification over nothing.

## A machine running the race

The desktop's version of the same problem is the close button: the server lives in the app's
process, so closing the window in the tent took the helpers' phones, the station and the sync
down with it. While a desktop machine holds a race (`steel_app/src/tray.rs`, the same ten-second
look at the lease as the phone's loop) a **tray icon** names it and closing the main window
**hides it there** instead of quitting. Left click opens it; the menu offers that and a quit that
says what it costs, since the window that would have asked is closed. When the lease goes, the
icon goes, a hidden window comes back on its own — otherwise nothing would be left to bring it
back by — and closing quits again.

Not a Windows service: a service runs before anybody signs in, has no desktop, and could not
show the window or the webview the sign-in runs through. Second windows close as before; only
the main one hides.

## Tests

`src/tests_race_day.rs` puts a cloud, the laptop at the finish and a second laptop in one
process, each with its own database, and drives all three states with the real agents — claims
through the actual cloud routes, collects the actual queue, pushes through the actual sync
route, while the second machine copies through the actual log and snapshot routes. It is the
only test here that examines the *conversation* rather than one server's answers.

The wire is missing there (routers are called directly), so `tests/three_machines.rs` closes
that seam with three real **processes**: `steel_online` and two `steel_venue` on ephemeral
ports, real sync loops at one-second ticks, the test as a fourth party talking HTTP. It needs no
Firebase project — the servers verify tokens exactly as in production, but `FIREBASE_JWKS_CACHE`
hands them the repository's test public key with a refresh deadline a year out. `#[ignore]`d, and run by CI as its own step:

```bash
cargo build -p steel_online && \
  cargo test -p steel_event --all-features --test three_machines -- --ignored
```

## Logging

`RUST_LOG` sits on a floor of `info` rather than replacing it, so raising one target adds detail
rather than trading it away. Every request gets a span carrying method and path, attached at the
edge so a route merged in later is traced without anyone remembering to.

| Level | Event |
|---|---|
| `warn` | no longer running the event; the cloud copy is behind; changes are waiting for a person |
| `info` | role changed; collected queued changes; merged a concurrent edit; a change was decided; a cursor was no good and a snapshot was taken |
| `debug` | one tick's counts, copies, prunes, follower acks, one request's start and finish |

**What stays out of the change trail.** The replication log, follower roll and follow cursor are
written untracked (`Core::set_untracked` / `delete_untracked`): they move several times a minute
for the length of a race, and recording them would bury what happened to the competitors under a
running commentary on the act of copying. The test for whether a write belongs there: would
anyone ever revert it, or read it back as "who changed what"?

**Operations.** Changes carry an operation — the unit git calls a commit — and the history is
read in those: one line, with the words that were on the button, opening to what it did. A
request that says nothing is its own operation, so nothing has to opt in; joining several
requests is the client's job (`X-Steel-Operation`, wrapped as `api.operation(label, work)`),
because the server sees four hundred unrelated requests and only the client knows they were one
press. Undo works on the operation and takes git's rule with it: **all of it or none**, refused
when any document it touched has moved since, naming the documents. The undo is itself an
operation, so undoing it redoes the original.

## Configuration

steel_app syncs when `STEEL_CLOUD_URL` is set. A venue machine keeps its instance id in its own
database (`Services::keeping_its_identity`), so a reboot mid-race resumes its own claim rather
than following a ghost of itself; `STEEL_INSTANCE_ID` overrides it; `STEEL_LAN_URL` overrides
the address published to venue clients; `STEEL_SYNC_INTERVAL_SECONDS` (default 10) is the pass
interval; `STEEL_SYNC_SOCKET=off` keeps the link on HTTP (*The link*); `STEEL_APP_DB` is where the local copy lives.

**Signing a machine in.** Talking to the cloud needs a signed-in identity and the only place a
Firebase session exists is a browser. A window's ID token lasts an hour, so a laptop left at the
finish with its lid shut went quiet an hour later. A machine therefore holds a **refresh token**
and mints its own:

```
FIREBASE_API_KEY=…                 # the public web key, the same one in the frontend
STEEL_CLOUD_REFRESH_TOKEN=…        # the session; treat it like a password
```

The window hands its refresh token down on sign-in, so an app somebody signed into once keeps
syncing after the window is closed, with nothing configured. `STEEL_CLOUD_TOKEN` still takes a
bare ID token, useful only for a test — spent within the hour, cannot renew itself. Minting runs
beside the sync loop, not inside it: the loop asks for a token from within the async runtime, and
fetching one there would block a worker driving the very calls waiting on it. The exchange
happens five minutes before expiry rather than after a refusal, so an ordinary expiry never
appears in the log as a failed pass.

**The operator, hours into a forest.** The person at the borrower signed into its window with
an account, and an account's ID token lapses within the hour and cannot be renewed without a
signal. A venue machine takes that lapsed token **from its own keyboard** for three days past
expiry (`auth::OFFLINE_GRACE`; the page sends the token it holds when renewal fails,
`accountToken`), checked for signature, audience and issuer as ever. Loopback for the reason
`local_operator` gives: somebody at that keyboard can read the database off the disk. A phone
on the venue's wifi is not trusted this way and signs in with the race's phrase — which, once
typed, is what the page sends in place of an account it can no longer renew.

## Anyone on the venue's network, in a browser

steel_app serves the **whole frontend** on `0.0.0.0:1421`. A helper at registration or a phone at
the start opens `http://<the machine>:1421`, signs in, and gets the same screens as the window on
the master — no installer, no second copy of the data, and everything they type goes to the
machine running the event because it *is* that machine's server. The master shows its own address
on the event page so somebody can read it out.

Three things that only bite in a browser, all handled:

- **`crypto.randomUUID` does not exist there** — secure-context only, and
  `http://192.168.1.9:1421` is not one. Every change carries a client-generated id, so every
  submission from a LAN browser threw until this had a fallback.
- **"The local machine" means something different.** A page served by the cloud must reach a
  steel_app on its own address; a page served *by* a steel_app is already talking to one, and
  asking loopback would ask the phone in somebody's pocket. The app marks the page it serves
  (`window.__STEEL_APP__`) and the frontend resolves the `local` backend to that origin.
- **The machine has to know its own address.** A wildcard bind says nothing about which address
  to publish, so it asks the operating system which interface it would reach the network on. A
  machine bound to `0.0.0.0` — the default, and what every venue installation is — published no
  `lan_url` at all, so clients on the same wifi routed their changes through the cloud rather
  than across the room.

Two limits: sign-in over plain HTTP works for email and password, which is what a venue uses, but
not for Google, because a LAN address is not an authorised domain. And a browser pointed at the
app sees the events **that machine** has joined, not everything in the cloud — the point, but it
surprises people the first time.

## Helpers with no account: the race passphrase

Every other way into steel needs a Firebase account, which needs the internet, which is the one
thing a forest does not have. The organiser sets **one passphrase for the race** and says it out
loud; a helper opens the machine's address, types a name and that phrase, and is working. The
organiser names the people who should get more than the default — *Anna runs the race, everybody
else records* — which is the conversation they are having anyway.

**Two people will type the same name**, so the master issues **three digits** with every sign-in:
`Anna#546`. That handle is the identity — in the uid, in event membership, in the audit trail —
so two Annas are two people with two roles and two histories. The tag belongs to the sign-in, not
the person: signing in twice gives `Anna#546` then `Anna#213`, because nothing here can tell they
are the same human and pretending otherwise would merge two people's work the first time it was
wrong. What is guaranteed is the other direction: no two people signed in at once on one race
share a handle. Random rather than counted up, so the next one is not guessable and it does not
announce how many people have signed in.

Roles are assigned by **name**, because the organiser decides who is doing what before anybody
has a tag; changing a name's role reaches every tag under it. The list of who is signed in also
offers a role per handle (`PUT {EVENTS_PATH}/{id}/venue/sessions`) — *that* Anna, the one on
download — lasting for that sign-in only.

What keeps it safe enough to say across a car park is what it cannot do:

- **One event.** The identity carries the event id, so a phrase overheard at one race is
  worthless at the next.
- **Never on the cloud.** Mounted by steel_app alone — a mounting decision rather than a check,
  because a check can be got wrong by a later edit.
- **Never an owner.** Renaming, visibility, deletion and setting the phrase itself stay with a
  real account. A venue session cannot change the terms of its own access, including its role.
- **It ends.** Twelve hours by default, and changing the phrase signs everybody out at once —
  the only way to put somebody out who should not be in.
- **Guessing is slowed.** Ten wrong tries pauses sign-in on that event for a minute. Not a
  defence against somebody determined and already on the wifi; enough against a script trying
  the thousand commonest words while nobody is watching.

The phrase is stored as an Argon2 hash and never leaves the machine — no route returns it, and
the type the routes answer with has no such field. A name plus a tag is not proof of anything:
the tag tells two helpers apart, it does not authenticate either. This is a logbook of who
*said* they were doing what, which is the right level for a race.
