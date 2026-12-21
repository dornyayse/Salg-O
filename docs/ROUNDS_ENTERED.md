# Who runs which round

A series somebody joins for one day of two. An entry's `stage_ids` lists the rounds it runs;
**empty is every round** — every entry made before the field existed, and still most of them.
The rule is `multiday::enters` (`steel_formats/src/multiday/mod.rs`); the browser's copy is
`formats/multiday/rounds.ts`, repeated in `startDesk.ts`, which imports nothing.

A spare place made by a draw belongs to its own round: new ones carry `stage_ids: [round]`,
and an older one with none belongs to the round its id names (`spare-{round}-{class}-{n}`).

## What a round an entry is not in does

| Where | What happens |
|---|---|
| The draw, the chase | No minute for them |
| Round results, still out, start check | Not listed; not out on the course |
| Public start list, IOF start-list export | Not listed — whatever an older draw still holds |
| Standings | The gap is deliberate: listed unranked, "Nem minden fordulóban indul" (`NOT_TAKING_PART`), never "a card nobody has read" |
| Maps | Not counted in that round's maps |

## Cards

- **A read goes to the holder who runs its round.** One stick lent across days (a child each
  day) is two entries with one number; each round's read is its runner's
  (`readouts::Reads::enters`, `CardIndex::in_round`, `holderAtStart`).
- **A read the finish never stamped** counts along the rounds its owner runs: the one run of
  somebody in for day two alone is day two's.
- **A read from somebody not entered for its round** says `NOT_ENTERED` ("Erre a fordulóra
  nincs nevezve") and counts for nothing until they are entered: the row menu and an amber
  counter beside "reads nobody claims" do it in one press. Record capability, like the card.
- **Changing an entry's card** first assigns to it every read the old number gives it
  (`keepReadsOnCardChange`), so a card changed on the second morning cannot orphan the first
  day's run.

## Out of competition — "versenyen kívül", VK

`ooc_stage_ids` names the rounds an entry runs out of competition; the entry's own status
`OOC` is every round. Only a clean run becomes OOC (a mispunch stays one),
timed and never placed, listed straight after the placed runners (`rank_rows`); "VK" in the
place column on the board, the TV view and paper. A round run out of competition counts in
the total and makes the total OOC — shown, not placed. Teams count only clean runs.

## When things change mid-series

- **Class.** See *Another class for a round*, below.
- **Removing a round** is refused while somebody runs it alone; otherwise its id leaves every
  entry's lists and its spare places go.
- **Two rounds on one day.** A read whose start punch puts it in another round of the same day
  (the last whose zero time it is not more than ten minutes before) says so —
  `likely_stage`, an amber counter, "Áthelyezés: {round}". Nothing is said where two rounds
  share a zero time.
- **One person entered twice**, once per round (an id a source gave, else name and birth
  year, no round in common): the entries screen offers to merge — one entry, both rounds, the
  second's start rows, checks, typed results, credits and card reads moved over.

## Another class for a round

Somebody runs day one in F21A, finds it too hard, runs day two in F21B and day three in F21A
again. No rulebook has it and every multi-day race does. `round_classes` holds the class of a
round run in another than the entry's own (`splits::class_in`); the entry's own class is the
one most of its rounds are run in (`classMovePlan.ts`, `settled`).

- **Where it is said.** A class changed on the entries screen, once there are several rounds,
  a draw or counted maps, opens the rounds (`ClassMove.tsx`): which rounds, and what each
  takes. The same from a row's menu there, and on a round's start list for that round. A write that only changes the class (a script, an import)
  keeps the old rule: the rounds already run stay in the class they were run in
  (`classesKeptOnClassChange`).
- **A trade, after the draw.** A map is printed for a course and a minute drawn for a place,
  so they take a spare place on the other course — its minute, its map — and the spare place
  takes theirs. Nobody else moves; neither course's count changes. On the same course the
  minute stays theirs.
- **No spare place.** A map left over: they start after the class's last start, one interval
  on, and the place they leave becomes a spare one. No map left: refused, unless an organiser
  says a map will be found — then the count goes below nought and the Maps page shows it.
- **Already run.** Never refused. With a spare place the trade is the same; with none they
  keep the minute they had.
- **Results.** Each day is a result in the class it was run in, placed like anybody's. The
  standings list them in each class they ran in, with that class's days and no total, the
  reason said (`CLASS_CHANGED`, "Több kategóriában futott") and the other days naming the
  class they were run in (`class_name`); `carry_across_classes` adds them up instead. The
  entries screen names them above the list, and their class cell says which round is run
  where.
- **Somebody who told nobody.** A mispunch that is a clean run of another class's course says
  so on the read (`likely_class`, `reads.rs`): an amber counter on the readout screen, and
  one press opens the rounds on that round and that class. Never acted on by itself.
- **Heats and finals** are not moved into from here: which heat is the heats' screen's.
- **One person entered twice**, in two classes: merging keeps each round in its class.

## After the draw

The organiser's start list says, for the round on screen, who holds a minute but no longer
runs it (take them off) and who runs it with no minute (`StartListGaps`): a late entry takes a
spare place in their class first — the minute a map was printed for — else the class's last
start plus its own interval, as `method: "late"`. No redraw.

## Entry lists

IOF `PersonEntry/RaceNumber` *n* is the *n*-th round. Every race named, or none, is every round,
as the standard reads it. A re-import changes a held entry's rounds only for the races the
file speaks for (those its entries name), so a list exported for Sunday alone cannot take
Saturday away from anybody; one that names no races leaves rounds set by hand alone.
After a draw a newcomer fills a spare place of a round they run, and takes the file's rounds.

Pinned end to end by `steel_formats/tests/rounds_entered.rs`.
