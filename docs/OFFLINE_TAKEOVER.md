# Taking a race over with no internet

**A design, opened at 0.5.26.** Not built. Each phase below folds its part into
[RACE_DAY_SYNC.md](RACE_DAY_SYNC.md) when it lands, and this file shrinks until nothing is left
in it, like [BORROWING_MASTER.md](BORROWING_MASTER.md).

## The case

A forest, no signal. The finish laptop (**A**) has borrowed the race; a second laptop (**B**) at
registration copies it over the venue wifi; phones at the start sign in to A with the race's
phrase. At 14:35 A's battery dies, or its disk does, or somebody closes the lid and drives off.

Today the race stops. Taking it over (`take_over` on the claim, *Run it here instead*) asks the
cloud, and there is no cloud. B has a copy of the race up to a few seconds before A went
silent, and cannot do anything with it.

What this design gives: a manager at B's keyboard takes the race over **on the spot**, from
B's own copy, and the race goes on at B. The cloud is told when it can be reached and accepts
the takeover after the fact. A, if it comes back, hands over whatever only it holds.

## The principle: local copies are the race

Every venue machine that follows a race keeps a **complete, durable copy** of it — enough that
it could run the race by itself from that copy. Taking over is then not a recovery procedure but
a change of who writes, which is cheap and which the copy makes safe. Everything below follows
from making that true and keeping it true:

- a copy that is incomplete is not a candidate, and says so;
- a copy that is behind another copy catches up from it before taking over;
- the race's access — who may do what, the phrase, who is signed in — is part of the copy,
  because a race nobody can sign in to has not been taken over.

## What a complete local copy holds

| | today | needed |
|---|---|---|
| Documents and card reads | copied, **filtered by the follower's role** (`Readable::for_role` on log and snapshot) | the whole race; a follower records `complete: true` only when it was copied with a role that reads everything |
| Event document (members, roles, invitations) | taken from the cloud every few minutes (`refresh_access`) | also through the log, so a member added at the venue reaches B with no cloud |
| Phrase and venue sessions | on the master only, untracked, never leaves it | **copied to venue followers over the LAN, never pushed to the cloud** |
| Where the copy stands | cursor `(session, seq)` | plus the epoch it was copied under and when it was last advanced — `GET {id}/copy` answers all four |
| Backups | on whichever machine runs the race | on every venue machine with a copy (`backup.rs` already runs per machine) |

**Copying the phrase to other machines** widens where its Argon2 hash lives from one laptop to
every laptop at the venue. Accepted, for the same reason it is stored at all: the phrase is
one event's, ends with the day, and a venue machine is somewhere somebody can already read the
database off the disk (`local_operator.rs`). It still never reaches the cloud — the master's push
leaves the `venue` namespace out, by the push building its list rather than by a filter.

**How far behind is a copy.** A follower pulls every sync interval (10 s), so the work only A
holds when it dies is up to ten seconds of the race. The log is pulled as a long poll instead —
the master holds `GET master/log` until it has an entry or 25 s pass, as the cloud's queue
already does for the borrower — and that window becomes about a second.

## Who may take over, and when

Offered on B only when all of these hold, each shown as a line on the screen so a refusal says
which:

1. **The cloud cannot be reached.** With the cloud there, the online takeover is the one to use:
   it is fenced by the record and needs nothing ratified.
2. **A has not answered B for five minutes** (`TAKEOVER_AFTER_SECONDS`, as online), measured by
   B's own monotonic clock from its last successful pull.
3. **Nobody at the venue has taken over already.** B searches the network (`Discovery::search`)
   and asks every steel machine it finds `GET {id}/master`; a lease newer than A's anywhere
   refuses this one and names that machine.
4. **B's copy is complete.** If another machine's copy is further along A's session (asked with
   `GET {id}/copy`), B first takes that machine's snapshot. Copies of one session are ordered
   — the further one has strictly more of the same history — so the newer snapshot replaces
   the older and nothing needs merging.
5. **A manager is at B's keyboard.** Loopback only, like `local_operator`: taking over moves the
   finish, and the station and the operator go with it, so the person who presses it is
   standing there. Manager by B's copy of the members, signed in by account (a lapsed token is
   accepted, `auth::OFFLINE_GRACE`) or by the phrase with a manager role.

**The confirmation names the cost.** *"This laptop has the race up to 14:34:58, entered on
finish-laptop. Anything typed or read there after that is on finish-laptop only and will be
offered here when it is switched on again. Move the station to this laptop. Helpers open
http://192.168.1.12:1421."* Card reads after that moment are also on the cards themselves, so
the screen lists who started and has no read and says to read those cards again.

## The act: a succession, made at the venue

B writes a lease into its own database:

```
epoch          A's epoch + 1
session_id     new
instance_id    B
phase          Borrowed           — the copy is already here; there is nothing to lend
ttl_seconds    BORROW_TTL_SECONDS
succession     { steps: [{ from_epoch, from_instance, from_session, from_seq,
                           taken_by, taken_seconds_ago }],
                 ratified: false }
```

From that moment B is a master to everybody who can reach it: it applies LAN changes, numbers
them into its log, serves `master/log` and `master/snapshot`, and its master agent runs every
step except those that need the cloud, which wait for ratification.

**This is the one place a machine decides for itself that it is the master**, against
`sync.rs`'s *The lease decides, not a local setting*. The danger that rule guards against is two
machines with a switch on. What replaces the cloud's single record here is the epoch: a
succession names the exact lease it succeeds, every machine at the venue obeys the newest epoch
it sees, and the cloud later accepts exactly one succession of any lease.

`taken_seconds_ago` is a duration measured on B's monotonic clock and recomputed when sent,
never a timestamp, because the cloud and a laptop that has been in a forest all day do not
agree what time it is.

## Everybody else at the venue

**Other followers (C).** A follower whose master stops answering searches the network on its
own, every minute while it stays silent — the exception to *looking only when asked*
(`discovery.rs`), because nobody is going to press a button on a laptop in a tent. Finding a
lease with a newer epoch whose succession names the session it was following, it follows that
machine: a new session, so it takes a snapshot, as after any change of master.

**A coming back.** A master asks its followers' addresses (its roll) and the network the same
question whenever the cloud does not answer. Finding a succession of its own epoch it stands
down at once, keeps its tail, and offers it (`handover.rs`) to B over the LAN — the destination
handover already tries first. The base is no longer only the cloud's acknowledgement: anything
up to `from_seq` of a succession of A's session is already on B, so the offer starts after the
later of the two.

**Two machines taking over at once** is refused by precondition 3 when they can see each other.
When they cannot — two halves of a venue on two networks — each runs its half until the cloud
picks one (below), and the other offers its work as a handover. Between machines that do see
each other the newer epoch wins, and between equal epochs the lower instance id, so the network
settles on one master without asking anybody.

**A chain.** B dies too, and C takes over from B: epoch + 2, and the succession carries both
steps. Ratification accepts the chain only from its first step, so the cloud never has to have
heard of B.

## Phones and browsers

A phone's page was served by A, and with A gone that origin is gone. Two things get it to B:

- **It knows where to look.** `GET master` on A carries the venue machines it knows (its follower
  roll's addresses), and the page keeps that list. When A stops answering, the page asks those
  machines `GET {id}/master` and, finding a succession, says *The race moved to registration-laptop
  — open it there* (`RaceElsewhere` already says this for a follower that has lost the cloud).
- **Its unsent work goes with it.** The outbox (`api/outbox.ts`) lives in that origin's storage,
  which B's page cannot read. So before offering the move, the page sends its outbox to B
  directly, under the same intent ids and its venue token — valid on B, since the sessions were
  copied — and only then navigates.

Helpers stay signed in: the same token, the same handle, the same role, on another machine.

## When the cloud can be reached again

B's next pass sends its claim with the succession:

```
PUT /api/events/{id}/master   { instance_id: B, take_over: true, succession: {...} }
```

The cloud **ratifies** when its lease is the one the first step names — epoch, instance and
session — and A has not reported in since the takeover (the cloud's last heartbeat from A is
older than `now − taken_seconds_ago`). It then writes B's lease **under B's session id** rather
than opening a new one, so B's log continues and nothing B wrote has to be renumbered; A's
session closes `Succeeded`. B pushes everything (a session the cloud has never acknowledged
always falls back to a full push) and collects what anybody queued at the cloud while the
venue was silent — queued for the race, not for a machine, so it is B's to apply.

It **refuses** when the epoch has moved (somebody took the race online, or another venue
succession arrived first), or A was heard from after the takeover — A had its own uplink and
was running the race all along, so the venue's split was B's, not A's. B then stands down like
any machine taken off a race, and its offline session is the handover it offers.

## What does not change

- The online takeover, the five-minute rule and the owner's force.
- One writer at a time on any network that can see itself; the cloud the single record once it
  can be reached.
- A handover is chosen by a person, never merged, for the reason `handover.rs` gives.

## How a machine signs in

**Landed in 0.5.27** — RACE_DAY_SYNC, *Follower agent*: a following machine signs in to the
master with the race's phrase, as `start laptop#418`, and copies on that session once its
account lapses. Chosen as the simplest: no second kind of credential, the cost being that a race
meant to survive without internet needs its phrase set. The session lives on the master that
issued it, so it carries across a takeover only once phase 1 copies the sessions.

## Open decision

**Copying the phrase and its sessions to every venue machine**, as above. Without it a takeover
signs every helper and every following machine out, and the phrase has to be set again on B.

## Phases

| | | |
|---|---|---|
| 1 | Complete copies | the `complete` flag; the event document through the log; the phrase and sessions copied over the LAN and left out of the push; `GET {id}/copy`; the log as a long poll |
| 2 | Machines sign in to each other | **landed 0.5.27**, above |
| 3 | The act | preconditions, catching up from the furthest copy, the succession lease, the master agent without a cloud, the confirmation screen |
| 4 | The venue settles | followers searching when their master is silent, the ex-master standing down, handover over the LAN from `from_seq`, epoch-then-instance ordering |
| 5 | Ratification | the claim with a succession, accepting a chain, keeping B's session id, the refusal path |
| 6 | Phones | the venue's machines on `GET master`, the page following a succession, the outbox carried across |

## Tests that have to exist

In `tests/three_machines.rs`, real processes, with the cloud killed before the takeover:

- **The race goes on at B.** A killed; B takes over; a change at B lands; C follows B; the cloud
  restarted ratifies B, and the cloud copy holds everything A had copied to B plus B's own.
- **A comes back.** Restarted after the takeover with no cloud: it stands down, follows B, and
  its unsent tail is offered starting after `from_seq`.
- **A was alive all along.** A keeps heartbeating the cloud on its own uplink while B, cut off
  from both, takes over: ratification is refused, and B offers its offline work to A.
- **Two at once.** B and C both take over on networks that cannot see each other: the cloud
  ratifies the first, the second stands down with its work offered.
- **The furthest copy wins.** C is twelve changes ahead of B; B takes over and holds those twelve.
- **A helper keeps going.** A phrase session made on A writes to B after the takeover.
