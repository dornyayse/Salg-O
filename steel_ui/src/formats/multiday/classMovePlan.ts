/**
 * **An entry run in another class for a round** — what stands in the way, round by round, and
 * what is written when it goes ahead. `docs/ROUNDS_ENTERED.md`, *Another class for a round*.
 *
 * The rule is a trade: a map is printed for a course and a minute drawn for a place, so
 * somebody moving onto another course takes a spare place there — its minute and its map —
 * and the spare place takes theirs. Nobody else moves and neither course's count changes.
 * Pure: the dialog (`ClassMove.tsx`) asks, and writes what this says.
 */
import { courseMaps, type Category, type Course, type StartRow, type Vacancy } from "./courseMaps";
import { enters } from "./rounds";
import { classIn, splitsOn } from "./stageClasses";

type Doc = Record<string, unknown> & { id?: string; category_id?: unknown; round_classes?: unknown; stage_ids?: unknown };

export interface MoveData {
  courses: Course[];
  categories: Category[];
  competitors: Doc[];
  startList: StartRow[];
}

export type Outcome =
  /** Already in that class there. */
  | { kind: "same" }
  /** The class is run in heats or finals there: which one is the heats' screen's to say. */
  | { kind: "split" }
  /** Nothing drawn and nothing counted in the way. */
  | { kind: "plain" }
  /** The same course and the same kind of start: the minute is still theirs. */
  | { kind: "relabel"; minute: number | null }
  /** A spare place to trade with; the first is the default. */
  | { kind: "trade"; spares: Vacancy[]; late: number | null }
  /** No spare place, a map to be had (or none counted): after the class's last start. */
  | { kind: "late"; minute: number | null; left: number | null }
  /** No spare place and no map: only when somebody says there is one. */
  | { kind: "short"; minute: number | null }
  /** Already run, no spare place: it happened, with the minute they had. */
  | { kind: "stays"; minute: number | null; left: number | null };

export interface RoundPlan {
  stageId: string;
  /** The class they are in there now. */
  from: string;
  /** Whether a run of theirs is in already. */
  ran: boolean;
  /** Their own start row there, if drawn. */
  row: StartRow | null;
  outcome: Outcome;
}

const isFree = (categories: Category[], id: string) => {
  const free = categories.find((c) => c.id === id)?.free_start as unknown;
  return free === true || free === "true";
};
const baseOf = (categories: Category[], id: string) => String(categories.find((c) => c.id === id)?.base || id);

/** After the class's last start, one of its own intervals on (`StartListGaps`). */
export function lateMinute(rows: StartRow[], classId: string): number | null {
  const minutes = rows
    .filter((r) => String(r.category_id) === classId && typeof r.start_minute === "number")
    .map((r) => r.start_minute as number)
    .sort((a, b) => a - b);
  const last = minutes.at(-1);
  if (last === undefined) return null;
  return last + (minutes.length > 1 ? Math.max(1, last - minutes.at(-2)!) : 1);
}

/** What moving `entry` to `to` on one round meets. */
export function planRound(entry: Doc, stageId: string, to: string, ran: boolean, data: MoveData): RoundPlan {
  const from = classIn(entry, stageId);
  const rows = data.startList.filter((r) => r.stage_id === stageId);
  const row = rows.find((r) => String(r.competitor_id ?? "") === String(entry.id ?? "")) ?? null;
  const plan = (outcome: Outcome): RoundPlan => ({ stageId, from, ran, row, outcome });
  const minute = typeof row?.start_minute === "number" ? row.start_minute : null;
  if (baseOf(data.categories, from) === to || from === to) return plan({ kind: "same" });
  if (splitsOn(data.categories, to, stageId).length > 0) return plan({ kind: "split" });

  const groups = courseMaps(stageId, data);
  const here = groups.find((g) => g.ids.includes(from));
  const there = groups.find((g) => g.ids.includes(to));
  const toFree = isFree(data.categories, to);
  const toDrawn = !toFree && rows.some((r) => String(r.category_id) === to);
  if (here && there && here.course.id === there.course.id && isFree(data.categories, from) === toFree) {
    return plan(row ? { kind: "relabel", minute } : { kind: "plain" });
  }

  // A place that starts the way the class does: a drawn one first, for its minute.
  const order = { drawn: 0, undrawn: 1, free: 2 } as const;
  const spares = (there?.vacancies ?? [])
    .filter((v) => (toFree ? v.kind === "free" : v.kind !== "free"))
    .sort((a, b) => order[a.kind] - order[b.kind] || (a.row?.start_minute ?? 0) - (b.row?.start_minute ?? 0));
  const late = toDrawn ? lateMinute(rows, to) : null;
  if (spares.length > 0) return plan({ kind: "trade", spares, late });

  const left = there ? there.left : null;
  if (ran) return plan({ kind: "stays", minute, left });
  if (left === null && !row && !toDrawn) return plan({ kind: "plain" });
  if (left === null || left > 0) return plan({ kind: "late", minute: late, left });
  return plan({ kind: "short", minute: late });
}

/** Whether a round's plan can go ahead, given what was said about a map being found. */
export const goesAhead = (plan: RoundPlan, mapFound: boolean) =>
  plan.outcome.kind !== "same" && plan.outcome.kind !== "split" && (plan.outcome.kind !== "short" || mapFound);

/**
 * The entry with its class settled for every round: the class most of its rounds are run in
 * is its own (the later one, level), and a round run in another is in `round_classes`.
 * `inRound` is the class per round after the move, heats and finals as they stand.
 */
export function settled<T extends Doc>(entry: T, stageIds: readonly string[], inRound: Record<string, string>, categories: Category[]): T {
  const entered = stageIds.filter((id) => enters(entry, id));
  const count = new Map<string, number>();
  let own = String(entry.category_id ?? "");
  let most = 0;
  for (const id of entered) {
    const base = baseOf(categories, inRound[id] ?? own);
    const n = (count.get(base) ?? 0) + 1;
    count.set(base, n);
    if (n >= most) {
      most = n;
      own = base;
    }
  }
  const rounds = { ...((entry.round_classes as Record<string, string> | undefined) ?? {}) };
  for (const id of entered) {
    const cls = inRound[id];
    if (!cls) continue;
    if (cls === own) delete rounds[id];
    else rounds[id] = cls;
  }
  return { ...entry, category_id: own, round_classes: rounds };
}

export interface Write {
  op: "update" | "create" | "remove";
  collection: "competitors" | "start_list";
  id?: string;
  doc?: Record<string, unknown>;
}

/**
 * What one round's move writes beside the entry itself: the start rows that change hands and
 * the spare place that takes the old one. `spare` is the place chosen for a trade.
 */
export function roundWrites(entry: Doc, plan: RoundPlan, to: string, spare: Vacancy | undefined, data: MoveData): Write[] {
  const { stageId, from, row, outcome } = plan;
  const out: Write[] = [];
  const id = String(entry.id ?? "");
  const fromBase = baseOf(data.categories, from);
  // The place they leave, as a spare one of the class they left: its own round's only.
  const place = (placeId: string): Record<string, unknown> => ({
    id: placeId,
    category_id: fromBase,
    vacant: true,
    stage_ids: [stageId],
    ...(fromBase !== from ? { round_classes: { [stageId]: from } } : {}),
  });
  const rowsHere = data.startList.filter((r) => r.stage_id === stageId);
  const toDrawn = !isFree(data.categories, to) && rowsHere.some((r) => String(r.category_id) === to);
  const lateRow = (minute: number | null) => {
    if (minute !== null && toDrawn)
      out.push({ op: "create", collection: "start_list", doc: { stage_id: stageId, category_id: to, competitor_id: id, start_minute: minute, method: "late" } });
  };

  switch (outcome.kind) {
    case "same":
    case "split":
    case "plain":
      return out;
    case "relabel":
    case "stays":
      if (row?.id) {
        // Run already, into a class that starts when it likes: the minute was theirs all the same.
        out.push({ op: "update", collection: "start_list", id: String(row.id), doc: { ...row, category_id: to } });
      }
      return out;
    case "trade": {
      const taken = spare ?? outcome.spares[0];
      const spareId = String(taken.competitor.id ?? "");
      if (taken.row?.id) {
        out.push({ op: "update", collection: "start_list", id: String(taken.row.id), doc: { ...taken.row, competitor_id: id, category_id: to, method: "late" } });
      } else {
        // A place with a map and no minute, in a class that is drawn: they start after it.
        lateRow(outcome.late);
      }
      if (row?.id) out.push({ op: "update", collection: "start_list", id: String(row.id), doc: { ...row, competitor_id: spareId, category_id: from } });
      out.push({ op: "update", collection: "competitors", id: spareId, doc: place(spareId) });
      return out;
    }
    case "late":
    case "short": {
      // The place they leave stays a place — a minute a map was printed for — where it is
      // one: drawn, or on a course whose maps are counted.
      const here = courseMaps(stageId, data).find((g) => g.ids.includes(from));
      if (row?.id || typeof here?.course.maps_printed === "number") {
        const held = new Set(data.competitors.map((c) => String(c.id ?? "")));
        let n = 0;
        while (held.has(`spare-${stageId}-${from}-${n}`)) n += 1;
        const placeId = `spare-${stageId}-${from}-${n}`;
        out.push({ op: "update", collection: "competitors", id: placeId, doc: place(placeId) });
        if (row?.id) out.push({ op: "update", collection: "start_list", id: String(row.id), doc: { ...row, competitor_id: placeId, category_id: from } });
      }
      lateRow(outcome.minute);
      return out;
    }
  }
}

/** The rounds an entry runs in a class other than its own: heats and finals of its own are not. */
export function otherClasses(entry: Doc, stageIds: readonly string[], categories: Category[]): { stageId: string; classId: string }[] {
  const own = String(entry.category_id ?? "");
  const rounds = entry.round_classes as Record<string, string> | undefined;
  if (!rounds || !own) return [];
  return stageIds
    .filter((id) => rounds[id] && enters(entry, id))
    .map((id) => ({ stageId: id, classId: baseOf(categories, classIn(entry, id)) }))
    .filter((one) => one.classId !== own);
}
