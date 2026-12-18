/**
 * A [`SlipDoc`] as the bytes a thermal printer understands.
 *
 * The second of the two compilers over the document, and the reason the document exists:
 * you cannot derive 32 monospace columns from arbitrary HTML and CSS, so for as long as a
 * template *was* HTML this path could not read it and printed a layout written out longhand
 * instead. On Android it is the only path that puts anything on paper at all.
 * `docs/PRINT_TEMPLATES.md` has the whole of it.
 *
 * Layout happens as **lines of text** first and bytes second. The editor's thermal preview
 * renders the same lines, so what an administrator sees before saving is the arithmetic the
 * printer will do rather than an impression of it.
 *
 * No React and no message catalogue here, matching `escpos.ts`: both are imported by a
 * check script running in a bare node.
 */

import {
  align,
  grow,
  inlineText,
  isDouble,
  PAPER,
  shares,
  size,
  visibleBlocks,
  weight,
  qrLayout,
  qrSize,
  type Align,
  type Block,
  type Paper,
  type RowBlock,
  type SlipDoc,
  type SplitsBlock,
  type TextBlock,
} from "./doc.ts";
import { CMD, encode, endOfSlip, startOfSlip, TAIL_FEED_DOTS } from "./escpos.ts";
import { LINE_DOTS, moduleDots, qrStrips, type Strip } from "./qrBits.ts";
import type { SlipData } from "./render";

const LF = 0x0a;
const GS = 0x1d;

/** A font-A line at 203dpi is 24 dots. What a `space` block's millimetres are spent on. */
const LINE_MM = 3;

/**
 * Printer dots per QR module.
 *
 * Five, at 203dpi, is about 0.62mm a module — so the short address a slip carries comes out
 * around 28mm, which is what a phone wants and what fits a 58mm roll. The **printed size
 * follows the address**, because the number of modules does; that is why the link on a slip
 * is the short `/r/{event}/{competitor}` form and not the query-string one.
 */
const QR_MODULE_DOTS = 5;

/** One line as it will be printed, before it is bytes. */
export interface ThermalLine {
  text: string;
  bold: boolean;
  /** Double width and height, which halves how many characters fit. */
  double: boolean;
  align: Align;
  /**
   * An address to draw as a QR code instead of printing the text.
   *
   * The printer draws it, from the address: unlike the browser, which is handed a square
   * somebody else drew because the frame it prints in runs no scripts.
   */
  qr?: string;
  /** Dots per module for [`qr`](Self::qr), from the block's size. Absent is the default. */
  qrModule?: number;
  /**
   * A strip of image printed at the head of the line, the text after it — a QR code with words
   * beside it (`qrBits.ts`). Its lines are printed 24 dots apart, so the strips meet.
   */
  strip?: Strip;
}

/** How many characters a line of this size fits on this paper. */
export function lineWidth(columns: number, double: boolean): number {
  return double ? Math.floor(columns / 2) : columns;
}

/**
 * Text into one cell of a known width.
 *
 * **Truncation has a direction.** A right-aligned cell keeps its tail, a left-aligned one
 * keeps its head: the right of a row is a number and half a number is a wrong number, while
 * half a name is still recognisable. This is `escpos.ts`'s `twoColumns` rule, generalised.
 */
function pad(text: string, width: number, at: Align): string {
  if (width <= 0) return "";
  const cut =
    text.length <= width ? text : at === "right" ? text.slice(-width) : text.slice(0, width);
  const room = width - cut.length;
  if (at === "right") return " ".repeat(room) + cut;
  if (at === "centre") {
    const left = Math.floor(room / 2);
    return " ".repeat(left) + cut + " ".repeat(room - left);
  }
  return cut + " ".repeat(room);
}

/**
 * A `row`: cells that take what they need, and a last cell against the end of the line.
 *
 * Where they do not all fit, the longest gives way first — the right of a row is usually a
 * number and the left is usually a name, and a name is the one that is still recognisable
 * with its tail gone. See [`RowBlock`] for why there are no shares to divide by.
 */
function fluidRow(cells: { text: string; align: Align }[], columns: number): string {
  const width = cells.map((c) => c.text.length);
  let over = width.reduce((a, b) => a + b, 0) - columns;
  while (over > 0) {
    let widest = 0;
    for (let i = 1; i < width.length; i += 1) if (width[i] > width[widest]) widest = i;
    if (width[widest] <= 0) break;
    width[widest] -= 1;
    over -= 1;
  }
  // Whatever nobody wanted goes to the last cell, where it is leading spaces in front of a
  // right-aligned number and invisible trailing ones behind anything else.
  if (over < 0) width[width.length - 1] -= over;
  return cells.map((c, i) => pad(c.text, width[i], c.align)).join("");
}

/** A `splits` row, which is a grid: the columns must line up down the roll, so nothing moves. */
function fixedRow(cells: { text: string; align: Align }[], widths: number[]): string {
  return cells.map((c, i) => pad(c.text, widths[i], c.align)).join("");
}

/** Text too long for the paper, broken at spaces where there are any and anywhere where not. */
function wrap(text: string, width: number): string[] {
  if (width <= 0) return [""];
  const out: string[] = [];
  for (const paragraph of text.split("\n")) {
    let line = "";
    for (const word of paragraph.split(" ")) {
      let piece = word;
      while (piece.length > width) {
        if (line !== "") {
          out.push(line);
          line = "";
        }
        out.push(piece.slice(0, width));
        piece = piece.slice(width);
      }
      if (line === "") line = piece;
      else if (line.length + 1 + piece.length <= width) line += ` ${piece}`;
      else {
        out.push(line);
        line = piece;
      }
    }
    out.push(line);
  }
  return out;
}

function textLines(block: TextBlock, data: SlipData, columns: number): ThermalLine[] {
  const double = isDouble(size(block));
  const bold = weight(block) === "bold" || size(block) === "large";
  return wrap(inlineText(block.parts, data), lineWidth(columns, double)).map((text) => ({
    text,
    bold,
    double,
    align: align(block),
  }));
}

function rowLines(block: RowBlock, data: SlipData, columns: number): ThermalLine[] {
  const cells = block.cells.map((cell) => ({
    text: inlineText(cell.block.parts, data),
    align: align(cell.block),
  }));
  // A row is one line whichever way it is aligned, because it was laid out to the full
  // width — so nothing here sets the printer's own alignment.
  return [{ text: fluidRow(cells, columns), bold: false, double: false, align: "left" }];
}

function splitsLines(block: SplitsBlock, data: SlipData, columns: number): ThermalLine[] {
  const widths = shares(block.columns.map(grow), columns);
  const lines: ThermalLine[] = [];
  if (block.header) {
    lines.push({
      text: fixedRow(
        block.columns.map((c) => ({ text: c.label ?? "", align: align(c) })),
        widths,
      ),
      bold: false,
      double: false,
      align: "left",
    });
  }
  for (const split of data.splits) {
    lines.push({
      text: fixedRow(
        block.columns.map((c) => ({ text: split[c.field] ?? "", align: align(c) })),
        widths,
      ),
      bold: false,
      double: false,
      align: "left",
    });
  }
  return lines;
}

/**
 * The document, as the lines a printer will put on the roll.
 *
 * One block produces nothing here and says so in the editor rather than in a manual: `html`,
 * because verbatim markup has no meaning in 32 characters.
 */
export function thermalLines(doc: SlipDoc, data: SlipData): ThermalLine[] {
  const paper = PAPER[doc.paper] ?? PAPER["58mm"];
  const plain = (text: string): ThermalLine => ({
    text,
    bold: false,
    double: false,
    align: "left",
  });
  const out: ThermalLine[] = [];
  for (const block of visibleBlocks(doc, data)) {
    out.push(...blockLines(block, data, paper, plain));
  }
  return out;
}

function blockLines(
  block: Block,
  data: SlipData,
  paper: Paper,
  plain: (text: string) => ThermalLine,
): ThermalLine[] {
  const columns = paper.columns;
  switch (block.t) {
    case "text":
      return textLines(block, data, columns);
    case "row":
      return rowLines(block, data, columns);
    case "splits":
      return splitsLines(block, data, columns);
    case "qr": {
      const code = data.qr[0];
      const module = moduleDots(code.link, qrSize(block, paper));
      const words = [
        ...(block.text ?? "").split("\n").filter((line) => line.trim() !== ""),
        ...(block.caption !== false && code.caption ? [code.caption] : []),
      ];
      if (qrLayout(block) === "beside") {
        const { strips, chars } = qrStrips(code.link, module);
        // One space between the square and the words, which the quiet zone mostly is already.
        const room = columns - chars - 1;
        const text = room > 0 ? words.flatMap((w) => wrap(w, room)) : [];
        // Words vertically centred on the square, as far as whole lines go.
        const top = Math.max(0, Math.floor((strips.length - text.length) / 2));
        const lines: ThermalLine[] = strips.map((strip, i) => ({
          text: text[i - top] === undefined ? "" : ` ${text[i - top]}`,
          bold: false,
          double: false,
          align: "left",
          strip,
        }));
        // Words the square was too short for, carried on under it at the same indent.
        for (const rest of text.slice(strips.length - top)) {
          lines.push(plain(`${" ".repeat(chars + 1)}${rest}`));
        }
        return lines;
      }
      const lines: ThermalLine[] = [
        { text: "", bold: false, double: false, align: "centre", qr: code.link, qrModule: module },
      ];
      lines.push(
        ...words.flatMap((w) => wrap(w, columns)).map((text) => ({
          text,
          bold: false,
          double: false,
          align: "centre" as Align,
        })),
      );
      return lines;
    }
    case "rule":
      return [plain("-".repeat(columns))];
    case "space":
      return Array.from({ length: Math.max(1, Math.round(block.mm / LINE_MM)) }, () =>
        plain(""),
      );
    default:
      return [];
  }
}

const ALIGN_CMD = { left: CMD.left, centre: CMD.centre, right: [0x1b, 0x61, 0x02] } as const;

/**
 * `GS ( k`, the four commands that put a QR code on a receipt.
 *
 * Model, module size, correction level, then the data into the printer's symbol store, then
 * one command to print what is stored. A printer with no QR support answers none of them and
 * prints nothing, which is why the address is printed under the code as well: a slip whose
 * square did not come out still tells somebody where to go.
 *
 * The data command's length covers `cn fn m` as well as the payload, which is the off-by-three
 * every implementation of this gets wrong once.
 */
function qrCommands(link: string, module = QR_MODULE_DOTS): number[] {
  const payload = Array.from(new TextEncoder().encode(link));
  const length = payload.length + 3;
  return [
    GS, 0x28, 0x6b, 0x04, 0x00, 0x31, 0x41, 0x32, 0x00, // model 2
    GS, 0x28, 0x6b, 0x03, 0x00, 0x31, 0x43, module, // module size, in dots
    GS, 0x28, 0x6b, 0x03, 0x00, 0x31, 0x45, 0x31, // correction level M
    GS, 0x28, 0x6b, length & 0xff, (length >> 8) & 0xff, 0x31, 0x50, 0x30, ...payload,
    GS, 0x28, 0x6b, 0x03, 0x00, 0x31, 0x51, 0x30, // print it
  ];
}

/** The lines as bytes, with the feed and the cut that get the last of them out of the machine. */
export function docToEscPos(doc: SlipDoc, data: SlipData): Uint8Array {
  const out: number[] = [];
  out.push(...startOfSlip());

  let at: Align = "left";
  let bold = false;
  let double = false;
  // Lines carrying image strips are printed 24 dots apart, so the strips meet; the printer's
  // own spacing (a little more) everywhere else.
  let tight = false;
  for (const line of thermalLines(doc, data)) {
    if (Boolean(line.strip) !== tight) {
      out.push(...(line.strip ? [0x1b, 0x33, LINE_DOTS] : [0x1b, 0x32]));
      tight = Boolean(line.strip);
    }
    if (line.align !== at) {
      out.push(...ALIGN_CMD[line.align]);
      at = line.align;
    }
    if (line.double !== double) {
      out.push(...(line.double ? CMD.large : CMD.normal));
      double = line.double;
      // `ESC !` carries the emphasis bit too, so the size command has just cleared it.
      bold = false;
    }
    if (line.bold !== bold) {
      out.push(...(line.bold ? CMD.bold : CMD.notBold));
      bold = line.bold;
    }
    if (line.qr !== undefined) {
      out.push(...qrCommands(line.qr, line.qrModule));
      continue;
    }
    if (line.strip) {
      // `ESC * 33`: 24-dot double density, the head's full resolution; width in dots, then
      // three bytes a column. The text that follows prints on the same line, after it.
      const { width, columns } = line.strip;
      out.push(0x1b, 0x2a, 33, width & 0xff, (width >> 8) & 0xff, ...columns);
    }
    out.push(...encode(line.text), LF);
  }

  if (tight) out.push(0x1b, 0x32);
  // Paper past the head, then the cut. See [`TAIL_FEED_DOTS`] for how far past, and for what it
  // looks like when it is not far enough.
  out.push(...CMD.normal, ...CMD.left, ...CMD.feedDots(TAIL_FEED_DOTS), ...endOfSlip());
  return new Uint8Array(out);
}

/** The same lines as text, for the editor's thermal preview and for the checks. */
export function thermalText(doc: SlipDoc, data: SlipData): string {
  const columns = PAPER[doc.paper].columns;
  return thermalLines(doc, data)
    .map((line) =>
      line.strip
        ? `[${"#".repeat(Math.max(0, Math.round(line.strip.width / 12) - 2))}]${line.text}`
        : pad(line.qr === undefined ? line.text : "[QR]", lineWidth(columns, line.double), line.align),
    )
    .join("\n");
}
