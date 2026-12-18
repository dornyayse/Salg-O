import { enters } from "./rounds";
import { classIn, docsOn, type SplitCategory } from "./stageClasses";

type Doc = Record<string, unknown> & { id?: string; category_id?: unknown; round_classes?: unknown };

export interface Course {
  id?: string;
  stage_id?: string;
  number?: number;
  category_ids?: string[];
  maps_printed?: number;
}

export interface Category extends SplitCategory {
  id?: string;
  name?: string;
  free_start?: boolean;
}

export interface StartRow {
  id?: string;
  stage_id?: string;
  category_id?: string;
  competitor_id?: string | null;
  start_minute?: number;
}

/**
 * A vacant place: drawn ones hold a start-list row, free-start ones have none, and one in a
 * drawn class that has no row on this stage yet — added after the draw, or before it — is
 * `undrawn`: it still takes a map.
 */
export interface Vacancy {
  key: string;
  competitor: Doc;
  row: StartRow | null;
  kind: "drawn" | "free" | "undrawn";
}

/** A place nobody has taken: flagged vacant and still without a name. */
export function isVacancy(competitor: Doc | undefined): boolean {
  if (!competitor || competitor.vacant !== true) return false;
  const named = [competitor.name, competitor.last_name, competitor.first_name]
    .map((part) => String(part ?? "").trim())
    .some((part) => part !== "");
  return !named;
}

/**
 * One stage's printed maps, course by course: the classes on each, the entries and vacant
 * places that take a map, and what is left over (`null` while nobody has said how many were
 * printed). The Maps page draws it, and the entry dialog quotes it for the class chosen.
 */
export function courseMaps(
  stageId: string,
  data: {
    courses: Course[];
    categories: Category[];
    competitors: Doc[];
    startList: StartRow[];
  },
) {
  const byId = new Map(data.competitors.map((c) => [String(c.id ?? ""), c]));
  const isFree = (id: string) =>
    data.categories.find((c) => c.id === id)?.free_start === true;
  const rows = data.startList.filter((row) => row.stage_id === stageId);

  const stageCourses = docsOn(data.courses, data.categories, stageId)
    .sort((a, b) => (a.number ?? Infinity) - (b.number ?? Infinity));

  // As the draw reads it: a class runs the first course of the stage that names it.
  const placed = new Set<string>();
  const groups = stageCourses.map((course, index) => {
    const ids = (course.category_ids ?? []).filter((id) => !placed.has(id));
    ids.forEach((id) => placed.add(id));
    const classes = new Set(ids);
    // Only who runs **this** round (`enters`): somebody in for day one alone takes no map on
    // day two, and counting them printed a map per one-day runner for every day.
    const entries = data.competitors.filter(
      (c) => classes.has(classIn(c, stageId)) && !isVacancy(c) && enters(c, stageId),
    ).length;
    const drawn: Vacancy[] = rows
      .filter(
        (row) =>
          classes.has(String(row.category_id ?? "")) &&
          isVacancy(byId.get(String(row.competitor_id ?? ""))),
      )
      .sort((a, b) => (a.start_minute ?? 0) - (b.start_minute ?? 0))
      .flatMap((row) => {
        const competitor = byId.get(String(row.competitor_id ?? ""));
        return competitor ? [{ key: String(row.id), competitor, row, kind: "drawn" as const }] : [];
      });
    // A free-start class's vacant places have no start-list row: they are the places
    // themselves, this stage's by their id — or every stage's, made by hand without one.
    const onThisStage = (c: Doc) =>
      classes.has(classIn(c, stageId)) && isVacancy(c) && enters(c, stageId);
    const free: Vacancy[] = data.competitors
      .filter((c) => isFree(classIn(c, stageId)) && onThisStage(c))
      .map((competitor) => ({
        key: String(competitor.id),
        competitor,
        row: null,
        kind: "free" as const,
      }));
    const held = new Set(rows.map((row) => String(row.competitor_id ?? "")));
    const undrawn: Vacancy[] = data.competitors
      .filter(
        (c) =>
          !isFree(classIn(c, stageId)) &&
          onThisStage(c) &&
          !held.has(String(c.id ?? "")),
      )
      .map((competitor) => ({
        key: String(competitor.id),
        competitor,
        row: null,
        kind: "undrawn" as const,
      }));
    // Where a vacancy may go: a class on these maps that starts the same way — a drawn place
    // holds a minute a free-start class has no use for, and the other way round.
    const drawnTargets = ids.filter((id) => !isFree(id));
    const freeTargets = ids.filter(isFree);
    return {
      course,
      index,
      ids,
      entries,
      vacancies: [...drawn, ...undrawn, ...free],
      drawnTargets,
      freeTargets,
      left:
        typeof course.maps_printed === "number"
          ? course.maps_printed - entries - drawn.length - undrawn.length - free.length
          : null,
    };
  });
  return groups;
}
