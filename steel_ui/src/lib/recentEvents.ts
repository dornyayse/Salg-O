/**
 * **The races opened on this device, newest first** — what "pick up where I left off" is read
 * from on the events page. Kept in this browser alone (chosen over keeping it with the
 * account): a laptop at the finish and a phone at home are opened for different races.
 *
 * By whatever the address named the race with, a slug or an id: the list matches either.
 */
const KEY = "steel.events.recent";
const KEPT = 8;

export function recentEvents(): string[] {
  try {
    const held: unknown = JSON.parse(window.localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(held) ? held.filter((id): id is string => typeof id === "string").slice(0, KEPT) : [];
  } catch {
    return [];
  }
}

/** Notes that a race was opened here. */
export function rememberOpened(event: string) {
  if (!event) return;
  try {
    const next = [event, ...recentEvents().filter((id) => id !== event)].slice(0, KEPT);
    window.localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    // Not being able to remember it is not a reason to refuse to open it.
  }
}
