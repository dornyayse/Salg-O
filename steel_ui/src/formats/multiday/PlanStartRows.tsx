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
  /** The classes whose rules ask a longer interval than the row has. */
  too_short?: { class: string; minimum: number }[];
}

interface Plan {
  /** The rule set the intervals were taken from, and the race's own. */
  rules?: string;
  race_rules?: string;
  /** The round says no distance, and was planned as a middle one. */
  distance_assumed?: boolean;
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
  // Empty is "as the rules ask": each class on its own least interval (`multiday::start_rows`).
  const [interval, setInterval] = useState("");
  // The rule set to plan by; empty is the planner's own choice — the race's, or the IOF's
  // where the race has none — which the plan then names.
  const [rules, setRules] = useState("");
  const [firstStart, setFirstStart] = useState("0");
  const [spare, setSpare] = useState("0");
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  const chosen = stage || String(stages[0]?.id ?? "");

  // A new stage or new numbers above the table start the plan over.
  const [edits, setEdits] = useStateFrom<EditedRow[] | null>(null, `${chosen}|${interval}|${firstStart}|${spare}|${rules}`);

  useEffect(() => {
    if (!chosen) return;
    let live = true;
    const timer = window.setTimeout(() => {
      api
        .call<Plan>("plan_start_rows", {
          stage_id: chosen,
          ...(Number.parseInt(interval, 10) > 0 ? { interval_minutes: Number.parseInt(interval, 10) } : {}),
          first_start_minute: Number.parseInt(firstStart, 10) || 0,
          spare: Number.parseInt(spare, 10) || 0,
          ...(rules ? { rules } : {}),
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
  }, [api, chosen, interval, firstStart, spare, rules, edits]);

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
        <Field label={t("Intervals by")}>
          <Select value={rules || plan?.rules || ""} onValueChange={setRules}>
            <SelectTrigger size="sm" className="w-60">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {RULE_SETS.map(([id, label]) => (
                <SelectItem key={id} value={id}>
                  {id === "club" ? t("No rule set: the interval typed") : t(label)}
                  {id !== "club" && id === plan?.race_rules ? ` · ${t("this race's")}` : ""}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </Field>
        <Field label={t("Interval (minutes)")}>
          <Input
            type="number"
            min="1"
            className="w-28"
            value={interval}
            placeholder={t("by the rules")}
            title={t("Left empty, each class starts on the shortest interval its rules allow; a number here is the least any class gets.")}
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
          {/* What the plan took for granted, where the race did not say. */}
          {!rules && plan.race_rules === "club" && plan.rules !== "club" ? (
            <p className="text-muted-foreground text-sm">
              {t("This race names no rule set, so the intervals follow the IOF rules. Choose another above, or none.")}
            </p>
          ) : null}
          {plan.distance_assumed ? (
            <p className="text-muted-foreground text-sm">
              {t("This round says no distance, so it is planned as a middle distance. A sprint's shorter intervals need the round's distance set.")}
            </p>
          ) : null}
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
                          {/* Shorter than a class of the row is owed by its rules: said, not refused. */}
                          {(row.too_short ?? []).map((short) => (
                            <div key={short.class} className="text-xs whitespace-nowrap text-amber-700 dark:text-amber-300">
                              {t("{class}: at least {n}", { class: short.class, n: short.minimum })}
                            </div>
                          ))}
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

/** The rule sets a plan can take its intervals from, labelled as the race's own setting is. */
const RULE_SETS: [string, string][] = [
  ["iof_2026", "IOF rules, 2026"],
  ["iof_2027", "IOF rules, 2027"],
  ["iof_masters_2026", "IOF masters, 2026"],
  ["iof_masters_2027", "IOF masters, 2027"],
  ["mtfsz_ranked_2026", "MTFSZ ranked race, 2026"],
  ["mtfsz_championship_2026", "MTFSZ championship, 2026"],
  ["club", "Club race"],
];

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
