/**
 * **Where a race is in its life, in a word**, from what its summary says: the days it is run
 * and whether it is published. Not entries or results — a list of races has neither — so the
 * four states are the ones a date and a visibility decide.
 */
export type EventState = "preparing" | "announced" | "today" | "over" | "undated";

export function eventState(
  event: { date?: string | null; days?: { first: string; last: string } | null; visibility: "private" | "public" },
  today: string,
): EventState {
  const first = event.days?.first ?? event.date ?? "";
  const last = event.days?.last ?? event.date ?? "";
  if (!first) return "undated";
  if (last < today) return "over";
  if (first <= today) return "today";
  return event.visibility === "public" ? "announced" : "preparing";
}

/** Today, as a race's own days are written, on this device's clock. */
export function isoToday(now: Date): string {
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
}
