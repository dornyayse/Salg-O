/**
 * **The passwords of public events kept behind one**, as this browser has been told them —
 * by a link's `?key=` or by typing it on the results page — so each request about that event
 * presents it (`X-Steel-Event-Password`, `steel_event::event_password`).
 *
 * Kept per event, under each name the event is reached by (its slug and its id), in
 * `localStorage` so a phone that comes back to the board is not asked again. A storage that
 * will not keep anything still works for the page it was typed on.
 */

const STORE = "steel:event-passwords";
export const EVENT_PASSWORD_HEADER = "X-Steel-Event-Password";

let memory: Record<string, string> = {};

function all(): Record<string, string> {
  try {
    const raw = window.localStorage.getItem(STORE);
    if (raw) memory = { ...memory, ...(JSON.parse(raw) as Record<string, string>) };
  } catch {
    // Private window, blocked storage: what is in memory is all there is.
  }
  return memory;
}

/** The password this browser holds for the event reached as `handle`, if any. */
export function eventPassword(handle: string): string | undefined {
  return all()[handle];
}

/** Remembers `password` for the event, under every name it is reached by. */
export function rememberEventPassword(handles: (string | undefined)[], password: string) {
  const next = { ...all() };
  for (const handle of handles) if (handle) next[handle] = password;
  memory = next;
  try {
    window.localStorage.setItem(STORE, JSON.stringify(next));
  } catch {
    // Kept for this page only.
  }
}

/** The password to present with a request to `url`, when it is about an event this holds one for. */
export function eventPasswordFor(url: string | undefined): string | undefined {
  const handle = /\/api\/events\/([^/?#]+)/.exec(url ?? "")?.[1];
  return handle ? eventPassword(decodeURIComponent(handle)) : undefined;
}

/** A password easy to read out and type on a phone: no 0/o, 1/l. */
export function makeEventPassword(): string {
  const letters = "abcdefghijkmnpqrstuvwxyz23456789";
  const bytes = new Uint8Array(8);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => letters[b % letters.length]).join("");
}
