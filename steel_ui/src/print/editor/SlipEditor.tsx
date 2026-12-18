/**
 * Drawing a slip.
 *
 * Three panes, no canvas — `docs/PRINT_TEMPLATES.md` says why the blocks are a list you
 * reorder rather than a surface you drag on: a 47mm roll is one column of unknown length,
 * and a slip is as long as however many controls the runner punched.
 */

import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  BLOCK_KINDS,
  PAPER,
  PAPER_IDS,
  inlineText,
  type Block,
  type PaperId,
  type SlipDoc,
} from "@/print/doc";

import { BlockInspector } from "./BlockInspector";
import { SAMPLE, SAMPLE_BARE } from "./sample";
import { SlipPreview, type PreviewTab } from "./SlipPreview";

/** A new block of each kind, in the state it is least surprising to find one in. */
function blankBlock(kind: Block["t"]): Block {
  switch (kind) {
    case "text":
      return { t: "text", parts: [{ text: "" }] };
    case "row":
      return {
        t: "row",
        cells: [
          { block: { t: "text", parts: [{ text: "" }] } },
          { block: { t: "text", parts: [{ field: "result.time" }], align: "right" } },
        ],
      };
    case "splits":
      return {
        t: "splits",
        header: true,
        columns: [
          { field: "order", grow: 13, label: "#" },
          { field: "control", grow: 21, label: "Control" },
          { field: "split", grow: 33, align: "right", label: "Leg" },
          { field: "elapsed", grow: 33, align: "right", label: "Time" },
        ],
      };
    case "space":
      return { t: "space", mm: 3 };
    case "qr":
      return { t: "qr", caption: true };
    case "html":
      return { t: "html", html: "" };
    default:
      return { t: "rule" };
  }
}

function useKindNames(): Record<Block["t"], string> {
  const intl = useIntl();
  return {
    text: intl.formatMessage({ defaultMessage: "Text", description: "A kind of block on a printed slip" }),
    row: intl.formatMessage({ defaultMessage: "Row", description: "A kind of block on a printed slip: cells side by side" }),
    splits: intl.formatMessage({ defaultMessage: "Splits", description: "A kind of block on a printed slip: the punches, as a grid" }),
    rule: intl.formatMessage({ defaultMessage: "Line", description: "A kind of block on a printed slip: a dividing line" }),
    space: intl.formatMessage({ defaultMessage: "Space", description: "A kind of block on a printed slip: blank paper" }),
    qr: intl.formatMessage({ defaultMessage: "QR code", description: "A kind of block on a printed slip" }),
    html: intl.formatMessage({ defaultMessage: "HTML", description: "A kind of block on a printed slip: markup written out as it stands" }),
  };
}

/** What a row of the outline says about itself, so a block can be found without opening it. */
function summarise(block: Block): string {
  switch (block.t) {
    case "text":
      return inlineText(block.parts, SAMPLE) || "—";
    case "row":
      return block.cells.map((c) => inlineText(c.block.parts, SAMPLE) || "—").join("  ·  ");
    case "splits":
      return block.columns.map((c) => c.label || c.field).join("  ");
    case "space":
      return `${block.mm}mm`;
    case "html":
      return block.html.slice(0, 40);
    default:
      return "";
  }
}

export function SlipEditor({
  doc,
  onChange,
}: {
  doc: SlipDoc;
  onChange: (doc: SlipDoc) => void;
}) {
  const intl = useIntl();
  const kinds = useKindNames();
  const [selected, setSelected] = useState(0);
  const [tab, setTab] = useState<PreviewTab>("paper");
  // What disappears is as much of a layout decision as what appears, and it is the half
  // nobody previews. One switch, so an author can see the mispunch with no splits, no round
  // and no code on it without inventing a second sample.
  const [bare, setBare] = useState(false);

  const at = Math.min(selected, doc.blocks.length - 1);
  const setBlocks = (blocks: Block[]) => onChange({ ...doc, blocks });
  const move = (from: number, to: number) => {
    if (to < 0 || to >= doc.blocks.length) return;
    const blocks = doc.blocks.slice();
    const [block] = blocks.splice(from, 1);
    blocks.splice(to, 0, block);
    setBlocks(blocks);
    setSelected(to);
  };

  return (
    <div className="grid gap-3 lg:grid-cols-[minmax(0,1fr)_auto]">
      <div className="grid gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-xs text-muted-foreground">
            <FormattedMessage defaultMessage="Paper" description="Label of the paper size picker" />
          </span>
          <Select
            value={doc.paper}
            onValueChange={(v) => onChange({ ...doc, paper: v as PaperId })}
          >
            <SelectTrigger className="h-8 w-40 text-xs">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {PAPER_IDS.map((id) => (
                <SelectItem key={id} value={id} className="text-xs">
                  {PAPER[id].rollMm}mm · {PAPER[id].columns}
                  {intl.formatMessage({
                    defaultMessage: " characters",
                    description: "Suffix of a paper size option: how many characters fit across it",
                  })}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>

        <ol className="grid gap-1">
          {doc.blocks.map((block, i) => (
            <li key={i}>
              <div
                className={`flex items-center gap-1 rounded-md border px-2 py-1 ${
                  i === at ? "border-primary bg-accent" : ""
                }`}
              >
                <button
                  type="button"
                  onClick={() => setSelected(i)}
                  className="flex min-w-0 flex-1 cursor-pointer items-baseline gap-2 text-left"
                >
                  <span className="shrink-0 text-xs font-medium">{kinds[block.t]}</span>
                  <span className="truncate text-xs text-muted-foreground">{summarise(block)}</span>
                </button>
                <button
                  type="button"
                  onClick={() => move(i, i - 1)}
                  className="cursor-pointer px-1 text-xs text-muted-foreground hover:text-foreground"
                  aria-label={intl.formatMessage({ defaultMessage: "Move up", description: "Moves a block earlier on the slip" })}
                >
                  ↑
                </button>
                <button
                  type="button"
                  onClick={() => move(i, i + 1)}
                  className="cursor-pointer px-1 text-xs text-muted-foreground hover:text-foreground"
                  aria-label={intl.formatMessage({ defaultMessage: "Move down", description: "Moves a block later on the slip" })}
                >
                  ↓
                </button>
                <button
                  type="button"
                  onClick={() => setBlocks(doc.blocks.filter((_b, x) => x !== i))}
                  className="cursor-pointer px-1 text-xs text-muted-foreground hover:text-destructive"
                  aria-label={intl.formatMessage({ defaultMessage: "Remove this block", description: "Removes a block from the slip" })}
                >
                  ×
                </button>
              </div>
            </li>
          ))}
        </ol>

        <div className="flex flex-wrap gap-1">
          {BLOCK_KINDS.map((kind) => (
            <Button
              key={kind}
              size="sm"
              variant="outline"
              className="h-7 text-xs"
              onClick={() => {
                setBlocks([...doc.blocks.slice(0, at + 1), blankBlock(kind), ...doc.blocks.slice(at + 1)]);
                setSelected(at + 1);
              }}
            >
              + {kinds[kind]}
            </Button>
          ))}
        </div>

        {doc.blocks[at] ? (
          <div className="grid gap-2 rounded-md border p-3">
            <p className="text-sm font-medium">{kinds[doc.blocks[at].t]}</p>
            <BlockInspector
              block={doc.blocks[at]}
              onChange={(block) => setBlocks(doc.blocks.map((b, i) => (i === at ? block : b)))}
            />
          </div>
        ) : null}
      </div>

      <div className="lg:w-[26rem]">
        <SlipPreview
          slip={{ kind: "doc", doc }}
          data={bare ? SAMPLE_BARE : SAMPLE}
          tab={tab}
          onTab={setTab}
          bare={bare}
          onBare={setBare}
        />
      </div>
    </div>
  );
}
