import { parseClock } from "./clockText";

/** Anything with the fields a stage is ordered by. */
export interface StageOrder {
  id?: string;
  /** `2026-11-22`. */
  date?: string;
  /** A stage stored before stages had dates. See `stageDate`. */
  day?: number;
  zero_time?: string;
}

/**
 * The stages of a competition, in their own order: date, then the hour it starts, then the id.
 *
 * **One copy, and it lives here rather than under `formats/` because the host needs it too.**
 * It was written out by hand in the stages screen, the stage filter, the start-list page and
 * the server; each miss was found separately, and the last of them was the worst — the
 * "Where card reads go" dialog, which sorted by day alone and so offered two rounds of one
 * afternoon in whatever order the store held them. That dialog decides which round **every
 * card read is stamped with**, so getting it wrong files an afternoon of cards into the
 * morning, and nothing on any screen says so.
 *
 * The tiebreaks are not decoration: two stages on one day are told apart by the hour, and two
 * with neither still need one order rather than whichever came back first.
 *
 * Matches `multiday::stage::ordered_stages`, which is what a card read carrying no stage is
 * filed by — so a screen listing them differently is a screen disagreeing with the results.
 */
export function orderedStages<T extends StageOrder>(stages: readonly T[]): T[] {
  // A stage from before dates has a day number instead and sorts by it among its own kind —
  // the same key as the server's, which has no race date to hand either.
  const key = (s: T): [string, number, number, string] => [
    (s.date ?? "").trim(),
    s.day ?? 0,
    parseClock(s.zero_time ?? "") ?? Number.MAX_SAFE_INTEGER,
    s.id ?? "",
  ];
  return [...stages].sort((a, b) => {
    const [ad, an, at, ai] = key(a);
    const [bd, bn, bt, bi] = key(b);
    return ad.localeCompare(bd) || an - bn || at - bt || ai.localeCompare(bi);
  });
}

/**
 * The day a stage is run, as `2026-11-22`: its own date, or — for a stage stored before stages
 * had dates — the race date plus its day number less one. Mirrors `multiday::stage::stage_date`.
 */
export function stageDate(stage: StageOrder | undefined, raceDate: string | undefined): string | undefined {
  const own = stage?.date?.trim();
  if (own) return own;
  const race = raceDate?.trim();
  if (!race || !/^\d{4}-\d{2}-\d{2}$/.test(race)) return undefined;
  const d = new Date(`${race}T00:00:00`);
  d.setDate(d.getDate() + Math.max(0, (stage?.day ?? 1) - 1));
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
