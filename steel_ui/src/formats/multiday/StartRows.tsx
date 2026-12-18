import { useCallback, useMemo } from "react";
import { TriangleAlertIcon } from "lucide-react";

import { useDeleteRow } from "@/api/grid";
import { usePluginCollection } from "@/api/plugins";
import { Button } from "@/components/ui/button";
import { useConfirm } from "@/components/Confirm";
import { DataGrid } from "@/components/DataGrid/DataGrid";
import type { GridAction } from "@/components/DataGrid/DataGrid";
import type { RowAction } from "@/components/DataGrid/GridRow";
import type { ColumnSpec } from "@/api/grid";

import { useFormatHost } from "../context";
import { useFormatGrid } from "../grid";
import { classIn, docsOn, type SplitCategory } from "./stageClasses";
import { useStageFilter } from "./StageFilter";
import { CourseBadge, CourseChip, PlanStartRows } from "./PlanStartRows";

interface StartRowDoc {
  id?: string;
  number?: number;
  stage_id?: string;
  category_ids?: string[];
  offset_minutes?: number;
  interval_minutes?: number;
  after_row_id?: string;
  gap_minutes?: number;
}

/**
 * The start rows: who leaves from one start line, in what order, how often.
 *
 * The same shape as a course and for the same reason — a start line is a place several classes
 * leave from, so the row names them. Optional: a race with no rows is drawn per class on one
 * interval, which is what a club Sunday is.
 *
 * A grid, because it is four fields and two of them are references, and the host's grid draws
 * that better than a page of its own making would.
 */
export function StartRows() {
  const grid = useFormatGrid();
  const { t, can, event, formatId } = useFormatHost();
  const round = useStageFilter();
  const props = grid("start_rows");
  const removeRow = useDeleteRow(props.source);
  const confirm = useConfirm();

  /**
   * Removing one row, from the row's own menu.
   *
   * The grid deletes a *selection* as a background job, which is right for four hundred rows
   * and wrong for the one you are looking at: ticking a box to remove a single line is a step
   * nobody expects. Confirmed, because a start row carries the order and the interval
   * somebody worked out and there is nothing on the screen to say what was in it afterwards.
   */
  const rowActions = useCallback(
    (row: Record<string, unknown>): RowAction[] => {
      if (!can.manage) return [];
      return [
        {
          key: "remove",
          label: t("Remove this start row"),
          destructive: true,
          run: async () => {
            const id = String(row.id ?? "");
            if (!id) return;
            const yes = await confirm({
              title: t("Remove this start row?"),
              description: t(
                "The classes on it go back to having no start line. Any start times already drawn from it stay where they are.",
              ),
              confirmLabel: t("Remove it"),
              destructive: true,
            });
            if (yes) await removeRow.mutateAsync(id);
          },
        },
      ];
    },
    [can.manage, confirm, removeRow, t],
  );

  // Rows naming a class that has since been removed: drawn as "[deleted category]" by the
  // grid, and the plan that made them is out of date, so planning again is offered here.
  const rows = usePluginCollection<StartRowDoc>(event.id, formatId, "start_rows").data;
  const competitors = usePluginCollection<{ category_id?: string; round_classes?: Record<string, string> }>(
    event.id,
    formatId,
    "competitors",
  ).data;
  const drawn = usePluginCollection<{ stage_id?: string; category_id?: string }>(
    event.id,
    formatId,
    "start_list",
  ).data;

  const categories = usePluginCollection<SplitCategory>(
    event.id,
    formatId,
    "categories",
  ).data;

  /**
   * Each row's first start as the draw will work it out (`start_list.rs`): its own, or for a
   * row that follows another, that row's next free minute plus the gap. A row's length is
   * the stage's drawn start list where there is one, the entries otherwise — an estimate
   * until the draw, which is why the screen says "≈".
   */
  const firstStarts = useMemo(() => {
    const byId = new Map((rows ?? []).map((r) => [String(r.id), r]));
    const drawnStages = new Set((drawn ?? []).map((d) => String(d.stage_id ?? "")));
    const count = (row: StartRowDoc) => {
      const stage = String(row.stage_id ?? "");
      const classes = new Set(docsOn([row], categories ?? [], stage)[0]?.category_ids ?? []);
      return drawnStages.has(stage)
        ? (drawn ?? []).filter((d) => d.stage_id === stage && classes.has(String(d.category_id ?? ""))).length
        : (competitors ?? []).filter((c) => classes.has(classIn(c, stage))).length;
    };
    const memo = new Map<string, number | null>();
    const first = (row: StartRowDoc, seen: Set<string>): number | null => {
      const id = String(row.id);
      if (memo.has(id)) return memo.get(id) ?? null;
      const before = row.after_row_id ? byId.get(row.after_row_id) : undefined;
      let out: number | null = row.offset_minutes ?? 0;
      if (before && before.id !== row.id && before.stage_id === row.stage_id) {
        if (seen.has(id)) return null;
        const start = first(before, new Set([...seen, id]));
        out =
          start === null
            ? null
            : start + count(before) * Math.max(0, before.interval_minutes ?? 0) + Math.max(0, row.gap_minutes ?? 0);
      }
      memo.set(id, out);
      return out;
    };
    const out = new Map<string, number | null>();
    for (const row of rows ?? []) out.set(String(row.id), first(row, new Set()));
    return { byId, out };
  }, [rows, drawn, competitors, categories]);
  const courses = usePluginCollection<{
    id?: string;
    stage_id?: string;
    number?: number;
    category_ids?: string[];
    controls?: string[];
  }>(event.id, formatId, "courses").data;

  // Each class's course on each stage: its number, and its place among that stage's courses
  // in number order — the planner's colour (`courseHue`), so the two screens agree.
  const courseOf = useMemo(() => {
    const byStage = new Map<string, Map<string, { id: string; number: number | null; index: number; first: string | null }>>();
    const stages = new Map<string, typeof courses>();
    for (const course of courses ?? []) {
      const list = stages.get(course.stage_id ?? "") ?? [];
      list.push(course);
      stages.set(course.stage_id ?? "", list);
    }
    for (const [stage, list] of stages) {
      const sorted = [...(list ?? [])].sort(
        (a, b) =>
          (a.number ?? Number.MAX_SAFE_INTEGER) - (b.number ?? Number.MAX_SAFE_INTEGER) ||
          String(a.id).localeCompare(String(b.id)),
      );
      const classes = new Map<string, { id: string; number: number | null; index: number; first: string | null }>();
      sorted.forEach((course, index) => {
        for (const id of course.category_ids ?? []) {
          if (!classes.has(id)) classes.set(id, {
              id: String(course.id),
              number: course.number ?? null,
              index,
              first: course.controls?.[0] ?? null,
            });
        }
      });
      byStage.set(stage, classes);
    }
    return byStage;
  }, [courses]);
  const nameOf = useMemo(
    () => new Map((categories ?? []).map((c) => [String(c.id), c.name ?? ""])),
    [categories],
  );

  /**
   * The row's first controls, each with the courses that leave through it as their numbers
   * on their colours — which course starts at which control, in the order the row sends them.
   */
  const renderCell = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      if (column.field !== "first_controls") return undefined;
      const onStage = courseOf.get(String(row.stage_id ?? ""));
      const controls: { code: string; courses: { id: string; number: number | null; index: number }[] }[] = [];
      for (const raw of Array.isArray(row.category_ids) ? row.category_ids : []) {
        const course = onStage?.get(String(raw));
        if (!course) continue;
        const code = course.first ?? "–";
        let at = controls.find((c) => c.code === code);
        if (!at) {
          at = { code, courses: [] };
          controls.push(at);
        }
        if (!at.courses.some((c) => c.id === course.id)) at.courses.push(course);
      }
      if (controls.length === 0) return <span className="text-muted-foreground">–</span>;
      return (
        <span className="flex flex-wrap gap-1 whitespace-normal">
          {controls.map((control) => (
            <span
              key={control.code}
              className="inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5"
            >
              <span className="font-semibold tabular-nums">{control.code}</span>
              {control.courses.map((course) => (
                <CourseBadge key={course.id} number={course.number} index={course.index} />
              ))}
            </span>
          ))}
        </span>
      );
    },
    [courseOf],
  );

  /**
   * Each class on offer in the picker, with its course on the row's stage as the course's
   * badge — which course a class runs is what decides the row it belongs in.
   */
  const optionBadge = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>, value: string) => {
      if (column.field !== "category_ids") return undefined;
      const course = courseOf.get(String(row.stage_id ?? ""))?.get(value);
      return <CourseBadge number={course?.number ?? null} index={course?.index ?? null} />;
    },
    [courseOf],
  );

  /**
   * A row's classes in their order, each run of classes sharing a course in that course's
   * colour with its number in front — a row may hold several courses, and a class with no
   * course on this stage gets a grey "–".
   */
  const renderValue = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      const before = row.after_row_id ? firstStarts.byId.get(String(row.after_row_id)) : undefined;
      // Following a row of another stage, or itself: the draw ignores it, and so says this.
      const foreign = before && (before.stage_id !== row.stage_id || before.id === row.id);
      if (column.field === "after_row_id" && before && foreign) {
        return (
          <span className="text-destructive" title={t("Not a row of this stage: the row keeps its own first start.")}>
            {String(before.number ?? "?")} ⚠
          </span>
        );
      }
      if (column.field === "offset_minutes" && before && !foreign) {
        const minute = firstStarts.out.get(String(row.id));
        const why = t(
          "Worked out at the draw: the last start of row {row}, plus its interval and the gap. Until then counted from the entries.",
          { row: String(before.number ?? "?") },
        );
        return (
          <span className="text-muted-foreground italic" title={why}>
            {minute === null || minute === undefined
              ? t("The rows wait for each other in a circle")
              : t("≈ {minute} (after row {row})", { minute, row: String(before.number ?? "?") })}
          </span>
        );
      }
      if (column.field !== "category_ids" || !Array.isArray(row.category_ids)) return undefined;
      if (row.category_ids.length === 0) return undefined;
      const onStage = courseOf.get(String(row.stage_id ?? ""));
      const runs: { key: string; number: number | null; index: number | null; classes: string[] }[] = [];
      for (const raw of row.category_ids) {
        const id = String(raw);
        const course = onStage?.get(id);
        const name = nameOf.get(id) ?? `[${t("deleted category")}]`;
        const last = runs.at(-1);
        if (last && last.key === (course?.id ?? "")) last.classes.push(name);
        else
          runs.push({
            key: course?.id ?? "",
            number: course?.number ?? null,
            index: course?.index ?? null,
            classes: [name],
          });
      }
      return (
        <span className="flex flex-wrap gap-1 whitespace-normal">
          {runs.map((run, i) => (
            <CourseChip key={i} number={run.number} index={run.index} classes={run.classes} />
          ))}
        </span>
      );
    },
    [courseOf, nameOf, firstStarts, t],
  );
  const stale = (() => {
    if (!rows || !categories) return false;
    const known = new Set(categories.map((c) => c.id));
    return rows.some(
      (row) =>
        (!round.current || row.stage_id === round.current) &&
        (row.category_ids ?? []).some((id) => !known.has(id)),
    );
  })();

  const actions: GridAction[] = [];
  if (can.manage) {
    actions.push({
      key: "plan-start-rows",
      label: t("Plan the start rows"),
      wide: true,
      content: (close) => (
        <PlanStartRows close={close} stageId={round.current} />
      ),
    });
  }

  return (
    <DataGrid
      {...props}
      can={can}
      title={t("Start rows")}
      // Interval, then first start: the rows that leave together, side by side.
      defaultGroup={
        round.several
          ? "stage_id,interval_minutes,offset_minutes"
          : "interval_minutes,offset_minutes"
      }
      defaultSort={{ field: "number", dir: "asc" }}
      actions={actions}
      rowActions={rowActions}
      renderValue={renderValue}
      renderCell={renderCell}
      optionBadge={optionBadge}
      notice={(open) => (
        <>
          {stale ? (
              <div className="flex flex-wrap items-center gap-3 rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2 text-sm">
                <TriangleAlertIcon
                  className="size-4 shrink-0 text-amber-600"
                  aria-hidden
                />
                <span className="min-w-0 flex-1">
                  {t(
                    "Some start rows name a deleted category. Plan the start rows again so they match the categories there are now.",
                  )}
                </span>
                {can.manage ? (
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => open("plan-start-rows")}
                  >
                    {t("Plan the start rows")}
                  </Button>
                ) : null}
              </div>
          ) : null}
        </>
      )}
      toolbar={round.control}
      fixedFilters={round.filters}
      // One stage is not a column; a new row is filled in with it, or with the one chosen.
      omitColumns={round.several ? undefined : ["stage_id"]}
      newRow={round.current ? { stage_id: round.current } : undefined}
    />
  );
}
