import qrcode from "qrcode-generator";

import { runnerToken } from "./runnerLink.ts";

/**
 * A QR code as an image, for a slip that comes out of a printer.
 *
 * # Why it has to be an image, and made here
 *
 * The slip is rendered in a sandboxed frame with **no scripts** (`print/printSlip.ts`), so
 * nothing inside the template can draw anything. The code therefore has to arrive already
 * drawn, as a `data:` URI the template can put in an `<img>` — which also means a template
 * written by a club official cannot accidentally break it, and cannot be used to run
 * anything.
 *
 * SVG rather than a canvas PNG for the reason that matters on paper: a QR is a grid of hard
 * squares, and a bitmap scaled to whatever size a template asks for is a grid of soft ones.
 * A blurred code is a code a phone reads on the third try in a car park, or not at all. SVG
 * is also smaller here — a few hundred bytes against tens of kilobytes — which matters when
 * it is inlined into every slip.
 *
 * # Correction level
 *
 * `M` — about 15% of the code can be missing and still read. The alternative to choosing is
 * discovering: a till roll smudges, gets rained on, and is folded into a pocket, and the
 * cheapest insurance against all three is a level up from the minimum. `H` would survive
 * more and makes the code denser, which on a 58mm roll is the failure it was meant to
 * prevent.
 */

/** Error correction: see above. */
const CORRECTION = "M" as const;

/**
 * The smallest square that fits `text`, as an SVG `data:` URI.
 *
 * Type 0 asks the encoder to choose the version, so a short URL gets a coarse grid with big
 * modules — which is the one that scans from furthest away.
 */
export function qrDataUri(text: string): string {
  // `encodeURIComponent` rather than base64: the payload is ASCII SVG, so percent-encoding
  // is both shorter and readable in a template somebody is debugging.
  return `data:image/svg+xml,${encodeURIComponent(qrSvg(text))}`;
}

/** The same code as SVG text — what a saved `.svg` file holds. */
export function qrSvg(text: string): string {
  const code = qrcode(0, CORRECTION);
  code.addData(text);
  code.make();

  const count = code.getModuleCount();
  // A quiet zone is not decoration: a code printed hard against a line of text is a code
  // that will not read. Four modules is what the specification asks for.
  const quiet = 4;
  const size = count + quiet * 2;

  // One path for every dark module, which is far smaller than one rect each and renders
  // identically. `shape-rendering` stops a renderer from anti-aliasing the edges into grey.
  let path = "";
  for (let row = 0; row < count; row += 1) {
    for (let column = 0; column < count; column += 1) {
      if (code.isDark(row, column)) {
        path += `M${column + quiet} ${row + quiet}h1v1h-1z`;
      }
    }
  }

  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${size} ${size}" ` +
    `shape-rendering="crispEdges">` +
    `<rect width="${size}" height="${size}" fill="#fff"/>` +
    `<path d="${path}" fill="#000"/>` +
    `</svg>`;

  return svg;
}

/**
 * Where a competitor's own result lives, for the code to point at.
 *
 * The **cloud**, always, and never the machine that printed the slip: the person holding
 * this piece of paper is about to walk away from the venue's network, and a link to
 * `192.168.1.9` is a link that works for exactly as long as they are standing next to the
 * finish tent. It is also the address that still means something next week.
 *
 * # Why it is `/r/…` and not the page's own address
 *
 * Every character costs modules. A QR encoding
 * `…/events/oszi-kupa/results?competitor=c1` needs a denser grid than one encoding
 * `…/r/oszi-kupa/c1`, and on a 24mm square printed at 203dpi the difference between grids
 * is the difference between a code a phone takes in one look and one it hunts for in a car
 * park. Both ids go in the **path**: a query string costs `?competitor=` — twelve
 * characters to say what position already says.
 *
 * `routes/r.$eventId.$competitorId.tsx` redirects it to the real page, which keeps its own
 * long address. Nothing that already points at that address stops working, which matters
 * because slips printed last season are still in people's pockets.
 */
export function resultUrl(base: string, eventId: string, competitorId: string, password?: string): string {
  const origin = base.replace(/\/+$/, "");
  // **Eight characters of each, not the whole of either.** The event's id head is also its
  // slug's tail, and the server answers to it alone (`steel_event::event_handle`); the runner's
  // head is matched on the results board by prefix. `/r/bdfa2658/9c82efd6` is one line on a
  // 58mm roll and a smaller code, where the full ids were three lines of hex.
  const short = (id: string) => (/^[0-9a-f]{32}$/.test(id) ? id.slice(0, 8) : id);
  const key = password ? `?key=${encodeURIComponent(password)}` : "";
  return `${origin}/r/${encodeURIComponent(short(eventId))}/${encodeURIComponent(runnerToken(competitorId))}${key}`;
}
