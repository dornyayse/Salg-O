import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import { useCollection } from "../common";
import { CourseBadge } from "./PlanStartRows";

import { classIn, docsOn, isSplit, type SplitCategory, splitsOn } from "./stageClasses";
interface Course {
  id?: string;
  stage_id?: string;
  number?: number;
  category_ids?: string[];
  maps_printed?: number;
}

/**
 * Spare places class by class, grouped by the course each class runs in this stage.
 *
 * A course's heading sets the maps printed for it against what the draw will need — its
 * entries plus the spare places asked for — so a course about to run out says so before the
 * draw rather than at the start.
 */
export function SparePerClass({
  stageId,
  every,
  byClass,
  onChange,
}: {
  stageId: string;
  /** The number for a class nobody has set. */
  every: string;
  byClass: Record<string, string>;
  onChange: (categoryId: string, value: string) => void;
}) {
  const { t } = useFormatHost();
  // A free-start class is never drawn, so it holds no spare places.
  const all = useCollection<SplitCategory & { free_start?: boolean }>("categories").items;
  // The heats or finals of this stage in place of what they divide, and no other stage's.
  const categories = all.filter(
    (c) =>
      c.free_start !== true &&
      (isSplit(c) ? (c.stage_ids ?? []).includes(stageId) : splitsOn(all, String(c.id), stageId).length === 0),
  );
  const courses = docsOn(useCollection<Course>("courses").items, all, stageId);
  const competitors = useCollection<{ id?: string; category_id?: string; round_classes?: Record<string, string> }>(
    "competitors",
  ).items;

  // The draw's own spare places for this stage are what this sets, so they are not entries.
  const mine = `spare-${stageId}-`;
  const entries = (categoryId: string) =>
    competitors.filter(
      (c) =>
        classIn(c, stageId) === categoryId && !String(c.id ?? "").startsWith(mine),
    ).length;
  const spare = (categoryId: string) => byClass[categoryId] ?? every;

  const stageCourses = courses
    .filter((c) => c.stage_id === stageId)
    .sort((a, b) => (a.number ?? Infinity) - (b.number ?? Infinity));
  const placed = new Set<string>();
  const groups = stageCourses.map((course, index) => {
    const ids = categories
      .filter(
        (c) => c.id && course.category_ids?.includes(c.id) && !placed.has(c.id),
      )
      .map((c) => c.id as string);
    ids.forEach((id) => placed.add(id));
    return {
      key: course.id ?? String(index),
      course,
      index: index as number | null,
      ids,
    };
  });
  const loose = categories
    .filter((c) => c.id && !placed.has(c.id))
    .map((c) => c.id as string);
  if (loose.length > 0)
    groups.push({ key: "none", course: {}, index: null, ids: loose });

  const name = (id: string) => categories.find((c) => c.id === id)?.name ?? id;

  return (
    <div className="max-h-[50svh] overflow-y-auto rounded-md border">
      <table className="w-full text-sm">
        <thead className="sticky top-0 bg-muted text-left text-muted-foreground">
          <tr>
            <th className="px-2 py-1.5 font-medium">{t("Category")}</th>
            <th className="px-2 py-1.5 text-right font-medium">
              {t("Entries")}
            </th>
            <th className="px-2 py-1.5 text-right font-medium">
              {t("Spare places")}
            </th>
          </tr>
        </thead>
        <tbody>
          {groups
            .filter((group) => group.ids.length > 0)
            .map((group) => {
              const needed = group.ids.reduce(
                (sum, id) =>
                  sum + entries(id) + (Number.parseInt(spare(id), 10) || 0),
                0,
              );
              const printed = group.course.maps_printed;
              const short = typeof printed === "number" && needed > printed;
              return [
                <tr key={group.key} className="border-t bg-muted/30">
                  <td
                    colSpan={3}
                    className="px-2 py-1 text-xs font-medium text-muted-foreground"
                  >
                    <span className="inline-flex items-center gap-2">
                      {group.index === null ? (
                        t("No course")
                      ) : (
                        <CourseBadge
                          number={group.course.number}
                          index={group.index}
                        />
                      )}
                      <span
                        className={cn(
                          short && "font-semibold text-destructive",
                        )}
                      >
                        {typeof printed === "number"
                          ? t("{needed} maps needed, {printed} printed", {
                              needed,
                              printed,
                            })
                          : t("{needed} maps needed", { needed })}
                      </span>
                    </span>
                  </td>
                </tr>,
                ...group.ids.map((id) => (
                  <tr key={id} className="border-t">
                    <td className="px-2 py-1">{name(id)}</td>
                    <td className="px-2 py-1 text-right tabular-nums">
                      {entries(id)}
                    </td>
                    <td className="px-2 py-1 text-right">
                      <Input
                        type="number"
                        min="0"
                        value={spare(id)}
                        onChange={(e) => onChange(id, e.currentTarget.value)}
                        className="ml-auto h-7 w-20 text-right tabular-nums"
                      />
                    </td>
                  </tr>
                )),
              ];
            })}
        </tbody>
      </table>
    </div>
  );
}
