/**
 * **The class somebody runs a stage in**, and a stage's courses and start rows as they stand
 * there — the browser's copy of `multiday::splits`, for the screens that work a stage out before
 * the server is asked. A category divided for a stage (heats, finals) has splits of its own with
 * a `base`; an entry's own class stays the base, and which split it runs is in `round_classes`.
 */
export interface SplitCategory {
  id?: string;
  name?: string;
  base?: string | null;
  stage_ids?: string[];
  split_by?: string;
  split?: number;
}

interface Placed {
  category_id?: unknown;
  round_classes?: unknown;
}

export const isSplit = (category: SplitCategory) => Boolean(category.base);

/** The classes somebody can be entered in: not the heats and finals made of them. */
export const enterable = <T extends object>(categories: readonly T[]): T[] =>
  categories.filter((category) => !isSplit(category as SplitCategory));

export function classIn(entry: Placed, stageId: string): string {
  const own = (entry.round_classes as Record<string, string> | undefined)?.[stageId];
  return String(own || entry.category_id || "");
}

/** The splits of a category on a stage, in the order they start (`splits::splits_on`). */
export function splitsOn<T extends SplitCategory>(categories: readonly T[], base: string, stageId: string): T[] {
  const nth = (c: T) => (c.split_by === "progression" ? -(c.split ?? 0) : (c.split ?? 0));
  return categories
    .filter((c) => c.base === base && (c.stage_ids ?? []).includes(stageId))
    .sort((a, b) => nth(a) - nth(b));
}

/** A stage's documents with every base standing for its splits none of them names. */
export function docsOn<T extends { stage_id?: string; category_ids?: string[] }>(
  docs: readonly T[],
  categories: readonly SplitCategory[],
  stageId: string,
): T[] {
  const here = docs.filter((doc) => doc.stage_id === stageId);
  if (!categories.some(isSplit)) return here;
  const named = new Set(here.flatMap((doc) => doc.category_ids ?? []));
  return here.map((doc) => ({
    ...doc,
    category_ids: (doc.category_ids ?? []).flatMap((id) => [
      id,
      ...splitsOn(categories, id, stageId).map((s) => String(s.id)).filter((split) => !named.has(split)),
    ]),
  }));
}

/** An entry put in `classId` for a stage: a split is kept for that stage, a class is its own. */
export function putIn<T extends Placed>(entry: T, classId: string, stageId: string, categories: readonly SplitCategory[]): T {
  const base = categories.find((c) => c.id === classId)?.base;
  const rounds = { ...((entry.round_classes as Record<string, string> | undefined) ?? {}) };
  if (base) rounds[stageId] = classId;
  else delete rounds[stageId];
  return { ...entry, category_id: base || classId, round_classes: rounds };
}
