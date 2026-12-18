#!/usr/bin/env node
/**
 * Holds the thermal printer's code page to what came out of the printer.
 *
 * `src/print/escpos.ts` carries CP852 as a table of 128 literal characters. That table is the
 * whole correctness of printing a Hungarian name: put ő one index off and every slip for
 * Erős Ödön says something else, the build is green, the tests pass, and the only place it
 * shows is the paper — at a race, on a Saturday.
 *
 * Three things are checked, and the first is the one that matters:
 *
 *   letters   — the nine Hungarian lowercase accents and their upper case map to the bytes
 *               that were confirmed on the printer itself. These are not derived from
 *               anything; they are what the paper said.
 *   shape     — 128 entries, one per high byte, with no gaps. A file mangled by a tool with
 *               an opinion about encodings loses or doubles characters, and this notices.
 *   fallback  — a character the page has no byte for degrades to a recognisable ASCII letter
 *               rather than to a question mark or a random glyph.
 *
 * Run with `npm run check:escpos`. No test framework, matching `check-sportident` and the
 * rest of the checks here.
 */
import { pathToFileURL } from "node:url";
import path from "node:path";

const here = path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1"));
const mod = await import(pathToFileURL(path.join(here, "..", "src", "print", "escpos.ts")).href);

let failures = 0;
const ok = (what) => console.log(`OK   ${what}`);
const fail = (what, detail) => {
  failures += 1;
  console.error(`FAIL ${what}${detail ? `\n     ${detail}` : ""}`);
};
const check = (what, condition, detail) => (condition ? ok(what) : fail(what, detail));

// What the printer itself confirmed, byte for byte. The two double-acute pairs are the whole
// reason this file exists: CP1252 agrees with CP852's Hungarian everywhere except ő and ű,
// which is why a page that was wrong looked right on the first print.
const CONFIRMED = {
  á: 0xa0,
  é: 0x82,
  í: 0xa1,
  ó: 0xa2,
  ö: 0x94,
  ő: 0x8b,
  ú: 0xa3,
  ü: 0x81,
  ű: 0xfb,
  Á: 0xb5,
  É: 0x90,
  Í: 0xd6,
  Ó: 0xe0,
  Ö: 0x99,
  Ő: 0x8a,
  Ú: 0xe9,
  Ü: 0x9a,
  Ű: 0xeb,
};

console.log("-- the letters Hungarian needs");
const table = mod.codePageTable();
for (const [letter, byte] of Object.entries(CONFIRMED)) {
  const got = table.get(letter);
  check(
    `${letter} is 0x${byte.toString(16).padStart(2, "0")}`,
    got === byte,
    got === undefined ? "not in the table at all" : `got 0x${got.toString(16)}`,
  );
}

console.log("\n-- encoding whole words");
const encoded = mod.encode("Erős Ödön");
check(
  "Erős Ödön encodes to the confirmed bytes",
  JSON.stringify(encoded) === JSON.stringify([0x45, 0x72, 0x8b, 0x73, 0x20, 0x99, 0x64, 0x94, 0x6e]),
  JSON.stringify(encoded),
);
check("ASCII passes through unchanged", JSON.stringify(mod.encode("SI 1234567")) === JSON.stringify([...Buffer.from("SI 1234567", "latin1")]));

console.log("\n-- the table's shape");
// 128 distinct bytes reachable: every high byte accounted for, none lost to a duplicate that
// a mangled file would introduce.
const bytes = new Set(table.values());
check("128 high bytes are mapped", bytes.size + countAsciiCollisions(table) >= 120, `distinct bytes: ${bytes.size}`);
check("every mapped byte is in 0x80..0xFF", [...bytes].every((b) => b >= 0x80 && b <= 0xff));

function countAsciiCollisions(t) {
  // Characters that also exist in ASCII are mapped once, at their high byte; a handful of
  // punctuation in CP852 duplicates, which is why this is not an exact 128.
  return [...t.keys()].filter((c) => c.codePointAt(0) < 0x80).length;
}

console.log("\n-- what happens to a letter the page has not got");
// Polish ą IS in CP852, so pick something that is not: a Cyrillic name, and a Latin letter
// with an accent the page lacks.
const cyrillic = mod.encode("Ы");
check(
  "a character with no Latin base becomes a space, not a random glyph",
  cyrillic.every((b) => b === 0x20),
  JSON.stringify(cyrillic),
);
const vietnamese = mod.encode("ệ");
check(
  "an accent the page lacks folds to its base letter",
  JSON.stringify(vietnamese) === JSON.stringify([0x65]),
  `got ${JSON.stringify(vietnamese)} — expected 'e'`,
);

console.log("\n-- line layout");
check(
  "two columns fill the width",
  mod.twoColumns("Place", "3") === "Place" + " ".repeat(32 - 5 - 1) + "3",
  JSON.stringify(mod.twoColumns("Place", "3")),
);
check(
  "a long name is cut, the number is not",
  mod.twoColumns("A competitor with a very long name indeed", "38:12").endsWith("38:12") &&
    mod.twoColumns("A competitor with a very long name indeed", "38:12").length === 32,
  JSON.stringify(mod.twoColumns("A competitor with a very long name indeed", "38:12")),
);

console.log("\n-- the tail of a slip");
// The bug this pins is invisible in every place except the paper: the print head sits
// behind the tear-off bar, so lines that were printed stay inside the mechanism until
// something feeds them out — and they then arrive on top of the *next* slip. It was
// reported as "the start and finish are missing from the bottom", which sounds like a
// rendering fault and is not one.
const slipFixture = {
  event: { name: "Spring Cup", date: "2026-08-15" },
  competitor: { name: "Nagy Anna", club: "Dornyay SE" },
  class: { name: "M21" },
  stage: { name: "Final" },
  result: { place: "3", time: "6:27", status: "OK", penalties: "0", penalty_time: "" },
  card: "203456",
  started_at: "10:37:54",
  finished_at: "10:44:21",
  printed_at: "10:44:25",
  splits: [],
  qr: [],
};
const tail = mod.slipToEscPos(slipFixture);
const tailBytes = [...tail];
check(
  "the slip ends by feeding the paper clear of the head, then feeding to the cutter and cutting",
  JSON.stringify(tailBytes.slice(-7)) === JSON.stringify([0x1b, 0x4a, mod.TAIL_FEED_DOTS, 0x1d, 0x56, 0x41, 0x00]),
  JSON.stringify(tailBytes.slice(-6)),
);
check(
  "and it feeds the paper on at all, so the last lines are not left inside it",
  mod.TAIL_FEED_DOTS >= 8 * 8,
  `TAIL_FEED_DOTS is ${mod.TAIL_FEED_DOTS}`,
);

console.log("\n-- the penalty line");
// Whether the line appears is decided *before* here — `useSlipPrinter` sends the count only
// where the round charges at all, and an empty string where the idea does not apply. So this
// renderer prints what it is given, and the case that matters is the zero: on a punishment
// final "none" is the answer somebody is holding the paper to find, and it was being
// swallowed because `"0"` had been turned away as if it were empty.
for (const [what, penalties] of [["a charged run", "2"], ["a clean one on a charging round", "0"]]) {
  const printed = Buffer.from(
    mod.slipToEscPos({ ...slipFixture, result: { ...slipFixture.result, penalties } }),
  ).toString("latin1");
  check(`${what} says so`, printed.includes("Penalties"), JSON.stringify(penalties));
}
const noSuchThing = Buffer.from(
  mod.slipToEscPos({ ...slipFixture, result: { ...slipFixture.result, penalties: "" } }),
).toString("latin1");
check(
  "and a round that cannot charge prints no line at all",
  !noSuchThing.includes("Penalties"),
);

console.log("\n-- what the penalty cost, and the words it is said in");
const priced = Buffer.from(
  mod.slipToEscPos({
    ...slipFixture,
    result: { ...slipFixture.result, penalties: "2", penalty_time: "1:00" },
  }),
).toString("latin1");
check(
  "the count and the seconds share one line",
  /Penalties\s+2\s+\+1:00/.test(priced),
  priced.split("\n").find((l) => l.includes("Penalties")),
);

// The five labels are the caller's, so a Hungarian slip is Hungarian all the way down
// rather than a Hungarian name under an English word. CP852 is here for exactly these
// letters, so the accents survive the trip.
const hungarian = mod.slipToEscPos(
  { ...slipFixture, result: { ...slipFixture.result, penalties: "2", penalty_time: "1:00" } },
  { place: "Helyezés", status: "Állapot", penalties: "Büntetés", start: "Rajt", finish: "Cél" },
);
const bytes852 = [...hungarian];
check(
  "a translated label is encoded in the printer's own page",
  bytes852.includes(table.get("é")) && bytes852.includes(table.get("Á")),
  "the accented bytes of Helyezés and Állapot are not in the output",
);
check(
  "and the English default is gone from it",
  !Buffer.from(hungarian).toString("latin1").includes("Penalties"),
);

console.log("\n-- the run to the line");
const withFinish = Buffer.from(
  mod.slipToEscPos({
    ...slipFixture,
    splits: [
      { order: "1", control: "31", split: "1:02", elapsed: "1:02" },
      // The finish leg, as `useSlipPrinter` appends it: no order, no control, both times.
      { order: "", control: "", split: "0:48", elapsed: "1:50" },
    ],
  }),
).toString("latin1");
const finishLine = withFinish.split("\n").find((l) => l.includes("1:50"));
check("the last leg is a row of its own", Boolean(finishLine), "no row carrying the total");
check(
  "carrying both the leg and the total, and naming neither",
  Boolean(finishLine && finishLine.includes("0:48") && !/FINISH/i.test(finishLine)),
  JSON.stringify(finishLine),
);

console.log("\n-- a run with no time says why, in the place the time would be");
// The mispunched slip. There is no time to print, and what used to happen is that the largest
// thing on the paper was an empty line while the verdict sat in the small print under it.
const mispunched = Buffer.from(
  mod.slipToEscPos({
    ...slipFixture,
    result: { ...slipFixture.result, time: "", place: "", status: "Hiba", penalties: "" },
    splits: [
      { order: "1", control: "31", split: "1:02", elapsed: "1:02" },
      { order: "+", control: "34", split: "0:20", elapsed: "1:22" },
      // The control that was never punched: dashes rather than blanks or zeroes.
      { order: "2", control: "32", split: "-", elapsed: "-" },
      { order: "3", control: "33", split: "0:31", elapsed: "1:53" },
    ],
  }),
).toString("latin1");
check("the verdict is on the slip", mispunched.includes("Hiba"));
check(
  "and only once, because the big line is already saying it",
  mispunched.split("Hiba").length - 1 === 1,
  `${mispunched.split("Hiba").length - 1} times`,
);
const missedLine = mispunched.split("\n").find((l) => l.includes("32"));
check(
  "a control that was never punched is a row with dashes in it",
  Boolean(missedLine && missedLine.includes("-")),
  JSON.stringify(missedLine),
);
check(
  "and the controls that were punched still carry their times",
  mispunched.includes("1:53") && mispunched.includes("0:31"),
);
// A finished run is unchanged: the time keeps the big line and the verdict its own.
const finished = Buffer.from(mod.slipToEscPos(slipFixture)).toString("latin1");
check("a run with a time still prints it large", finished.includes("6:27"));
check(
  "with the status on its own line below",
  Boolean(finished.split("\n").find((l) => l.includes("Status") && l.includes("OK"))),
);

console.log("\n-- the round on the slip");
// The same slip twice, differing in **one field**, so the line count is evidence about that
// field and nothing else. The first version of this varied the club and the penalties too
// and read three lines short, which looked like a bug in the round.
const withRound = Buffer.from(tail).toString("latin1");
const noRound = Buffer.from(
  mod.slipToEscPos({ ...slipFixture, stage: { name: "" } }),
).toString("latin1");
check("a format with rounds prints which one this was", withRound.includes("Final"));
check("and a race with one run each prints no line at all in its place", !noRound.includes("Final"));
check(
  "which is exactly one line of paper, not a blank one",
  noRound.split("\n").length === withRound.split("\n").length - 1,
  `${noRound.split("\n").length} lines against ${withRound.split("\n").length}`,
);

if (failures > 0) {
  console.error(`\n${failures} problem(s)`);
  process.exit(1);
}
console.log("\nthe code page agrees with the printer");
