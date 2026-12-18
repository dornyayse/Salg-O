import * as React from "react";

import { type Align, DEFAULT_DOC, PAPER } from "./doc";
import { docToEscPos, type ThermalLine } from "./docToEscPos";
import { chosenEncoding, codePageTable, COLUMNS, slipToEscPos, type SlipLabels } from "./escpos";
import type { SlipData } from "./render";
import { raceKey } from "./raceScope";
import type { Slip } from "./template";

/**
 * A printer that prints onto the screen.
 *
 * Chosen like a real one, from any device, and handed **the same bytes** a real one would
 * be: this reads them back the way the printer does — alignment, size, emphasis, the code
 * page, the QR store — rather than drawing the slip a second way. A difference between the
 * screen and the roll would be the one thing a demo printer must not have. So a desk can try
 * automatic printing, a slip layout and the whole read-to-paper chain on a laptop with
 * nothing plugged in, and see what the paper would say.
 */
export const DEMO_PRINTER = "demo:screen";

export interface DemoSlip {
  id: number;
  at: number;
  columns: number;
  lines: ThermalLine[];
  /** Whose slip, and what it says, for the list of what was printed. */
  who: string;
  what: string;
}

/** How many slips the tray keeps. Paper on a real printer is torn off, too. */
const KEEP = 5;

let slips: DemoSlip[] = [];
/**
 * Every slip this page printed, newest first, shown or muted — so one torn off, or never
 * shown, can be looked at again. In memory only: a reload starts a fresh roll.
 */
let printed: DemoSlip[] = [];
/** How many the list keeps. */
const HISTORY = 200;
let next = 0;
const listeners = new Set<() => void>();
const changed = () => {
  for (const listener of listeners) listener();
};

/** Where muting is remembered: per device, like the choice of printer. */
const MUTED = "steel.demoPrinter.muted";

let muted: boolean | undefined;

function isMuted(): boolean {
  if (muted !== undefined) return muted;
  try {
    muted = localStorage.getItem(MUTED) === "1";
  } catch {
    muted = false;
  }
  return muted;
}

/**
 * Keeps printing but stops showing: a muted demo printer still takes every slip — the bar's
 * light stays green, automatic printing still runs, a test slip still succeeds — and puts
 * none of them on the screen. For a demonstration that is about something else while the
 * printer is chosen.
 */
export function setDemoMuted(on: boolean) {
  muted = on;
  // Muted means nothing on the screen, the slips already there included.
  if (on) slips = [];
  try {
    if (on) localStorage.setItem(MUTED, "1");
    else localStorage.removeItem(MUTED);
  } catch {
    // Held for this page if it cannot be remembered.
  }
  changed();
}

/** Whether the demo printer is muted, for the toolbar that says so. */
export function useDemoMuted(): boolean {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => {
        listeners.delete(onChange);
      };
    },
    isMuted,
    () => false,
  );
}

/** Where "also on the screen" is remembered: per race and per browser, like the printer. */
const MIRRORED = "steel.demoPrinter.mirror";

let mirrored: { key: string; value: boolean } | undefined;

/**
 * Whether every slip also comes out on the demo printer while a real one is chosen — the
 * real printer for the runner, the screen for whoever is watching: a demonstration on a
 * projector, a desk checking what the roll said without reaching for it.
 */
export function isDemoMirrored(): boolean {
  const key = raceKey(MIRRORED);
  if (!key) return false;
  if (mirrored?.key === key) return mirrored.value;
  let value = false;
  try {
    value = localStorage.getItem(key) === "1";
  } catch {
    // Not remembered: off.
  }
  mirrored = { key, value };
  return value;
}

export function setDemoMirrored(on: boolean) {
  const key = raceKey(MIRRORED);
  if (!key) return;
  mirrored = { key, value: on };
  try {
    if (on) localStorage.setItem(key, "1");
    else localStorage.removeItem(key);
  } catch {
    // Held for this page if it cannot be remembered.
  }
  changed();
}

export function useDemoMirrored(): boolean {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => {
        listeners.delete(onChange);
      };
    },
    isDemoMirrored,
    () => false,
  );
}

/** "Prints" a slip: the bytes `printSlipThermally` would send, read back as lines. */
export function printOnScreen(data: SlipData, labels?: SlipLabels, slip?: Slip) {
  const doc = slip?.kind === "doc" ? slip.doc : null;
  const bytes = doc ? docToEscPos(doc, data) : slipToEscPos(data, labels);
  const entry: DemoSlip = {
    id: ++next,
    at: Date.now(),
    columns: doc ? (PAPER[doc.paper] ?? PAPER[DEFAULT_DOC.paper]).columns : COLUMNS,
    lines: escPosLines(bytes),
    who: data.competitor.name || data.card,
    what: data.result.headline,
  };
  printed = [entry, ...printed].slice(0, HISTORY);
  // Printed all the same — encoded, kept in the list — and then not shown.
  if (!isMuted()) slips = [entry, ...slips].slice(0, KEEP);
  changed();
}

/** Puts a slip from the list back on the tray, muted or not: somebody asked for this one. */
export function showAgain(id: number) {
  const slip = printed.find((entry) => entry.id === id);
  if (!slip) return;
  // A fresh sheet, so it gets its own five seconds and its own key on the tray.
  slips = [{ ...slip, id: ++next }, ...slips.filter((entry) => entry.id !== id)].slice(0, KEEP);
  changed();
}

/** What this page has printed, newest first. */
export function useDemoPrinted(): DemoSlip[] {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => {
        listeners.delete(onChange);
      };
    },
    () => printed,
    () => printed,
  );
}

/** Tears one slip off, or every one. */
export function tearOff(id?: number) {
  slips = id === undefined ? [] : slips.filter((slip) => slip.id !== id);
  changed();
}

/** The slips on the tray, newest first. */
export function useDemoSlips(): DemoSlip[] {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => {
        listeners.delete(onChange);
      };
    },
    () => slips,
    () => slips,
  );
}

const ESC = 0x1b;
const GS = 0x1d;
const LF = 0x0a;
const ALIGN: Align[] = ["left", "centre", "right"];

/**
 * ESC/POS back into lines, for the subset `escpos.ts` and `docToEscPos.ts` write.
 *
 * An unknown command is skipped by its own length where that is known and otherwise as two
 * bytes, so a byte added later shows up as a slip that looks wrong rather than as no slip.
 */
export function escPosLines(bytes: Uint8Array): ThermalLine[] {
  const fromByte = new Map<number, string>();
  for (const [ch, byte] of codePageTable()) fromByte.set(byte, ch);
  const utf8 = chosenEncoding() === "utf8";

  const lines: ThermalLine[] = [];
  let text = "";
  let align: Align = "left";
  let bold = false;
  let double = false;
  let stored = "";
  let module: number | undefined;
  // An image strip waiting for the end of its line (`ESC *`), the text after it on the same line.
  let strip: ThermalLine["strip"];
  const flush = () => {
    lines.push(strip ? { text, bold, double, align, strip } : { text, bold, double, align });
    text = "";
    strip = undefined;
  };

  let i = 0;
  while (i < bytes.length) {
    const b = bytes[i];
    if (b === LF) {
      flush();
      i += 1;
    } else if (b === ESC) {
      const cmd = bytes[i + 1];
      const n = bytes[i + 2] ?? 0;
      if (cmd === 0x40) {
        align = "left";
        bold = false;
        double = false;
        i += 2;
      } else if (cmd === 0x61) {
        align = ALIGN[n] ?? "left";
        i += 3;
      } else if (cmd === 0x21) {
        double = (n & 0x30) !== 0;
        bold = (n & 0x08) !== 0;
        i += 3;
      } else if (cmd === 0x45) {
        bold = n !== 0;
        i += 3;
      } else if (cmd === 0x64) {
        // Print what is buffered, then feed: the tail that clears the mechanism.
        if (text) flush();
        for (let k = 0; k < n; k++) lines.push({ text: "", bold, double, align });
        i += 3;
      } else if (cmd === 0x4a) {
        // `ESC J n`: print what is buffered, then feed n dots — paper, not a line of text.
        if (text) flush();
        for (let k = 0; k < Math.round(n / 24); k++) lines.push({ text: "", bold, double, align });
        i += 3;
      } else if (cmd === 0x74 || cmd === 0x33) {
        // A code page, or the line spacing image strips are printed at.
        i += 3;
      } else if (cmd === 0x2a) {
        // `ESC * m nL nH d…`: a bit image on this line; 24-dot modes take three bytes a column.
        const width = (bytes[i + 3] ?? 0) + ((bytes[i + 4] ?? 0) << 8);
        const per = n === 32 || n === 33 ? 3 : 1;
        if (per === 3) strip = { width, columns: bytes.slice(i + 5, i + 5 + width * 3) };
        i += 5 + width * per;
      } else {
        i += 2;
      }
    } else if (b === GS) {
      const cmd = bytes[i + 1];
      if (cmd === 0x28 && bytes[i + 2] === 0x6b) {
        // `GS ( k pL pH cn fn …`: the QR store takes the data, `fn 0x51` prints it.
        const length = (bytes[i + 3] ?? 0) + ((bytes[i + 4] ?? 0) << 8);
        const fn = bytes[i + 6];
        if (fn === 0x43) {
          module = bytes[i + 7] ?? module;
        } else if (fn === 0x50) {
          stored = new TextDecoder().decode(bytes.slice(i + 8, i + 5 + length));
        } else if (fn === 0x51 && stored) {
          lines.push({ text: "", bold: false, double: false, align: "centre", qr: stored, qrModule: module });
        }
        i += 5 + length;
      } else if (cmd === 0x56) {
        // `GS V m`, and `GS V m n` for the functions that feed to the cutter first (m ≥ 65).
        i += (bytes[i + 2] ?? 0) >= 0x41 ? 4 : 3;
      } else {
        i += 2;
      }
    } else if (b === 0x1c) {
      // `FS .` and the like: the printer's Chinese mode, nothing on paper.
      i += 2;
    } else if (b >= 0x80 && utf8) {
      // A UTF-8 printer's letters: the whole sequence at once.
      let end = i + 1;
      while (end < bytes.length && (bytes[end] & 0xc0) === 0x80) end += 1;
      text += new TextDecoder().decode(bytes.subarray(i, end));
      i = end;
    } else {
      text += b >= 0x20 && b <= 0x7e ? String.fromCharCode(b) : (fromByte.get(b) ?? "?");
      i += 1;
    }
  }
  if (text) flush();
  // The tail feed is paper past the head, not part of what somebody reads.
  while (
    lines.length > 0 &&
    !lines[lines.length - 1].text &&
    !lines[lines.length - 1].qr &&
    !lines[lines.length - 1].strip
  )
    lines.pop();
  return lines;
}
