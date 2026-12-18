import { useStateFrom } from "@/lib/useStateFrom";
import { Fragment, useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { orderedStages } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import { ErrorLine, Field, useCollection } from "../common";

interface PlannedRow {
  doc: {
    number: number;
    offset_minutes: number;
    interval_minutes: number;
    category_ids: string[];
  } & Record<string, unknown>;
  pinned: boolean;
  classes: string[];
  /** The classes in runs that share a course; `index` is the course's place in the stage. */
  courses: { number: number | null; index: number | null; classes: string[] }[];
  first_controls: string[];
  runners: number;
  last_start: number | null;
  clashes: number;
}

interface Plan {
  rows: PlannedRow[];
  remove: string[];
  clashes: number;
  last_start: number;
  best_possible: number;
}

/** A row as the table hands it back: a first start only where somebody typed one. */
interface EditedRow {
  category_ids: string[];
  interval_minutes: number;
  offset_minutes?: number;
}

/**
 * The start-row planner: rows in which no two runners leave in the same minute through the
 * same first control (`multiday::start_rows`). The table is editable — an interval changed or
 * a first start typed is kept, and the rest is planned again around it — and what is shown is
 * exactly what the button writes, replacing the stage's rows in one act.
 */
export function PlanStartRows({
  close,
  stageId,
}: {
  close: () => void;
  stageId?: string;
}) {
  const { api, t } = useFormatHost();
  const stages = orderedStages(
    useCollection<{ id?: string; name?: string }>("stages").items,
  );
  const [stage, setStage] = useState(stageId ?? "");
  const [interval, setInterval] = useState("3");
  const [firstStart, setFirstStart] = useState("0");
  const [spare, setSpare] = useState("0");
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  const chosen = stage || String(stages[0]?.id ?? "");

  // A new stage or new numbers above the table start the plan over.
  const [edits, setEdits] = useStateFrom<EditedRow[] | null>(null, `${chosen}|${interval}|${firstStart}|${spare}`);

  useEffect(() => {
    if (!chosen) return;
    let live = true;
    const timer = window.setTimeout(() => {
      api
        .call<Plan>("plan_start_rows", {
          stage_id: chosen,
          interval_minutes: Number.parseInt(interval, 10) || 1,
          first_start_minute: Number.parseInt(firstStart, 10) || 0,
          spare: Number.parseInt(spare, 10) || 0,
          ...(edits ? { rows: edits } : {}),
        })
        .then((next) => {
          if (!live) return;
          setPlan(next);
          setError(null);
        })
        .catch((err: unknown) => {
          if (!live) return;
          setError(err);
        });
    }, 200);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [api, chosen, interval, firstStart, spare, edits]);

  const edit = (index: number, change: Partial<EditedRow>) => {
    if (!plan) return;
    setEdits(
      plan.rows.map((row, i) => ({
        category_ids: row.doc.category_ids,
        interval_minutes: row.doc.interval_minutes,
        ...(row.pinned ? { offset_minutes: row.doc.offset_minutes } : {}),
        ...(i === index ? change : {}),
      })),
    );
  };

  const apply = async () => {
    if (!plan) return;
    setBusy(true);
    try {
      await api.operation(t("Planned the start rows"), async () => {
        for (const id of plan.remove) await api.remove("start_rows", id);
        for (const row of plan.rows) await api.create("start_rows", row.doc);
      }, "start_rows.plan");
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const minute = (n: number | null | undefined) =>
    n === null || n === undefined ? "–" : `+${n}`;

  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-end gap-3">
        {stages.length > 1 ? (
          <Field label={t("Stage")}>
            <Select value={chosen} onValueChange={setStage}>
              <SelectTrigger size="sm" className="w-44">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {stages.map((s) => (
                  <SelectItem key={s.id} value={String(s.id)}>
                    {s.name ?? s.id}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </Field>
        ) : null}
        <Field label={t("Interval (minutes)")}>
          <Input
            type="number"
            min="1"
            className="w-24"
            value={interval}
            onChange={(e) => setInterval(e.currentTarget.value)}
          />
        </Field>
        <Field label={t("First start (minutes)")}>
          <Input
            type="number"
            min="0"
            className="w-24"
            value={firstStart}
            onChange={(e) => setFirstStart(e.currentTarget.value)}
          />
        </Field>
        <Field label={t("Spare places per class")}>
          <Input
            type="number"
            min="0"
            className="w-24"
            value={spare}
            onChange={(e) => setSpare(e.currentTarget.value)}
          />
        </Field>
      </div>

      {plan ? (
        <>
          <p className="text-sm">
            {t("Last start {last}, best possible {best}.", {
              last: minute(plan.last_start),
              best: minute(plan.best_possible),
            })}{" "}
            {plan.clashes > 0 ? (
              <span className="font-medium text-destructive">
                {t("{n} clashes", { n: plan.clashes })}
              </span>
            ) : null}
          </p>

          <div className="overflow-x-auto rounded-md border">
            <table className="w-full text-sm">
              <thead className="bg-muted/50 text-left text-muted-foreground">
                <tr>
                  <th className="px-2 py-1.5 font-medium">{t("Start row")}</th>
                  <th className="px-2 py-1.5 font-medium">
                    {t("First control")}
                  </th>
                  <th className="px-2 py-1.5 font-medium">{t("Classes")}</th>
                  <th className="px-2 py-1.5 text-right font-medium">
                    {t("Runners")}
                  </th>
                  <th className="px-2 py-1.5 text-right font-medium">
                    {t("Interval")}
                  </th>
                  <th className="px-2 py-1.5 text-right font-medium">
                    {t("First start")}
                  </th>
                  <th className="px-2 py-1.5 text-right font-medium">
                    {t("Last start")}
                  </th>
                </tr>
              </thead>
              <tbody>
                {sections(plan.rows).map((section) => (
                  <Fragment key={section.key}>
                    <tr className="border-t bg-muted/30">
                      <td
                        colSpan={7}
                        className="px-2 py-1 text-xs font-medium text-muted-foreground"
                      >
                        {t("Interval")} {section.interval} · {t("First start")}{" "}
                        {minute(section.offset)} · {section.rows.length}
                      </td>
                    </tr>
                    {section.rows.map(({ row, i }) => (
                      <tr
                        key={`${row.doc.category_ids.join(",")}`}
                        className={cn(
                          "border-t",
                          row.clashes > 0 && "bg-destructive/10",
                        )}
                      >
                        <td className="px-2 py-1 tabular-nums">
                          {row.doc.number}
                        </td>
                        <td className="px-2 py-1 tabular-nums">
                          {row.first_controls.join(", ") || "–"}
                        </td>
                        <td className="px-2 py-1">
                          <div className="flex flex-wrap gap-1">
                            {row.courses.map((course, j) => (
                              <CourseChip key={j} {...course} />
                            ))}
                          </div>
                        </td>
                        <td className="px-2 py-1 text-right tabular-nums">
                          {row.runners}
                        </td>
                        <td className="px-2 py-1 text-right">
                          <NumberCell
                            value={row.doc.interval_minutes}
                            min={0}
                            onCommit={(n) => edit(i, { interval_minutes: n })}
                          />
                        </td>
                        <td className="px-2 py-1 text-right">
                          <NumberCell
                            value={row.doc.offset_minutes}
                            min={0}
                            emphasis={row.pinned}
                            onCommit={(n) => edit(i, { offset_minutes: n })}
                          />
                        </td>
                        <td className="px-2 py-1 text-right tabular-nums">
                          {minute(row.last_start)}
                        </td>
                      </tr>
                    ))}
                  </Fragment>
                ))}
              </tbody>
            </table>
          </div>
        </>
      ) : null}

      <ErrorLine error={error} />
      <div className="flex gap-2">
        <Button disabled={busy || !plan} loading={busy} onClick={() => void apply()}>
          {busy ? t("Arranging…") : t("Apply the plan")}
        </Button>
        {edits ? (
          <Button variant="outline" onClick={() => setEdits(null)}>
            {t("Reset")}
          </Button>
        ) : null}
        <Button variant="ghost" onClick={close}>
          {t("Close")}
        </Button>
      </div>
    </div>
  );
}

/** A number edited in place, sent on Enter or when the cell is left. */
function NumberCell({
  value,
  min,
  emphasis,
  onCommit,
}: {
  value: number;
  min: number;
  emphasis?: boolean;
  onCommit: (next: number) => void;
}) {
  const [text, setText] = useStateFrom(String(value));
  const commit = () => {
    const n = Number.parseInt(text, 10);
    if (Number.isFinite(n) && n >= min && n !== value) onCommit(n);
    else setText(String(value));
  };
  return (
    <Input
      type="number"
      min={String(min)}
      value={text}
      onChange={(e) => setText(e.currentTarget.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
      }}
      className={cn(
        "ml-auto h-7 w-20 text-right tabular-nums",
        emphasis && "font-semibold",
      )}
    />
  );
}

/** A course's colour: its place among the stage's courses, round the wheel by the golden angle. */
export function courseHue(index: number | null): number | null {
  return index === null ? null : Math.round((index * 137.508) % 360);
}

/** A course's number on its colour, as the planner and the spare places both show it. */
export function CourseBadge({
  number,
  index,
}: {
  number: unknown;
  index: number | null;
}) {
  const hue = courseHue(index);
  return (
    <span
      className="min-w-4 rounded px-1 text-center text-xs font-semibold tabular-nums text-white"
      style={{
        backgroundColor:
          hue === null ? "var(--muted-foreground)" : `hsl(${hue} 65% 42%)`,
      }}
    >
      {number === null || number === undefined ? "–" : String(number)}
    </span>
  );
}

/**
 * One course's classes within a row: bordered, its number in front, in the course's colour.
 * The hue is the course's place among the stage's courses, spread round the wheel by the
 * golden angle so neighbouring courses never look alike.
 */
export function CourseChip({
  number,
  index,
  classes,
}: {
  number: number | null;
  index: number | null;
  classes: string[];
}) {
  const hue = courseHue(index);
  return (
    <span
      className="inline-flex max-w-full items-start gap-1.5 rounded-md border-2 px-1.5 py-0.5 text-left"
      style={
        hue === null
          ? undefined
          : {
              borderColor: `hsl(${hue} 65% 50%)`,
              backgroundColor: `hsl(${hue} 65% 50% / 0.12)`,
            }
      }
    >
      <CourseBadge number={number} index={index} />
      <span>{classes.join(", ")}</span>
    </span>
  );
}

/** The planned rows under one heading per interval and first start, in that order. */
function sections(rows: PlannedRow[]): {
  key: string;
  interval: number;
  offset: number;
  rows: { row: PlannedRow; i: number }[];
}[] {
  const groups = new Map<
    string,
    { interval: number; offset: number; rows: { row: PlannedRow; i: number }[] }
  >();
  rows.forEach((row, i) => {
    const { interval_minutes: interval, offset_minutes: offset } = row.doc;
    const key = `${interval}:${offset}`;
    const group = groups.get(key) ?? { interval, offset, rows: [] };
    group.rows.push({ row, i });
    groups.set(key, group);
  });
  return [...groups.entries()]
    .map(([key, group]) => ({ key, ...group }))
    .sort((a, b) => a.interval - b.interval || a.offset - b.offset);
}
