import { eventOf } from "../lib/eventPath.ts";

/**
 * The race this page is on, for the printer choices that are kept per race and per browser.
 *
 * Read off the address rather than handed down, because the place that prints — a card read
 * arriving, `printSlipThermally` — has no event in hand, and every window of the desktop app
 * has an address of its own. The race's key is the route's `$eventId`, the same one the
 * invented station is kept under, so the two demo devices go together.
 */
export function raceKey(base: string): string | null {
  if (typeof window === "undefined") return null;
  const event = eventOf(window.location.pathname);
  return event ? `${base}:${event}` : null;
}
