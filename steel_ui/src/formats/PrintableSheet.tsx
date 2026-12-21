import { Fragment, type ReactNode } from "react";

import { asDuration } from "./duration";
import { isPart, partsOf, type PublicRowData, type PublicSplit, behindOf, resultOf } from "./ResultsBoard";
import { controlsOf, rank, type Control, type RankedLeg } from "./SplitTimes";

/**
 * A stage's results, laid out for paper.
 *
 * # Why this is not the results board with a print stylesheet
 *
 * The board on screen is one class at a time, follows the finish, and is read on a phone
 * held in one hand. A printout is the opposite of all three: **every class at once**,
 * frozen at the moment it was made, and read pinned to a board by people standing in front
 * of it. A stylesheet can hide a class picker; it cannot turn a page that shows one class
 * into a page that shows nine, and it cannot make "as of a moment ago" mean anything on
 * paper. So this is its own layout, fed by the same `public_view` the board reads and
 * ranking legs with the board's own [`rank`] — because a rank worked out twice is how a
 * printout comes to disagree with the screen it was printed from.
 *
 * # Why it is always white
 *
 * Everything else in steel follows the reader's theme. Paper has one. A dark board printed
 * on a light theme wastes a cartridge and comes out grey on grey, and the browser's own
 * "background graphics" setting is off by default, so a page that *relies* on printing its
 * background prints white anyway with white text on it. The colours here are therefore
 * fixed rather than tokens, and stated as ordinary text on white so that the default print
 * settings give the right answer.
 *
 * # Pure, and rendered from props
 *
 * Nothing here fetches. That is what lets the layout be rendered to static HTML and looked
 * at — see `scripts/render-printable.mjs` — rather than shipped on the strength of it
 * having typechecked.
 */

/** One class, and the rows that belong to it. */
export interface SheetClass {
  id: string;
  name: string;
  rows: PublicRowData[];
  /** Ends its page, so the group after it starts on a fresh sheet. */
  pageAfter?: boolean;
}

/** What the sheet says at the top of every page. */
export interface SheetHeading {
  event: string;
  stage: string;
  /** The race's own date, when it has one. */
  date?: string;
}

/**
 * What goes along the foot of every printed page: when it was printed, and which page.
 *
 * In the page's margin (`@page` margin boxes) rather than in the document, because only the
 * printer knows where a page ends — an element placed at "the bottom" is at the bottom of
 * the last page only. Chromium draws them (Chrome, Edge, the app's webview); a browser that
 * does not prints the sheet without a footer.
 */
export interface SheetFooter {
  /** "Printed 20 Nov 2026, 14:32", already in the reader's language. */
  printed: string;
}

/** A CSS string literal: the footer's words go into a stylesheet, not into markup. */
const cssString = (text: string): string =>
  `"${text.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/[\n\r]/g, " ")}"`;

/** Seconds past midnight as a clock time, for a start column. */
function clock(seconds: number | null | undefined): string {
  if (seconds == null) return "—";
  const whole = Math.max(0, Math.floor(seconds));
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(whole / 3600))}:${pad(Math.floor(whole / 60) % 60)}:${pad(whole % 60)}`;
}

/** The behind-the-leader column, which is blank for the leader and for anybody without a time. */
function behind(row: PublicRowData): string {
  return behindOf(row);
}

/**
 * A status worth printing, or nothing.
 *
 * `OK` is not printed: a row with a time and a place says it finished, and a column of
 * "OK" down a results sheet is a column of noise. Everything else is exactly what somebody
 * scanning the sheet is looking for.
 */
function statusOf(row: PublicRowData): string {
  const status = (row.status ?? "").trim();
  // Out of competition has a time to print, and says so in the place column instead; a round
  // run in another class says so in that round's column, where the class is named.
  return status && status !== "OK" && status !== "OOC" && status !== "CLASS_CHANGED" ? status : "";
}

/**
 * The stylesheet, carried with the sheet.
 *
 * Kept here rather than in `index.css` because every rule is about this one page and half
 * of them are `!important` against the app's own theme — putting that in the global sheet
 * would mean a rule that fires on pages nobody was thinking about. It renders inside the
 * page, so it exists exactly when the page does.
 *
 * `@page` gives the margin, and the sheet itself then has none: a printer's own unprintable
 * edge is not the same on two machines, and a page that adds its own margin on top comes
 * out visibly off-centre on one of them.
 */
export type Orientation = "portrait" | "landscape";
export type PaperSize = "a3" | "a4" | "a5";

/** The short edge of each sheet, in millimetres. The long edge is the next size up. */
const SHORT_EDGE: Record<PaperSize, number> = { a3: 297, a4: 210, a5: 148 };
const LONG_EDGE: Record<PaperSize, number> = { a3: 420, a4: 297, a5: 210 };

/** The margin `@page` reserves, on each side. */
const MARGIN_MM = 12;

/** How wide a sheet of this paper is, in millimetres. */
function widthMm(paper: PaperSize, orientation: Orientation): number {
  return orientation === "portrait" ? SHORT_EDGE[paper] : LONG_EDGE[paper];
}

/**
 * How many controls fit across one band.
 *
 * Worked out from the width rather than looked up, because the sizes multiply: three papers
 * and two orientations is six answers, and a table of six numbers is six things to get
 * wrong separately. What is left is two constants — what the place, name and time columns
 * cost, and what one leg costs — and both were fixed by rendering a twenty-control course
 * at every combination and measuring the overflow, which is what
 * `scripts/render-printable.mjs` exists for.
 *
 * Never fewer than three: an A5 in portrait is a narrow thing, and a band of one leg would
 * be a page of names with a column beside it.
 */
const NAME_COLUMNS_MM = 62;
const LEG_MM = 15;
function bandWidth(paper: PaperSize, orientation: Orientation): number {
  const usable = widthMm(paper, orientation) - 2 * MARGIN_MM;
  return Math.max(3, Math.floor((usable - NAME_COLUMNS_MM) / LEG_MM));
}

/** How wide a sheet is, for anything drawn alongside it. */
export const paperWidth = (paper: PaperSize, orientation: Orientation): string =>
  `${widthMm(paper, orientation)}mm`;

/**
 * The sheet's stylesheet for one paper and one orientation.
 *
 * `@page size` is stated rather than left `auto` because it is the whole point of offering
 * the choice: `auto` hands the decision to whatever the print dialog happens to remember,
 * so a split sheet built to be landscape would still come out portrait — clipped — for
 * anybody whose last print job was a letter.
 */
/**
 * The type size each paper is set in.
 *
 * A5 is not A4 with the same words on it. At 11pt the column headings alone — Helyezés,
 * Egyesület, Hátrány, each a single word that cannot be broken — wanted 126mm inside a
 * 124mm page, so the results table hung off the edge before a single runner was long-named.
 * Smaller type is also simply what a half-sheet wants: 11pt on 148mm reads like large print.
 *
 * A3 keeps A4's size rather than growing to match, because a wall sheet is read from a
 * distance and the extra room is better spent on more of the field per page than on bigger
 * letters.
 */
const TYPE: Record<PaperSize, { base: string; splits: string }> = {
  a3: { base: "11pt", splits: "8pt" },
  a4: { base: "11pt", splits: "8pt" },
  a5: { base: "9pt", splits: "7pt" },
};

export const sheetCss = (
  paper: PaperSize,
  orientation: Orientation,
  footer?: SheetFooter,
): string =>
  `
.sheet { max-width: ${widthMm(paper, orientation)}mm; font-size: ${TYPE[paper].base}; }
.sheet.splits { font-size: ${TYPE[paper].splits}; }
@media print {
  @page {
    margin: ${MARGIN_MM}mm; size: ${paper.toUpperCase()} ${orientation};
    ${
      footer
        ? `@bottom-left { content: ${cssString(footer.printed)}; ${FOOTER_TYPE} }
    @bottom-right { content: counter(page) " / " counter(pages); ${FOOTER_TYPE} }`
        : ""
    }
  }
}
` + SHEET_BASE_CSS;

/** The footer's type: small and grey, so it reads as the paper's and not the results'. */
const FOOTER_TYPE = "font-family: ui-sans-serif, system-ui, sans-serif; font-size: 7.5pt; color: #555;";

const SHEET_BASE_CSS = `
.sheet, .sheet * { color: #000; border-color: #999; }
.sheet {
  /* **Stated, not inherited.** max-width is the paper's full width, and whether the 12mm
     padding sits inside it or outside it decides whether the sheet holds 186mm of content
     or 210mm — 24mm, which is a column and a half of a split table. In the application
     Tailwind's preflight makes everything border-box and it came out right; in a bare
     document rendered to check the layout there is no preflight, so it came out 24mm wider
     and the check was measuring room the real page has not got.
     (No backticks anywhere in this stylesheet: it is a template literal, and one ends it.) */
  box-sizing: border-box;
  background: #fff;
  color-scheme: light;
  font-family: ui-sans-serif, system-ui, sans-serif;
  line-height: 1.3;
  padding: 12mm;
  margin: 0 auto;
}
/* 13pt, not 15: the title is the event, the sheet and the date on one line, and at 15pt a
   real race name ran past the edge of A4 — which wrapped the line and left the divider
   stranded at the end of it. */
.sheet h1 { font-size: 13pt; font-weight: 700; margin: 0 0 2mm; }
/* The divider travels with the date. Without the nowrap the line broke between them and
   the sheet was headed with a dangling middot. */
.sheet .when { font-weight: 400; font-size: 0.78em; color: #333 !important; white-space: nowrap; }
.sheet h2 {
  font-size: 12pt; font-weight: 700; margin: 6mm 0 1.5mm;
  border-bottom: 1.5px solid #000; padding-bottom: 1mm;
}
.sheet table { width: 100%; border-collapse: collapse; }
/* Every class's table laid out to the same widths, worked out once for the sheet, so a
   column is one column all the way down the page. Cells wrap inside them. */
.sheet table.aligned { table-layout: fixed; }
.sheet table.aligned td { overflow-wrap: anywhere; }
.sheet th, .sheet td {
  padding: 0.9mm 1.6mm; text-align: left; vertical-align: top;
  border-bottom: 1px solid #ccc;
}
.sheet thead th {
  font-size: 8.5pt; text-transform: uppercase; letter-spacing: 0.04em;
  border-bottom: 1px solid #000;
}
/* **The class's name is the table's first heading row**, so it repeats with the column
   headings on every page the class runs onto: the half of a class that lands overleaf
   otherwise starts with a bare table and says nothing of whose it is. Set as the h2 it
   replaced. */
.sheet thead tr.group th {
  font-size: 12pt; font-weight: 700; text-transform: none; letter-spacing: 0;
  padding: 6mm 0 1mm; border-bottom: 1.5px solid #000;
}
.sheet thead tr.group + tr th { padding-top: 1.5mm; }
/* Column headings may wrap; the figures under them may not. Holding a heading on one line
   is worth nothing and costs width, and on A5 it cost more than there was: HELYEZÉS,
   EGYESÜLET and HÁTRÁNY together pushed the results table past the edge of the paper.
   A heading over two lines is the cheapest thing here to give up, and the numbers — where
   a wrap would actually be misread — keep their nowrap through .num below. */
.sheet .num { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
.sheet .place { width: 9mm; }
.sheet .muted { color: #444 !important; }
.sheet .mark { text-align: center; }
.sheet td.who-name { font-weight: 600; }
.sheet td.who-name i { font-weight: 400; }
.sheet .empty { font-size: 9.5pt; color: #444 !important; padding: 2mm 0; }
/* **The row is the unit that must not be split, not the class.**
   Asking a whole class not to straddle a fold reads well for a small one and is a trap for
   a big one: a class taller than what is left of the page cannot fit there, so the browser
   moves the whole block to the next page — and the first sheet comes out of the printer
   carrying nothing but the title. That is exactly what it did, and the paper it wasted was
   page one every time.
   So a class may break, a *row* may not, and the column headings repeat on each page so the
   half that landed overleaf can still be read. A heading never sits alone at the foot of a
   page either. */
.sheet tr { break-inside: avoid; page-break-inside: avoid; }
.sheet h2 { break-after: avoid; page-break-after: avoid; }
.sheet section.page-after { break-after: page; page-break-after: always; }
.sheet thead { display: table-header-group; }
/* Splits are wide by nature: a twenty-control course is twenty columns, so they are set
   smaller — see TYPE above, which sizes them per paper — and packed tighter. */
.sheet.splits th, .sheet.splits td { padding: 0.6mm 1.1mm; }
/* Right, like every other column of figures on the sheet. The leg cells were the one
   exception: their times sat left while the headings above them and the finish column
   beside them sat right, so the digits of one control did not line up with the digits of
   the next and the block read as ragged. The control label goes right with them, since a
   column aligned two ways is the thing being fixed. */
.sheet .leg { font-variant-numeric: tabular-nums; white-space: nowrap; text-align: right; }
.sheet .at { color: #444 !important; }
.sheet .rankone { font-weight: 700; }
/* Deliberately allowed to wrap. Holding a name on one line reads better and is what a
   nowrap was added for, and it is also what pushed a band past the right edge of the page
   — where the overflow is invisible on screen and simply missing on paper. A name over two
   lines is the cheapest thing on this sheet to give up. */
.sheet .who { overflow-wrap: anywhere; }
/* Bands sit under each other with a little air, and one may break across a fold for the
   same reason a class may: a band of thirteen runners is taller than the tail of a page,
   and refusing to break it is what pushed the first page's contents overleaf. Its column
   headings repeat through the table-header-group rule above. */
/* **A runner is the unit that stays together on a split sheet**, which is the whole point
   of printing it one runner per block: their legs are theirs, and finding half of them
   overleaf is exactly what somebody reading a split sheet cannot do. A tbody is the only
   grouping a table gives that a page break respects. */
.sheet.splits tbody.runner { break-inside: avoid; page-break-inside: avoid; }
/* **One line between runners, and none inside a runner.**
   "tbody.runner + tbody.runner td" selects every cell of the following block, not the first
   row of it — so from the second runner on, each wrapped row of legs was ruled off as well,
   and the first runner had no rule at all. The block is one race: it is divided from the
   next one and never from itself.
   The child-of-first-row selector is what says "the top of the block". The base table rule
   is turned off for every cell here so the two cannot double up. */
.sheet.splits td { border-bottom: none; }
.sheet.splits tbody.runner + tbody.runner > tr:first-child > td { border-top: 1px solid #999; }
.sheet.splits .pad { border: none; }
.sheet.splits .who, .sheet.splits .place, .sheet.splits .finish { vertical-align: top; }
.sheet .code { margin-left: 0.4em; }
/* A punch that is on the card and not on the course. Marked rather than numbered, and set
   in italic so a glance down a block finds it. */
.sheet .stray .at:first-child { font-style: italic; }
/* The punches that are not on the course, after the course and ruled off from it with a gap,
   so nobody reads them as more of it. */
.sheet.splits tr.strays > td { border-top: 1px dashed #999; padding-top: 2mm; }
/* The run-in closes a runner's block, so it is set apart from the controls before it. */
.sheet .runin .at:first-child { font-weight: 600; }
@media print {
  .sheet { padding: 0; max-width: none; }
}
`;

/**
 * One line: what race, which sheet, and what day.
 *
 * The date sits on the title row rather than under it, lighter, behind a divider — it is
 * part of naming the race and not a second heading. When it was printed is not here but at
 * the foot of every page (`SheetFooter`), small, where it dates the paper without making two
 * copies of the same results look like different documents at a glance.
 */
function Heading({ heading }: { heading: SheetHeading }) {
  return (
    <header>
      <h1>
        {heading.event} — {heading.stage}
        {heading.date ? <span className="when"> · {heading.date}</span> : null}
      </h1>
    </header>
  );
}

/**
 * What one round contributed, as the overall prints it: the time, and the place it earned.
 *
 * Both, because the sheet is read as "how did they do in each half" and a time alone only
 * half answers that — a runner can be three seconds off the pace and still have won the
 * round. The place is the round's own (`PublicSplit.place`), not one worked out from these
 * columns: it was settled against that round's dead heats and its runners who went wrong,
 * and none of that survives a second derivation from the totals.
 */
function PartCell({ part }: { part: PublicSplit | undefined }) {
  // Run in another class: its name where the time would be.
  if (part?.class_name) return <td className="num muted">{part.class_name}</td>;
  if (!part || part.split_seconds == null) return <td className="num muted">—</td>;
  return (
    <td className="num">
      {asDuration(part.split_seconds)}
      {part.place == null ? null : <span className="at"> ({part.place})</span>}
    </td>
  );
}

/**
 * One column of a results or start-list table: its heading, what a row puts in it, and the
 * same as plain text, which is what its width is worked out from.
 */
export interface SheetColumn {
  /** Stable, for the address: what a chosen arrangement is written down as. */
  field: string;
  /** The heading, and the column's name in the chooser. */
  label: string;
  /** Figures: set right, never wrapped, so never capped either. */
  num?: boolean;
  /** Further classes on the heading and the cells. */
  extra?: string;
  /** Text longer than this many characters wraps rather than widening the column. */
  cap?: number;
  /** The cells' font weight, where it is not the body's, so they are measured as printed. */
  weight?: number;
  cell: (row: PublicRowData) => ReactNode;
  text: (row: PublicRowData) => string;
}

/**
 * **The columns are the sheet's, not each class's.**
 *
 * Every class is its own table, and a table left to size itself sizes each column to what is
 * in it — so the club column of F21 started a centimetre left of the club column of N21, and
 * a sheet read by running a finger down it read as nine sheets. So which columns there are is
 * decided once from every row on the sheet, and so is how wide each one is
 * (`columnWidths`), and every table is laid out fixed to those widths.
 *
 * A column is offered when some row anywhere has something in it: a start column of dashes
 * on a race with no start times is a column somebody reads and wonders about, and a column
 * one class lacks is printed empty rather than shifting everything right of it. These are
 * what the page's chooser offers, in their default order; which of them print, and in what
 * order, is the reader's (`PrintableSheet`'s `columns`).
 */
export function printableColumns(
  rows: PublicRowData[],
  labels: SheetLabels,
  {
    classNames,
    startList = false,
  }: {
    /** Given when the groups are not classes, so each row can say which class it is in. */
    classNames?: Map<string, string>;
    /** Offers what only a start list carries: the bib, the card, whether it is hired. */
    startList?: boolean;
  } = {},
): SheetColumn[] {
  const hasStart = rows.some((r) => r.start_time != null || r.free_start);
  const hasClub = rows.some((r) => (r.club ?? "").trim());
  // The named parts a total is made of — a mikrosprint's two rounds. Present on the overall
  // and on nothing else, so the same table prints a round and the standings without being
  // told which it is holding.
  const parts = partsOf(rows);
  // Only where the round charges for a wrong control. The qualification publishes null and
  // gets no column, which is right: there a wrong control ends the run, so the column could
  // only ever print zeroes and invite somebody to wonder what would fill it.
  const hasPenalty = rows.some((r) => r.penalty_seconds != null);
  // **A start list has no places and no times**, and the three columns for them printed
  // empty on every row: a sheet pinned to a tree with a blank Place column invites the
  // reader to wonder what would fill it, and a Behind column on a race nobody has run is
  // three centimetres of paper saying nothing. Decided from the rows rather than from being
  // told which sheet this is, like every other column here — a results table always has at
  // least one row with a time or a status to put in its place.
  const ranked = rows.some((r) => r.place != null || r.time_seconds != null || statusOf(r));
  const partText = (row: PublicRowData, part: string) => {
    const p = (row.splits ?? []).filter(isPart).find((s) => s.stage_name === part);
    if (p?.class_name) return p.class_name;
    if (!p || p.split_seconds == null) return "—";
    return asDuration(p.split_seconds) + (p.place == null ? "" : ` (${p.place})`);
  };
  const columns: (SheetColumn | false)[] = [
    ranked && {
      field: "place",
      label: labels.place,
      num: true,
      extra: "place",
      cell: (r) => r.place ?? (r.status === "OOC" ? labels.outOfCompetition : ""),
      text: (r) => String(r.place ?? (r.status === "OOC" ? labels.outOfCompetition : "")),
    },
    startList && {
      field: "bib",
      label: labels.bib,
      num: true,
      cell: (r) => r.bib ?? "",
      text: (r) => String(r.bib ?? ""),
    },
    {
      field: "name",
      label: labels.name,
      // A little heavier than the rest of the row: the name is what the eye runs down.
      extra: "who-name",
      weight: 600,
      cap: 32,
      cell: (r) => (r.vacant ? <i className="muted">{labels.vacant}</i> : (r.name ?? "")),
      text: (r) => (r.vacant ? labels.vacant : (r.name ?? "")),
    },
    classNames !== undefined && {
      field: "class",
      label: labels.klass,
      cap: 14,
      cell: (r) => classNames.get(String(r.class_id ?? "")) ?? "",
      text: (r) => classNames.get(String(r.class_id ?? "")) ?? "",
    },
    hasClub && {
      field: "club",
      label: labels.club,
      extra: "muted",
      cap: 26,
      cell: (r) => r.club ?? "",
      text: (r) => r.club ?? "",
    },
    startList && {
      field: "card",
      label: labels.card,
      num: true,
      cell: (r) => r.si_card ?? "",
      text: (r) => String(r.si_card ?? ""),
    },
    startList && {
      field: "hire",
      label: labels.hire,
      // A mark rather than a word: the column's heading already says what it means, and
      // a word repeated down the page is a column of noise to find the few in.
      extra: "mark",
      cell: (r) => (r.hire_card ? "x" : ""),
      text: (r) => (r.hire_card ? "x" : ""),
    },
    hasStart && {
      field: "start",
      label: labels.start,
      num: true,
      extra: "muted",
      cell: (r) => (r.free_start ? labels.freeStart : clock(r.start_time)),
      text: (r) => (r.free_start ? labels.freeStart : clock(r.start_time)),
    },
    ...parts.map(
      (part): SheetColumn => ({
        field: `part:${part}`,
        label: labels.part(part),
        num: true,
        cell: (r) => (
          <PartCell part={(r.splits ?? []).filter(isPart).find((p) => p.stage_name === part)} />
        ),
        text: (r) => partText(r, part),
      }),
    ),
    hasPenalty && {
      field: "penalty",
      label: labels.penalty,
      num: true,
      extra: "muted",
      cell: (r) => (r.penalty_seconds ? `+${asDuration(r.penalty_seconds)}` : ""),
      text: (r) => (r.penalty_seconds ? `+${asDuration(r.penalty_seconds)}` : ""),
    },
    ranked && {
      field: "time",
      label: parts.length > 0 ? labels.total : labels.time,
      num: true,
      // The status stands where the time would be: a runner with no time has no time, and
      // printing a dash beside "MP" says it twice.
      cell: (r) => statusOf(r) || resultOf(r),
      text: (r) => statusOf(r) || resultOf(r),
    },
    ranked && {
      field: "behind",
      label: labels.behind,
      num: true,
      extra: "muted",
      cell: (r) => (statusOf(r) || r.status === "OOC" ? "" : behind(r)),
      text: (r) => (statusOf(r) || r.status === "OOC" ? "" : behind(r)),
    },
  ];
  return columns.filter((c): c is SheetColumn => c !== false);
}

/** A cell's padding, both sides (1.6 mm each, from the stylesheet), in points. */
const PAD_PT = (3.2 / 25.4) * 72;
/** The stylesheet's fonts, for measuring: the body, and the headings above it. */
const SHEET_FONT = "ui-sans-serif, system-ui, sans-serif";
const HEAD_PT = 8.5;
const HEAD_SPACING_EM = 0.04;

/**
 * How wide a piece of text is, in points: measured against the sheet's own font where there
 * is a page to measure on, and otherwise guessed at half an em a letter (capitals at two
 * thirds), which is what a node render of the layout gets.
 */
function measurer(): (text: string, pt: number, head: boolean, weight?: number) => number {
  const context =
    typeof document === "undefined" ? null : document.createElement("canvas").getContext("2d");
  return (text, pt, head, weight) => {
    if (text === "") return 0;
    const spacing = head ? [...text].length * HEAD_SPACING_EM * pt : 0;
    if (context) {
      // Canvas lengths are CSS pixels, three quarters of a point each.
      context.font = `${head ? 700 : (weight ?? 400)} ${pt}pt ${SHEET_FONT}`;
      return context.measureText(text).width * 0.75 + spacing;
    }
    const guess = [...text].reduce((sum, c) => sum + (c === c.toLowerCase() ? 0.5 : 0.67), 0);
    return guess * pt + spacing;
  };
}

/**
 * Each column's share of the table, in percent, worked out from the longest thing in it.
 *
 * Every text on the sheet is measured in the font it prints in (`measurer`), against the
 * width the paper leaves inside its margins. Figures and their headings never wrap (".num"),
 * so a figure column gets exactly what its longest entry needs. What is left goes to the text
 * columns in proportion to theirs — a heading over text wraps, so it counts by its longest
 * word, and text past its column's cap wraps rather than taking the page from the columns
 * beside it. Short of room, text gives way first: long entries wrap between words, then
 * words break; a heading or a figure is never cut, unless they alone overrun the paper.
 */
function columnWidths(
  columns: SheetColumn[],
  rows: PublicRowData[],
  paper: PaperSize,
  orientation: Orientation,
): number[] {
  const measure = measurer();
  const bodyPt = parseFloat(TYPE[paper].base);
  // The paper less the margin `@page` keeps on each side, which is the sheet's padding on screen.
  const page = ((widthMm(paper, orientation) - 2 * MARGIN_MM) / 25.4) * 72;
  // Three widths per column, each at least the one before: what it cannot do with less (its
  // heading's longest word, which never breaks, and a figure whole); what keeps its text
  // wrapping between words rather than inside one (its longest word); and what it would
  // like (its longest entry, capped). Figures want the same at every level.
  const levels: [number[], number[], number[]] = [[], [], []];
  for (const column of columns) {
    const words = column.num ? [column.label] : column.label.split(/\s+/);
    const head = Math.max(0, ...words.map((w) => measure(w.toUpperCase(), HEAD_PT, true)));
    let widest = 0;
    let word = 0;
    for (const row of rows) {
      const text = column.text(row);
      widest = Math.max(widest, measure(text, bodyPt, false, column.weight));
      if (!column.num) {
        for (const w of text.split(/\s+/)) word = Math.max(word, measure(w, bodyPt, false, column.weight));
      }
    }
    if (column.cap !== undefined && !column.num) {
      const cap = measure("n".repeat(column.cap), bodyPt, false, column.weight);
      widest = Math.min(widest, cap);
      word = Math.min(word, cap);
    }
    const hard = (column.num ? Math.max(head, widest) : head) + PAD_PT;
    const soft = Math.max(hard, (column.num ? widest : word) + PAD_PT);
    levels[0].push(hard);
    levels[1].push(soft);
    levels[2].push(Math.max(soft, Math.max(head, widest) + PAD_PT));
  }
  const sum = (values: number[]) => values.reduce((total, v) => total + v, 0);
  const [hard, , wanted] = levels;
  let widths: number[];
  if (sum(hard) >= page) {
    // More than the paper holds even at the least: shrink everything alike.
    widths = hard.map((w) => (w / sum(hard)) * page);
  } else if (sum(wanted) <= page) {
    // Room for every entry on one line: the text columns share what is over, as they asked.
    const fixed = sum(columns.map((c, i) => (c.num ? wanted[i] : 0)));
    const text = sum(wanted) - fixed;
    widths = columns.map((c, i) =>
      c.num || text === 0 ? wanted[i] : (wanted[i] / text) * (page - fixed),
    );
  } else {
    // Between two levels: each column gets the lower one, and the room left goes to them by
    // how much more the higher one asks.
    const upper = sum(levels[1]) <= page ? 2 : 1;
    const low = levels[upper - 1];
    const high = levels[upper];
    const spare = page - sum(low);
    const more = sum(high) - sum(low);
    widths = low.map((w, i) => w + (more > 0 ? ((high[i] - w) / more) * spare : 0));
  }
  return widths.map((w) => (w / page) * 100);
}

/** One class's results table, in the sheet's columns at the sheet's widths. */
function ClassResults({
  klass,
  labels,
  columns,
  widths,
}: {
  klass: SheetClass;
  labels: SheetLabels;
  columns: SheetColumn[];
  widths: number[];
}) {
  // A heading takes the column's alignment but not its greying.
  const headClassOf = (column: SheetColumn) =>
    column.num
      ? column.extra === "place"
        ? "place num"
        : "num"
      : column.extra === "mark"
        ? "mark"
        : undefined;
  const classOf = (column: SheetColumn) =>
    [column.num ? "num" : "", column.extra ?? ""].filter(Boolean).join(" ") || undefined;
  return (
    <section className={klass.pageAfter ? "page-after" : undefined}>
      {klass.rows.length === 0 ? (
        <>
          <h2>{klass.name}</h2>
          <p className="empty">{labels.nobody}</p>
        </>
      ) : (
        <table className="aligned">
          <colgroup>
            {columns.map((column, i) => (
              <col key={column.field} style={{ width: `${widths[i].toFixed(2)}%` }} />
            ))}
          </colgroup>
          <thead>
            <tr className="group">
              <th colSpan={columns.length}>{klass.name}</th>
            </tr>
            <tr>
              {columns.map((column) => (
                <th key={column.field} className={headClassOf(column)}>
                  {column.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {klass.rows.map((row, index) => (
              <tr key={row.competitor_id ?? index}>
                {columns.map((column) =>
                  column.field.startsWith("part:") ? (
                    <Fragment key={column.field}>{column.cell(row)}</Fragment>
                  ) : (
                    <td key={column.field} className={classOf(column)}>
                      {column.cell(row)}
                    </td>
                  ),
                )}
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

/**
 * One leg, printed — and it says which control it is.
 *
 * In a band-major table the control was named once, in a column heading above the whole
 * field. Runner-major has no such column: the cell in the third position means control 3 on
 * the first row of a runner's block and control 11 on the second, so a heading could only
 * ever be right for one of them. The label goes in the cell instead, which is also what
 * makes a block readable on its own — the thing that was wanted.
 */
function LegCell({ leg, labels }: { leg: RankedLeg | undefined; labels: SheetLabels }) {
  if (!leg) return <td className="leg pad" />;
  // A punch that answered nothing owed — a neighbouring post taken by mistake, or a second
  // visit to one already counted. It is on the card, so it is on the sheet, and it is
  // marked rather than numbered because it has no place in the course.
  const stray = leg.order == null;
  // The run-in is a leg of the course, not a control on it, so it is named rather than
  // numbered — printing "21 (FINISH)" would read as a twenty-first post somebody had to
  // find.
  if (leg.finish) {
    return (
      <td className="leg runin">
        <div className="at">{labels.finishLeg}</div>
        <div className={leg.legPlace === 1 ? "rankone" : undefined}>
          {asDuration(leg.split_seconds)}
        </div>
        <div className="at">{asDuration(leg.seconds)}</div>
      </td>
    );
  }
  return (
    <td className={stray ? "leg stray" : "leg"}>
      <div className="at">
        {stray ? "✗" : leg.order}
        {leg.control ? <span className="code">({leg.control})</span> : null}
      </div>
      <div className={leg.legPlace === 1 ? "rankone" : undefined}>
        {asDuration(leg.split_seconds)}
      </div>
      <div className="at">{asDuration(leg.seconds)}</div>
    </td>
  );
}

/**
 * **A split table does not fit the width of a page and never has.**
 *
 * A twenty-control course is twenty columns of `0:15` over `3:34`, and at A4 width that runs
 * off the right edge — on screen it scrolls and nobody notices; on paper the last eight legs
 * and the finish time are simply not there. It was rendered and looked at before this
 * existed, which is how it was found.
 *
 * So the course prints in bands, which is what every split printout in the sport does: a
 * band of legs across, then the next band underneath with the names repeated. It fits
 * whatever the course length — a mikrosprint final is twenty and an SI5 can hold thirty-six
 * — and it degrades by growing downwards, which paper has plenty of. Turning the paper
 * sideways buys a wider band rather than a different mechanism, which is why splits default
 * to landscape and why the number below is per orientation.
 */

/**
 * One class's split table: **one block per runner**, their legs wrapping inside it.
 *
 * # Why not one band of the whole field at a time
 *
 * It used to print band by band — every runner's first eight legs, then every runner's next
 * eight underneath. That is compact and it puts a runner's own race in two places separated
 * by the entire field, so on any class bigger than a page the second half of somebody's run
 * is overleaf from the first. A split sheet is read one runner at a time — "where did I lose
 * it" — and that is the one thing the layout made hard.
 *
 * So a runner is a block: their name and time down the left, their legs wrapping across as
 * many rows as the paper needs, and the block kept whole
 * (`break-inside: avoid` on the `tbody`). It costs vertical space, which paper has, and buys
 * a run you can read without turning the page.
 *
 * Every row carries exactly `across` leg cells — padded where the course ran out — so the
 * columns line up down the class and the rowspans beside them stay square.
 */
function ClassSplits({
  klass,
  labels,
  across,
}: {
  klass: SheetClass;
  labels: SheetLabels;
  /** How many legs go across one row — see [`bandWidth`]. */
  across: number;
}) {
  const controls: Control[] = controlsOf(klass.rows);
  const ranked = rank(klass.rows, controls);
  /**
   * **Every punch on the card, not only the ones the course asked for.**
   *
   * The ranking above is built on the course, because a place on a leg only means something
   * where the whole field ran the same leg. What is *printed* is the card: a runner who took
   * a neighbouring post by mistake spent that time, and a sheet that quietly drops the punch
   * shows a run whose splits do not add up to its finish time — which is precisely the
   * moment somebody stops trusting the sheet.
   *
   * This is only possible because the table is runner-major now. A shared column per control
   * could not hold a punch that belongs to one runner alone; a runner's own block can.
   */
  const legsFor = (row: SheetClass["rows"][number]): RankedLeg[] =>
    (ranked.get(row) ?? []).filter((leg) => !isPart(leg));
  /**
   * **The course's legs on their own rows, and what is not on the course after them.**
   * Interleaved in card order, one stray punch pushed every later control of that runner a
   * cell to the right, so the same control stood in different columns from one runner to the
   * next and comparing down the class meant counting. The course now fills the same cells for
   * everybody, and the strays follow the finish on a row of their own, ruled off, starting in
   * the first control's column.
   */
  // `=== null`, not `== null`: a leg with no order at all is a relay's or a day's, not a stray
  // (`PublicSplit::order`).
  const isStray = (leg: RankedLeg) => leg.order === null && !leg.finish;
  const onCourse = (row: SheetClass["rows"][number]) => legsFor(row).filter((leg) => !isStray(leg));
  const strays = (row: SheetClass["rows"][number]) => legsFor(row).filter(isStray);
  // The tallest course decides how many rows of course every block gets, so the columns stay
  // square down the class.
  const widest = Math.max(1, ...klass.rows.map((row) => onCourse(row).length));
  const courseRows = Math.max(1, Math.ceil(widest / across));
  const strayRows = (row: SheetClass["rows"][number]) => Math.ceil(strays(row).length / across);

  return (
    <section>
      {klass.rows.length === 0 || widest === 0 ? (
        <>
          <h2>{klass.name}</h2>
          <p className="empty">{labels.noSplits}</p>
        </>
      ) : (
        <table>
          <thead>
            <tr className="group">
              <th colSpan={(ranked ? 1 : 0) + 1 + across + 1}>{klass.name}</th>
            </tr>
            <tr>
              {ranked ? <th className="place num">{labels.place}</th> : null}
              <th>{labels.name}</th>
              <th colSpan={across}>{labels.legs}</th>
              <th className="num">{labels.time}</th>
            </tr>
          </thead>
          {klass.rows.map((row, index) => {
            const legs = onCourse(row);
            const extra = strays(row);
            const rows = courseRows + strayRows(row);
            const status = statusOf(row);
            return (
              <tbody className="runner" key={row.competitor_id ?? index}>
                {Array.from({ length: courseRows }, (_, band) => (
                  <tr key={band}>
                    {band === 0 ? (
                      <>
                        <td className="place num" rowSpan={rows}>
                          {row.place ?? ""}
                        </td>
                        <td className="who" rowSpan={rows}>
                          {row.name ?? ""}
                          {/* Under the name rather than a column of its own: the legs need
                              the width, and the block is as tall as its legs anyway. */}
                          {row.club ? <div className="at">{row.club}</div> : null}
                        </td>
                      </>
                    ) : null}
                    {Array.from({ length: across }, (_, at) => (
                      <LegCell key={at} leg={legs[band * across + at]} labels={labels} />
                    ))}
                    {band === 0 ? (
                      <td className="num finish" rowSpan={rows}>
                        {status || asDuration(row.time_seconds)}
                        {/* What the wrong controls cost. On the sheet that charges for
                            them, the finish time is the run plus this, and showing only
                            the total invites the question this answers. */}
                        {row.penalty_seconds ? (
                          <div className="at">+{asDuration(row.penalty_seconds)}</div>
                        ) : null}
                      </td>
                    ) : null}
                  </tr>
                ))}
                {Array.from({ length: strayRows(row) }, (_, band) => (
                  <tr key={`stray-${band}`} className={band === 0 ? "strays" : undefined}>
                    {Array.from({ length: across }, (_, at) => (
                      <LegCell key={at} leg={extra[band * across + at]} labels={labels} />
                    ))}
                  </tr>
                ))}
              </tbody>
            );
          })}
        </table>
      )}
    </section>
  );
}

/** Every word on the sheet, so the page can translate them and this file need not. */
export interface SheetLabels {
  place: string;
  name: string;
  club: string;
  /** Column heading for a row's class, on a sheet grouped by something else. */
  klass: string;
  start: string;
  /** Where a start time would be, for a runner in a class that starts when ready. */
  freeStart: string;
  /** Where the place would be, for a run out of competition: "VK" on a Hungarian list. */
  outOfCompetition: string;
  /** Where the name would be, for a place on a start list held for nobody yet. */
  vacant: string;
  /** Start-list columns the page may add: the bib, the SI card, whether the card is hired. */
  bib: string;
  card: string;
  hire: string;
  time: string;
  behind: string;
  /**
   * A class with nothing in it yet.
   *
   * The **page** chooses the words, because only it knows which sheet this is: an empty class
   * has no rows to read the answer off, and "nobody has finished" printed on a start list
   * before the race is a sentence about the wrong thing.
   */
  nobody: string;
  noSplits: string;
  /** The word for a total made of parts, which is not the same word as one round's time. */
  total: string;
  /** Heading over the block of legs on a split sheet. */
  legs: string;
  /** Column heading for what the wrong controls cost, on the round that charges. */
  penalty: string;
  /** What the last control to the line is called on a split sheet. */
  finishLeg: string;
  /**
   * The heading over one part's column, given the part's own name.
   *
   * A function because the names come from the *format* — "Qualification", "Final", a stage
   * race's days — and are translated against its catalogue rather than the application's.
   */
  part: (name: string) => string;
}

/**
 * The whole sheet: one stage, every class, results or splits.
 *
 * Classes in the order `public_view` returned them, which is the order the format put them
 * in — the same order they are met everywhere else in the event.
 */
export function PrintableSheet({
  heading,
  classes,
  splits = false,
  labels,
  paper = "a4",
  orientation = "portrait",
  columns: chosen,
}: {
  heading: SheetHeading;
  classes: SheetClass[];
  splits?: boolean;
  /** What to print, in order, from `printableColumns`. Absent, every column it offers. */
  columns?: SheetColumn[];
  labels: SheetLabels;
  paper?: PaperSize;
  orientation?: Orientation;
}) {
  const across = bandWidth(paper, orientation);
  const everyRow = classes.flatMap((klass) => klass.rows);
  const columns = splits ? [] : (chosen ?? printableColumns(everyRow, labels));
  const widths = columnWidths(columns, everyRow, paper, orientation);
  return (
    <div className={splits ? "sheet splits" : "sheet"}>
      <Heading heading={heading} />
      {classes.map((klass) =>
        splits ? (
          <ClassSplits key={klass.id} klass={klass} labels={labels} across={across} />
        ) : (
          <ClassResults
            key={klass.id}
            klass={klass}
            labels={labels}
            columns={columns}
            widths={widths}
          />
        ),
      )}
    </div>
  );
}
