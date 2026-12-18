import type { CourseItem } from "./CourseEditor";

/**
 * **A course edited as blocks** — what the planner does to a course's parts, and how they are
 * written. Reading the notation is the server's (`multiday::course`); this only writes it, so an
 * edit made on the drawing is the same line somebody would have typed.
 */

/** Where the next control goes: after a part of the main line (`-1` before all), or into a block. */
export type Target = { after: number } | { item: number; part: string };

export const SPINE = "spine";
export const REST = "rest";

const letters = (variation: Record<string, string[]>) => Object.keys(variation).sort();

/** The lists a part is made of, by the name a target calls them. */
export function listsOf(item: CourseItem): [part: string, controls: string[]][] {
  if ("control" in item) return [];
  if ("variation" in item) return letters(item.variation).map((l) => [l, item.variation[l]]);
  if ("free" in item) return [[REST, item.free]];
  return [[SPINE, item.spine], [REST, item.collect]];
}

function withList(item: CourseItem, part: string, controls: string[]): CourseItem {
  if ("control" in item) return item;
  if ("variation" in item) return { variation: { ...item.variation, [part]: controls } };
  if ("free" in item) return { free: controls };
  return part === SPINE ? { ...item, spine: controls } : { ...item, collect: controls };
}

export function write(items: readonly CourseItem[]): string {
  return items
    .map((item) => {
      if ("control" in item) return item.control;
      if ("variation" in item) return `[${letters(item.variation).map((l) => `${l}: ${item.variation[l].join(" ")}`.trim()).join("; ")}]`;
      if ("free" in item) return `[${item.free.join(" ")}]`;
      return `[(${item.spine.join(" ")}) ${item.collect.join(" ")}]`;
    })
    .join(" ");
}

export interface Edit {
  items: CourseItem[];
  target: Target;
}

const swap = <T,>(list: readonly T[], at: number, value: T) => list.map((x, i) => (i === at ? value : x));

/** A control pressed: it goes where the target is, or comes off again if it is the last one there. */
export function press(items: CourseItem[], target: Target, code: string): Edit {
  if ("item" in target) {
    const item = items[target.item];
    if (!item) return { items, target };
    const list = listsOf(item).find(([part]) => part === target.part)?.[1] ?? [];
    const next = list.at(-1) === code ? list.slice(0, -1) : list.includes(code) ? list : [...list, code];
    return { items: swap(items, target.item, withList(item, target.part, next)), target };
  }
  const here = items[target.after];
  if (here && "control" in here && here.control === code) {
    return { items: items.filter((_, i) => i !== target.after), target: { after: target.after - 1 } };
  }
  return { items: [...items.slice(0, target.after + 1), { control: code }, ...items.slice(target.after + 1)], target: { after: target.after + 1 } };
}

/** A new block after the target, ready to be filled. */
export function addBlock(items: CourseItem[], target: Target, block: CourseItem): Edit {
  const at = ("item" in target ? target.item : target.after) + 1;
  return { items: [...items.slice(0, at), block, ...items.slice(at)], target: { item: at, part: listsOf(block)[0]?.[0] ?? REST } };
}

export function addOption(items: CourseItem[], at: number): Edit {
  const item = items[at];
  if (!item || !("variation" in item)) return { items, target: { after: at } };
  const letter = String.fromCharCode(Math.max(64, ...letters(item.variation).map((l) => l.charCodeAt(0))) + 1);
  return { items: swap(items, at, { variation: { ...item.variation, [letter]: [] } }), target: { item: at, part: letter } };
}

export function removeOption(items: CourseItem[], at: number, letter: string): Edit {
  const item = items[at];
  if (!item || !("variation" in item)) return { items, target: { after: at } };
  const { [letter]: _gone, ...rest } = item.variation;
  return { items: swap(items, at, { variation: rest }), target: { after: at } };
}

/** A part taken out, with everything in it. */
export function removeItem(items: CourseItem[], at: number): Edit {
  return { items: items.filter((_, i) => i !== at), target: { after: at - 1 } };
}

export function removeFrom(items: CourseItem[], at: number, part: string, index: number): Edit {
  const item = items[at];
  if (!item) return { items, target: { after: items.length - 1 } };
  const list = listsOf(item).find(([p]) => p === part)?.[1] ?? [];
  return { items: swap(items, at, withList(item, part, list.filter((_, i) => i !== index))), target: { item: at, part } };
}

export interface Place {
  x: number;
  y: number;
}

/** A leg as drawn: whose it is (a variation's letter, or nobody's), and whether it is run in any order. */
export interface Leg {
  from: Place;
  to: Place;
  letter?: string;
  loose?: boolean;
}

/**
 * The legs of a course on the ground, a line for every way there is through it. A control whose
 * place is not known is passed over.
 */
export function legsOf(items: readonly CourseItem[], placeOf: (code: string) => Place | undefined, start?: Place, finish?: Place): Leg[] {
  type End = { at: Place; letter?: string };
  const legs: Leg[] = [];
  let ends: End[] = start ? [{ at: start }] : [];
  const through = (from: End[], controls: string[], letter?: string, loose?: boolean): End[] => {
    let now = from;
    for (const code of controls) {
      const at = placeOf(code);
      if (!at) continue;
      for (const end of now) legs.push({ from: end.at, to: at, letter: letter ?? end.letter, loose });
      now = [{ at, letter }];
    }
    // Nothing on the way: the next leg is this way's all the same.
    return now === from ? from.map((end) => ({ at: end.at, letter: letter ?? end.letter })) : now;
  };
  for (const item of items) {
    if ("control" in item) ends = through(ends, [item.control]);
    else if ("variation" in item) {
      const before = ends;
      ends = letters(item.variation).flatMap((l) => through(before, item.variation[l], l));
    } else if ("free" in item) ends = through(ends, item.free, undefined, true);
    else ends = through(ends, item.spine);
  }
  if (finish) for (const end of ends) legs.push({ from: end.at, to: finish, letter: end.letter });
  return legs;
}
