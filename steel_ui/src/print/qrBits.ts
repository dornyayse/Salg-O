/**
 * A QR code as printer dots, for the thermal slip's code with words beside it.
 *
 * A receipt printer draws its own QR from an address (`GS ( k`), and nothing can be put on the
 * same lines as that. Beside it, then, the code is drawn here and sent as **24-dot image
 * strips** (`ESC *`), one per line of text — a printer prints an image strip and the characters
 * after it as one line, so the address sits next to the square instead of under it.
 *
 * No React and no DOM, like the rest of the thermal path: a check script imports it in node.
 */

import qrcode from "qrcode-generator";

/** A 203dpi head: dots per millimetre. */
export const DOTS_PER_MM = 8;
/** A font-A character is this many dots wide, and a line this many high. */
export const CHAR_DOTS = 12;
export const LINE_DOTS = 24;
/** The white margin round a code, in modules. Four is what the specification asks for. */
const QUIET = 4;

function matrix(link: string) {
  const code = qrcode(0, "M");
  code.addData(link);
  code.make();
  return { count: code.getModuleCount(), dark: (r: number, c: number) => code.isDark(r, c) };
}

/**
 * Dots per module for a square of about `mm`, never under two (a module of one dot does not
 * scan off thermal paper) nor over eight.
 */
export function moduleDots(link: string, mm: number): number {
  const { count } = matrix(link);
  return Math.max(2, Math.min(8, Math.floor((mm * DOTS_PER_MM) / (count + 2 * QUIET))));
}

/** One image strip: `width` dots across, three bytes per column, the top dot the high bit. */
export interface Strip {
  width: number;
  columns: Uint8Array;
}

/**
 * The code as strips of 24 dots, quiet zone included, its width rounded up to whole characters
 * so the text after it starts on a character boundary.
 */
export function qrStrips(link: string, module: number): { strips: Strip[]; chars: number } {
  const { count, dark } = matrix(link);
  const side = (count + 2 * QUIET) * module;
  const chars = Math.ceil(side / CHAR_DOTS);
  const width = chars * CHAR_DOTS;
  const isDark = (x: number, y: number) => {
    const c = Math.floor(x / module) - QUIET;
    const r = Math.floor(y / module) - QUIET;
    return r >= 0 && c >= 0 && r < count && c < count && dark(r, c);
  };
  const strips: Strip[] = [];
  for (let top = 0; top < side; top += LINE_DOTS) {
    const columns = new Uint8Array(width * 3);
    for (let x = 0; x < width; x += 1) {
      for (let dy = 0; dy < LINE_DOTS; dy += 1) {
        if (isDark(x, top + dy)) columns[x * 3 + (dy >> 3)] |= 0x80 >> (dy & 7);
      }
    }
    strips.push({ width, columns });
  }
  return { strips, chars };
}

/** Whether the dot at `x`, `y` of a strip is dark — for drawing one on screen. */
export function stripDot(strip: Strip, x: number, y: number): boolean {
  return (strip.columns[x * 3 + (y >> 3)] & (0x80 >> (y & 7))) !== 0;
}

/** The side of a code drawn at `module` dots, quiet zone included — what a printer's own QR comes to. */
export function qrSideDots(link: string, module: number): number {
  return (matrix(link).count + 2 * QUIET) * module;
}
