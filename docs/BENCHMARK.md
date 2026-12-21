# Benchmarking the server

How to find out what size of server a size of race day needs, and what was found. The harness
is `bench/`; it runs on one machine, beside a dev stack, and touches nothing else.

## What is run

`bench/stack.sh` starts a Redis and the release server (`cargo build --release -p
steel_online`, in `$BENCH_TARGET`) in containers held to a number of CPUs and an amount of
memory — the limits are the point — on ports of their own (Redis 16390, servers 18090 up).
The store is given room, so what is measured is the server; what the store needs is reported
as a number of its own.

`bench/race.mjs` builds a public race of a given size: classes of uneven size, two classes to a
course, twelve to twenty-five controls, everybody drawn a start, four in ten cards already
read. `bench/load.mjs` then plays its busiest stretch for three minutes, each kind of page as
it behaves:

| Who | What they do |
|---|---|
| The finish | cards read at a steady rate — the whole field in an hour, about twice a real peak |
| The start | a runner ticked off for every card read |
| Organisers | a page each on the race's stream; on a change, once a second at most, a sync and the newest rows of the read log |
| Spectators | nobody signed in; their own class of the results every thirty seconds |
| A hall's screen | the whole results on every change, once a second at most |

A run **holds** when nothing failed, no server was killed for memory, and 95 % of what a desk
or a spectator waits for came back within a second. `bench/matrix.sh` runs sizes against
servers; `bench/duo.sh` several races of one size on one day; `bench/report.mjs` makes tables
of the results, which also carry what the servers themselves counted per route
(`docs/STATISTICS.md`) — that, not a profiler, is how the time was found.

`bench/scenario.sh` is the day the deployment is sized for, two ways: `MODE=cloud`, every desk
on the cloud, and `MODE=tent`, each race held by a tent of its own — `steel_venue`, the desktop
app's server without its window, held to a laptop's two cores and four gigabytes — which takes
the race (`bench/tent.mjs`), is where the finish and half the organisers are, and relays to the
cloud. The start's three phones then write through the cloud's queue, which the tent collects.
With a tent a run also says how many cards the cloud was behind it by, and holds only if the
two end with the same cards and the same ticks.

## What was found (2026-12-20, 0.12.0)

One race, the whole field through the finish in an hour, spectators a fifth of the field:

| Runners | 0.5 vCPU / 1 GiB | the same ×2 | 1 vCPU / 2 GiB | 2 vCPU / 4 GiB |
|---|---|---|---|---|
| 1,000 | holds (sync 0.1 s) | holds | holds | holds |
| 3,000 | holds (0.6 s) | holds (0.5 s) | holds (0.3 s) | holds (0.3 s) |
| 5,000 | no (2.4 s) | no (5.6 s) | holds (0.8 s) | holds (0.5 s) |
| 10,000 | no, killed for memory | no, killed | no (23 s) | no, killed |

These were measured **before** the two changes below; they are the floor.

Two races of 3,000 on one day, before and after:

| Server | Before | After |
|---|---|---|
| 0.5 vCPU / 1 GiB | no — 3.5 s | holds — 0.67 s |
| 0.5 vCPU / 1 GiB ×2 | no — 6.0 s | holds — 0.87 s |
| 1 vCPU / 1 GiB | not run | holds — 0.23 s |
| 1 vCPU / 2 GiB | holds — 0.5 s | not run again |

What the two changes were, both found by this harness:

- **A sync copied every card read.** Each organiser's sync, once a second, made its own deep
  copy of all the race's card reads to pick the few that moved out of: 60–70 ms of a sync's 75
  on a race of 3,000. They are shared now (`Reads::values`), and a sync counts its twenty
  change logs in one storage call rather than twenty.
- **A change re-read its whole namespace.** `snapshot::collection` now reads only the
  documents the change log says moved, where that is provably all of them (`moved_since`).

### The day it is sized for: two races of 3,000, twenty organisers each

Per race: twenty organisers, three phones at the start, 600 spectators, a hall's screen, fifty
cards a minute. The slowest thing a desk waits for, 95th percentile:

| Cloud servers | Every desk on the cloud | A tent for each race |
|---|---|---|
| 0.5 vCPU / 1 GiB | no — 2.3 s | on the edge — 1.0 s |
| 0.5 vCPU / 1 GiB ×2 | no — 3.9 s | holds — 0.7 s |
| 1 vCPU / 2 GiB | holds — 0.3 s | holds — 0.3 s |

With tents: a card read is stored in 7 ms and a tent's own organisers sync in 19 ms whatever
the cloud is doing; each tent used a quarter of one core and 400–460 MB; the cloud was behind
its tent by less than one card on average and five at most, and ended every run with the same
cards and ticks. A tent took its race — 3,000 runners, 1,159 cards — in 9 to 50 seconds.

**Why two small servers were worse than one, and what was done.** Each server keeps its own
copy of a race and works out for itself the two things a change makes stale: the round's
results table (every runner ranked in their class, about 80 ms for 3,000) and the read log
(every card read with whose run it was, 105–190 ms). For the same 604 changes in three
minutes, one 0.5 vCPU server worked the results out 350 times and two worked them out 1,857
times — each of the two about one and a half times a change, where the single one, being
behind, covered several changes with one — and the read log 292 times against 1,728: 344
seconds of working-out on 180 seconds of CPU. For the public the board now stands a second
and a half (`public_answers::whole`), which brought every desk on the cloud to 1.4 s on one
0.5 vCPU server (from 2.3), 1.0 s on two (from 3.9) and 0.25 s on one of 1 vCPU. The read
log, which organisers ask for after every change, is still worked out per change per server.
Making callers wait for one working-out instead of each doing their own was tried and was
slower: the waiting parked the server's worker threads.

**The organisers' read log, which was the rest of it.** Three things made a card cost the
whole race at the finish screen, and none of them is done now: every read's row was made again
for every card (a read nothing touched keeps its row, `multiday::reads::annotate_reusing`);
every desk's request copied all the rows to return fifty (`grid_query::recent_borrowed`); and
the newest-first order listed every key of the race's change log after each card
(`snapshot::Reads::newest`). And a runner ticked off at the start, which is half of a
morning's writes and moves no result, no longer makes anything be worked out again
(`Format::results_unmoved`). With those, every desk on the cloud: **0.5 s on one 0.5 vCPU
server (from 1.4), 0.5 s on two (from 1.0), 0.17 s on one of 1 vCPU (from 0.25)** — all three
hold, and the 0.5 vCPU server runs at 40 % of its CPU where it was flat out.

### A crowd, and a race with days behind it

`ORGANISERS=15 SPECTATORS=2000 bench/scenario.sh` on two servers — two races of 3,000 with
fifteen organisers and two thousand spectators each. Every desk on the cloud: **0.41 s on two
0.5 vCPU servers, 0.12 s on two of 1 vCPU**; a spectator's class in 0.12 s and 0.05 s. A run
also says how long each server stood still at its CPU limit (`held_at_cpu_limit`, the kernel's
own count): the 0.5 vCPU servers used their allowance up in four of every ten tenths of a
second and stood still for 31 of 180 seconds, which is where a card read's 40 ms goes when
storing it takes 3; the 1 vCPU ones were never held back.

`STAGES=3` makes each the last day of a three-day race, the two days before run and read in
full — 7,200 card reads a race where a one-day race has 1,200. Every desk on the cloud, two
servers:

| | 2 × 0.5 vCPU / 1 GiB | 2 × 1 vCPU / 2 GiB |
|---|---|---|
| Slowest desk request, 95th percentile | 0.8–1.1 s (the edge) | 0.25 s |
| A spectator's class | 0.37 s | 0.1 s |
| Opening the race | 1.0 s | 0.7 s |
| A server's memory, most | 350 MB | 310 MB |
| Stood still at its CPU limit | 50 of 180 s | never |

No request failed on either. The first time this was run both sizes were killed for memory
within seconds, and what that was is worth knowing, because none of it was the size of the
race (`docs/PERFORMANCE.md` has each): the card reads held as a JSON tree (99 MB for 6 MB of
cards); every runner's legs walked and kept to list the reads; the first request reading the
race's whole change log; everybody asking for an answer working it out at once; thousands
of changed documents copied for each open page; and the boards worked out for every class
after each card. One such race is now about 135 MB in a server. With a tent of
its own holding each race (`MODE=tent`, 2026-12-21) both sizes hold as well — 0.4 s and 0.2 s
at the desks, a card read at the tent in 12 ms, the cloud at most nine cards behind and the
same at the end. What is slow there is the taking: a tent needs two to three and a half
minutes to take a three-day race of three thousand, fetched in one request and then stored a
document at a time, and 1.5 GB while it does.

**A tent's first push was refused.** Having taken a race, a machine sends all of it up once,
in one request; past two megabytes — a race of about two thousand — the cloud answered 413 to
that and to every push after it, so nothing read at the finish reached the cloud while the
machine held the race. Found by the first run of this scenario; the route takes 64 MB now.

**Two small servers are slower than one of the same total size.** Each replica keeps its own
copy of a race and works its results out for itself, so two replicas work everything out twice
— in the run above, 1,223 computations of the results and the read log on two servers against
308 on one — each with half the CPU. A second replica is for surviving the loss of one, not for
carrying more.

The store is not what runs out: a day of 3,000 came to about 40 MB here. Real days hold
several times that per runner — edits, history, a tent's relay — which `docs/ARCHIVING.md`
has the measured figures for.

## Edges

`bench/edges.sh` runs the days a deployment is not sized for, to see what gives first; its
header lists them. On two servers, the slowest desk request at the 95th percentile, 2026-12-21:

| | 2 × 0.5 vCPU / 1 GiB | 2 × 1 vCPU / 2 GiB |
|---|---|---|
| One race of 10,000 | 0.41 s | 0.14 s |
| One race of 5,000 | 0.10 s | 0.04 s |
| One three-day race watched by ten thousand | 0.21 s | 0.09 s |
| Twenty races of 200 at once | under 0.1 s | under 0.1 s |
| A server stopped and started a minute in | 0.7 s; about twenty requests in flight lost | 0.13 s; the same |
| Two three-day races of 3,000, an ordinary day | 0.6 s | 0.12 s |
| A mass finish, ten cards a second in each of them | the finish list 9 s, a card stored in 0.15 s | the finish list 1.3 s, everything else under 0.15 s, a card stored in 3 ms |

Nothing failed in any of them but the requests a stopped server was holding, and no server
was killed. The mass finish is the one that does not hold on the small size: cards are
stored and spectators answered (a board up to thirty seconds old while a newer one is made),
but half a core cannot work the read log out as fast as twenty cards a second change it, and
the desks wait for it. On 1 vCPU only the finish list is past a second, and that is the
pacing: under such a load a race's answers are made again at most every twice what they
cost. `docs/PERFORMANCE.md`, *When changes come faster than answers*, has what made it
seven seconds, and a server killed, before.

## Looking inside

`perf` is not to be had in a container, so the server carries its own
(`steel_online/src/profiling.rs`): started with `STEEL_PROFILE_ADDR=127.0.0.1:6060` it serves,
on that loopback address and nowhere else,

- `/cpu?seconds=20` — the next twenty seconds as folded stacks, which `inferno-flamegraph`,
  `flamegraph.pl` or speedscope draws (the server draws nothing: the crate that would is
  under a licence this project does not ship);
- `/memory` — what the allocator has in use (`allocated`) and what the machine has given it
  (`resident`, which is what a container is killed for);
- `/heap.pb.gz` — what is allocated now by the code that allocated it (a pprof profile), where the
  server was started with `prof:true,prof_active:true,lg_prof_sample:19` added to
  `_RJEM_MALLOC_CONF`.

In the benchmark: `BENCH_SERVER_ENV="-e STEEL_PROFILE_ADDR=127.0.0.1:6060 -e _RJEM_MALLOC_CONF=…"
bench/stack.sh up …`, then `curl -o cpu.folded 'http://127.0.0.1:6060/cpu?seconds=30'` while the
load runs. In production, from a console in the container.
