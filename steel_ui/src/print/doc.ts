/**
 * A slip's layout, as a document rather than as markup.
 *
 * The whole of the reasoning is in `docs/PRINT_TEMPLATES.md`; what matters at this file's
 * own level is that **every choice which shows on paper is decided here**, so that the two
 * compilers over it — `docToHtml.ts` for the browser, `docToEscPos.ts` for a thermal
 * printer — cannot disagree about a proportion, a truncation or a size. A preview that does
 * not predict the paper is worse than no preview.
 */

import type { SlipData } from "./render.ts";

/** The rolls a slip may be drawn for. */
export type PaperId = "58mm" | "80mm";

export interface Paper {
  id: PaperId;
  /** What the roll is called, and what it measures. */
  rollMm: number;
  /**
   * How much of it a head can reach — measured against a ruler, not derived from the roll.
   * Going wider does not reach further, it silently loses the right of every line.
   */
  widthMm: number;
  /** Characters across one line in the printer's font A. */
  columns: number;
  /** The QR square. It does not grow with the paper: 24mm is enough for a phone at 203dpi. */
  qrMm: number;
}

export const PAPER: Record<PaperId, Paper> = {
  "58mm": { id: "58mm", rollMm: 58, widthMm: 47, columns: 32, qrMm: 24 },
  "80mm": { id: "80mm", rollMm: 80, widthMm: 71, columns: 48, qrMm: 24 },
};

export const PAPER_IDS: PaperId[] = ["58mm", "80mm"];

/**
 * Named, because a thermal printer has three sizes and no way to round to them visibly.
 *
 * A document that said `13px` would have to be rounded by a rule nobody could see, and the
 * club would find out about the rounding on paper. Only `huge` is double on the thermal
 * side; see the table in `docs/PRINT_TEMPLATES.md`.
 */
export type Size = "small" | "normal" | "medium" | "large" | "huge";

export type Weight = "normal" | "bold";
export type Align = "left" | "centre" | "right";

/** Point size and line height, for the browser. The thermal side reads only [`isDouble`]. */
export const SIZES: Record<Size, { px: number; line: number }> = {
  small: { px: 9, line: 1.25 },
  normal: { px: 11, line: 1.35 },
  medium: { px: 12, line: 1.3 },
  large: { px: 15, line: 1.2 },
  huge: { px: 17, line: 1.15 },
};

/** The one size a printer sets double width and height for. */
export function isDouble(size: Size): boolean {
  return size === "huge";
}

/**
 * The paths off [`SlipData`] a document may place.
 *
 * A union rather than a string, so a field the editor offers is a field that exists and a
 * typo is a build error rather than a blank on a piece of paper.
 */
export type FieldPath =
  | "event.name"
  | "event.date"
  | "stage.name"
  | "competitor.name"
  | "competitor.club"
  | "competitor.team"
  | "event.password"
  | "class.name"
  | "result.headline"
  | "result.place"
  | "result.finished"
  | "result.time"
  | "result.status"
  | "result.penalties"
  | "result.penalty_time"
  | "card"
  | "card_battery"
  | "started_at"
  | "finished_at"
  | "printed_at";

export const FIELDS: FieldPath[] = [
  "event.name",
  "event.date",
  "stage.name",
  "competitor.name",
  "competitor.club",
  "competitor.team",
  "event.password",
  "class.name",
  "result.headline",
  "result.place",
  "result.finished",
  "result.time",
  "result.status",
  "result.penalties",
  "result.penalty_time",
  "card",
  "card_battery",
  "started_at",
  "finished_at",
  "printed_at",
];

/** One punch's columns. The only list a slip has, which is why it is a block of its own. */
export type SplitField = "order" | "control" | "split" | "elapsed";

export const SPLIT_FIELDS: SplitField[] = ["order", "control", "split", "elapsed"];

/** A run of text: something typed, or something off the card read. */
export type Inline = { text: string } | { field: FieldPath };

export interface TextBlock {
  t: "text";
  parts: Inline[];
  size?: Size;
  weight?: Weight;
  align?: Align;
}

/**
 * Cells side by side — the flex, declared rather than written as CSS.
 *
 * A cell is a [`TextBlock`] and not any block: on 47mm there is no second dimension, and a
 * row of rows would be a promise the paper cannot keep.
 *
 * **No weights.** A cell takes what it needs and whatever nobody wanted ends up in front of
 * the last one, so the number at the end sits against the edge of the paper. A share per
 * cell was a number only the printer could honour — CSS has no way to say "take your share
 * only if you want it" — and the browser wrapped a two-word label onto two lines while the
 * printer had room for it on one. Proportions belong to [`SplitsBlock`], which is a grid.
 */
export interface RowBlock {
  t: "row";
  cells: { block: TextBlock }[];
}

export interface SplitColumn {
  field: SplitField;
  grow?: number;
  align?: Align;
  /** The heading. Typed by whoever wrote the template, in whatever language it is in. */
  label?: string;
}

export interface SplitsBlock {
  t: "splits";
  columns: SplitColumn[];
  header?: boolean;
  size?: Size;
}

export interface QrBlock {
  t: "qr";
  /** Whether the address is printed as well. Absent is yes. */
  caption?: boolean;
  /** The square's side in millimetres; absent is the paper's own (`Paper.qrMm`). */
  size?: number;
  /**
   * Where the words go: `below` the code, centred, or `beside` it on the right — which keeps a
   * small code and its address to a few lines of roll. Absent is below.
   */
  layout?: "below" | "beside";
  /** Words of the template's own beside or under the code ("Your results:"); lines as typed. */
  text?: string;
}

/** The smallest and largest square a QR block may ask for, in millimetres. */
export const QR_MM = { min: 12, max: 30 } as const;

/** A QR block's square, in millimetres, within [`QR_MM`]. */
export function qrSize(block: QrBlock, paper: Paper): number {
  const asked = Number(block.size);
  if (!Number.isFinite(asked) || asked <= 0) return paper.qrMm;
  return Math.min(QR_MM.max, Math.max(QR_MM.min, asked));
}

/** A QR block's layout. */
export function qrLayout(block: QrBlock): "below" | "beside" {
  return block.layout === "beside" ? "beside" : "below";
}

export interface RuleBlock {
  t: "rule";
}

export interface SpaceBlock {
  t: "space";
  mm: number;
}

/**
 * Verbatim HTML, for the club that wants something no block covers.
 *
 * Nothing here draws it — see `docs/PRINT_TEMPLATES.md` for what the thermal side does with
 * a block that is markup, and why the editor has to say so on the block itself.
 */
export interface HtmlBlock {
  t: "html";
  html: string;
}

export type Block =
  | TextBlock
  | RowBlock
  | SplitsBlock
  | QrBlock
  | RuleBlock
  | SpaceBlock
  | HtmlBlock;

export interface SlipDoc {
  paper: PaperId;
  blocks: Block[];
}

/** The kinds, in the order an editor should offer them. */
export const BLOCK_KINDS: Block["t"][] = [
  "text",
  "row",
  "splits",
  "rule",
  "space",
  "qr",
  "html",
];

// ---------------------------------------------------------------------------------------
// Reading a document. Both compilers go through these, which is what keeps them agreeing.
// ---------------------------------------------------------------------------------------

/** One field off a card read, as text. Missing is empty, never `undefined`. */
export function fieldValue(data: SlipData, path: FieldPath): string {
  let at: unknown = data;
  for (const part of path.split(".")) {
    if (at === null || typeof at !== "object") return "";
    at = (at as Record<string, unknown>)[part];
  }
  return at === null || at === undefined || typeof at === "object" ? "" : String(at);
}

/** A run of inlines, filled in. Plain text — escaping is the HTML compiler's business. */
export function inlineText(parts: Inline[], data: SlipData): string {
  return parts.map((p) => ("text" in p ? p.text : fieldValue(data, p.field))).join("");
}

/**
 * Whether a block has anything to say about *this* card read.
 *
 * The document has no conditionals, and this is what stands in for them: **a block that
 * names fields and whose fields are all empty is not printed**, while a block of typed text
 * always is. So the round disappears on a race that has one run each, and the penalties row
 * disappears where nothing was charged, without either of them being a condition somebody
 * has to write. A block naming no field at all — a rule, a heading — is unconditional,
 * which is the other half of the same rule.
 */
export function renders(block: Block, data: SlipData): boolean {
  switch (block.t) {
    case "text":
      return speaks(block.parts, data);
    case "row":
      // The row whole, not cell by cell: a label beside an empty field is a row saying
      // nothing, and dropping only the empty cell would change what the rest lines up with.
      return speaks(
        block.cells.flatMap((c) => c.block.parts),
        data,
      );
    case "splits":
      return data.splits.length > 0 && block.columns.length > 0;
    case "qr":
      return data.qr.length > 0;
    default:
      return true;
  }
}

/**
 * The blocks that will actually be on the paper, in order.
 *
 * Both compilers go through this rather than filtering for themselves, so what is printed is
 * one decision. Beyond dropping what has nothing to say, it collapses **a dividing line that
 * ended up against another one**, and drops one left at the very end: a run with no splits
 * takes the grid away and would otherwise leave the two rules that were around it stacked,
 * which reads as a mistake rather than as an empty section.
 */
export function visibleBlocks(doc: SlipDoc, data: SlipData): Block[] {
  const out: Block[] = [];
  for (const block of doc.blocks) {
    if (!renders(block, data)) continue;
    if (block.t === "rule" && out[out.length - 1]?.t === "rule") continue;
    out.push(block);
  }
  while (out.length > 0 && out[out.length - 1].t === "rule") out.pop();
  return out;
}

/** True when the parts are typed text, or name a field that has something in it. */
function speaks(parts: Inline[], data: SlipData): boolean {
  if (parts.length === 0) return false;
  const fields = parts.filter((p) => "field" in p);
  if (fields.length === 0) return parts.some((p) => "text" in p && p.text !== "");
  return fields.some((p) => "field" in p && fieldValue(data, p.field) !== "");
}

/**
 * A total split by weight — 100 for percentages, 32 for characters.
 *
 * **This is the whole of "the preview predicts the paper".** A row's proportions and a
 * splits column's proportions are one set of numbers going through one function, so the
 * browser and the printer cannot round them differently.
 *
 * Largest remainder, ties to the lower index, and nothing ends up with nothing: a column of
 * width zero is a column that silently stops printing.
 */
export function shares(grows: number[], total: number): number[] {
  const n = grows.length;
  if (n === 0) return [];
  const weights = grows.map((g) => (Number.isFinite(g) && g > 0 ? g : 0));
  const sum = weights.reduce((a, b) => a + b, 0);
  const even = sum <= 0;
  const exact = weights.map((w) => ((even ? 1 / n : w / sum) * total));
  const out = exact.map((x) => Math.floor(x));
  let left = total - out.reduce((a, b) => a + b, 0);
  const order = exact
    .map((x, i) => ({ i, frac: x - Math.floor(x) }))
    .sort((a, b) => b.frac - a.frac || a.i - b.i);
  for (let k = 0; left > 0; k = (k + 1) % n) {
    out[order[k].i] += 1;
    left -= 1;
  }
  // Anything that came out with nothing borrows one from whoever has the most. Only
  // possible when the total is smaller than the number of columns, which is a template
  // nobody should have written and still must not print blanks.
  for (let i = 0; i < n; i += 1) {
    if (out[i] > 0) continue;
    let widest = 0;
    for (let j = 1; j < n; j += 1) if (out[j] > out[widest]) widest = j;
    if (out[widest] <= 1) break;
    out[widest] -= 1;
    out[i] = 1;
  }
  return out;
}

export const size = (b: { size?: Size }): Size => b.size ?? "normal";
export const weight = (b: { weight?: Weight }): Weight => b.weight ?? "normal";
export const align = (b: { align?: Align }): Align => b.align ?? "left";
export const grow = (c: { grow?: number }): number => c.grow ?? 1;

/** A deep copy, for an editor that edits a draft and saves it whole. */
export function cloneDoc(doc: SlipDoc): SlipDoc {
  return JSON.parse(JSON.stringify(doc)) as SlipDoc;
}

/** Whether a stored value is a document rather than something else that parsed as JSON. */
export function isSlipDoc(value: unknown): value is SlipDoc {
  if (value === null || typeof value !== "object") return false;
  const doc = value as Partial<SlipDoc>;
  return (
    typeof doc.paper === "string" &&
    doc.paper in PAPER &&
    Array.isArray(doc.blocks) &&
    doc.blocks.every((b) => b !== null && typeof b === "object" && typeof b.t === "string")
  );
}

const text = (
  parts: Inline[],
  props: { size?: Size; weight?: Weight; align?: Align } = {},
): TextBlock => ({ t: "text", parts, ...props });

const labelled = (label: string, field: FieldPath): RowBlock => ({
  t: "row",
  cells: [
    { block: text([{ text: label }]) },
    { block: text([{ field }], { align: "right" }) },
  ],
});

/**
 * What a deployment prints before anybody has drawn its own.
 *
 * The same slip the built-in HTML draws, redrawn as blocks — not byte for byte, because
 * the two paths had drifted: the browser's headed the paper left-aligned and never named
 * the round on the thermal side, the printer's centred it and did. Where they disagreed
 * this takes the better of the two.
 *
 * Every field it names exists for every format, so an event type nobody has customised
 * still gets a usable slip.
 */
/**
 * The words the built-in slip prints beside its fields, in somebody's language.
 *
 * Passed in rather than written into the layout: the language is the reader's, known only
 * where there is an intl — `labels.ts`. Written in, they printed "Place" and "Leg" on every
 * slip at a Hungarian finish.
 */
export interface DocWords {
  place: string;
  finished: string;
  status: string;
  penalties: string;
  penaltyTime: string;
  control: string;
  leg: string;
  time: string;
  start: string;
  finish: string;
  /** Beside the results password, where the event has one. */
  password: string;
}

export const ENGLISH_WORDS: DocWords = {
  place: "Place",
  finished: "Finished",
  status: "Status",
  penalties: "Penalties",
  penaltyTime: "Penalty time",
  control: "Control",
  leg: "Leg",
  time: "Time",
  start: "Start",
  finish: "Finish",
  password: "Password",
};

/** The built-in slip, its labels in `words`. */
export function defaultDoc(words: DocWords = ENGLISH_WORDS): SlipDoc {
  return {
    paper: "58mm",
    blocks: [
      text([{ field: "event.name" }], { size: "medium", weight: "bold", align: "centre" }),
      text([{ field: "event.date" }], { size: "small", align: "centre" }),
      // Which run of the day this was. A runner holding two slips carrying the same event,
      // class and card number tells them apart by this line and nothing else — and on a race
      // with one run each it disappears by itself, because its only field is empty.
      text([{ field: "stage.name" }], { weight: "bold", align: "centre" }),
      { t: "rule" },
      text([{ field: "competitor.name" }], { size: "large", weight: "bold" }),
      // The team, where there are teams — gone on its own where there are not.
      text([{ field: "competitor.team" }], { weight: "bold" }),
      text([{ field: "competitor.club" }], { size: "small" }),
      {
        t: "row",
        cells: [
          { block: text([{ field: "class.name" }], { weight: "bold" }) },
          { block: text([{ text: "#" }, { field: "card" }], { align: "right" }) },
        ],
      },
      { t: "rule" },
      // The time, or on a run that has none the reason. One field, decided before the
      // template ever sees it — see `result.headline`.
      text([{ field: "result.headline" }], { size: "huge", weight: "bold", align: "centre" }),
      labelled(words.place, "result.place"),
      // Of how many: the place means more beside it, and while the race is on it says how
      // many of the class are in so far.
      labelled(words.finished, "result.finished"),
      labelled(words.status, "result.status"),
      // Both halves of a charged run, and each row gone where its own field is empty: the
      // count is what the runner did, the time is what it did to their result.
      labelled(words.penalties, "result.penalties"),
      labelled(words.penaltyTime, "result.penalty_time"),
      // A SIAC with a low battery: said where the runner is already looking, and gone when not.
      text([{ field: "card_battery" }], { weight: "bold", align: "centre" }),
      { t: "rule" },
      {
        t: "splits",
        header: true,
        columns: [
          { field: "order", grow: 13, label: "#" },
          { field: "control", grow: 21, label: words.control },
          { field: "split", grow: 33, align: "right", label: words.leg },
          { field: "elapsed", grow: 33, align: "right", label: words.time },
        ],
      },
      { t: "rule" },
      labelled(words.start, "started_at"),
      labelled(words.finish, "finished_at"),
      text([{ field: "printed_at" }], { size: "small", align: "centre" }),
      // The results password, for typing in: the code below already carries it.
      labelled(words.password, "event.password"),
      { t: "qr", caption: true },
    ],
  };
}

/** The built-in slip in English — the editor's starting point and the checks' fixture. */
export const DEFAULT_DOC: SlipDoc = defaultDoc();
