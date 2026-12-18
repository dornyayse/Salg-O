/**
 * The paper, both ways.
 *
 * **Two tabs, and this is the point of the editor.** *Paper* is the browser's own compiler
 * in the same sandbox the printer uses, at the roll's true millimetre width. *Thermal* is
 * the other compiler's lines, in the column count the printer counts in. An administrator
 * sees both before saving, which is a thing nobody could do while a template was HTML.
 */

import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { ThermalQr, ThermalStripLine } from "@/components/ThermalStrip";
import { PAPER, type SlipDoc } from "@/print/doc";
import { docToHtml } from "@/print/docToHtml";
import { lineWidth, thermalLines } from "@/print/docToEscPos";
import { renderTemplate } from "@/print/render";
import type { SlipData } from "@/print/render";
import type { Slip } from "@/print/template";

export type PreviewTab = "paper" | "thermal";

export function SlipPreview({
  slip,
  data,
  tab,
  onTab,
  bare,
  onBare,
}: {
  slip: Slip;
  data: SlipData;
  tab: PreviewTab;
  onTab: (tab: PreviewTab) => void;
  /**
   * Whether to preview against a card read with nothing on it.
   *
   * Beside the tabs because it is a question about the preview and not about the document:
   * what disappears is as much of a layout decision as what appears, and it is the half
   * nobody looks at.
   */
  bare?: boolean;
  onBare?: (bare: boolean) => void;
}) {
  const intl = useIntl();
  const paper = slip.kind === "doc" ? PAPER[slip.doc.paper] : PAPER["58mm"];

  return (
    <div className="grid gap-2">
      <div className="flex items-center gap-1">
        <Button
          size="sm"
          variant={tab === "paper" ? "secondary" : "ghost"}
          onClick={() => onTab("paper")}
        >
          <FormattedMessage
            defaultMessage="Paper"
            description="Tab showing the slip as a browser would print it"
          />
        </Button>
        <Button
          size="sm"
          variant={tab === "thermal" ? "secondary" : "ghost"}
          onClick={() => onTab("thermal")}
          // A template written as HTML has no meaning in 32 characters, so there is nothing
          // to show — see `docs/PRINT_TEMPLATES.md` on the escape hatch.
          disabled={slip.kind !== "doc"}
        >
          <FormattedMessage
            defaultMessage="Thermal"
            description="Tab showing the slip as a receipt printer would print it"
          />
        </Button>
        <span className="ml-auto font-mono text-xs text-muted-foreground">
          {paper.rollMm}mm · {paper.widthMm}mm · {paper.columns}
        </span>
      </div>

      {onBare ? (
        <label className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <input
            type="checkbox"
            checked={bare ?? false}
            onChange={(e) => onBare(e.currentTarget.checked)}
          />
          <FormattedMessage
            defaultMessage="A run with nothing on it"
            description="Previews the slip against a card read with no round, no splits and no code"
          />
        </label>
      ) : null}

      <div className="flex justify-center overflow-auto rounded-md border bg-neutral-200 p-3 dark:bg-neutral-800">
        {tab === "paper" || slip.kind !== "doc" ? (
          <iframe
            title={intl.formatMessage({
              defaultMessage: "What this prints",
              description: "Title of the print template preview frame",
            })}
            sandbox=""
            srcDoc={
              slip.kind === "doc"
                ? docToHtml(slip.doc, data)
                : renderTemplate(slip.html, data)
            }
            // The roll's own width, so what is on screen is the size of the thing coming
            // out of the printer rather than an impression of it.
            style={{ width: `${paper.widthMm}mm` }}
            className="h-[32rem] shrink-0 border-0 bg-white"
          />
        ) : (
          <ThermalPreview doc={slip.doc} data={data} />
        )}
      </div>
    </div>
  );
}

/**
 * The printer's own lines.
 *
 * Rendered from `thermalLines`, not from a second layout: the arithmetic on screen is the
 * arithmetic that will happen. A double-height line is drawn at twice the size and fits half
 * as many characters, which is the one place the two tabs look least alike and the one place
 * a template most often turns out to be wrong.
 */
function ThermalPreview({ doc, data }: { doc: SlipDoc; data: SlipData }) {
  const columns = PAPER[doc.paper].columns;
  const lines = thermalLines(doc, data);
  const align = { left: "text-left", centre: "text-center", right: "text-right" } as const;
  return (
    <div
      className="h-[32rem] shrink-0 overflow-auto bg-white p-2 font-mono text-black"
      style={{ width: `${columns + 2}ch`, fontSize: "12px", lineHeight: 1.25 }}
    >
      {lines.map((line, i) =>
        line.qr !== undefined ? (
          // The printer draws its own code, from the address: drawn here at the size its
          // module setting comes to on a 203dpi head, at the text's scale.
          <ThermalQr key={i} link={line.qr} module={line.qrModule} />
        ) : line.strip ? (
          <ThermalStripLine key={i} strip={line.strip} text={line.text} />
        ) : (
          <div
            key={i}
            className={`${align[line.align]} whitespace-pre`}
            style={{
              fontWeight: line.bold ? 700 : 400,
              fontSize: line.double ? "24px" : undefined,
              lineHeight: line.double ? 1.1 : undefined,
              width: line.double ? `${lineWidth(columns, true)}ch` : undefined,
              margin: line.double ? "0 auto" : undefined,
            }}
          >
            {line.text === "" ? " " : line.text}
          </div>
        ),
      )}
    </div>
  );
}
