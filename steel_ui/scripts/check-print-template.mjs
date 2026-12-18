#!/usr/bin/env node
/**
 * The slip template renderer, against what it is supposed to produce.
 *
 * Pure — a template and one card read in, HTML out — which is exactly the shape worth
 * pinning and exactly the shape a browser test would be a silly way to check. Run with
 * `npm run check:print-template`. Same shape as `check-sportident.mjs` and
 * `check-timeformat.mjs`; no test framework on purpose.
 *
 * The cases are the ones that would go wrong quietly: a name with an ampersand in it, a
 * loop over an empty list, two loops in one template, and a value inside a loop that
 * shares its name with something at the top level.
 */
import { renderTemplate, escapeHtml } from "../src/print/render.ts";
import { DEFAULT_DOC, PAPER, renders, shares, visibleBlocks } from "../src/print/doc.ts";
import { docToHtml, docToHtmlTemplate } from "../src/print/docToHtml.ts";
import { docToEscPos, thermalLines, thermalText } from "../src/print/docToEscPos.ts";
import { qrDataUri, resultUrl } from "../src/lib/qr.ts";
import { runnerMatches } from "../src/lib/runnerLink.ts";
import jsQRModule from "jsqr";

/** The decoder ships as a default export under CommonJS interop. */
const jsQR = jsQRModule.default ?? jsQRModule;

let failures = 0;
const check = (what, got, want) => {
  if (got !== want) {
    failures += 1;
    console.log(`FAIL ${what}\n  got:  ${JSON.stringify(got)}\n  want: ${JSON.stringify(want)}`);
  } else {
    console.log(`OK   ${what}`);
  }
};

const slip = {
  event: { name: "Spring Cup", date: "2026-08-15", password: "b2bmqfh8" },
  competitor: { name: "Nagy & Tóth", club: "Dornyay SE", team: "Dornyay A" },
  class: { name: "M21" },
  stage: { name: "Final" },
  result: { place: "3", time: "6:27", headline: "6:27", status: "OK", penalties: "0", penalty_time: "", finished: "12" },
  card: "203456",
  started_at: "10:37:54",
  finished_at: "10:44:21",
  printed_at: "10:44:25",
  splits: [
    { order: "1", control: "31", split: "0:42", elapsed: "0:42" },
    { order: "+", control: "108", split: "0:15", elapsed: "0:57" },
    { order: "2", control: "32", split: "1:03", elapsed: "1:45" },
  ],
};

check("a plain value", renderTemplate("{{class.name}}", slip), "M21");
check("a nested value", renderTemplate("{{event.name}}", slip), "Spring Cup");

// The reason values are escaped at all: a real club name breaks the document otherwise.
check(
  "a name with an ampersand prints as the name",
  renderTemplate("{{competitor.name}}", slip),
  "Nagy &amp; Tóth",
);

// The template itself is HTML on purpose — an administrator wrote it.
check(
  "the template's own markup is left alone",
  renderTemplate("<b>{{class.name}}</b>", slip),
  "<b>M21</b>",
);

check(
  "a loop, once per item",
  renderTemplate("{{#each splits}}[{{control}}={{split}}]{{/each}}", slip),
  "[31=0:42][108=0:15][32=1:03]",
);

// The course's own numbering, and the "+" that marks a punch which was not on it. A slip
// that prints the extras as though they were controls is a slip that argues with the
// results, and the runner holding it is the one who has to work out which is right.
check(
  "the course numbering prints, and extras print as +",
  renderTemplate("{{#each splits}}{{order}}:{{control}} {{/each}}", slip),
  "1:31 +:108 2:32 ",
);

// A card read with no splits — a mispunch, or a card with no start — is the common case
// this must not turn into the word "undefined" on a piece of paper.
check(
  "an empty list renders nothing",
  renderTemplate("a{{#each splits}}x{{/each}}b", { ...slip, splits: [] }),
  "ab",
);

check(
  "a missing field is empty rather than undefined",
  renderTemplate("[{{competitor.nickname}}]", slip),
  "[]",
);

// Non-greedy matching: two loops in one template are two loops, not one swallowing
// everything between the first `{{#each}}` and the last `{{/each}}`.
check(
  "two loops stay two loops",
  renderTemplate(
    "{{#each splits}}{{control}}{{/each}}|{{#each splits}}{{elapsed}}{{/each}}",
    slip,
  ),
  "3110832|0:420:571:45",
);

// Inside a loop the row's own field wins, which is what lets `{{control}}` mean the row.
check(
  "the row's own fields win inside a loop",
  renderTemplate("{{#each splits}}{{control}}-{{class.name}} {{/each}}", slip),
  "31-M21 108-M21 32-M21 ",
);

check("escaping covers the quote characters", escapeHtml(`<a href="x">'&`), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;");


// ---------------------------------------------------------------------------------------
// The QR code on the slip.
//
// It cannot be eyeballed — a wrong code looks exactly like a right one and is discovered by
// a runner in a car park whose phone does nothing — so what is checkable is checked: that a
// code is produced at all, that it is the shape an `<img>` can take, that it grows with its
// payload, and that the link it carries points at the runner rather than at the machine
// that printed it.
// ---------------------------------------------------------------------------------------

const uri = qrDataUri("https://steel.example.org/events/e1/results?competitor=c1");
check("a QR is an SVG data URI", uri.startsWith("data:image/svg+xml,"), true);
check("with a white quiet zone", decodeURIComponent(uri).includes('fill="#fff"'), true);
check(
  "and dark modules",
  decodeURIComponent(uri).includes('fill="#000"') && decodeURIComponent(uri).includes("h1v1h-1z"),
  true,
);

// A longer address needs a bigger grid. If this stopped being true the encoder would be
// silently truncating, which is the failure that prints a code nothing can read.
const small = decodeURIComponent(qrDataUri("https://s.example/e/1"));
const large = decodeURIComponent(qrDataUri("https://steel.example.org/events/" + "e".repeat(60) + "/results?competitor=" + "c".repeat(60)));
const viewBox = (svg) => Number(svg.match(/viewBox="0 0 (\d+)/)[1]);
check("a longer link needs a bigger grid", viewBox(large) > viewBox(small), true);

check(
  "the link points at the runner's own result",
  resultUrl("https://steel.example.org/", "e1", "c1"),
  "https://steel.example.org/r/e1/c1",
);
check(
  "and escapes what it puts in the address",
  resultUrl("https://x.test", "a b", "c/d"),
  "https://x.test/r/a%20b/c%2Fd",
);

// A spare place somebody was entered into keeps the draw's id, which is long and has no
// unique prefix: it goes in as a hash, and the board recognises it by the same hash.
const spare = "spare-6d6f4ea8123a42e68aef621b920af6cb-c14c33ddcb8848699cceb892d5de04db-2";
const spareLink = resultUrl("https://salg-o.hu", "bdfa2658aaaabbbbccccddddeeeeffff", spare);
check("a spare place's link is one short line", /^https:\/\/salg-o\.hu\/r\/bdfa2658\/~[0-9a-f]{8}$/.test(spareLink), true);
const token = spareLink.split("/").pop();
check("and names that runner on the board", runnerMatches(spare, token), true);
check("and nobody else in the class", runnerMatches(spare.replace(/-2$/, "-3"), token), false);
check("a slip printed before this still finds her", runnerMatches(spare, spare), true);
check("a short id matches whole, not by a short prefix", `${runnerMatches("c1", "c1")} ${runnerMatches("c12", "c1")}`, "true false");

// The reason the short form exists. Every character is modules, and modules on a 24mm
// square are how far away a phone can be. If this ever stops being true the short route has
// been undone and nobody would otherwise notice — the code still works, just not as well.
const shortForm = resultUrl("https://salg-o.hu", "oszi-kupa", "c1");
const longForm = "https://salg-o.hu/events/oszi-kupa/results?competitor=c1";
check("the short form is shorter", shortForm.length < longForm.length, true);
check(
  "and encodes into a coarser grid than the address it replaces",
  viewBox(decodeURIComponent(qrDataUri(shortForm))) < viewBox(decodeURIComponent(qrDataUri(longForm))),
  true,
);

// The whole slip, with a code on it: the template must be able to place one, and the block
// must vanish when there is nothing to point at.
const withQr = renderTemplate(
  '<p>{{competitor.name}}</p>{{#each qr}}<img src="{{image}}"><i>{{caption}}</i>{{/each}}',
  { ...slip, qr: [{ image: uri, caption: "steel.example.org/…" }] },
);
check("the slip carries the image", withQr.includes("<img src=\"data:image/svg+xml,"), true);
check("and the caption", withQr.includes("<i>steel.example.org/…</i>"), true);

const withoutQr = renderTemplate(
  '<p>{{competitor.name}}</p>{{#each qr}}<img src="{{image}}">{{/each}}',
  { ...slip, qr: [] },
);
check("a private race prints no empty square", withoutQr.includes("<img"), false);

// And the part none of the above proves: that a phone can read it.
//
// Everything before this checks the *shape* of the code. A code with the wrong bytes in it
// has exactly that shape, and is discovered by a runner in a car park whose phone does
// nothing — so the code is drawn as pixels and read back with a decoder that shares no
// code with the encoder. This is the same reason `check-sportident` exists: two
// implementations of one format is how you find out that one of them is wrong.
const readBack = (text) => {
  const svg = decodeURIComponent(qrDataUri(text).slice("data:image/svg+xml,".length));
  const size = Number(svg.match(/viewBox="0 0 (\d+)/)[1]);
  const dark = new Set();
  for (const m of svg.matchAll(/M(\d+) (\d+)h1v1h-1z/g)) dark.add(`${m[1]},${m[2]}`);
  // Four pixels a module: a decoder needs more than one to find the timing patterns, and
  // this is roughly what a 28mm square on a 203dpi till roll gives it.
  const scale = 4;
  const px = size * scale;
  const data = new Uint8ClampedArray(px * px * 4).fill(255);
  for (let y = 0; y < px; y += 1) {
    for (let x = 0; x < px; x += 1) {
      const i = (y * px + x) * 4;
      if (dark.has(`${Math.floor(x / scale)},${Math.floor(y / scale)}`)) {
        data[i] = 0;
        data[i + 1] = 0;
        data[i + 2] = 0;
      }
      data[i + 3] = 255;
    }
  }
  return jsQR(data, px, px)?.data;
};

const link = resultUrl("https://salg-o.hu", "abc", "xyz");
check("a phone reads the link back off the paper", readBack(link), link);
// A long one, which pushes the encoder into a denser grid — the case where a mistake in
// the version or the correction level stops being invisible.
const longLink = resultUrl("https://salg-o.hu", "e".repeat(40), "c".repeat(40));
check("and off a crowded one", readBack(longLink), longLink);

// ---------------------------------------------------------------------------------------
// The document, and its two compilers.
//
// `docs/PRINT_TEMPLATES.md` says the design stands or falls on one thing: that the browser
// and the printer never disagree about a proportion, a truncation or whether a block prints
// at all. So that is what is checked here, on both compilers over one document, rather than
// each one against a picture of what it ought to look like.
// ---------------------------------------------------------------------------------------

const docSlip = {
  ...slip,
  qr: [{ image: uri, caption: "steel.example.org/r/e1/c1", link: link }],
};
const html = docToHtml(DEFAULT_DOC, docSlip);
const lines = thermalLines(DEFAULT_DOC, docSlip);
const text = thermalText(DEFAULT_DOC, docSlip);
const columns = PAPER[DEFAULT_DOC.paper].columns;

// The one function both compilers divide by. If a row's percentages and a row's characters
// stopped coming out of it, the preview would stop predicting the paper and nothing would
// say so.
check("shares add up to the total", shares([13, 21, 33, 33], 100).reduce((a, b) => a + b, 0), 100);
check("and to the columns", shares([13, 21, 33, 33], 32).reduce((a, b) => a + b, 0), 32);
check("a lopsided split keeps its order", JSON.stringify(shares([1, 3], 32)), "[8,24]");
check("an even split is even", JSON.stringify(shares([1, 1], 32)), "[16,16]");
// A column of width zero is a column that silently stops printing.
check("nothing ends up with nothing", shares([1, 200], 8).every((w) => w > 0), true);

check("the paper's width is named", html.includes("width: 47mm"), true);
check("and the page has no margin, so the browser prints no footer", html.includes("@page { margin: 0; }"), true);

// Every thermal line is exactly the paper, which is what makes a column line up with the
// one below it. Double-height lines fit half as much and are the exception.
const wrong = lines.filter((l) => l.text.length > (l.double ? columns / 2 : columns));
check("no line runs off the paper", wrong.length, 0);

// A row is laid out to the full width; the number at the end of it sits against the end.
const placeLine = text.split("\n").find((l) => l.startsWith("Place"));
check("a label and its value fill the line", placeLine.length, columns);
check("and the value is flush right", placeLine.endsWith("3"), true);

// The splits grid, which is the other half of the same arithmetic: fixed columns, because
// these have to line up down the roll rather than each take what it wants.
const splitRows = text.split("\n").filter((l) => /^[1+]\s/.test(l));
check("every split row is one line of the paper", splitRows.every((l) => l.length === columns), true);
check(
  "and the elapsed times line up under each other",
  new Set(splitRows.map((l) => l.trimEnd().length)).size,
  1,
);

// The document has no conditionals, and this is what stands in for them. Both compilers go
// through the same `renders`, so a block cannot appear on one and not the other.
const noRound = { ...docSlip, stage: { name: "" } };
check("the round prints when there is one", docToHtml(DEFAULT_DOC, docSlip).includes("Final"), true);
check("and takes no room when there is not", docToHtml(DEFAULT_DOC, noRound).includes("Final"), false);
check("the thermal side agrees", thermalText(DEFAULT_DOC, noRound).includes("Final"), false);
// A block of typed text with no fields in it is unconditional — the other half of the rule.
check("a rule always prints", renders({ t: "rule" }, noRound), true);
check("a penalties row goes when nothing was charged", thermalText(DEFAULT_DOC, { ...docSlip, result: { ...docSlip.result, penalties: "" } }).includes("Penalties"), false);
check("a card read with no splits prints no grid", thermalText(DEFAULT_DOC, { ...docSlip, splits: [] }).includes("Control"), false);
check("and a private race no empty square", docToHtml(DEFAULT_DOC, { ...docSlip, qr: [] }).includes("<img"), false);
// The team under the name and the results password, each only where there is one.
check("a team prints where there is one", thermalText(DEFAULT_DOC, docSlip).includes("Dornyay A"), true);
check("and nothing where there is none", thermalText(DEFAULT_DOC, { ...docSlip, competitor: { ...docSlip.competitor, team: "" } }).includes("Dornyay A"), false);
check("the results password prints where there is one", thermalText(DEFAULT_DOC, docSlip).includes("b2bmqfh8"), true);
check("and its row goes where there is none", thermalText(DEFAULT_DOC, { ...docSlip, event: { ...docSlip.event, password: "" } }).includes("Password"), false);

// The two representations one save writes. The stored HTML is what a machine too old to
// read a document prints from, so it has to be a **template** — compiling the filled-in slip
// instead would store one card read's numbers and print them for everybody, which is a bug
// with no symptom until somebody looks at the paper.
const asTemplate = docToHtmlTemplate(DEFAULT_DOC);
check("the stored HTML keeps its placeholders", asTemplate.includes("{{competitor.name}}"), true);
check("and loops over the splits rather than listing one read's", asTemplate.includes("{{#each splits}}"), true);
check("and over the code, so a private race prints no empty square", asTemplate.includes("{{#each qr}}"), true);
// The property that makes the second copy safe to keep: on a card read with something in
// every field, the old renderer over the template lands on exactly what the document's own
// compiler produces. **Only there** — the old renderer has no conditionals, so a field that
// is empty prints as an empty row on the machine that has not updated, where the document
// would have taken the row away. That is the price of the compatibility copy, and it is
// paid on a page nobody looks at rather than on the paper everybody does.
const everything = {
  ...docSlip,
  result: { ...docSlip.result, penalties: "2", penalty_time: "1:00" },
  card_battery: "Replace the card's battery",
};
check(
  "the old renderer over it lands on the same page",
  renderTemplate(asTemplate, everything),
  docToHtml(DEFAULT_DOC, everything),
);

// An empty section takes its dividing lines with it. Both compilers ask `visibleBlocks`, so
// neither can be the one that leaves a doubled line behind.
const bare = { ...docSlip, splits: [], qr: [], stage: { name: "" } };
const left = visibleBlocks(DEFAULT_DOC, bare);
check(
  "no two dividing lines end up against each other",
  left.some((b, i) => b.t === "rule" && left[i + 1]?.t === "rule"),
  false,
);
check(
  "and none is left at the very end",
  visibleBlocks(DEFAULT_DOC, bare).at(-1).t !== "rule",
  true,
);

// The code on a thermal slip, which the printer draws from the address rather than being
// handed a picture of. Four `GS ( k` commands and then the print; what goes wrong here is
// the length byte, which covers three command bytes as well as the payload and is off by
// three in every implementation of this that was written from memory.
const withCode = Array.from(docToEscPos(DEFAULT_DOC, docSlip));
const dataCommand = withCode.findIndex(
  (b, i) =>
    b === 0x1d && withCode[i + 1] === 0x28 && withCode[i + 5] === 0x31 && withCode[i + 6] === 0x50,
);
check("the slip carries a QR command", dataCommand > 0, true);
check(
  "whose length covers the payload and the three bytes before it",
  withCode[dataCommand + 3] + withCode[dataCommand + 4] * 256,
  link.length + 3,
);
check(
  "and whose payload is the address a phone will be sent to",
  new TextDecoder().decode(new Uint8Array(withCode.slice(dataCommand + 8, dataCommand + 8 + link.length))),
  link,
);
// The scheme is in it. A code that says `steel.example.org/r/e1/c1` is a code a phone offers
// to search the web for.
check("scheme and all", link.startsWith("https://"), true);
check(
  "a private race sends no code to the printer",
  Array.from(docToEscPos(DEFAULT_DOC, { ...docSlip, qr: [] })).some(
    (b, i, all) => b === 0x1d && all[i + 1] === 0x28 && all[i + 2] === 0x6b,
  ),
  false,
);

// The other paper. One field on the document, and both compilers follow it.
const wide = { ...DEFAULT_DOC, paper: "80mm" };
check("the wide roll is named in the stylesheet", docToHtml(wide, docSlip).includes("width: 71mm"), true);
check(
  "and counted in the printer's columns",
  thermalText(wide, docSlip)
    .split("\n")
    .filter((l) => /^[1+]\s/.test(l))
    .every((l) => l.length === PAPER["80mm"].columns),
  true,
);

// The bytes. The layout is checked above as text; what is left is that the stream is a
// stream — it initialises, it feeds past the head, and it cuts.
const bytes = docToEscPos(DEFAULT_DOC, docSlip);
check("the stream initialises the printer", bytes[0] === 0x1b && bytes[1] === 0x40, true);
check("and ends by feeding to the cutter and cutting", Array.from(bytes.slice(-4)).join(","), "29,86,65,0");
check("having fed the paper past the head first", Array.from(bytes.slice(-7, -4)).join(","), "27,74,64");
// Escaping is the HTML compiler's business and it does it for typed text as well as for
// fields — an editor's text box is not a place to be writing markup.
check(
  "a name with an ampersand survives the document too",
  docToHtml(DEFAULT_DOC, docSlip).includes("Nagy &amp; Tóth"),
  true,
);

// The code with its words beside it, smaller. On the roll that is image strips with text on
// the same lines — so the strips, stacked, have to still be a code a phone reads.
const besideDoc = {
  ...DEFAULT_DOC,
  blocks: DEFAULT_DOC.blocks.map((b) =>
    b.t === "qr" ? { ...b, layout: "beside", size: 16, text: "Your results:" } : b,
  ),
};
const besideLines = thermalLines(besideDoc, docSlip).filter((l) => l.strip);
check("beside, the code is image strips", besideLines.length > 0, true);
check(
  "with the words on the same lines as the square",
  besideLines.some((l) => l.text.includes("Your results:")),
  true,
);
{
  const width = besideLines[0].strip.width;
  const height = besideLines.length * 24;
  const rgba = new Uint8ClampedArray(width * height * 4).fill(255);
  besideLines.forEach((line, row) => {
    for (let x = 0; x < width; x += 1)
      for (let y = 0; y < 24; y += 1)
        if (line.strip.columns[x * 3 + (y >> 3)] & (0x80 >> (y & 7))) {
          const at = ((row * 24 + y) * width + x) * 4;
          rgba[at] = rgba[at + 1] = rgba[at + 2] = 0;
        }
  });
  check("and the strips, stacked, read as the address", jsQR(rgba, width, height)?.data, link);
  check("16mm asked is at most 16mm printed", width <= 16 * 8 + 12, true);
}
const besideBytes = Array.from(docToEscPos(besideDoc, docSlip));
check(
  "the strips go out as ESC * in 24-dot mode",
  besideBytes.some((b, i) => b === 0x1b && besideBytes[i + 1] === 0x2a && besideBytes[i + 2] === 33),
  true,
);
check(
  "with the line spacing set to the strip's height, and put back",
  besideBytes.some((b, i) => b === 0x1b && besideBytes[i + 1] === 0x33 && besideBytes[i + 2] === 24) &&
    besideBytes.some((b, i) => b === 0x1b && besideBytes[i + 1] === 0x32),
  true,
);
check("in the browser, beside is a row", docToHtml(besideDoc, docSlip).includes("display:flex;align-items:center"), true);
check("the size asked for is the size drawn", docToHtml(besideDoc, docSlip).includes("width:16mm;height:16mm"), true);

process.exit(failures === 0 ? 0 : 1);
