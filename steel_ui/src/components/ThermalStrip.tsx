import { useMemo } from "react";

import { qrDataUri } from "@/lib/qr";
import { CHAR_DOTS, LINE_DOTS, qrSideDots, stripDot, type Strip } from "@/print/qrBits";

/**
 * One image strip off a thermal line (`qrBits.ts`), drawn at the scale of the text beside it:
 * a character is 12 dots wide and a line 24 high, so one `ch` is 12 dots both ways and the
 * strips of one code stack into a square.
 */
export function ThermalStrip({ strip }: { strip: Strip }) {
  const path = useMemo(() => {
    let d = "";
    for (let x = 0; x < strip.width; x += 1) {
      for (let y = 0; y < LINE_DOTS; y += 1) if (stripDot(strip, x, y)) d += `M${x} ${y}h1v1h-1z`;
    }
    return d;
  }, [strip]);
  return (
    <svg
      viewBox={`0 0 ${strip.width} ${LINE_DOTS}`}
      preserveAspectRatio="none"
      shapeRendering="crispEdges"
      aria-hidden
      style={{ width: `${strip.width / CHAR_DOTS}ch`, height: `${LINE_DOTS / CHAR_DOTS}ch`, flex: "none" }}
    >
      <path d={path} fill="#000" />
    </svg>
  );
}

/** A line of a thermal slip that carries a strip: the strip, then its text, one line high. */
export function ThermalStripLine({ strip, text }: { strip: Strip; text: string }) {
  return (
    <div className="flex items-center whitespace-pre" style={{ height: `${LINE_DOTS / CHAR_DOTS}ch` }}>
      <ThermalStrip strip={strip} />
      <span>{text}</span>
    </div>
  );
}

/** The printer's own QR, at the size its module setting comes to on the roll. */
export function ThermalQr({ link, module }: { link: string; module?: number }) {
  const side = qrSideDots(link, module ?? 5) / CHAR_DOTS;
  return (
    <img
      src={qrDataUri(link)}
      alt={link}
      className="mx-auto my-1 block [image-rendering:pixelated]"
      style={{ width: `${side}ch`, height: `${side}ch` }}
    />
  );
}
