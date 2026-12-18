import * as React from "react";

import type { InventedRead } from "./inventedReads";

/**
 * What the invented station made, newest first: per race and per browser, so a read that
 * landed oddly can be checked against what it was *meant* to be — whose run, how it went, on
 * which card — after the notice over the buttons has faded, and after a reload.
 *
 * Kept in this browser's storage only. It is a rehearsal's notebook, not a record of the race,
 * and the race already holds the reads themselves.
 */
const KEY = "steel.inventedHistory";
const KEEP = 200;

const cache = new Map<string, InventedRead[]>();
const listeners = new Set<() => void>();
const EMPTY: InventedRead[] = [];

function read(eventId: string): InventedRead[] {
  const held = cache.get(eventId);
  if (held) return held;
  let value: InventedRead[] = EMPTY;
  try {
    const raw = window.localStorage.getItem(`${KEY}:${eventId}`);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) value = parsed;
    }
  } catch {
    // Unreadable or no storage: an empty notebook.
  }
  cache.set(eventId, value);
  return value;
}

function write(eventId: string, value: InventedRead[]) {
  cache.set(eventId, value);
  try {
    if (value.length) window.localStorage.setItem(`${KEY}:${eventId}`, JSON.stringify(value));
    else window.localStorage.removeItem(`${KEY}:${eventId}`);
  } catch {
    // Held for this page if it cannot be kept.
  }
  for (const listener of listeners) listener();
}

export function rememberInvented(eventId: string, made: InventedRead) {
  write(eventId, [made, ...read(eventId)].slice(0, KEEP));
}

export function forgetInvented(eventId: string) {
  write(eventId, []);
}

export function useInventedHistory(eventId: string): InventedRead[] {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => listeners.delete(onChange);
    },
    () => read(eventId),
    () => EMPTY,
  );
}
