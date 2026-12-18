/**
 * A finish slip as bytes a 58mm thermal printer understands.
 *
 * Beside the HTML template rather than through it: `printSlip.ts` renders an administrator's
 * template into a hidden frame and asks the browser to print, which is right for A4 and cannot
 * work here for two separate reasons — the Android WebView does not implement `window.print()`
 * at all (it returns cleanly and does nothing), and a thermal printer is not a page device but
 * 32 characters of monospace and a paper cut. So a thermal slip is its own rendering of the same
 * [`SlipData`], which was already fields rather than markup.
 *
 * **The code page was measured, not looked up.** ESC/POS printers hold one single-byte code page
 * at a time (`ESC t n`), and which page each `n` selects is firmware's business, not the
 * standard's. The published tables for this family say 16 is CP1252 and 30 is CP1250; on the
 * MINI58 this was written against, **18 is CP852**, which is the one that is right for
 * Hungarian. Two candidates looked correct on paper because CP1250 and CP1252 differ on only two
 * Hungarian letters — `0xF5` is ő against õ, `0xFB` is ű against û — which at normal size on a
 * till roll are the same glyph. Set double height they are obviously different: 16 is CP1252,
 * and a slip for Erős Ödön would have come out Erõs Ödön.
 *
 * **The table below came from Windows**, not from memory: CP852 is a DOS page no browser has, so
 * unlike a `windows-*` page it cannot come from `TextDecoder`. Generated from
 * `[System.Text.Encoding]::GetEncoding(852)` and cross-checked against the bytes that had
 * already printed correctly. Typing 128 entries by hand is 128 chances to put ő one index off,
 * invisible everywhere except the paper.
 */

import { profileForChosenPrinter } from "./printerProfileMatch.ts";
import type { SlipData } from "./render";

/** Characters across one line in font A on 58mm paper. */
export const COLUMNS = 32;

const ESC = 0x1b;
const GS = 0x1d;
const LF = 0x0a;

/**
 * `ESC t n` for CP852 on this printer.
 *
 * Not what the published table for this command says. See the module header: this number
 * came off the paper, twice.
 */
export const CODE_PAGE_CP852 = 18;

const CODE_PAGE_KEY = "steel.escposCodePage";

/**
 * The `ESC t` number that selects CP852 on **this device's** printer. Each printer's firmware
 * numbers its code pages its own way: 18 is the MINI58's, and on another printer 18 can be
 * a page without the Hungarian letters, which then print as nothing or as something else.
 * Chosen from the code-page test slip ([`codePageTest`]) and kept per device, since the
 * printer belongs to the device rather than the race; with nothing chosen, the deployment's
 * printer list for this printer's name (`printerProfileMatch.ts`), then 18.
 */
export function chosenCodePage(): number {
  return storedCodePage() ?? profileForChosenPrinter()?.code_page ?? CODE_PAGE_CP852;
}

/** The number chosen on this device, or `null` when it follows the printer list. */
export function storedCodePage(): number | null {
  try {
    const raw = localStorage.getItem(CODE_PAGE_KEY);
    const stored = Number(raw);
    if (raw !== null && Number.isInteger(stored) && stored >= 0 && stored < 256) return stored;
  } catch {
    // No storage: the default.
  }
  return null;
}

export function setChosenCodePage(n: number | null) {
  try {
    if (n === null) localStorage.removeItem(CODE_PAGE_KEY);
    else localStorage.setItem(CODE_PAGE_KEY, String(n));
  } catch {
    // Not remembered; the slip still prints with the default.
  }
}

/** The page numbers the test slip tries: every one a common firmware might use for CP852. */
export const CODE_PAGE_CANDIDATES = Array.from({ length: 60 }, (_, i) => i);

/**
 * CP852, bytes `0x80`–`0xFF`, sixteen per row so a byte can be found by counting.
 *
 * Literal characters, which are readable and are also the thing most easily corrupted by any
 * tool with an opinion about file encodings — and corrupting them would move a letter to the
 * wrong byte, which shows up on paper and nowhere else. That is what
 * `scripts/check-escpos.mjs` is for: it holds this table to the letters Hungarian needs and to
 * its shape, so a mangled file fails a check rather than a race.
 */
const CP852_HIGH =
  // 0x80
  "ÇüéâäůćçłëŐőîŹÄĆ" +
  // 0x90
  "ÉĹĺôöĽľŚśÖÜŤťŁ×č" +
  // 0xA0
  "áíóúĄąŽžĘę¬źČş«»" +
  // 0xB0
  "░▒▓│┤ÁÂĚŞ╣║╗╝Żż┐" +
  // 0xC0
  "└┴┬├─┼Ăă╚╔╩╦╠═╬¤" +
  // 0xD0
  "đĐĎËďŇÍÎě┘┌█▄ŢŮ▀" +
  // 0xE0
  "ÓßÔŃńňŠšŔÚŕŰýÝţ´" +
  // 0xF0
  "­˝˛ˇ˘§÷¸°¨˙űŘř■ ";

/**
 * The other Hungarian-capable pages a printer may carry instead of CP852, generated from Python's
 * codec tables rather than typed. `\uFFFD` marks a byte with no printable character.
 */
const CP1250_HIGH =
  "€\uFFFD‚\uFFFD„…†‡\uFFFD‰Š‹ŚŤŽŹ" +
  "\uFFFD‘’“”•–—\uFFFD™š›śťžź" +
  "\uFFFDˇ˘Ł¤Ą¦§¨©Ş«¬\uFFFD®Ż" +
  "°±˛ł´µ¶·¸ąş»Ľ˝ľż" +
  "ŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎ" +
  "ĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢß" +
  "ŕáâăäĺćçčéęëěíîď" +
  "đńňóôőö÷řůúűüýţ˙";

const ISO8859_2_HIGH =
  "\uFFFD".repeat(32) +
  "\uFFFDĄ˘Ł¤ĽŚ§¨ŠŞŤŹ\uFFFDŽŻ" +
  "°ą˛ł´ľśˇ¸šşťź˝žż" +
  "ŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎ" +
  "ĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢß" +
  "ŕáâăäĺćçčéęëěíîď" +
  "đńňóôőö÷řůúűüýţ˙";

/** Western European: á é í ó ö ú ü, but no ő or ű — those print as ö and ü. */
const CP850_HIGH =
  "ÇüéâäàåçêëèïîìÄÅ" +
  "ÉæÆôöòûùÿÖÜø£Ø×ƒ" +
  "áíóúñÑªº¿®¬½¼¡«»" +
  "░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐" +
  "└┴┬├─┼ãÃ╚╔╩╦╠═╬¤" +
  "ðÐÊËÈıÍÎÏ┘┌█▄¦Ì▀" +
  "ÓßÔÒõÕµþÞÚÛÙýÝ¯´" +
  "\uFFFD±‗¾¶§÷¸°¨·¹³²■\uFFFD";

/** The encodings a slip can be written in, and the letter the test slip names each by. */
export const ENCODINGS = [
  { id: "cp852", letter: "a", label: "CP852" },
  { id: "cp1250", letter: "b", label: "Windows-1250" },
  { id: "iso8859-2", letter: "c", label: "ISO-8859-2" },
  { id: "cp850", letter: "d", label: "CP850 (ő→ö, ű→ü)" },
  // A printer that takes its text as UTF-8 — some Chinese 58 mm models — and then swallows the
  // rest of a line after a byte that is not valid UTF-8. No code page applies.
  { id: "utf8", letter: "e", label: "UTF-8" },
] as const;
export type Encoding = (typeof ENCODINGS)[number]["id"];

const HIGH: Record<Encoding, string> = {
  cp852: CP852_HIGH,
  cp1250: CP1250_HIGH,
  "iso8859-2": ISO8859_2_HIGH,
  cp850: CP850_HIGH,
  // No single-byte table: `encodeAs` writes UTF-8 itself.
  utf8: "",
};

const ENCODING_KEY = "steel.escposEncoding";

/** The encoding this device's printer is written in, chosen with the code page. */
export function chosenEncoding(): Encoding {
  return storedEncoding() ?? listedEncoding() ?? "cp852";
}

/** The encoding chosen on this device, or `null` when it follows the printer list. */
export function storedEncoding(): Encoding | null {
  try {
    const stored = localStorage.getItem(ENCODING_KEY);
    if (stored && stored in HIGH) return stored as Encoding;
  } catch {
    // No storage: the default.
  }
  return null;
}

/** What the deployment's printer list says for the chosen printer, if anything. */
export function listedEncoding(): Encoding | null {
  const listed = profileForChosenPrinter()?.encoding;
  return listed && listed in HIGH ? (listed as Encoding) : null;
}

export function setChosenEncoding(encoding: Encoding | null) {
  try {
    if (encoding === null) localStorage.removeItem(ENCODING_KEY);
    else localStorage.setItem(ENCODING_KEY, encoding);
  } catch {
    // Not remembered; the slip still prints with the default.
  }
}

/** Letters a page lacks, printed as the nearest it has: ő and ű on a Western page. */
const NEAREST: Partial<Record<Encoding, Record<string, string>>> = {
  cp850: { ő: "ö", Ő: "Ö", ű: "ü", Ű: "Ü" },
};

/**
 * Character → byte, from one of the tables above.
 *
 * First writing wins, so a character that appears twice in the page keeps its lower byte.
 */
function buildTable(high: string): Map<string, number> {
  const map = new Map<string, number>();
  for (let i = 0; i < high.length; i += 1) {
    const ch = high[i];
    if (ch !== "\uFFFD" && !map.has(ch)) map.set(ch, 0x80 + i);
  }
  return map;
}

const tables = new Map<Encoding, Map<string, number>>();

/** An encoding's table — the chosen one unless asked — for the encoder, the demo printer and the check. */
export function codePageTable(encoding: Encoding = chosenEncoding()): Map<string, number> {
  let table = tables.get(encoding);
  if (!table) {
    table = buildTable(HIGH[encoding]);
    tables.set(encoding, table);
  }
  return table;
}

/**
 * What to print when the page has no byte for a character.
 *
 * Accents are stripped rather than replaced with a question mark: a name printed `Eros`
 * is a name somebody recognises, and `Er?s` is a fault report. Anything with no Latin base
 * at all — a Cyrillic or CJK name — becomes a space rather than a random glyph, because a
 * byte the printer maps to something else entirely is worse than a gap.
 *
 * `NFD` then dropping combining marks is the same folding `steel_event::slugify` does for
 * URLs, and for the same reason: one rule beats a table of national preferences.
 */
function fallback(ch: string): number[] {
  const bare = ch.normalize("NFD").replace(/\p{M}+/gu, "");
  const out: number[] = [];
  for (const c of bare) {
    const code = c.codePointAt(0) ?? 0;
    out.push(code >= 0x20 && code <= 0x7e ? code : 0x20);
  }
  // A character that folded away entirely still occupies its column, so a line that was
  // padded to 32 stays 32.
  return out.length > 0 ? out : [0x20];
}

/**
 * What every slip ends with after its feed: the cut — or nothing, for a printer the printer
 * list says has no cutter, which would take the cut as a further feed to where a cutter would
 * be. A printer the list does not name keeps the cut it always had.
 */
export function endOfSlip(): number[] {
  return profileForChosenPrinter()?.cutter === false ? [] : [...CMD.cut];
}

/**
 * What every slip starts with: reset, this printer's code page, left.
 *
 * A printer on the defaults (CP852 at 18, nobody chose otherwise and the printer list does not
 * name it) gets **exactly the bytes it always got**, so a printer that worked is not handed a
 * command it was never tried with. Only one set up otherwise — a PT-210 on UTF-8, a page found
 * by the code-page test — is also taken out of Chinese mode (`FS .`).
 */
export function startOfSlip(): number[] {
  const encoding = chosenEncoding();
  const page = chosenCodePage();
  const onDefaults = encoding === "cp852" && page === CODE_PAGE_CP852;
  // A UTF-8 printer takes no code page.
  const select = encoding === "utf8" ? [] : CMD.codePage(page);
  return [...CMD.init, ...(onDefaults ? [] : CMD.noKanji), ...select, ...CMD.left];
}

/**
 * The code-page test: one line per candidate page number, each switching to that page and
 * printing the Hungarian letters in each encoding — `18 a:áéőű b:áéőű c:áéőű d:áéöü`. The
 * group that comes out right names the number and the encoding to choose.
 */
export function codePageTest(): Uint8Array {
  const out: number[] = [...CMD.init, ...CMD.noKanji, ...CMD.left];
  const ascii = (text: string) => encodeAs(text, "cp852");
  const line = (bytes: number[]) => out.push(...bytes, LF);
  out.push(...CMD.codePage(0));
  line(ascii("Code page test / Kodlap-teszt"));
  line(ascii("Choose the line that reads"));
  line(ascii("aeou = áéőű (d: aeoo = áéöü)"));
  for (const e of ENCODINGS) line(ascii(`${e.letter} = ${e.label}`));
  line(ascii("(b, c: same for Hungarian)"));
  out.push(LF);
  // UTF-8 first: no code page applies, and on a printer that swallows the rest of a line after
  // an invalid byte, nothing before it can be lost.
  line([...ascii("e: "), ...encodeAs("áéőű ÁÉŐŰ", "utf8")]);
  out.push(LF);
  // Then each number, one encoding per line in the small font, so a line one encoding spoils
  // cannot hide another.
  out.push(...CMD.small);
  for (const n of CODE_PAGE_CANDIDATES) {
    out.push(...CMD.codePage(n));
    for (const e of ENCODINGS) {
      if (e.id === "iso8859-2" || e.id === "utf8") continue;
      line([
        ...ascii(`${String(n).padStart(2)} ${e.letter}: `),
        ...encodeAs(e.id === "cp850" ? "áéöü ÁÉÖÜ" : "áéőű ÁÉŐŰ", e.id),
      ]);
    }
  }
  out.push(...CMD.normal, ...CMD.codePage(chosenCodePage()), ...CMD.feed(4), ...endOfSlip());
  return Uint8Array.from(out);
}

/** Encode text for the printer's current code page. */
export function encode(text: string): number[] {
  return encodeAs(text, chosenEncoding());
}

/** Encode text in one encoding, whatever is chosen — the test slip's groups. */
export function encodeAs(text: string, encoding: Encoding): number[] {
  if (encoding === "utf8") {
    // Control characters and the like stay out, as on every other page.
    const clean = Array.from(text, (c) => {
      const code = c.codePointAt(0) ?? 0;
      return code < 0x20 || code === 0x7f ? " " : c;
    }).join("");
    return Array.from(new TextEncoder().encode(clean));
  }
  const table = codePageTable(encoding);
  const nearest = NEAREST[encoding] ?? {};
  const out: number[] = [];
  for (const original of text) {
    const ch = nearest[original] ?? original;
    const code = ch.codePointAt(0) ?? 0;
    if (code >= 0x20 && code <= 0x7e) {
      out.push(code);
      continue;
    }
    const mapped = table.get(ch);
    if (mapped !== undefined) {
      out.push(mapped);
      continue;
    }
    out.push(...fallback(ch));
  }
  return out;
}

/**
 * One line with something at each end — "Time" and "38:12" — filled to the column width.
 *
 * Truncates the left side rather than the right when they will not both fit: the right is a
 * number and half a number is a wrong number, while half a name is still recognisable.
 */
export function twoColumns(left: string, right: string, width = COLUMNS): string {
  const room = Math.max(0, width - right.length - 1);
  const cut = left.length > room ? left.slice(0, room) : left;
  return cut + " ".repeat(Math.max(1, width - cut.length - right.length)) + right;
}

/** The commands this uses, named so a reader does not have to know the byte. */
export const CMD = {
  init: [ESC, 0x40],
  codePage: (n: number) => [ESC, 0x74, n],
  left: [ESC, 0x61, 0x00],
  centre: [ESC, 0x61, 0x01],
  normal: [ESC, 0x21, 0x00],
  /** Double width and height — for the one thing somebody reads from arm's length. */
  large: [ESC, 0x21, 0x30],
  /** Font B: smaller, for the code-page test's many lines. */
  small: [ESC, 0x21, 0x01],
  /**
   * `FS .` — leave Chinese double-byte mode. A printer sold for that market can start in it,
   * and then every byte above 0x7F is half of a Chinese character: the accented letters vanish.
   * A printer without the mode ignores it.
   */
  noKanji: [0x1c, 0x2e],
  bold: [ESC, 0x45, 0x01],
  notBold: [ESC, 0x45, 0x00],
  /** `ESC d n` — print what is buffered and feed n lines in one command. */
  feed: (n: number) => [ESC, 0x64, n],
  /** `ESC J n` — print what is buffered and feed exactly n dots (n/203 inch), up to 255. */
  feedDots: (n: number) => [ESC, 0x4a, Math.max(0, Math.min(255, Math.round(n)))],
  /**
   * `GS V 65 0` — feed to **this printer's own cutting position**, then a full cut. Not a plain
   * cut (`GS V 0`), which cuts wherever the paper is: on a printer whose cutter is further from
   * the head than the feed before it — a TM-T20 on 80 mm — that cut through the last lines.
   * Ignored by a printer with no cutter.
   */
  cut: [GS, 0x56, 0x41, 0x00],
} as const;

/**
 * Paper fed after the last line printed, in printer dots (8 a millimetre at 203 dpi), so the
 * whole slip clears the mechanism before the cut.
 *
 * **The print head is not at the edge of the paper.** On this class of 58 mm printer it sits
 * roughly 12–15 mm behind the tear-off bar, so the last lines printed are still inside the
 * machine and only appear when something later pushes them out. Too little feed and they
 * arrive on top of the *next* slip — which is what three lines did: the start, the finish and
 * the printed-at time were missing from the bottom, and came out on the next runner's slip.
 *
 * **A distance, not a count of lines.** Six lines (`ESC d 6`) fed at whatever line spacing was
 * left set: 24 dots after the QR code that ends the default slip, so 18 mm. At the printer, that
 * left visibly too much blank roll, and 8 mm — a centimetre less, fed exactly (`ESC J`) — is
 * what was asked for. If the last lines start arriving on the next slip again, this is too short.
 *
 * On a printer **with a cutter** this is the margin below the last line, not the whole feed:
 * the cut ([`CMD.cut`]) then feeds on to wherever that model's cutter is.
 */
export const TAIL_FEED_DOTS = 8 * 8;

/**
 * The words on a slip, in the reader's language.
 *
 * The slip had five English words baked into it, on a printer whose code page was chosen
 * for Hungarian — `CP852` is here precisely so *Erős Ödön* comes out right, and then the
 * line above his name said "Place". They are passed in rather than looked up here because
 * this module is deliberately free of React and of the message catalogue: it turns a
 * structure into bytes, and it is called from a check script that has neither.
 *
 * English by default, so the defaults are also the fallback for a caller that has no intl
 * to hand.
 */
export interface SlipLabels {
  place: string;
  status: string;
  penalties: string;
  start: string;
  finish: string;
}

const IN_ENGLISH: SlipLabels = {
  place: "Place",
  status: "Status",
  penalties: "Penalties",
  start: "Start",
  finish: "Finish",
};

/**
 * A finish slip, as bytes.
 *
 * The layout is deliberately plain and fixed: a slip is read once, standing up, by somebody
 * who wants their time and their splits. The place and the time are the only things set
 * large, because everything set large is nothing set large.
 */
/** Words onto lines of at most `width` characters; a word longer than a line is cut. */
function wrapWords(text: string, width: number): string[] {
  const lines: string[] = [];
  let current = "";
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const next = current ? `${current} ${word}` : word;
    if (next.length <= width) current = next;
    else {
      if (current) lines.push(current);
      current = word.slice(0, width);
    }
  }
  if (current) lines.push(current);
  return lines;
}

export function slipToEscPos(data: SlipData, labels: SlipLabels = IN_ENGLISH): Uint8Array {
  const out: number[] = [];
  const line = (text = "") => out.push(...encode(text), LF);
  const rule = () => line("-".repeat(COLUMNS));

  out.push(...startOfSlip());

  out.push(...CMD.centre, ...CMD.bold);
  line(data.event.name);
  out.push(...CMD.notBold);
  line(data.event.date);
  // Which run of the day this was. A mikrosprint runner ends up holding two slips carrying
  // the same event, the same class and the same card number, and this is the only line that
  // tells them apart at a glance — so it is bold, and it is up here with the event's own
  // identity rather than buried among the numbers. Absent where a race has one run each.
  if (data.stage.name) {
    out.push(...CMD.bold);
    line(data.stage.name);
    out.push(...CMD.notBold);
  }
  out.push(...CMD.left);
  rule();

  out.push(...CMD.bold);
  line(data.competitor.name);
  out.push(...CMD.notBold);
  if (data.competitor.club) line(data.competitor.club);
  line(twoColumns(data.class.name, `#${data.card}`));
  rule();

  // The two numbers the slip is for — or, on a run that has none, the reason.
  //
  // **A mispunch printed a blank line here.** The largest thing on the paper was nothing at
  // all, and the verdict was a word in the small print below it, which is the wrong way round
  // for the one runner who has to be told something they did not expect. So where there is no
  // time the status takes the big line, and the line that would repeat it is dropped: two
  // "Hiba"s a centimetre apart say no more than one.
  const headline = data.result.time || data.result.status;
  out.push(...CMD.centre, ...CMD.large);
  line(headline);
  out.push(...CMD.normal, ...CMD.left);
  line(twoColumns(labels.place, data.result.place));
  if (data.result.status && data.result.status !== headline) {
    line(twoColumns(labels.status, data.result.status));
  }
  // Only where the round charges at all — `useSlipPrinter` decides that from what the format
  // said, and sends an empty string where the idea does not apply. **A zero is printed**: on
  // a punishment final "none" is the answer somebody is holding the paper to find, while on
  // a qualification the line would name a thing that does not exist there.
  if (data.result.penalties) {
    // The count and what it cost, together: "2" alone says what they did and not what it
    // did to them, and the seconds are the half a runner argues about.
    const cost = data.result.penalty_time ? `+${data.result.penalty_time}` : "";
    line(twoColumns(labels.penalties, `${data.result.penalties}${cost ? `  ${cost}` : ""}`));
  }
  // A SIAC with a low battery, where the runner is already looking.
  if (data.card_battery) {
    out.push(...CMD.bold);
    for (const piece of wrapWords(data.card_battery, COLUMNS)) line(piece);
    out.push(...CMD.notBold);
  }
  rule();

  if (data.splits.length > 0) {
    // Four columns of a fixed width, so the numbers line up down the roll: order, control,
    // the split, and the time elapsed. Padded rather than tabbed — HT on these printers has
    // its own stop table and nobody sets it.
    for (const s of data.splits) {
      const order = s.order.padEnd(3);
      const control = s.control.padEnd(5);
      const split = s.split.padStart(8);
      const elapsed = s.elapsed.padStart(COLUMNS - 3 - 5 - 8 - 1);
      line(`${order}${control}${split} ${elapsed}`.slice(0, COLUMNS));
    }
    rule();
  }

  line(twoColumns(labels.start, data.started_at));
  line(twoColumns(labels.finish, data.finished_at));
  out.push(...CMD.centre);
  line(data.printed_at);
  out.push(...CMD.left);

  // Paper past the head, then the cut: without the feed the last lines are still inside the
  // mechanism when it cuts, and come out attached to the next slip. See [`TAIL_FEED_DOTS`] for
  // how far "past the head" has to be, and for what it looks like when it is not far enough.
  out.push(...CMD.feedDots(TAIL_FEED_DOTS), ...endOfSlip());
  return new Uint8Array(out);
}
