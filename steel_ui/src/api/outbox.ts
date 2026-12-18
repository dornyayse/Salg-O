/**
 * Changes this browser has made that no server has answered yet.
 *
 * A change is kept here from the moment it is sent until some server returns a receipt for
 * it, so a reload in a tent with bad signal does not lose a change that was never accepted.
 * Once a receipt exists the server holds the truth and the copy here is dropped. Retried
 * with the **same id**, which is what makes a retry safe: the queue answers a second copy
 * with the first one's receipt. `docs/BORROWING_MASTER.md`, *Rejection and retry*.
 *
 * Kept in `localStorage`, per event, and only as a convenience: a browser that refuses
 * storage still sends and retries for as long as the page is open.
 */
import type { IntentOp } from "./master";

export interface Unsent {
  id: string;
  op: IntentOp;
  retry_of?: string;
  /** The act it belongs to, for the history. */
  headers: Record<string, string>;
  saved_at: string;
}

const key = (eventId: string) => `steel.outbox.${eventId}`;
const memory = new Map<string, Unsent[]>();
const watchers = new Set<() => void>();

function read(eventId: string): Unsent[] {
  try {
    const raw = localStorage.getItem(key(eventId));
    if (raw) return JSON.parse(raw) as Unsent[];
  } catch {
    // Private window, blocked storage: the copy in memory is all there is.
  }
  return memory.get(eventId) ?? [];
}

function write(eventId: string, items: Unsent[]) {
  memory.set(eventId, items);
  try {
    if (items.length) localStorage.setItem(key(eventId), JSON.stringify(items));
    else localStorage.removeItem(key(eventId));
  } catch {
    // As above.
  }
  snapshots.delete(eventId);
  watchers.forEach((notify) => notify());
}

export function keepUnsent(eventId: string, item: Unsent) {
  const items = read(eventId).filter((i) => i.id !== item.id);
  write(eventId, [...items, item]);
}

export function forgetUnsent(eventId: string, id: string) {
  const items = read(eventId);
  if (items.some((i) => i.id === id)) write(eventId, items.filter((i) => i.id !== id));
}

/** Stable per change, for `useSyncExternalStore`. */
const snapshots = new Map<string, Unsent[]>();
export function unsentOf(eventId: string): Unsent[] {
  let snapshot = snapshots.get(eventId);
  if (!snapshot) {
    snapshot = read(eventId);
    snapshots.set(eventId, snapshot);
  }
  return snapshot;
}

export function watchUnsent(onChange: () => void): () => void {
  watchers.add(onChange);
  return () => watchers.delete(onChange);
}

/** Waits before each further attempt, in seconds: soon at first, then every half minute. */
export const BACKOFF_SECONDS = [1, 2, 5, 10, 30];

/**
 * Whether a failed request is worth sending again unchanged: no answer at all, or a server
 * that failed rather than refused. A 4xx is an answer — sending it again gets it again.
 */
export function worthRetrying(error: unknown): boolean {
  const response = (error as { response?: { status?: number } }).response;
  return !response || (response.status ?? 0) >= 500;
}
