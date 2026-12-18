/**
 * Reading a time of day that somebody typed.
 *
 * The other half of `dateFormats.ts`: that turns seconds into the reader's own clock, this
 * turns what they typed back into seconds. Both are needed because the box a zero time is
 * entered in **cannot be `<input type="time">`** — that renders and edits in the *browser's*
 * locale, which is not the clock steel was asked to use, and there is no property, attribute
 * or CSS that changes it. A reader who chose a 24-hour clock on an American laptop saw
 * `2:52 PM` in the one place they were typing a time.
 *
 * So the box is text, shown through `clockSeconds` and read back through here.
 *
 * **Generous in what it accepts, exact in what it refuses.** A zero time read wrongly times a
 * whole round from the wrong hour, so anything this cannot be sure of comes back `null` and
 * the caller keeps what was typed rather than storing a guess. What it accepts is every shape
 * the formatters here produce, in both languages, plus the ones a person types instead:
 *
 * ```text
 *   14:30      14.30      14:30:15        →  afternoon, exactly
 *   2:30 pm    2:30PM     2:30 p.m.       →  afternoon
 *   du. 2:30   2:30 du.                   →  afternoon, which is what Hungarian writes
 *   de. 9:05   9:05 am                    →  morning
 *   9:05                                  →  morning, as written; never guessed at
 * ```
 *
 * Pure and free of React so `scripts/check-timeformat.mjs` can hold it to those cases: two
 * implementations of one format drift silently, and this one drifts into somebody's start
 * times.
 */

/** Midnight-relative seconds for a time of day, or `null` when this is not one. */
export function parseClock(text: string): number | null {
  const trimmed = text.trim().toLowerCase();
  if (trimmed === "") return null;

  // The half-of-day marker, wherever it sits and however it is punctuated. Hungarian puts
  // it in front (`du. 2:30`), English behind (`2:30 pm`), and both are written with and
  // without full stops.
  let half: "am" | "pm" | null = null;
  let rest = trimmed;
  for (const [marker, which] of [
    ["de.", "am"],
    ["du.", "pm"],
    ["de", "am"],
    ["du", "pm"],
    ["a.m.", "am"],
    ["p.m.", "pm"],
    ["am", "am"],
    ["pm", "pm"],
  ] as const) {
    // **Bounded by anything that is not a letter**, which is what lets `2:30pm` work while
    // `delta 9:00` does not become a morning: the digits either side of a marker are a
    // boundary, the letters of a word are not. Whitespace alone was too strict — nobody
    // types the space — and no boundary at all reads the end of a word as a half of the day.
    const pattern = new RegExp(
      `(^|[^a-z])${marker.replace(/\./g, "\\.")}([^a-z]|$)`,
      "u",
    );
    if (pattern.test(rest)) {
      half = which;
      // The boundary characters are put back: one of them may be a digit of the time.
      rest = rest.replace(pattern, (_m, before, after) => `${before} ${after}`).trim();
      break;
    }
  }

  const match = /^(\d{1,2})[:.](\d{2})(?:[:.](\d{2}))?$/u.exec(rest);
  if (!match) return null;
  let hours = Number(match[1]);
  const minutes = Number(match[2]);
  const seconds = Number(match[3] ?? 0);
  if (minutes > 59 || seconds > 59) return null;

  if (half) {
    // Twelve is the awkward one in both directions: 12 am is midnight and 12 pm is noon.
    if (hours < 1 || hours > 12) return null;
    if (half === "am" && hours === 12) hours = 0;
    if (half === "pm" && hours !== 12) hours += 12;
  } else if (hours > 23) {
    return null;
  }

  return hours * 3600 + minutes * 60 + seconds;
}

/**
 * Seconds as `hh:mm`, or `hh:mm:ss` where there are seconds to keep.
 *
 * What gets **stored**, and deliberately not what gets shown: a stored time is read by a
 * format, an export and another machine, none of which have a language.
 */
export function toStoredClock(seconds: number): string {
  const day = 86_400;
  const within = ((Math.round(seconds) % day) + day) % day;
  const two = (n: number) => String(n).padStart(2, "0");
  const h = Math.floor(within / 3600);
  const m = Math.floor(within / 60) % 60;
  const s = within % 60;
  return s === 0 ? `${two(h)}:${two(m)}` : `${two(h)}:${two(m)}:${two(s)}`;
}

/**
 * What a time box should hold after somebody has typed one more character into it.
 *
 * **The enforcement is in the typing, not in a verdict afterwards.** A box that takes
 * anything and rejects it on the way out tells you what was wrong once it is too late to be
 * still looking at it; this one cannot be made to hold `25:9x` in the first place. Digits go
 * in, the colon puts itself in, and an hour or a minute that could not exist is simply not
 * accepted.
 *
 * Takes what is *in the box now* — already including the new character, which is what an
 * input's `value` gives you — and returns what should be there instead. Deleting is left
 * alone: shortening always shortens, or backspace over the colon would put it straight back.
 *
 * ```text
 *   "1"     → "1"        one digit, could still become 1x
 *   "14"    → "14:"      two digits are an hour; the colon follows on its own
 *   "9:"    → "09:"      a lone hour that cannot be the first of two is padded
 *   "143"   → "14:3"
 *   "1430"  → "14:30"
 *   "25"    → "2"        no hour is 25, so the 5 never lands
 *   "14:7"  → "14:7"     could still become 14:70? no — 7 can only start 0-5x
 *   "14:6"  → "14:"      no minute starts with 6
 * ```
 */
export function typedClock(text: string, shortening: boolean): string {
  if (shortening) return text;
  const digits = text.replace(/\D/gu, "").slice(0, 4);
  if (digits === "") return "";

  const first = Number(digits[0]);
  // A first digit above 2 can only be a one-digit hour — nobody's clock has a 30th hour — so
  // it becomes `0x:` rather than waiting for a second digit that can never be valid.
  if (digits.length === 1) return first > 2 ? `0${first}:` : digits;

  let hours = Number(digits.slice(0, 2));
  let rest = digits.slice(2);
  if (hours > 23) {
    // The second digit made an impossible hour. Keep the first, drop what would not fit.
    hours = first;
    rest = "";
    return `${first}`;
  }
  const hh = String(hours).padStart(2, "0");
  if (rest === "") return `${hh}:`;
  // A minute's first digit is 0-5; anything else could never be the start of one.
  if (Number(rest[0]) > 5) return `${hh}:`;
  return `${hh}:${rest}`;
}
