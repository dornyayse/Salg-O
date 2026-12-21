# What happens to a card read

A runner holds a stick to the reader and one document is stored. Everything after that is
three questions, asked in this order and answered in three different places:

1. **Which round is this?** — stamped as the read is recorded, or worked out from the card.
2. **Whose run is it?** — the number on the card, unless somebody says otherwise.
3. **What was it worth?** — the format's own scoring, against the course that round ran.

They are separate because they fail separately, and every one of them fails on a real race
day. This is the single description of who answers each.

**Before any of them: an SI5's clock.** An SI5 keeps twelve hours with no AM/PM, so a punch
at 12:03 reads back as 00:03. `readoutFromCard` (`steel_ui/src/api/stationReads.ts`) puts
each time on the later of its two readings that is not after the moment of the read — on
the device beside the station, whose clock is the race's. Reads stored before `cd0df26` were
not corrected; at Salgó Kupa 2026 two were repaired by hand. It fails across midnight and
for late reads — see *Still to fix* below.

**When it guesses wrong, the desk moves the read.** Wherever one read's punches are shown (the
readout list's punches, a runner's run, and "whose run is it?"), an SI5 read has **−12 / +12
óra** buttons for anybody who may record reads: `POST {EVENTS_PATH}/{id}/readouts/{rid}/half-day`
moves every punch twelve hours, wrapping round midnight, as one tracked and replicated write
(`SiReadoutStore::shift_half_day`), so the history shows it and the other button undoes it. The
card's fingerprint stays as it was read, so reading the card again is still the same read.
Refused for every other family, whose punches carry their own AM/PM.

**Before any of them: the station itself.** Opening a station asks it to describe itself
(`GetSystemData`, `steel_si::protocol::system_data`) and tries the other baud rate (38400 ↔
4800) when nothing answers, so a 4800 station is found rather than chosen. The station screen
shows what it said (product, mode, code, firmware, battery) and what is wrong with it as the
station cards are read on: **a station in clear mode erases every card held on it, and one in
a punching mode punches it**, so those are red here and turn the bar's station pill red, and so
is **the legacy protocol, on which no card is read** (only a station's memory is read in its
format); autosend, no handshake, a low battery and old firmware are warnings. A station
that describes itself at neither rate is opened as asked, as before. A station on the page's own cable
(Web Serial, no app) does the same in the page, with `steel_si`'s decoders as a WebAssembly file of
their own (`lib/stationWasm.ts`, fetched when such a station connects): description, problems,
the 4800 fallback, decoded sent punches and the memory read on the SPORTident page.

**A SIAC's battery is read with it.** After the punches the reader asks for block 3, where a
SIAC keeps the voltage it last measured and its own low threshold (`decode_siac_battery`); a
refusal there leaves the read as it is. The read keeps `card_battery`, the station feed says
so the moment the card is read, and the slip prints a line (`card_battery`) while it is low.

**When a card and a station disagree: the event's SPORTident page** (`/events/{id}/sportident`,
under Administration). A control, start or finish station plugged into the machine in place of
the reader gives up its backup memory (`GET /api/station/backup`, `steel_si::protocol::punches`:
8-byte records of card, date, half-day and time); each punch is set against the event's reads of
that card and marked when the read lacks it; **Add to the read** gives the read that control by
hand (`added_punches`, which now takes a control code beside START and FINISH; `as_run` puts it
among the card's punches by time and replaces none of them). A readout station's memory holds
the cards it read, block after block (`steel_si::card::backup`); each is set against the
event's reads and flagged when the event has no read of it or one with other punches — never
added by itself, only by **Add as a read**. SI6 cards in it are decoded with the SI6 layout, and
a legacy-protocol station's 6-byte, dateless records are read too. The same page lists the punches stations in autosend send to the machine,
decoded (`ReaderEvent::Punch::punch`), and holds the Reader BT.

## 1. Which round

Only formats that run a competitor more than once have this question at all: a single race
has one result per person and the stage a read carries is merely where the desk filed it.

Two ways, and a competition picks one (`rounds_overlap`, *Fordulók: egymást átfedve*).

| | The desk says | The card says |
|---|---|---|
| Who decides | somebody at the finish, once per round | the read's position among that runner's runs |
| Set by | nothing — the default | `rounds_overlap`, read by `Format::routes_readouts_by_run_order` |
| Stamped | `replication::record_readout`, from `Event::active_stage` | nothing is stamped |
| Used by | a stage race, a qualification-and-final with a gap | a mikrosprint |
| Why | the rounds do not overlap, so there **is** a round the finish is on | the rounds overlap: one runner reads out a qualification while the next reads out a final, and any single answer is wrong for one of the two queues |

**The desk's answer is better wherever it is available**, and that is the whole reason the
default is not the clever one. Position on a card is a guess from punch times; a person
saying "we are on the final now" is not.

Where the desk decides, the round is chosen in **`ReadoutRouting`** (the pill in the event
bar) and **`ChooseRoundOnCardRead`** blocks the first read of a round until somebody has
chosen — a card filed under no round belongs to nobody's results and is found hours later,
when the runner has gone home.

### Rounds that are rows

**A competition's rounds are documents** somebody added this morning, not names in a source. `StageSpec::rounds_from("stages")` says so, and the picker lists that
collection's rows in `day` order instead of the stage itself. `active_stage` then holds a
document id, and so does every read stamped from it.

Nothing downstream changes: a round has an id, that id is what a read carries, and the
format looks its results up by it.

### The reads that arrive before anybody chose

The reader is listening before the desk has picked the morning, so the first few reads of a
day carry no stage. Rather than showing as belonging to no round for the rest of the
afternoon, they take the round their **position on the card** implies —
`readouts::Reads::stage_by_run_order`, which a stamping format may also switch on as a
safety net.

**A read that names a round is never another round's**, whatever position it falls in. That
is the mixed case, and it cost a mikrosprint a race: a runner holding one read stamped
`final` has nothing at position 1, so the final is found by its stamp — and then the
qualification takes position 0 of the same list and scores the very same run a second time.
See `multiday::stage::readouts_for`, which answers this from one end, and
`readouts::stage_by_run_order` from the other; the two must agree.

**Reads sharing a start punch are one run.** A card lifted early leaves a partial read
beside the read of the same run that worked. Counted as two runs they become two rounds, and
the truncated half wins.

## 2. Whose run

The card number, matched against what registration recorded — and wrong in both directions
on any real race day: a hire stick handed out and never written down, a borrowed one, two
people who swapped at the start.

So the desk can say instead. `helpers::whose` is the one rule, and every screen and every
scoring path asks it:

| `Whose` | Means |
|---|---|
| `Stated(id)` | somebody said whose it is; the number is not consulted |
| `Nobody` | somebody took it away from everybody — distinct from unclaimed, because this one had an answer |
| `ByCard` | nothing has been said, so the number decides |

**`formats/AssignReads.tsx`** is where it is said. It is mounted around every screen of the
event, not on the finish page alone: a card is read while somebody is correcting an entry as
often as while they are watching the list. It opens by itself when a card lands that no entry
claims, because the only cheap moment to sort that out is the one where it happens — the
runner is at the desk with the stick in their hand.

An entry can be **created** from it, with the number that was just read already filled in:
the commonest unknown card is not a mistake, it is somebody who turned up and ran. Which
fields it asks for is the format's (`FormatDefinition.entryFields`).

## 3. What it was worth

The format's, and only the format's. `readouts::annotate` fills the finish screen's columns
by **matching each read to the answer the results computation produced** — never by reading
the card against the course a second time, which would be a second implementation of the race
free to disagree with the results table about the same run.

A format supplies `Reads` (where its entries live, which rounds exist) and a function
returning one round's results. The card-to-entry join, the states and the column priorities
are decided once, in `steel_formats/src/readouts.rs`.

The states a read can be in, beyond the ordinary statuses:

| | |
|---|---|
| `UNCLAIMED` | no entry holds this number — the row this whole screen exists for |
| `UNASSIGNED` | detached from everybody on purpose |
| `SUPERSEDED` | the same card was read into this round again later, and that read carries the result |
| `NO_ROUND` | filed under no round that produces a result |

**Every read that found its runner carries its legs**, which is what the slip's control area
is printed from: the course's controls as punched or missed (a dash), and the card's other
punches as extras (`+`). A card with no start punch is timed from the start time drawn; one
never drawn either lists its punches without times; one with no finish (a retirement) still
lists where it got to. An empty control area on a slip is therefore a fault, never a verdict.

**A hired card stops the desk.** A read whose runner's entry says the card is hired
(`Reads::hire`) and not yet returned carries `hired_card`, and every screen of the event asks
whoever is at the finish to take it back (`HiredCardDialog`, finish reads only — a card held at
the start box asks nothing). "Taken back" ticks the entry's *returned* field; filtering the
entries on it after the race lists the cards still out.

### A control that did not record

Two answers in a stage race, for two different failures.

| | For | Stored | Effect |
|---|---|---|---|
| **Accepted** | one runner the station missed, with proof — a pin punch on the map, a marshal | `control_credits`, `{stage}-{competitor}-{control}`, from the read's menu ("Accept a missing control…", `multiday/AcceptControls.tsx`) | not owed by them; still on their splits, marked `excused` |
| **Taken out** | a control that failed for everybody | the round's `void_controls` (Stages, "Controls taken out") | off every course of the round: the legs either side become one, a punch there is an extra, never a wrong control |

Both are read by `multiday::stage::score_read` and nowhere else.

### A round's corrections to the cards

Three lists on a round (`stages`), beside the controls taken out, read by `stage::PunchRules`
before the card is scored: **station clock corrections** (`31:-12` moves every punch at 31
twelve seconds earlier; `START` and `FINISH` name the units), **replacement controls**
(`31=131`: a punch at 131 counts as 31) and **neutralised legs** (`45-46`: the time from the
punch at 45 to the next at 46 comes off the result). The card's punches stay as read; only the
scoring sees the corrected ones.

### A start or finish given by hand

A free start whose runner missed the start unit, a finish not set up yet: the read's punch
views (the finish's dialog, the punch list, a run's details) take a start and a finish time
typed in (`HandPunches`). Kept as `added_punches` beside the card's punches, which stay as the
card said them; `steel_formats::readouts::as_run` puts them in place of the card's own for every
round, on the server and in the browser alike. Without one, a free start with no start punch is
`NOTIME`.

## At the start

The same reader does a second job earlier in the day. A device's reader is in one of two modes
(`api/stationMode`, per device, chosen at the top of the reader dialog and shown in the bar
when it is not the default):

| Mode | A card arriving |
|---|---|
| **Readout** (default) | is read out and stored as a read — everything above |
| **Start check** | ticks its runner off on the Start check screen, and nothing is stored as a read |

Start check exists only on an event with a start desk — its format shows the `start_check`
stage, which turning start times off hides (`useHasStartDesk`). Elsewhere the choice is not
offered, and a device left in start mode is put back to readout when such an event is opened.

At the start only the number matters, so the card is taken the moment it is **inserted**
rather than after its memory has been read. `api/startTicks` finds the runner — a card changed
at the start first, then registration's number — and marks them started for the round the
event is on (or its first day before anybody chose), merging onto whatever the start check
already holds, through the format's data API so a borrowed race queues it. **A card nobody holds**
asks whose it is, on whatever page is open (`CardAtStartDialog`) — the start's half of the
finish's question: an entered runner, offered nearest their start first, whose card becomes
this one (the entry and the start check's `new_card`/`old_card`, as "Change card" does), or a
new entry made with it and sent off at the next whole minute; either is ticked off as started,
in one operation. It is also kept on the start's list of strays (`start_strangers`,
`{stage}-{card}`), so "not now" leaves it there, for any device to answer later:
the warning button in the Start check toolbar opens that list, and a card that has since become
somebody's drops off it. The finish has the same button over its log for `UNCLAIMED` reads
(`formats/UnclaimedReads.tsx`). **A card of another lane's runner** — the device serves one start lane
(`start_lanes`, `formats/multiday/laneClasses.ts`) and their class is not in it — is not ticked
either: the same dialog asks whether to tick them here or change nothing. **A card a full minute after its runner's start** ticks them off and says how late, in a
warning: the drawn minute stands unless the start gives a new one (Late start). **A reader's
tick records its card** (`by_card`), so when the start moves that card to whoever really held
it ("Change card"), the tick it made on the card's registered owner is undone with it.
`formats/multiday/startDesk.ts` decides all of this, and `npm run check:start-desk` plays it. **A new start
time** ("Új rajtidő…" in any runner's menu) is the start check's minute without a tick: the runner
is listed, called, counted and swept at it, and timed from it. **A card before its runner is called** — their start minute (a late start's moved one first)
less the box's lead, the Start check screen's "Szólítás", on this device's clock and **on the
round's own date** (the stage's `date`; a stage stored before stages had dates is read as the
race date plus its day number less one; time of day alone where neither is known) — is not ticked. It opens a dialog on whatever page of the event is open (`EarlyArrivalDialog`): send
them back, which writes nothing, or let them in, ticked off now, at their own time or a new one
(stored as the start check's minute, as a late start is) and with a comment.
`formats/multiday/startClock.ts` is the one home of the call arithmetic, and the Start check
screen keeps the same clock: the called minute, "Calling now", the missed count, following the
clock and a late start's suggested time all measure from the round's midnight, the one clock
on it is the call clock — the time of day plus the lead, ticking — floating above the search
with it, and on another day the round's date in its place. The round prompt (`ChooseRoundOnCardRead`) does not ask in this mode. The screen's settings (the gear beside its search) hold the lead and,
off by default and per device, **DNS by the clock**: on the round's own day, a runner whose
minute (or late start's minute) has been **called** and gone by with nothing said is marked DNS
— the call clock's minute, the lead ahead of the start, because somebody not in the box when
their minute's beeps are over is the one the start marks — in one undoable operation per sweep.
It runs while the Start check screen is open on that device. Nothing else changes a start status on its own.

The invented station follows the mode: at the start it plays the queue — the next runner
already called and not yet ticked, a runner before their call, a card nobody holds, or the
start on its own **by the clock**, where a set share of those who come hold a stick that is
not theirs. Played, each runner with a card is given a fate a few
minutes before their call (`useStartQueue`, `InventedStartDock`): most step in during the
first part of their call, and set shares come early (sent back, they come again when
called), after their minute, or never — so a played start always ends with somebody for the
start check to mark absent. Runners already overdue when it is pressed come at once, a few
seconds apart. It stops when everybody who is coming has come.

## An invented card is read like a real one

At the finish, the invented station's `invent_readout` (a function declared `card_memory`)
answers with the card's **raw memory** as well as the run: `memory`, the SI5 image or the
blocks a station would hand over, made by `steel_si::card::encode_card` — the exact inverse of
the decoder, tested to read back as itself for every family a station reads. The page then reads
it through the same path as a card on its own cable: `readCardFrom` (the decoder asking for
blocks until it has the card), `readoutFromCard` — which for an SI5 places twelve-hour times by
when the card was read, taken as five seconds after the finish — and the station's own
`useSyncReadouts`, so the round gate, the page's copy, the outbox and the announcement that
prints the slip all run. The journal records `mode: "invented"` with `decode_ms` and
`store_ms`. A card no station reads (a tCard, a number in no range) has no memory and is posted
as before.

**Where cards are not tied to entries** (`cards_tied` off) a card says nobody's name, so the
invented station reads every run on one of **the cards that go round** — a list in its settings,
kept **on the event** (`demo_cards`, `PUT {EVENTS_PATH}/{id}/demo-cards`, timekeeper and up) so
every device and everybody rehearsing it draws from one list — the rest of its settings stay per
device. It reaches other screens with the next sync; each server keeps its own, so it is not
refused while a machine holds the race. Empty until somebody adds a number or presses *Make
up 5 cards* (numbers no entry holds). Each run is on one drawn at random; who has been read is
counted by runner, not by card, and `invent_readout` is told who it already made up a run for
(`exclude_competitors`), since those reads land assigned to nobody. Any entry may be drawn — such an event
often has no start list — and with nobody entered left, or nobody entered at all, the run is on
one of the round's courses by nobody in particular, for the desk to add whoever it was. All of
this only where cards are not tied; a tied event still stops when everybody has been read. With the list empty the
station says so rather than reading. The borrowed-card share is not offered there: every card is
one nobody registered.

**A card put together by hand** (a demo race, the readout list's Demo menu:
`formats/AddReadout.tsx` with `demo`). Started from a runner or a course and a kind of run —
`invent_readout` answers without storing anything, so asking is the preview — changed punch by
punch, and then read: `invent_readout` again with `exact` (that card, those punches), whose
answer carries the memory, through `readInventedCard` like any invented card. Outside a demo
the same form starts a hand-typed read from the course's controls, times left to be typed.
The invented station's floating controls raise the same form from any page of the race
(`formats/composeCard.ts`), and beside the clean and the wrong run they hold one menu of the
cards a finish meets less often: on a card they were never issued, retired, with no start
punch, empty, nobody's.

## The readout list, and a read's sheet

`formats/RoundReads.tsx`. Who it was and how it went come first (the format's columns, ahead
of the host's card number); the verdict is one mark (`ReadVerdict`), and a mispunch says which
controls are owed (`missing`, carried on the row by `readouts::annotate`). Opening a read — a
press on its card, the menu, the card number — raises **one sheet** (`RunDialog`): the verdict,
time and place, everything that can be done with the read (the row's own menu, as buttons),
the splits against the course and the card's punches. Above the list, who is still out and
which controls can come in are one line each until opened (`Strip`).

**A card read twice into a round, with different punches**, waits for somebody to say which
read counts (`UNDECIDED`): a counter beside the reads nobody claims opens each, and the read's
sheet says why it is waiting above the three answers.

**Two contactless cards on one arm** are one punching record (IOF 20.7): from a read's menu,
"a second card's punches" (`formats/MergeCards.tsx`) adds the controls the other card holds
and this read lacks as punches given by hand — one a control — gives the other read to the
same runner and sets it aside. Both cards stay as they were read.

## Still to fix: card times at noon and midnight

Found 2026-11-29, not fixed. Neither problem has happened at a race yet.

**The SI5 correction is wrong across midnight.** `onTheRaceClock` only ever chooses between
the two halves of the *same* day. A card read at 00:45 whose start was at 23:30 (stored as
11:30) keeps the start at 11:30. The finish stays 00:40, and the run comes out at −10:50, which
`wrapped` leaves negative because it only turns round gaps past twelve hours. It needs
"yesterday evening" as a candidate.

**It also depends on the reading device's clock and on reading soon.** It fails for a card
read twelve hours or more after the run (a forgotten card, a station's backup memory read the
next day), and when the device's clock is more than fifteen minutes out. The SI5 itself has no
AM/PM to help.

**The planned fix: place an SI5's times from the start**, from the runner's start or the zero time, in a window from two hours
before to ten after.
1. **The reference:** the runner's start time in a class with assigned starts; the round's zero
   time in a free-start class.
2. **The first time** goes in the twelve hours from two hours before that reference.
3. **The rest, in card order** (start, controls, finish): add twelve hours from any step
   backwards of **more than six hours**. A rule of "more than eleven" would miss a leg longer
   than an hour across noon: 11:00 → 12:30 reads 11:00 → 00:30, a step of −10:30. No leg lasts
   six hours, and an unsynchronised station clock is out by seconds, which stays the honest
   negative.
4. **Where:** in `steel_formats`, where a read is paired with its entry (`multiday/stage.rs`),
   because that is the first place the runner's start is known. The server and the page's
   local computing then cannot disagree. Reduce every SI5 time to its twelve-hour value first,
   so reads already corrected by the reading time come out the same. That also repairs the
   reads stored before `cd0df26`.
5. **Keep the reading-time correction**, with the midnight fix, for what is shown before a read
   is matched: the readout screen and the slip.

**Newer cards at a night race:** SI6, SI8 and later, and SIAC have a PM flag, so their times are
right across the day, but they carry no date. A run's duration across midnight is fine:
`elapsed_between` and `wrapped` turn a gap of more than twelve hours backwards round by a day.
**Not yet audited:** code that compares times of day directly rather than subtracting them.
Sorting reads by time, or checking a start punch against the scheduled start, would see 00:40
as before 23:30. SI8 and later also store each punch's day of the week (the DLL reads it from
the record's first byte), which steel ignores and which would settle midnight outright.

## Where the pieces are

| | |
|---|---|
| The shared reading of a read | `steel_formats/src/readouts.rs` |
| A format's half of it | `multiday/reads.rs` |
| Which round a read belongs to | `multiday::stage::readouts_for` |
| Stamping the round | `steel_event/src/replication.rs`, `record_readout` |
| Choosing the round | `components/ReadoutRouting.tsx`, `components/ChooseRoundOnCardRead.tsx` |
| Rounds that are rows | `StageSpec::rounds_from`, and `useReadoutRounds` |
| Saying whose run it is | `formats/AssignReads.tsx`, `helpers::whose` |
| The finish's card log | `formats/RoundReads.tsx` |
| Typing a read in by hand | `formats/AddReadout.tsx` |
| The reader at the start | `api/stationMode.ts`, `api/startTicks.ts`, `formats/multiday/startDesk.ts` |
| A race day, scenario by scenario | `steel_formats/tests/race_day.rs`, `steel_ui/scripts/check-start-desk.mjs` |
