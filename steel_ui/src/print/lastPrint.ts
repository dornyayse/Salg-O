import * as React from "react";

/**
 * How the last slip went, for whoever is watching the bar.
 *
 * A finish tent prints while looking at something else, and the failure this exists for is
 * the one the whole printing path was built to stop: **paper that never came out and said
 * nothing about it**. A card is read, a slip is meant to follow, and the operator finds out
 * twenty runners later — or when somebody asks for theirs.
 *
 * So every attempt announces itself here, and the printer pill in the event bar draws the
 * answer: a pulse when a slip has just gone out, red when the last one did not. It is the
 * same job the station pill does for the reader — the light that proves the chain works, in
 * a place somebody is already looking.
 *
 * **Per page, and it crosses no network.** Like `api/readoutArrivals`, this is "I tried to
 * print this", heard only in the tab that tried. Another laptop's failure is not this
 * screen's to report, and it is not this screen's to fix.
 */

export interface PrintOutcome {
  at: number;
  ok: boolean;
  /**
   * Why it did not print, in words somebody can act on.
   *
   * Already translated: the messages come from the hook that does the printing, which is a
   * React component's business and has an `intl` to hand. This module holds a string.
   */
  error?: string;
  /** What a thermal printer said about its paper after the slip, where it answers at all. */
  paper?: PaperState;
}

/** `low` is the printer's near-end sensor: the roll is nearly done. */
export type PaperState = "ok" | "low" | "unknown";

let last: PrintOutcome | null = null;
/** Said by the printing path, picked up by the announcement that follows it. */
let paperNow: PaperState | undefined;
const listeners = new Set<() => void>();

function announce() {
  for (const listener of listeners) listener();
}

/** A slip went out. */
export function announcePrinted() {
  last = { at: Date.now(), ok: true, paper: paperNow };
  paperNow = undefined;
  announce();
}

/** What the printer said about its paper, for the next `announcePrinted`. */
export function notePaper(state: PaperState) {
  paperNow = state;
}

/** A slip did not, and this is why. */
export function announcePrintFailed(error: string) {
  last = { at: Date.now(), ok: false, error };
  announce();
}

/** Clears the failure once somebody has read it, so the bar stops holding a stale alarm. */
export function forgetLastPrint() {
  if (!last) return;
  last = null;
  announce();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useLastPrint(): PrintOutcome | null {
  return React.useSyncExternalStore(
    subscribe,
    () => last,
    // Nothing has been printed before the page is interactive, and the server has no idea
    // what this browser has put on paper.
    () => null,
  );
}
