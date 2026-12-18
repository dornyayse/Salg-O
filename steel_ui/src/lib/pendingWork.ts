/**
 * Writes in flight that are not react-query mutations — the format screens' own
 * (`formats/api.ts`): a check-in at the start, an entry saved from a format's screen. Counted so
 * the slow-work notice (`components/SlowWorkNotice.tsx`) sees them with the mutations.
 */
import { useSyncExternalStore } from "react";

let inFlight = 0;
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((listener) => listener());

/** Counts `work` as pending until it settles, and hands it back unchanged. */
export function trackPending<T>(work: Promise<T>): Promise<T> {
  inFlight += 1;
  notify();
  return work.finally(() => {
    inFlight -= 1;
    notify();
  });
}

export function usePendingWork(): number {
  return useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => listeners.delete(onChange);
    },
    () => inFlight,
    () => 0,
  );
}
