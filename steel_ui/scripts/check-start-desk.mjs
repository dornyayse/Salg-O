#!/usr/bin/env node
/**
 * A morning at the start box, played through `decideTick`: what a card held to the reader
 * means for somebody on time, early, late, holding another runner's stick, holding a stick
 * nobody entered, or moved to another minute. The results side of the same scenarios is
 * `steel_formats/tests/race_day.rs`.
 *
 * Run with `npm run check:start-desk`. Same shape as `check-timeformat.mjs`.
 */
import { decideTick, holderAtStart, tickDoc, tickedByCard } from "../src/formats/multiday/startDesk.ts";

let failures = 0;
const check = (what, got, want) => {
  const g = JSON.stringify(got);
  const w = JSON.stringify(want);
  if (g !== w) {
    failures += 1;
    console.error(`FAIL ${what}\n  got  ${g}\n  want ${w}`);
  } else {
    console.log(`OK   ${what}`);
  }
};

const ZERO = 10 * 3600;
const at = (h, m, s = 0) => h * 3600 + m * 60 + s;
const entries = [
  { id: "anna", name: "Anna", si_card: "1001" },
  { id: "bela", name: "Béla", si_card: 1002 },
  { id: "cili", name: "Cili", si_card: "1003" },
  { id: "free", name: "Free", si_card: "1009" },
];
// Drawn 10:00, 10:02, 10:04; "free" runs a free-start class and has no minute.
const startsAt = new Map([
  ["anna", ZERO],
  ["bela", ZERO + 2 * 60],
  ["cili", ZERO + 4 * 60],
]);
const tick = (card, now, checks = [], times = startsAt) =>
  decideTick({ card, stageId: "s1", checks, entries, startsAt: times, now, leadMinutes: 3 });
const kind = (d) => ({ kind: d.kind, who: d.entry?.id, lateBy: d.lateBy });

// ---- on time ----------------------------------------------------------------------------
check("on time: ticked, not late", kind(tick("1002", at(10, 1, 30))), { kind: "started", who: "bela", lateBy: 0 });
check("on their minute: not late", kind(tick("1002", at(10, 2, 59))), { kind: "started", who: "bela", lateBy: 0 });
check("a number stored as a number is found", kind(tick(" 1002 ", at(10, 2))), { kind: "started", who: "bela", lateBy: 0 });
check(
  "already ticked: said so, nothing new",
  tick("1001", at(10, 0), [{ id: "s1-anna", stage_id: "s1", competitor_id: "anna", status: "started" }]).kind,
  "already",
);

// ---- early ------------------------------------------------------------------------------
const early = tick("1003", at(10, 0, 59));
check("before the call (10:01 for 10:04): early", early.kind, "early");
check("early: says when they are called", [early.startsAt, early.calledAt], [ZERO + 240, ZERO + 60]);
check("at the call: ticked", tick("1003", at(10, 1)).kind, "started");
check("a free start is never early", kind(tick("1009", at(9, 0))), { kind: "started", who: "free", lateBy: 0 });

// ---- late -------------------------------------------------------------------------------
check("a full minute past: late by one", kind(tick("1001", at(10, 1))), { kind: "started", who: "anna", lateBy: 1 });
check("seven minutes past: late by seven", tick("1002", at(10, 9, 30)).lateBy, 7);
check("a free start is never late", tick("1009", at(15, 0)).lateBy, 0);

// ---- a different start time, accepted -----------------------------------------------------
// The start moved Anna to 10:20 (a start check's minute, which `startTimes` puts first).
const moved = new Map(startsAt).set("anna", ZERO + 20 * 60);
check("moved to 10:20, held at 10:05: early", tick("1001", at(10, 5), [], moved).kind, "early");
check("moved to 10:20, held at 10:18: on time", kind(tick("1001", at(10, 18), [], moved)), { kind: "started", who: "anna", lateBy: 0 });
check(
  "a DNS who turns up is ticked off after all",
  tick("1003", at(10, 4), [{ id: "s1-cili", stage_id: "s1", competitor_id: "cili", status: "dns" }]).kind,
  "started",
);

// ---- unknown card -----------------------------------------------------------------------
check("a card nobody holds: asked about", tick("7777", at(10, 0)).kind, "unknown");
check("a blank card is nobody's", tick("", at(10, 0)).kind, "unknown");

// ---- somebody else's card ---------------------------------------------------------------
// Béla held Anna's 1001: the reader ticks Anna, the notice names her, and the start moves
// the card to Béla ("Change card"). Anna's tick came from that card, so it is undone.
const misTick = tickDoc(undefined, "s1", "anna", "1001", "2026-11-21T09:00:00Z");
check("a reader's tick records its card", misTick.by_card, "1001");
check("moving that card undoes the tick it made", tickedByCard(misTick, "1001"), true);
check("moving another card does not", tickedByCard(misTick, "1002"), false);
check("a tick by hand is never undone by a card", tickedByCard({ status: "started" }, "1001"), false);
check("a DNS is not a tick", tickedByCard({ status: "dns", by_card: "1001" }, "1001"), false);
// After the change: 1001 is Béla's on the start check, whatever registration still says.
const afterChange = [{ id: "s1-bela", stage_id: "s1", competitor_id: "bela", new_card: "1001", status: "started" }];
check("a card changed at the start is that runner's", holderAtStart("1001", "s1", afterChange, entries)?.id, "bela");
check("only in that round", holderAtStart("1001", "s2", afterChange, entries)?.id, "anna");

// One stick, a child each day: the holder is whoever runs the round.
const siblings = [
  { id: "saturday", name: "Csaba", si_card: "2000", stage_ids: ["s1"] },
  { id: "sunday", name: "Dóra", si_card: "2000", stage_ids: ["s2"] },
];
check("a lent stick on day one is day one's runner", holderAtStart("2000", "s1", [], siblings)?.id, "saturday");
check("and on day two, day two's", holderAtStart("2000", "s2", [], siblings)?.id, "sunday");
check("held again: already started", tick("1001", at(10, 2), afterChange).kind, "already");

// ---- what a tick keeps ------------------------------------------------------------------
const kept = tickDoc(
  { id: "s1-cili", stage_id: "s1", competitor_id: "cili", status: "dns", comment: "phoned", start_minute: 9 },
  "s1",
  "cili",
  "1003",
  "2026-11-21T09:09:00Z",
);
check("a tick keeps a comment and a moved minute", [kept.status, kept.comment, kept.start_minute], ["started", "phoned", 9]);

if (failures > 0) {
  console.error(`\n${failures} failed`);
  process.exit(1);
}
console.log("\nall passed");
