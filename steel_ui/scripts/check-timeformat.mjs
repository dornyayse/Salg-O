#!/usr/bin/env node
/**
 * The date and time formatters, against the outputs they are supposed to produce.
 *
 * `makeTimeFormatter` is pure — a locale and three choices in, strings out — which is
 * exactly the shape that is worth pinning and exactly the shape a browser test would be
 * a silly way to check. The cases here are the ones that were wrong at some point while
 * this was written, plus the two that are easy to get wrong later: a clock forced to 12
 * hours in a language that does not say AM, and a race that crossed midnight.
 *
 * Run with `npm run check:timeformat`. No test framework on purpose: the same shape as
 * `check-sportident.mjs` and `smoke-plugin-ui.mjs`, which is how this repository checks
 * things that only need to be checked. Needs a node that strips TypeScript.
 */
import { parseClock, toStoredClock, typedClock } from "../src/lib/clockText.ts";
import { makeTimeFormatter } from "../src/lib/dateFormats.ts";

let failures = 0;
const check = (what, got, want) => {
  if (got !== want) {
    failures += 1;
    console.error(`FAIL ${what}\n  got  ${JSON.stringify(got)}\n  want ${JSON.stringify(want)}`);
  } else {
    console.log(`OK   ${what}`);
  }
};

const prefs = (over = {}) => ({
  clock: "auto",
  date: "auto",
  timestamps: "relative",
  ...over,
});

// 25 August 2026, 14:52:30 — a day and a month above twelve, so day-first and
// month-first cannot be confused with one another.
const sample = new Date(2026, 7, 25, 14, 52, 30);

// ---- the three date orders --------------------------------------------------

{
  const f = makeTimeFormatter("en", prefs({ date: "iso" }));
  check("iso date", f.date_(sample), "2026-08-25");
}
{
  const f = makeTimeFormatter("en", prefs({ date: "day-first" }));
  check("day-first date", f.date_(sample), "25/08/2026");
}
{
  const f = makeTimeFormatter("en", prefs({ date: "month-first" }));
  check("month-first date", f.date_(sample), "08/25/2026");
}
{
  // Following the language means the language decides, and two languages must differ or
  // the setting is not doing anything.
  const hu = makeTimeFormatter("hu", prefs()).date_(sample);
  const en = makeTimeFormatter("en", prefs()).date_(sample);
  check("following the language is not the same in two languages", hu !== en, true);
}

// ---- the clock ---------------------------------------------------------------

{
  const f = makeTimeFormatter("en", prefs({ clock: "24" }));
  check("24-hour clock", f.time(sample), "14:52");
}
{
  // The point of forcing it: an English page can be made to read 24-hour, and a
  // Hungarian one 12-hour, without changing the language.
  const f = makeTimeFormatter("hu", prefs({ clock: "12" }));
  // Hungarian writes de./du. rather than AM/PM, which is exactly why this goes through
  // Intl instead of being assembled from `h:mm` and a hard-coded "PM".
  check("12-hour in Hungarian says du., not PM", f.time(sample).includes("du."), true);
  check("...and does not say PM", f.time(sample).includes("PM"), false);
}

// ---- seconds past midnight ---------------------------------------------------

{
  const f = makeTimeFormatter("en", prefs({ clock: "24" }));
  check("a start time from seconds", f.clockSeconds(10 * 3600 + 10 * 60), "10:10:00");
  // A race that ran past midnight: the punch is recorded as seconds past the start of
  // the day it began, so the number can exceed a day and must wrap rather than read 25.
  check("a run past midnight wraps", f.clockSeconds(25 * 3600), "01:00:00");
  check("nothing is a dash, not a zero time", f.clockSeconds(null), "—");
  check("nonsense is a dash too", f.clockSeconds(Number.NaN), "—");
}
{
  const f = makeTimeFormatter("en", prefs({ clock: "24" }));
  check("a drawn start from minutes", f.clockMinutes(10 * 60 + 10), "10:10");
  check("no drawn start is a dash", f.clockMinutes(null), "—");
}

// ---- the two together ---------------------------------------------------------

{
  const f = makeTimeFormatter("en", prefs({ clock: "24", date: "iso" }));
  check("a full moment", f.dateTime(sample), "2026-08-25 14:52");
}

// ---- reading back what somebody typed ------------------------------------------
//
// The box a zero time is entered in cannot be `<input type="time">` — that edits in the
// browser's locale rather than the clock steel was asked for — so it is a text box, shown
// through the formatters above and read back through `parseClock`. **Every shape those
// formatters produce has to survive the round trip**, in both languages, or a time shown to
// somebody is a time they cannot re-enter.

const reads = (what, text, want) => check(what, parseClock(text), want);
const HALF_TWO_PM = 14 * 3600 + 30 * 60;

reads("a plain 24-hour time", "14:30", HALF_TWO_PM);
reads("with seconds", "14:30:15", HALF_TWO_PM + 15);
reads("a full stop, which is how a lot of people type it", "14.30", HALF_TWO_PM);
reads("english pm, spaced", "2:30 pm", HALF_TWO_PM);
reads("english pm, not spaced", "2:30pm", HALF_TWO_PM);
reads("english pm, with stops", "2:30 p.m.", HALF_TWO_PM);
reads("uppercase", "2:30 PM", HALF_TWO_PM);
// Hungarian puts the half of the day in front, which is the shape `clockSeconds` produces
// under a 12-hour choice and the one an English-only parser silently refuses.
reads("hungarian afternoon, in front", "du. 2:30", HALF_TWO_PM);
reads("hungarian afternoon, behind", "2:30 du.", HALF_TWO_PM);
reads("hungarian morning", "de. 9:05", 9 * 3600 + 5 * 60);
reads("no marker is taken as written, never guessed", "9:05", 9 * 3600 + 5 * 60);

// The two that are backwards from every other hour.
reads("twelve at night", "12:00 am", 0);
reads("twelve at noon", "12:00 pm", 12 * 3600);

// Refused rather than guessed: a zero time read wrongly times a whole round from the wrong
// hour, so the box keeps what was typed instead of storing something plausible.
reads("an hour that does not exist", "25:00", null);
reads("a minute that does not exist", "10:75", null);
reads("half a time", "10", null);
reads("words", "half ten", null);
reads("empty", "   ", null);
reads("a 12-hour marker on a 24-hour hour", "14:30 pm", null);
// `de` and `du` are words in their own right; only one standing alone beside the digits
// counts, or "monday 9:00" would be read as a morning by its last two letters.
reads("a marker that is really the end of a word", "kedd9:00", null);

check("what gets stored is the machine's shape", toStoredClock(HALF_TWO_PM), "14:30");
check("and keeps seconds only when there are any", toStoredClock(HALF_TWO_PM + 15), "14:30:15");
check("midnight", toStoredClock(0), "00:00");

// The round trip that matters: shown in the reader's clock, typed back, same time.
for (const [locale, clock] of [["hu", "24"], ["hu", "12"], ["en", "12"], ["en", "24"]]) {
  const f = makeTimeFormatter(locale, prefs({ clock }));
  for (const seconds of [0, 9 * 3600 + 5 * 60, 12 * 3600, HALF_TWO_PM, 23 * 3600 + 59 * 60]) {
    check(
      `${locale}/${clock}: ${f.clockSeconds(seconds)} reads back`,
      parseClock(f.clockSeconds(seconds)),
      seconds,
    );
  }
}

// ---- what the box will let somebody type ---------------------------------------
//
// The enforcement is in the typing rather than in a verdict afterwards: a box that takes
// anything and complains on the way out complains after somebody has stopped looking at it.
// So the cases here are "one more character has been typed; what is in the box now".

const types = (what, text, want) => check(what, typedClock(text, false), want);

types("one digit stands alone", "1", "1");
types("two make an hour, and the colon follows", "14", "14:");
types("then the minutes", "143", "14:3");
types("and the whole time", "1430", "14:30");
types("a fifth digit does not land", "14305", "14:30");
// Nobody's clock has a thirtieth hour, so the second digit is refused rather than accepted
// and complained about later.
types("an impossible hour keeps only what could still be one", "25", "2");
types("nor a 90th minute", "14:9", "14:");
types("a minute may start with 5", "1459", "14:59");
// A first digit that cannot be the first of two is an hour on its own, padded so the colon
// can follow immediately — otherwise 9 waits forever for a second digit that cannot come.
types("a lone late hour pads itself", "9", "09:");
types("midnight", "0", "0");
types("and its second digit", "00", "00:");
types("nothing is nothing", "", "");
types("letters never land", "1a4", "14:");

// Deleting always deletes, or backspace over the colon would put it straight back.
check("shortening is left alone", typedClock("14:", true), "14:");
check("and again", typedClock("14", true), "14");

process.exit(failures === 0 ? 0 : 1);
