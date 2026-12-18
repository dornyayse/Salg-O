# Borrowing the master: changing a race from far away

**A plan, opened at 0.5.0.** Being built. Each phase below folds its part into
[RACE_DAY_SYNC.md](RACE_DAY_SYNC.md) when it lands, and this file shrinks until nothing is left
in it. Until a phase has landed, RACE_DAY_SYNC describes what runs and this file describes what
is meant to.

## The words

An event lives in the cloud. On race day one steel_app **borrows** it: it takes the lease,
becomes the single writer, and **returns** it when the race is over (or the loan **lapses** when
the machine goes quiet past the lease's TTL). In code this is still a *claim* and a *release*,
and the machine is still the *master*. "Borrow" is the word for people, because it says the
part they get wrong: the race belongs to the cloud, and is on loan to the machine at the finish.

| | |
|---|---|
| **lender** | steel_online, the event's home |
| **borrower** | the steel_app holding the lease, the master |
| **client** | anybody else: a browser anywhere, a phone on the venue wifi, a second laptop, the borrower's own window |
| **change** | what a client asks for, an *intent* in code |
| **receipt** | the change's state, which the client watches |
| **outbox** | a person's own changes that have no final answer yet |
| **applier** | the one loop on the borrower that turns changes into writes |

## The rule: one door while the race is on loan

**Landed in 0.5.4** — RACE_DAY_SYNC, *One door*. While a race is borrowed no server takes a
direct write to its documents, the borrower included; the queue is the only door. Still direct
on the borrower until phase 4: format functions that write (`IntentOp::Run`), readout routing,
imports and migrations.

## Changing hands: frozen while the race moves

**Landed in 0.5.2** — RACE_DAY_SYNC, *Changing hands*. Two parts of the original design were
dropped on the way: a separate `handing_on` phase (a transfer already pushes first, and the
incoming machine starting at `lending` covers the rest), and an explicit "borrow without the
cloud's copy" (claiming needs the cloud, so a seed that fails is a moment of bad signal and is
retried).

## A change's life

```
client                  where it was sent (cloud, or the borrower)   borrower's applier
──────                  ──────────────────────────────────────────   ──────────────────
id = uuid
base = doc as last seen
POST queue ───────────▶ check role, phase, open/closed
                        store: queued
◀────── queued ─────────                                             borrowed?
                                                                     collect (fenced by epoch)
                        stamp: collected  ◀───────────────────────── 
◀──── collected ────────                                             re-check role
                                                                     merge / validate / write
                                                                     log at (session, seq)
                        receipt: applied @ (s, seq) ◀──── outcomes + push
◀── applied, visible ───  once the copy the client reads has seq
```

Sent to the borrower, the whole of this happens inside one request. Sent to the cloud, it
takes the applier's next collection.

| State | Set by | Means for the person | Next |
|---|---|---|---|
| `queued` (today `pending`) | whoever took it | Sent; not picked up yet | `collected`, `withdrawn` |
| `collected` *new* | the cloud, when the applier collects | The race's machine has it | a final state |
| `applied` | applier | In the race, exactly as sent | — |
| `merged` | applier | In the race, beside somebody else's edit to the same entry | — |
| `rejected` | applier, or the server it was sent to | Not in the race, with a reason | **retry**, as a new change |
| `conflicted` | applier | Not in the race; somebody changed the same field | **decide**, then `applied` or `rejected` |
| `withdrawn` *new* | submitter | Taken back before it was collected | — |

**"In" and "visible" are different moments.** The receipt carries `applied_position`. The
client calls the change visible once the copy it reads has reached that seq: at the borrower
immediately, at the cloud once the push's ack covers it (`GET master` gains `cloud_seq`). Only
then are the views refreshed, so a refresh never shows the old row.

### Collection is a mark, not a read

Collecting stamps `collected_at` and `collected_epoch` on every intent it returns, fenced by
epoch. The submitter learns "the machine has it", which tells a borrower that is offline from
one that is busy. Withdrawal is allowed only while `queued`, in one compare-and-set on the
server holding it.

A borrower that collects and dies leaves intents `collected` and unanswered. The next writer
(a new borrower, or the cloud after a forced return) collects anything `collected` under an
older epoch again. Applying is idempotent by intent id, and an outcome reported under a stale
epoch is refused.

### Fast collection

**Landed in 0.5.7** — RACE_DAY_SYNC, *Collecting is a long poll*.

### Rejection and retry

**A rejection is an answer, and is never retried by a machine.** Retry is a person's act:

- **Edit and send again.** The outbox row opens the change's fields, filled with what was
  sent (see *What people see* for how this landed). The person fixes it and sends. That is a
  **new change**: a new id, `retry_of: <old id>`, the original base. The old receipt stays
  `rejected` and links forward.
- **Drop it.** The row leaves their outbox. Nothing is written: the receipt is already final.

**A transport failure is retried by the machine, with the same id**: a lost response, a 5xx, a
timeout, the borrower's address gone. Backoff is 1, 2, 5, 10, then 30 seconds. The change stays
in the browser's own outbox (`localStorage`, keyed by event) until some server has answered with
a receipt, so a reload in a tent with bad signal does not lose it. The same id over LAN and
cloud is one change. A 409 with `use_queue` (a direct write that met a loan) is the same kind of
retry: the client resubmits the same change into the queue, without telling the person.

**A conflict is not a rejection.** `POST queue/{iid}/decide` settles it. The submitter may
take `theirs` (withdraw their own edit) or `edited` on their own change, and `mine` (which
overrides somebody else) stays with managers.

### Identity of what does not exist yet

**Landed in 0.5.4**, and the refusal naming a refused create in 0.5.10 — RACE_DAY_SYNC, *One
door*.

### Functions, not their output

**Landed in 0.5.7** as `IntentOp::Job` — RACE_DAY_SYNC, *One door*. Bulk work here is already a
job (`jobs_http`), so the queued change carries the job request rather than a new kind of
function call. Two choices on the way: the job is planned under the role **stamped on the
change where it was submitted**, because the borrower's copy of the membership may be older
than the cloud's (gap 19); and the borrower's own screens still start jobs directly, since a
job is already one writer applying one operation and gains nothing from the merge.

### Leftovers when the loan ends

**Landed in 0.5.2** — RACE_DAY_SYNC, *Changing hands*. Still open: anything `collected` under a
dead epoch (needs `collected`, phase 3), and the role check on applying (phase 2).

### Closed to the internet

**Landed in 0.5.9** — RACE_DAY_SYNC, state 2: a fresh borrow is open, and the switch is on the
race-machine card.

## What people see

**Landed in 0.5.6** — RACE_DAY_SYNC, *Acknowledgement*. Two parts came out differently from
the plan. **No toasts**: the application has none, and the banner on every screen already says
when something was refused and stays until it is dealt with, which a toast would not. **Corrected in
declared fields, not reopened in the screen that made it** (0.5.15): a format names, per
collection, the fields a refusal can be fixed in (`FormatDefinition.correctable`, a class as a
`pick` from its collection), and the drawer opens them filled with what was sent; the change
goes again under its original base, so whatever moved meanwhile is merged. A collection with
none is sent again as it was, or put away. Settling a conflict was never limited to
managers, as this plan assumed: anybody whose role allows the write may decide, from the
drawer as from the race's home page.

## Who checks what

- **On submit, wherever it was sent:** the role allows this write (`require_capability_for`),
  the race is not closed to that server, and the change is well-formed.
- **On apply:** the role **again**, where the change waited (landed in 0.5.4). The borrower's
  copy of the members follows the cloud's within a minute (0.5.13), so the cloud's answer is
  the fresher one.
- **The audit trail** names the submitter as the actor and the applier's operation as the
  carrier, as today.
- **Withdrawing** is the submitter's alone. **Deciding** is as under *Rejection and retry*.

## The gaps, in one list

| # | Gap today | Fixed by |
|---|---|---|
| 1 | A queued change resolves like a saved one; the form closes on `pending` | **fixed in 0.5.6** |
| 2 | A refusal is visible to managers only, and cannot be retried | **fixed in 0.5.6** |
| 3 | A queued create has no id until applied | **fixed in 0.5.4** |
| 4 | Format functions that write cannot be queued | **fixed in 0.5.7** |
| 5 | Changes still queued when the loan ends are never applied; a change queued with no lease waits forever | **fixed in 0.5.2** |
| 6 | "Applied" arrives before the cloud's copy has it | **fixed in 0.5.6** |
| 7 | Venue clients and the borrower's window write directly, with no base and no merge | **fixed in 0.5.4** |
| 8 | Borrowing: seeded a tick after the claim; empty screens and 409s in between | **fixed in 0.5.2** |
| 9 | A failed seed lets the borrower run, and push, an empty race | **fixed in 0.5.2** |
| 10 | Returning: no final push, so work is stranded and recovered by hand | **fixed in 0.5.2** |
| 11 | Remote latency is the sync interval, 10 s or more | **fixed in 0.5.7** |
| 12 | A direct write meeting a loan fails in front of the person | **fixed in 0.5.4** |
| 13 | "Waiting" cannot tell an offline borrower from a busy one | **fixed in 0.5.6** |
| 14 | A role removed while a change waits does not stop it | **fixed in 0.5.4** |
| 15 | A card read at the borrower while the race changes hands was refused, and the station page never posts a refused read again: the run was left only on the card | **fixed in 0.5.12**: held by the borrower and handed on (`held_reads`) |
| 16 | A borrower that applied a create and died before pushing: the cloud re-applies the queued create, giving a second document | **fixed in 0.5.4**: the same create again answers `applied`; a different document under that id is refused |
| 17 | `tests/three_machines.rs` is `#[ignore]`d and not run by CI; it had been failing since closed became the default (0.3.14) without anyone seeing | **fixed in 0.5.3**: CI builds steel_online and runs it |
| 18 | The cloud's leftovers were applied with no role check | **fixed in 0.5.4** |
| 19 | A borrower's copy of the event document was from when it joined: a member added afterwards was unknown to it, so it refused them at the venue | **fixed in 0.5.13**: members and grants come down from the cloud every minute (`refresh_access`); roles are still re-checked where a change waited |
| 21 | Withdrawn in the instant between a borrower reading the queue and stamping what it read: the change is applied, the receipt said withdrawn | **fixed in 0.5.5**: an applied outcome overwrites a withdrawal |
| 22 | A refused change could not be corrected before it was sent again | **fixed in 0.5.15**: *Edit and send again*, in the fields the format declares per collection |
| 23 | A submitter's later change is applied after their earlier one was refused, which can leave an edit naming a create that never happened | **fixed in 0.5.10**: refused as `depends on a refused change: <id>`, and *My changes* names the create |
| 24 | The sync loop runs events one after another, so a long poll on one race delays the passes of the others by up to an interval | **fixed in 0.5.11**: a task per race (`sync::race_task`) under a supervisor |
| 25 | A card read typed in from far away (the readout screens) was refused during a loan instead of queued | **fixed in 0.5.8** for the format host, and **in 0.5.18** for the station feed and *Add a read*, which posted directly and dropped the read on a loan or with no answer: sent as `readout_sync` like any other change |
| 20 | A bulk act on the borrower through the format host was one queue round trip per document | **fixed in 0.5.14**: an act's writes go as one `POST queue/batch`, flushed before any read |
| 26 | A borrow lapsed 90 s after its last heartbeat, so a venue with no uplink lost the race on both sides: the cloud applied its queue, the laptop stopped logging what it wrote | **fixed in 0.5.16**: a borrow lasts a day (`BORROW_TTL_SECONDS`); the card shows when the machine was last heard from, and a manager may take the race off one silent for five minutes (`take_over`, or a forced return) |
| 27 | The borrower's own operator, signed in with an account, was refused by their own machine once the token lapsed with no signal to renew it — within the hour | **fixed in 0.5.17**: a venue machine takes a lapsed account token from its own keyboard for three days (`auth::OFFLINE_GRACE`) |
| 28 | A follower with no cloud to ask stopped copying altogether, though the venue's network was up — and after a restart it no longer knew which machine to copy from | **fixed in 0.5.18**: it goes on following the machine it last followed (`{slug}:followed`) |
| 29 | steel_app made up a new instance id at every start unless `STEEL_INSTANCE_ID` was set, which no club sets: a borrower restarted mid-race was a stranger to its own claim | **fixed in 0.5.19**: a venue machine keeps its id in its database |
| 30 | With the venue's uplink gone, the public results page showed the last results the cloud had as the race as it stands | **fixed in 0.5.20**: it says when the finish was last heard from (`venue_quiet_seconds`) |
| 31 | A second laptop's own screens read the race from the cloud, so with no uplink they showed an error and nothing else, though the race was running across the room | **fixed in 0.5.22**: the error offers the page of the machine it follows (`follows`, `RaceElsewhere`) |
| 32 | Taking the cloud's members every minute (0.5.13) dropped the helpers signed in on the race's phrase, whom only the borrower knows | **fixed in 0.5.24**: venue and operator members are kept across the copy |
| 33 | Nothing warned an organiser who had not taken the race before leaving the internet, and at a venue with no signal it cannot be taken | **fixed in 0.5.25**: the race-machine card says so in the two days before the race's date |

## Phases

| Version | What lands | Gaps |
|---|---|---|
| 0.5.0 | This plan. The words. State 2 is no longer frozen. | — |
| 0.5.2 ✓ | **Changing hands**: lease phases, seed inside take, drained return, forced return and lapse, leftovers applied by the cloud, applying with no lease | 5, 8, 9, 10 |
| 0.5.4 ✓ | **One door**: data routes refuse during a loan with `use_queue`; the format host sends every write of a borrowed race through the queue; client-chosen create ids; role re-check; submission-order applying | 3, 7, 12, 14 |
| 0.5.6 ✓ | **Receipts people see**: `collected`, `withdrawn`, `cloud_seq` and visibility, browser outbox with transport retry, queued writes resolve as queued, *My changes*, retry and drop, own-conflict settling, the hand-over banner | 1, 2, 6, 13 |
| 0.5.7 ✓ | **Speed and functions**: long-poll collection, push after apply, `IntentOp::Run`, dependency rejection | 4, 11 |
| 0.5.9 ✓ | Open by default, with the switch on the race-machine card | — |
| after | A stream instead of polling, if the statistics ask for it | — |

Changing hands goes first because it is where data is lost today; one door second because
everything after it assumes a single path. Each phase ends with `tests_race_day.rs` driving it
across cloud, borrower and second laptop, and `tests/three_machines.rs` covering the wire
wherever the phase added a route.

## Tests that have to exist

- Take: no write is accepted anywhere between the claim and the end of the seed; a change
  queued in that window is applied right after, once.
- A failed seed: the lease stays `lending` and the borrower writes nothing.
- Return with unsent work: everything the borrower applied is in the cloud before the lease
  ends, and changes queued during `returning` are applied by the cloud, in order.
- Forced return of a dead borrower: the cloud applies its collected-but-unanswered changes;
  the dead one's late outcome is refused by epoch; its unsent work appears in the handover
  offer.
- During a loan, a direct write to the cloud **and to the borrower** answers 409 `use_queue`;
  the same change through the queue at the borrower answers `applied` in the same request.
- Two venue clients edit different fields of one competitor: `merged`, both kept. The same
  field: `conflicted`, nothing written.
- A remote change reads `queued`, `collected`, then `applied`, and *visible* only once the
  cloud's ack reaches its seq.
- Withdraw before collection succeeds; after collection it is refused with the state found.
- A queued create with a client id, then an edit of it: both apply in order. Create refused:
  the edit is refused naming it.
- A role removed while a change waits: rejected on apply.
- `Run` of a draw from the cloud and from the borrower's own window: one operation, undone as
  one.
- A lost response retried with the same id over the other transport: one change.
- Closed to the internet: cloud submissions refused with `offline_only`; the venue unaffected.
