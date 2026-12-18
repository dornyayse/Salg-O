
/**
 * What a card held to the reader at the start means, as a pure function of the round's lists
 * and the clock. `api/startTicks` reads the lists and writes the answer; this decides it, so
 * `scripts/check-start-desk.mjs` can play a morning through it. No imports, for that reason.
 */

export interface DeskEntry {
  id?: string;
  name?: string;
  si_card?: string | number | null;
  /** The rounds the entry runs; empty is every round (`rounds.ts`). */
  stage_ids?: string[];
}

export interface DeskCheck {
  id?: string;
  stage_id?: string;
  competitor_id?: string;
  status?: string;
  at?: string;
  new_card?: string;
  /** The card that ticked this runner off at the reader, when one did. */
  by_card?: string;
  start_minute?: number;
  [field: string]: unknown;
}

export type Decision =
  /** No entry holds the card, and no start check moved it to anybody. */
  | { kind: "unknown" }
  | { kind: "already"; entry: DeskEntry }
  /** Before their call: their start less the box's lead. Nothing is written. */
  | { kind: "early"; entry: DeskEntry; startsAt: number; calledAt: number }
  /**
   * Ticked off. `lateBy` is whole minutes past their start, 0 when they are not: the start
   * sees it in the notice and decides whether to give them a new minute (a late start) —
   * otherwise the drawn minute stands, as the rules have it for a runner late by their own fault.
   */
  | { kind: "started"; entry: DeskEntry; startsAt: number | null; lateBy: number };

/** Whose card this is in the round: a card changed at the start first, then registration's. */
export function holderAtStart(
  card: string,
  stageId: string,
  checks: DeskCheck[],
  entries: DeskEntry[],
): DeskEntry | undefined {
  const number = card.trim();
  const changed = checks.find((c) => c.stage_id === stageId && String(c.new_card ?? "").trim() === number);
  if (changed) return entries.find((e) => e.id === changed.competitor_id);
  // A stick lent across days has a holder per day: the one running this round, else the first.
  const holders = entries.filter((e) => String(e.si_card ?? "").trim() === number);
  return holders.find((e) => runsRound(e, stageId)) ?? holders[0];
}

/** `rounds.ts`'s `enters`, repeated: this file imports nothing (see its header). */
function runsRound(entry: DeskEntry, stageId: string): boolean {
  const ids = Array.isArray(entry.stage_ids) ? entry.stage_ids.map(String).filter(Boolean) : [];
  if (ids.length > 0) return ids.includes(stageId);
  const id = String(entry.id ?? "");
  return !id.startsWith("spare-") || id.startsWith(`spare-${stageId}-`);
}

/**
 * A card at the start, decided. `startsAt` is each runner's start in seconds on the round's
 * clock (a minute the start moved them to first); `now` is on the same clock.
 */
export function decideTick(input: {
  card: string;
  stageId: string;
  checks: DeskCheck[];
  entries: DeskEntry[];
  startsAt: Map<string, number>;
  now: number;
  leadMinutes: number;
}): Decision {
  const entry = holderAtStart(input.card, input.stageId, input.checks, input.entries);
  if (!entry?.id) return { kind: "unknown" };
  const before = input.checks.find((c) => c.id === `${input.stageId}-${entry.id}`);
  if (before?.status === "started") return { kind: "already", entry };
  const startsAt = input.startsAt.get(entry.id);
  // A runner with no minute (a free start) is never early and never late.
  if (startsAt === undefined) return { kind: "started", entry, startsAt: null, lateBy: 0 };
  const calledAt = startsAt - input.leadMinutes * 60;
  if (input.now < calledAt) return { kind: "early", entry, startsAt, calledAt };
  const lateBy = input.now >= startsAt + 60 ? Math.floor((input.now - startsAt) / 60) : 0;
  return { kind: "started", entry, startsAt, lateBy };
}

/**
 * The start check a reader's tick writes: merged onto what is there, so a comment or a moved
 * minute survives, and a DNS becomes a start — somebody marked absent who turns up started.
 */
export function tickDoc(
  before: DeskCheck | undefined,
  stageId: string,
  competitorId: string,
  card: string,
  at: string,
): DeskCheck {
  return {
    ...before,
    id: `${stageId}-${competitorId}`,
    stage_id: stageId,
    competitor_id: competitorId,
    status: "started",
    at,
    by_card: card.trim(),
  };
}

/**
 * Whether moving `card` to somebody else undoes this runner's tick: the reader ticked them off
 * with that card, so it was whoever held it, not them. A tick by hand, or by another card,
 * stays.
 */
export function tickedByCard(
  check: { status?: string; by_card?: string } | undefined,
  card: string,
): boolean {
  return check?.status === "started" && String(check.by_card ?? "") === card.trim();
}
