/**
 * **The lanes of a start** (`start_lanes`): a round's classes shared out among the people
 * ticking runners off, and which of them this device serves. Pure, so the screen, the editor
 * and the reader's tick (`api/startTicks`) decide a runner's lane the same way.
 *
 * A class is in one lane at most; a class in none is nobody's in particular and is on the
 * list of a device serving every lane.
 */

export interface StartLane {
  id?: string;
  stage_id?: string;
  name?: string;
  /** Its place among the round's lanes. */
  order?: number;
  category_ids?: string[];
}

/** A class as far as a lane cares. */
export interface LaneClass {
  id?: string;
  name?: string;
  sex?: string;
  free_start?: boolean;
}

/** One lane being edited, before it has a document. */
export interface LaneDraft {
  id: string;
  name: string;
  category_ids: string[];
}

const key = (eventId: string, stageId: string) => `steel.startLane.${eventId}.${stageId}`;

/**
 * The lane this device serves in a round: a lane's id, empty for every lane, and `null` when
 * nobody has chosen on this device yet — which is when the screen asks.
 */
export function rememberedLane(eventId: string, stageId: string): string | null {
  try {
    const held = localStorage.getItem(key(eventId, stageId));
    return held === null ? null : held === EVERY ? "" : held;
  } catch {
    return null;
  }
}

/** What is stored for "every lane", so that having chosen it is told from not having chosen. */
const EVERY = "*";

export function rememberLane(eventId: string, stageId: string, laneId: string) {
  try {
    localStorage.setItem(key(eventId, stageId), laneId || EVERY);
  } catch {
    // Held for as long as the page is open.
  }
}

/** A round's lanes, in their order. */
export function lanesOn<T extends StartLane>(lanes: readonly T[], stageId: string): T[] {
  return lanes
    .filter((lane) => lane.stage_id === stageId)
    .sort((a, b) => (a.order ?? 0) - (b.order ?? 0) || String(a.name ?? "").localeCompare(String(b.name ?? "")));
}

/** The lane a class is in, among one round's. */
export function laneOf<T extends StartLane>(lanes: readonly T[], classId: string): T | undefined {
  return lanes.find((lane) => (lane.category_ids ?? []).includes(classId));
}

/**
 * Who a class is for: what it says (`sex`), else what its name starts with — Hungarian classes
 * are F (*férfi*) and N (*nő*), international ones M/H and W/D.
 */
export function sexOfClass(category: LaneClass): "M" | "F" | "" {
  if (category.sex === "M" || category.sex === "F") return category.sex;
  if (category.sex === "B") return "";
  const first = String(category.name ?? "").trim().charAt(0).toUpperCase();
  if ("NWD".includes(first) && first) return "F";
  if ("FMH".includes(first) && first) return "M";
  return "";
}

export type LanePreset = "sex" | "free";

/**
 * Lanes proposed from what the classes say: by who they are for, or the timed classes apart
 * from the free starters. The free starters are a lane of their own in both — they queue apart
 * and are called by no clock.
 */
export function proposedLanes(
  kind: LanePreset,
  classes: readonly LaneClass[],
  names: { men: string; women: string; other: string; free: string; timed: string },
): { name: string; category_ids: string[] }[] {
  const id = (c: LaneClass) => String(c.id ?? "");
  const free = classes.filter((c) => c.free_start === true);
  const timed = classes.filter((c) => c.free_start !== true);
  const out: { name: string; category_ids: string[] }[] = [];
  if (kind === "sex") {
    out.push({ name: names.women, category_ids: timed.filter((c) => sexOfClass(c) === "F").map(id) });
    out.push({ name: names.men, category_ids: timed.filter((c) => sexOfClass(c) === "M").map(id) });
    out.push({ name: names.other, category_ids: timed.filter((c) => sexOfClass(c) === "").map(id) });
  } else {
    out.push({ name: names.timed, category_ids: timed.map(id) });
  }
  out.push({ name: names.free, category_ids: free.map(id) });
  return out.filter((lane) => lane.category_ids.length > 0);
}
