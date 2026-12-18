import { stageDate } from "@/lib/stageOrder";

/**
 * The start's clock: when a runner is called, from the round's zero time, their minute and how
 * far ahead the box calls. One home, because the Start check screen and a reader at the start
 * (`api/startTicks`) have to agree about who is early.
 */

/** How far ahead of a start time the box calls people up — per device, like the printer. */
export const LEAD_KEY = "steel.startCheck.lead";

export function rememberedLead(): number {
  try {
    const held = localStorage.getItem(LEAD_KEY);
    // Nothing held is the default, not nought: `Number(null)` is 0, which called people at
    // their start time rather than three minutes before it.
    if (held === null || held.trim() === "") return 3;
    const n = Number(held);
    return Number.isFinite(n) && n >= 0 && n <= 15 ? n : 3;
  } catch {
    return 3;
  }
}

/** `14:00` or `14:00:30` as seconds after midnight. */
export function clockSeconds(text: string | undefined): number | null {
  const m = /^(\d{1,2}):(\d{2})(?::(\d{2}))?$/.exec(String(text ?? "").trim());
  if (!m) return null;
  return Number(m[1]) * 3600 + Number(m[2]) * 60 + Number(m[3] ?? 0);
}

/** Seconds after midnight, now, on this device's clock — the start's own. */
export function secondsNow(): number {
  const d = new Date();
  return d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds();
}

/** `10:05` for seconds after midnight. */
export function clockText(seconds: number): string {
  const s = ((Math.round(seconds) % 86400) + 86400) % 86400;
  return `${String(Math.floor(s / 3600)).padStart(2, "0")}:${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}`;
}

/**
 * Midnight, on this device's clock, of the day a round is run — its date (`stageDate`, which
 * reads an older stage's day number off the race date). `null` with no date to be had, when
 * only the time of day can be compared.
 */
export function roundMidnight(
  stage: { date?: string; day?: number } | undefined,
  raceDate: string | undefined,
): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(stageDate(stage, raceDate) ?? "");
  if (!m) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
}

/**
 * Now, as seconds after the round's own midnight: negative on an earlier day, past 86 400 on a
 * later one — so "before the call" is right across dates, not only within one. Without a date,
 * the time of day.
 */
export function secondsIntoRound(midnight: number | null): number {
  return midnight === null ? secondsNow() : Math.floor((Date.now() - midnight) / 1000);
}

/** `2026-11-22` for a round's midnight, when it is not today; `null` when it is, or unknown. */
export function roundDateIfNotToday(midnight: number | null): string | null {
  if (midnight === null) return null;
  const day = new Date(midnight);
  const today = new Date();
  if (day.getFullYear() === today.getFullYear() && day.getMonth() === today.getMonth() && day.getDate() === today.getDate()) {
    return null;
  }
  return `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, "0")}-${String(day.getDate()).padStart(2, "0")}`;
}
