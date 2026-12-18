/**
 * A [`SlipDoc`] as the HTML a browser prints.
 *
 * One of the two compilers over the document; the other is `docToEscPos.ts`. Neither knows
 * anything the other does not — every proportion and every size comes out of `doc.ts` — and
 * `docs/PRINT_TEMPLATES.md` says why that rule is the whole design.
 *
 * **The document carries no stylesheet.** This emits one, from the paper and the blocks. A
 * document that could carry free CSS could not be drawn faithfully by an editor and could
 * not be compiled to bytes, which is the point of it not being HTML in the first place.
 *
 * Everything is **black**: a thermal head is one bit deep, so `#444` at 203dpi is a dither
 * pattern rather than a lighter grey, and at 9px that is a smudge. Hierarchy is size and
 * weight only.
 */

import {
  align,
  grow,
  inlineText,
  PAPER,
  qrLayout,
  qrSize,
  shares,
  SIZES,
  size,
  visibleBlocks,
  weight,
  type Block,
  type RowBlock,
  type SlipDoc,
  type SplitsBlock,
  type TextBlock,
} from "./doc.ts";
import { escapeHtml, type SlipData } from "./render.ts";

/**
 * A card read whose every value is its own name, for compiling a template.
 *
 * One split and one code, because a loop needs a body and one row is a body; the `{{#each}}`
 * around them is put on by whatever emitted the row.
 */
const PLACEHOLDERS: SlipData = {
  event: { name: "{{event.name}}", date: "{{event.date}}", password: "{{event.password}}" },
  competitor: { name: "{{competitor.name}}", club: "{{competitor.club}}", team: "{{competitor.team}}" },
  class: { name: "{{class.name}}" },
  stage: { name: "{{stage.name}}" },
  result: {
    place: "{{result.place}}",
    time: "{{result.time}}",
    headline: "{{result.headline}}",
    status: "{{result.status}}",
    penalties: "{{result.penalties}}",
    penalty_time: "{{result.penalty_time}}",
    finished: "{{result.finished}}",
  },
  card: "{{card}}",
  card_battery: "{{card_battery}}",
  started_at: "{{started_at}}",
  finished_at: "{{finished_at}}",
  printed_at: "{{printed_at}}",
  splits: [
    { order: "{{order}}", control: "{{control}}", split: "{{split}}", elapsed: "{{elapsed}}" },
  ],
  qr: [{ image: "{{image}}", caption: "{{caption}}", link: "{{link}}" }],
};

/** CSS `text-align` for one of ours. The document says *centre*; CSS says *center*. */
const CSS_ALIGN = { left: "left", centre: "center", right: "right" } as const;

function styleOf(block: TextBlock): string {
  const { px, line } = SIZES[size(block)];
  const parts = [`font-size:${px}px`, `line-height:${line}`];
  if (weight(block) === "bold") parts.push("font-weight:bold");
  parts.push(`text-align:${CSS_ALIGN[align(block)]}`);
  return parts.join(";");
}

function textHtml(block: TextBlock, data: SlipData): string {
  return `<div style="${styleOf(block)}">${escapeHtml(inlineText(block.parts, data))}</div>`;
}

/**
 * The flex.
 *
 * `flex: 0 1 auto` with `margin-left: auto` on the last cell, which is CSS for exactly what
 * `fluidRow` does in `docToEscPos.ts` — see [`RowBlock`] for why there is no share to divide
 * by here.
 *
 * `min-width: 0` because a flex item's default minimum is its content, and a club name with
 * no spaces in it would push the times off the side of the paper rather than wrap.
 */
function rowHtml(block: RowBlock, data: SlipData): string {
  const last = block.cells.length - 1;
  const cells = block.cells
    .map(
      (cell, i) =>
        `<div style="flex:0 1 auto;min-width:0;` +
        `${i === last && last > 0 ? "margin-left:auto;" : ""}${styleOf(cell.block)}">` +
        `${escapeHtml(inlineText(cell.block.parts, data))}</div>`,
    )
    .join("");
  return `<div style="display:flex;align-items:baseline">${cells}</div>`;
}

/**
 * The one list a slip has, as a table.
 *
 * Percentages rather than millimetres, so the columns keep their proportions whatever the
 * paper is and a three-digit control does not shove the times about.
 */
function splitsHtml(block: SplitsBlock, data: SlipData, asTemplate: boolean): string {
  const widths = shares(block.columns.map(grow), 100);
  const cell = (i: number, tag: "td" | "th", body: string, small = false) =>
    `<${tag} style="width:${widths[i]}%;text-align:${CSS_ALIGN[align(block.columns[i])]};` +
    `padding:1px 0;${small ? "font-size:9px;font-weight:normal;border-bottom:1px solid #000" : ""}">` +
    `${body}</${tag}>`;

  const head = block.header
    ? `<thead><tr>${block.columns
        .map((c, i) => cell(i, "th", escapeHtml(c.label ?? ""), true))
        .join("")}</tr></thead>`
    : "";
  const rows = data.splits
    .map(
      (split) =>
        `<tr>${block.columns
          .map((c, i) => cell(i, "td", escapeHtml(split[c.field] ?? "")))
          .join("")}</tr>`,
    )
    .join("");
  const body = asTemplate ? `{{#each splits}}${rows}{{/each}}` : rows;
  const { px, line } = SIZES[size(block)];
  return (
    `<table style="width:100%;border-collapse:collapse;font-size:${px}px;line-height:${line}">` +
    `${head}<tbody>${body}</tbody></table>`
  );
}

function blockHtml(block: Block, data: SlipData, doc: SlipDoc, asTemplate: boolean): string {
  switch (block.t) {
    case "text":
      return textHtml(block, data);
    case "row":
      return rowHtml(block, data);
    case "splits":
      return splitsHtml(block, data, asTemplate);
    case "rule":
      return `<div style="border-top:1px solid #000;margin:3px 0"></div>`;
    case "space":
      return `<div style="height:${block.mm}mm"></div>`;
    case "qr": {
      const code = data.qr[0];
      const mm = qrSize(block, PAPER[doc.paper]);
      const words = (block.text ?? "")
        .split("\n")
        .filter((line) => line.trim() !== "")
        .map((line) => `<div>${escapeHtml(line)}</div>`)
        .join("");
      const caption =
        block.caption !== false && code.caption
          ? `<div style="font-size:8px;line-height:1.2;overflow-wrap:anywhere">${escapeHtml(code.caption)}</div>`
          : "";
      const image = `<img src="${escapeHtml(code.image)}" alt="" style="width:${mm}mm;height:${mm}mm;flex:none">`;
      // Beside: the square on the left and the words in what is left of the line, centred on
      // it. Below: the square centred and the words under it, as it always was.
      const square =
        qrLayout(block) === "beside"
          ? `<div style="margin-top:4px;display:flex;align-items:center;gap:2mm">${image}` +
            `<div style="min-width:0;font-size:9px;line-height:1.25">${words}${caption}</div></div>`
          : `<div style="margin-top:4px;text-align:center">${image}` +
            `${words ? `<div style="font-size:9px;line-height:1.25">${words}</div>` : ""}${caption}</div>`;
      // A list of zero or one, so the whole block — image, caption and the box around them
      // — disappears by itself on a race with no public page to point at.
      return asTemplate ? `{{#each qr}}${square}{{/each}}` : square;
    }
    case "html":
      // The one thing not escaped, because it is markup on purpose. Written by a global
      // administrator, and printed into a frame with no `allow-scripts` — see `printSlip.ts`.
      return block.html;
  }
}

/**
 * The whole document, ready for a hidden frame or a preview.
 *
 * **The width is named on purpose, both ways round.** `width: auto` with `@page {margin: 0}`
 * loses the last centimetre, and dropping the margin rule instead makes the browser print
 * its own header and footer — and that footer lands at the bottom of a 297mm form, so every
 * slip feeds a third of a metre of paper. Measured; see `docs/PRINTING.md`.
 */
export function docToHtml(doc: SlipDoc, data: SlipData): string {
  return compile(doc, data, false);
}

/**
 * The same document as a **template**, with `{{placeholders}}` where the values go.
 *
 * This is what is stored beside the document, and it is the whole of why an older machine
 * keeps printing: it renders through `render.ts` exactly as a hand-written template always
 * did. `docs/PRINT_TEMPLATES.md` has what that copy costs and where it stops agreeing.
 *
 * Everything renders, because a template has to cover every card read rather than the one in
 * front of it — the disappearing act in `renders()` is the document's, and the old renderer
 * has no conditionals to do it with.
 */
export function docToHtmlTemplate(doc: SlipDoc): string {
  return compile(doc, PLACEHOLDERS, true);
}

function compile(doc: SlipDoc, data: SlipData, asTemplate: boolean): string {
  const paper = PAPER[doc.paper] ?? PAPER["58mm"];
  const body = visibleBlocks(doc, data)
    .map((block) => blockHtml(block, data, doc, asTemplate))
    .join("\n");
  return `<meta charset="utf-8">
<style>
  @page { margin: 0; }
  * { box-sizing: border-box; }
  body {
    width: ${paper.widthMm}mm;
    margin: 0;
    padding: 0 0 2mm;
    font: 11px/1.35 "Segoe UI", Arial, sans-serif;
    color: #000;
    /* A club name or a results URL has no spaces to break at, and prints off the side of
       the paper instead of wrapping. */
    overflow-wrap: anywhere;
  }
</style>
${body}
`;
}
