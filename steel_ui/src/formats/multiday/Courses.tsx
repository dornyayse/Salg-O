import { useCallback, useMemo, useState } from "react";

import type { ColumnSpec } from "@/api/grid";
import { usePluginCollection } from "@/api/plugins";

import { useDeleteRow } from "@/api/grid";
import { useConfirm } from "@/components/Confirm";
import type { RowAction } from "@/components/DataGrid/GridRow";
import type { ChangeWarning } from "@/components/DataGrid/cells";

import { DataGrid, type GridAction } from "@/components/DataGrid/DataGrid";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { RequestError } from "@/components/RequestError";

import { useFormatHost } from "../context";
import { useFormatGrid } from "../grid";
import { type CourseDoc as EditedCourse, CourseEditor } from "./CourseEditor";
import { useStageFilter } from "./StageFilter";
import { LockButton, LockedNotice, useLock } from "./lock";

/**
 * Courses for the classes this event already has, for practising on.
 *
 * The gap it fills: inventing a *programme* invents its courses with it, but an event whose
 * classes came from an entry list — or from the invent-classes button on its own — had
 * classes and no courses, which is the state where every card read is refused, one class at
 * a time, at the finish. So this puts every class on a course in every round.
 */
function InventCourses({ close }: { close: () => void }) {
  const { api, t } = useFormatHost();
  const [howMany, setHowMany] = useState("2");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const generate = async () => {
    setBusy(true);
    setError(null);
    try {
      const plan = await api.call<{ courses?: unknown[] }>("invent_courses", {
        count: Number.parseInt(howMany, 10) || 2,
        // The computation is pure and has no clock, so the randomness comes from here.
        seed: Date.now() % 1000000,
      });
      // One act in the history, so a set of courses invented by mistake is one press to undo.
      await api.operation(t("Invented courses"), async () => {
        for (const course of plan.courses ?? [])
          await api.create("courses", course);
      }, "courses.invent");
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid gap-3">
      <div className="grid gap-1.5">
        <span className="text-sm font-medium">{t("Courses per stage")}</span>
        <Input
          type="number"
          min="1"
          max="26"
          value={howMany}
          onChange={(e) => setHowMany(e.currentTarget.value)}
          className="w-28"
        />
        <p className="text-sm text-muted-foreground">
          {t(
            "The classes are dealt across them, so every class runs one course in each stage.",
          )}
        </p>
      </div>
      <RequestError error={error} />
      <div className="flex gap-2">
        <Button disabled={busy} loading={busy} onClick={() => void generate()}>
          {busy ? t("Inventing…") : t("Invent courses")}
        </Button>
      </div>
    </div>
  );
}

/**
 * A course for one class on one stage.
 *
 * Empty on most events, and that is the design: a class carries the course it runs, and a
 * series whose classes run one course all week sets nothing here at all. A row is only
 * needed where a stage runs *a different* course — a second round over new controls, a
 * middle day on its own map.
 *
 * A grid rather than a page of its own making: it is three fields, two of them references,
 * and the host's grid already draws references as names and a course as the sequence it is.
 * A bespoke screen here would be a worse editor and a second place for the same rule to live.
 */
export function Courses() {
  const grid = useFormatGrid();
  const { t, can: allowed, event, features } = useFormatHost();
  const CategoryImport = features.categoryImport;
  // Locked (`lock.tsx`), the courses are read-only for everybody, the managers included.
  const lock = useLock("courses_frozen");
  const can = useMemo(() => ({ ...allowed, manage: allowed.manage && !lock.held }), [allowed, lock.held]);
  const round = useStageFilter();
  const props = grid("courses");
  const removeRow = useDeleteRow(props.source);
  const confirm = useConfirm();
  const warnChange = useOtherCourseWarning();
  const [editing, setEditing] = useState<EditedCourse | null>(null);
  // A course with blocks is shown as it is written, and edited where that can be done.
  const renderCell = useCallback(
    (column: ColumnSpec, row: Record<string, unknown>) => {
      if (column.field !== "controls" || typeof row.notation !== "string" || !row.notation) return undefined;
      return (
        <button type="button" className="text-left font-mono text-xs underline decoration-dotted underline-offset-4" onClick={() => setEditing(row as EditedCourse)}>
          {row.notation}
        </button>
      );
    },
    [],
  );

  /**
   * Removing one course, from its own menu and from the right mouse button alike.
   *
   * Confirmed, and the confirmation says what goes with it: a course is the controls its
   * classes punch, so taking it away leaves them with nothing to be read against — which is
   * the state where every card at the finish is refused, one class at a time.
   */
  const rowActions = useCallback(
    (row: Record<string, unknown>): RowAction[] => {
      const edit: RowAction = {
        key: "edit-course",
        label: can.manage ? t("Edit the course, variations…") : t("Show the course…"),
        run: () => setEditing(row as EditedCourse),
      };
      if (!can.manage) return [edit];
      return [
        edit,
        {
          key: "remove",
          label: t("Remove this course"),
          destructive: true,
          run: async () => {
            const id = String(row.id ?? "");
            if (!id) return;
            const yes = await confirm({
              title: t("Remove this course?"),
              description: t(
                "The classes on it are left with no course for that stage, so no card can be read against them until they have one.",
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

  const actions: GridAction[] = [];
  if (can.manage && CategoryImport) {
    actions.push({
      key: "import-courses",
      label: t("Import courses"),
      description: t(
        "What your course planner exported (IOF XML), as one stage's courses. Courses are matched by their name in the file, so importing again after a re-plan updates them; classes the event lacks are added.",
      ),
      content: (close) => <CategoryImport onImported={close} stages={round.stages} stage={round.current} />,
      wide: true,
    });
  }
  if (event.demo && can.manage) {
    actions.push({
      key: "invent-courses",
      demo: true,
      label: t("Invent courses"),
      description: t("Courses to practise on, with every class on one."),
      content: (close) => <InventCourses close={close} />,
    });
  }

  return (
    <>
    {editing ? <CourseEditor course={editing} readOnly={!can.manage} close={() => setEditing(null)} /> : null}
    <DataGrid
      {...props}
      can={can}
      renderCell={renderCell}
      title={t("Courses")}
      actions={actions}
      rowActions={rowActions}
      toolbar={
        <>
          {round.control}
          {allowed.manage ? (
            <LockButton
              held={lock.held}
              onChange={(frozen) => void lock.setHeld(frozen)}
              lockLabel={t("Lock the courses")}
              unlockLabel={t("Unlock the courses")}
            />
          ) : null}
        </>
      }
      notice={() =>
        lock.held || lock.error ? (
          <div className="grid gap-2">
            {lock.held ? (
              <LockedNotice>
                {t("The courses are locked: their controls and classes are held still for everybody. Unlock them to change one.")}
              </LockedNotice>
            ) : null}
            <RequestError error={lock.error} />
          </div>
        ) : null
      }
      fixedFilters={round.filters}
      // One stage is not a column: every row would say the same thing. A new course still
      // needs it, so it is filled in for them — as is the stage chosen in the picker.
      omitColumns={round.several ? undefined : ["stage_id"]}
      newRow={round.current ? { stage_id: round.current } : undefined}
      // By stage, because that is how somebody arrives here: the second round has new
      // controls and every class needs them.
      defaultGroup={round.several ? "stage_id" : undefined}
      defaultSort={{ field: "number", dir: "asc" }}
      warnChange={warnChange}
    />
    </>
  );
}

interface CourseDoc {
  id?: string;
  stage_id?: string;
  number?: number;
  category_ids?: string[];
}

/**
 * A class put on a course while another course of the same stage has it: marked in the
 * picker, and asked about before it is saved. The server takes it off the other course
 * (`knock_on`), because a class runs one course in a stage.
 */
function useOtherCourseWarning(): ChangeWarning {
  const { t, event, formatId } = useFormatHost();
  // Through the query cache rather than a one-off read, so a save that moved a class off
  // another course is reflected the moment the grid refetches.
  const courses = usePluginCollection<CourseDoc>(
    event.id,
    formatId,
    "courses",
  ).data;
  const categories = usePluginCollection<{ id?: string; name?: string }>(
    event.id,
    formatId,
    "categories",
  ).data;

  return useCallback(
    (column, row, value) => {
      if (column.field !== "category_ids" || !courses) return null;
      const had = new Set(
        Array.isArray(row.category_ids) ? row.category_ids.map(String) : [],
      );
      const wanted = (Array.isArray(value) ? value : [value])
        .filter((v) => v !== null && v !== undefined)
        .map(String)
        .filter((id) => !had.has(id));
      const stage = String(row.stage_id ?? "");
      const lines = wanted.flatMap((id) => {
        const other = courses.find(
          (c) =>
            c.id !== row.id &&
            String(c.stage_id ?? "") === stage &&
            (c.category_ids ?? []).map(String).includes(id),
        );
        if (!other) return [];
        return [
          t(
            "{class} is on course {course} already, and will be taken off it.",
            {
              class: String(categories?.find((c) => c.id === id)?.name ?? id),
              course: String(other.number ?? "–"),
            },
          ),
        ];
      });
      return lines.length > 0 ? lines.join(" ") : null;
    },
    [courses, categories, t],
  );
}
