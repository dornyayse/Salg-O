import { useStateFrom } from "@/lib/useStateFrom";
import { useState } from "react";
import { InfoIcon, Trash2Icon } from "lucide-react";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tooltip } from "@/components/ui/tooltip";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { orderedStages } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

import { type Collection, useCollection } from "../common";
import { useFormatHost } from "../context";
import {
  type Category,
  type Course,
  type StartRow,
  type Vacancy,
  courseMaps,
} from "./courseMaps";
import { CourseBadge } from "./PlanStartRows";
import { useStageFilter } from "./StageFilter";
import { classIn, docsOn, putIn } from "./stageClasses";

type Doc = Record<string, unknown> & { id?: string; category_id?: unknown; round_classes?: unknown };

interface Stage {
  id?: string;
  name?: string;
  day?: number;
  zero_time?: string;
}

interface StartLine {
  id?: string;
  number?: number;
  stage_id?: string;
  category_ids?: string[];
  offset_minutes?: number;
  interval_minutes?: number;
  /** Follows that row: its first start is worked out at the draw, not `offset_minutes`. */
  after_row_id?: string;
}

/** The minute a new vacant place would take, and why that one. */
interface Suggestion {
  minute: number;
  why: string;
}

/**
 * The printed maps, course by course: how many there are, how many the entries take, and
 * which minutes are still held by a vacant place.
 *
 * A map is printed for a course, not a class, so a vacant place may be handed to any other
 * drawn class on the same course — the class that has a late entry and no place left. That
 * is the one change this page makes: the vacancy keeps its minute and its map, and changes
 * class.
 */
export function Maps() {
  const { t } = useFormatHost();
  const round = useStageFilter();
  const stages = useCollection<Stage>("stages");
  const data: Data = {
    courses: useCollection<Course>("courses"),
    categories: useCollection<Category>("categories"),
    competitors: useCollection<Doc>("competitors"),
    startList: useCollection<StartRow>("start_list"),
    startLines: useCollection<StartLine>("start_rows"),
  };
  const ordered = orderedStages(stages.items).filter(
    (stage) => round.chosen === "all" || stage.id === round.chosen,
  );

  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <h2 className="text-lg font-semibold">{t("Maps")}</h2>
        {round.control}
      </div>
      {ordered.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("No stages yet.")}</p>
      ) : (
        ordered.map((stage) => (
          <StageMaps
            key={stage.id}
            stage={stage}
            data={data}
            titled={ordered.length > 1}
          />
        ))
      )}
    </div>
  );
}

interface Data {
  courses: Collection<Course>;
  categories: Collection<Category>;
  competitors: Collection<Doc>;
  startList: Collection<StartRow>;
  startLines: Collection<StartLine>;
}

function StageMaps({
  stage,
  data: { courses, categories, competitors, startList, startLines },
  titled,
}: {
  stage: Stage;
  data: Data;
  titled: boolean;
}) {
  const { api, can, t } = useFormatHost();
  const confirm = useConfirm();
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);

  const stageId = stage.id ?? "";
  const byId = new Map(competitors.items.map((c) => [String(c.id ?? ""), c]));
  const category = (id: string) => categories.items.find((c) => c.id === id);
  const className = (id: string) =>
    category(id)?.name ?? `[${t("deleted category")}]`;
  const isFree = (id: string) => category(id)?.free_start === true;
  const rows = startList.items.filter((row) => row.stage_id === stageId);
  const lines = docsOn(startLines.items, categories.items, stageId);

  const groups = courseMaps(stageId, {
    courses: courses.items,
    categories: categories.items,
    competitors: competitors.items,
    startList: startList.items,
  });

  const move = async ({ competitor, row }: Vacancy, to: string) => {
    if (!competitor.id || to === classIn(competitor, stageId)) return;
    setBusy(String(competitor.id));
    setError(null);
    try {
      await api.operation(
        t("A vacant place moved to {class}", { class: className(to) }),
        async () => {
          await api.update("competitors", String(competitor.id), putIn(competitor, to, stageId, categories.items));
          if (row?.id)
            await api.update("start_list", String(row.id), {
              ...row,
              category_id: to,
            });
        }, "vacancy.move",
      );
      await Promise.all([competitors.reload(), startList.reload()]);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  const savePrinted = async (course: Course, printed: number | null) => {
    if (!course.id || printed === (course.maps_printed ?? null)) return;
    setError(null);
    try {
      // The course as it is stored, whose classes are not written out into their heats.
      const stored = courses.items.find((c) => c.id === course.id) ?? course;
      await api.update("courses", course.id, { ...stored, maps_printed: printed });
      await courses.reload();
    } catch (err) {
      setError(err);
    }
  };

  /**
   * The minute a new vacant place in this class should take: after the class's last start,
   * on its start line's interval, and on no minute anybody on that line already holds.
   */
  const suggestMinute = (categoryId: string): Suggestion => {
    const line = lines.find((r) => r.category_ids?.includes(categoryId));
    const mine = rows
      .filter((r) => r.category_id === categoryId)
      .map((r) => r.start_minute ?? 0);
    const cls = className(categoryId);
    if (line) {
      const interval = Math.max(0, line.interval_minutes ?? 1);
      // A row following another started where the draw put it, which only the drawn
      // minutes say.
      const drawnOnLine = line.after_row_id
        ? rows
            .filter((r) => line.category_ids?.includes(String(r.category_id ?? "")))
            .map((r) => r.start_minute ?? 0)
        : [];
      const offset =
        drawnOnLine.length > 0 ? Math.min(...drawnOnLine) : (line.offset_minutes ?? 0);
      const row = String(line.number ?? "–");
      // Zero is a mass start: everybody on the line goes at its first minute.
      if (interval === 0)
        return {
          minute: offset,
          why: t("Row {row}: mass start", { row, first: startText(offset) }),
        };
      const lineClasses = new Set(line.category_ids ?? []);
      const used = new Set(
        rows
          .filter((r) => lineClasses.has(String(r.category_id ?? "")))
          .map((r) => r.start_minute ?? 0),
      );
      const last = mine.length > 0 ? Math.max(...mine) : null;
      const first = last === null ? offset : last + interval;
      let at = first;
      while (used.has(at)) at += interval;
      // Skipped past other classes on the row: say where the run of their starts ends,
      // not only the first minute that was taken, or the jump reads as arbitrary.
      const busyUntil = at === first ? null : startText(at - interval);
      const why =
        busyUntil === null
          ? last === null
            ? t("First start of row {row}, {interval} min interval", {
                row,
                interval,
              })
            : t("Last start {last} + {interval} min interval (row {row})", {
                last: startText(last),
                row,
                interval,
              })
          : last === null
            ? t(
                "Row {row} is taken by other classes until {until}, + {interval} min interval",
                { row, until: busyUntil, interval },
              )
            : t(
                "Last start {last}, but row {row} is taken by other classes until {until}, + {interval} min interval",
                { last: startText(last), row, until: busyUntil, interval },
              );
      return { minute: at, why };
    }
    // No start line: the class is drawn on its own, so its own spacing is the interval.
    if (mine.length === 0)
      return {
        minute: 0,
        why: t("No start row, nobody drawn: zero time", { class: cls }),
      };
    const sorted = [...new Set(mine)].sort((a, b) => a - b);
    const gaps = sorted.slice(1).map((m, i) => m - sorted[i]);
    const interval = gaps.length > 0 ? Math.min(...gaps) : 1;
    const last = sorted[sorted.length - 1];
    return {
      minute: last + interval,
      why: t("Last start {last} + {interval} min interval", {
        class: cls,
        last: startText(last),
        interval,
      }),
    };
  };

  /** `minute` is `null` for a free-start class, which has no start-list row to make. */
  const addVacancy = async (categoryId: string, minute: number | null) => {
    setBusy("add");
    setError(null);
    try {
      // The draw's own naming, so the start list's spare-place view counts it as one.
      const prefix = `spare-${stageId}-${categoryId}-`;
      let n = 0;
      while (byId.has(`${prefix}${n}`)) n += 1;
      const id = `${prefix}${n}`;
      await api.operation(
        t("A vacant place added to {class}", { class: className(categoryId) }),
        async () => {
          await api.update("competitors", id, putIn({ id, category_id: categoryId, vacant: true }, categoryId, stageId, categories.items));
          if (minute !== null)
            await api.create("start_list", {
              stage_id: stageId,
              category_id: categoryId,
              competitor_id: id,
              start_minute: minute,
              method: "drawn",
            });
        }, "vacancy.add",
      );
      await Promise.all([competitors.reload(), startList.reload()]);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  /** The classes sharing a start line with this one, itself included. */
  const lineOf = (categoryId: string): Set<string> => {
    const line = lines.find((r) => r.category_ids?.includes(categoryId));
    // A mass start shares its minute on purpose.
    if (line && (line.interval_minutes ?? 1) === 0) return new Set();
    return new Set(line?.category_ids ?? [categoryId]);
  };

  /**
   * A vacant place given up: its minute on this stage, and the place itself unless another
   * stage's start list still holds it.
   */
  const removeVacancy = async ({ competitor, row, kind }: Vacancy) => {
    const competitorId = String(competitor.id ?? "");
    const cls = className(classIn(competitor, stageId));
    const yes = await confirm({
      title: t("Remove this vacant place?"),
      description: row
        ? t(
            "The {start} start in {class} is given up, and its map is left over.",
            { start: startText(row.start_minute), class: cls },
          )
        : kind === "free"
          ? t(
              "The free-start place in {class} is given up, and its map is left over.",
              {
                class: cls,
              },
            )
          : t(
              "The place in {class} with no start time is given up, and its map is left over.",
              { class: cls },
            ),
      confirmLabel: t("Remove it"),
      destructive: true,
    });
    if (!yes) return;
    // Another stage's start list may still hold the place — a drawn one's, or one with no
    // minute here that was drawn on another day.
    const elsewhere = startList.items.some(
      (r) => r.id !== row?.id && String(r.competitor_id ?? "") === competitorId,
    );
    setBusy(competitorId);
    setError(null);
    try {
      await api.operation(
        t("A vacant place removed from {class}", { class: cls }),
        async () => {
          if (row?.id) await api.remove("start_list", String(row.id));
          if (competitorId && !elsewhere)
            await api.remove("competitors", competitorId);
        }, "vacancy.remove",
      );
      await Promise.all([competitors.reload(), startList.reload()]);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(null);
    }
  };

  // After the zero time, as the entries' Start column reads; a minus only before it.
  const startText = (minute: number | undefined) => {
    const m = minute ?? 0;
    // Whole minutes, as a drawn start always is: "80", not "80:00".
    return String(m);
  };

  return (
    <section className="grid gap-2">
      {titled ? (
        <h3 className="font-medium">{stage.name || t("Stage")}</h3>
      ) : null}
      <RequestError error={error} />
      {groups.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t("No courses in this stage yet.")}
        </p>
      ) : null}
      <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
        {groups.map(
          ({
            course,
            index,
            ids,
            entries,
            vacancies,
            drawnTargets,
            freeTargets,
          }) => {
            const printed = course.maps_printed;
            const free =
              typeof printed === "number"
                ? printed - entries - vacancies.length
                : null;
            return (
              <div key={course.id ?? index} className="rounded-md border">
                <div className="flex flex-wrap items-center gap-2 border-b bg-muted/30 px-3 py-2 text-sm">
                  <CourseBadge number={course.number} index={index} />
                  <span className="text-muted-foreground">
                    {ids.map(className).join(", ") || t("No classes")}
                  </span>
                </div>
                <dl className="grid grid-cols-4 gap-1 px-3 py-2 text-center text-xs text-muted-foreground">
                  <Figure
                    label={t("Printed")}
                    value={
                      can.manage && course.id ? (
                        <PrintedInput
                          value={printed}
                          onSave={(n) => void savePrinted(course, n)}
                        />
                      ) : (
                        (printed ?? "—")
                      )
                    }
                  />
                  <Figure label={t("Entries")} value={entries} />
                  <Figure label={t("Vacant")} value={vacancies.length} />
                  <Figure
                    label={t("Left over")}
                    value={free ?? "—"}
                    alarm={free !== null && free < 0}
                  />
                </dl>
                {vacancies.length === 0 ? null : (
                  <table className="w-full text-sm">
                    <thead className="text-left text-xs text-muted-foreground">
                      <tr className="border-t">
                        <th className="px-3 py-1 font-medium">{t("Start")}</th>
                        <th className="px-3 py-1 font-medium">{t("Class")}</th>
                        {can.manage ? <th className="w-0" /> : null}
                      </tr>
                    </thead>
                    <tbody>
                      {vacancies.map((vacancy) => {
                        const { row, competitor, kind } = vacancy;
                        const targets = kind === "free" ? freeTargets : drawnTargets;
                        return (
                          <tr key={vacancy.key} className="border-t">
                            <td className="px-3 py-1 tabular-nums">
                              {row ? (
                                startText(row.start_minute)
                              ) : (
                                <span className="text-muted-foreground italic">
                                  {kind === "free" ? t("Free start") : t("No start time")}
                                </span>
                              )}
                            </td>
                            <td className="px-3 py-1">
                              {can.manage && targets.length > 1 ? (
                                <Select
                                  value={classIn(competitor, stageId)}
                                  disabled={busy !== null}
                                  onValueChange={(to) => void move(vacancy, to)}
                                >
                                  <SelectTrigger size="sm" className="w-full">
                                    <SelectValue />
                                  </SelectTrigger>
                                  <SelectContent>
                                    {targets.map((id) => (
                                      <SelectItem key={id} value={id}>
                                        {className(id)}
                                      </SelectItem>
                                    ))}
                                  </SelectContent>
                                </Select>
                              ) : (
                                className(classIn(competitor, stageId))
                              )}
                            </td>
                            {can.manage ? (
                              <td className="px-1 py-1">
                                <Button
                                  size="icon"
                                  variant="ghost"
                                  className="size-7"
                                  title={t("Remove this vacant place")}
                                  aria-label={t("Remove this vacant place")}
                                  disabled={busy !== null}
                                  loading={busy !== null}
                                  onClick={() => void removeVacancy(vacancy)}
                                >
                                  <Trash2Icon className="size-4" />
                                </Button>
                              </td>
                            ) : null}
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                )}
                {can.manage && ids.length > 0 ? (
                  <AddVacancy
                    targets={ids}
                    isFree={isFree}
                    className={className}
                    suggest={suggestMinute}
                    startText={startText}
                    taken={(categoryId, minute) =>
                      rows.some(
                        (r) =>
                          r.start_minute === minute &&
                          lineOf(categoryId).has(String(r.category_id ?? "")),
                      )
                    }
                    disabled={busy !== null}
                    onAdd={(c, m) => void addVacancy(c, m)}
                  />
                ) : null}
              </div>
            );
          },
        )}
      </div>
    </section>
  );
}

function Figure({
  label,
  value,
  alarm,
}: {
  label: string;
  value: React.ReactNode;
  alarm?: boolean;
}) {
  return (
    <div>
      <dt>{label}</dt>
      <dd
        className={cn(
          "text-base font-semibold tabular-nums text-foreground",
          alarm && "text-destructive",
        )}
      >
        {value}
      </dd>
    </div>
  );
}

/** The maps printed for a course, typed in place and saved when the box is left. */
function PrintedInput({
  value,
  onSave,
}: {
  value: number | undefined;
  onSave: (printed: number | null) => void;
}) {
  const [text, setText] = useStateFrom(value === undefined ? "" : String(value));
  const commit = () => {
    const trimmed = text.trim();
    const n = trimmed === "" ? null : Number.parseInt(trimmed, 10);
    if (n !== null && (!Number.isFinite(n) || n < 0)) {
      setText(value === undefined ? "" : String(value));
      return;
    }
    onSave(n);
  };
  return (
    <Input
      type="number"
      min="0"
      value={text}
      onChange={(e) => setText(e.currentTarget.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
      }}
      className="mx-auto h-7 w-20 text-center text-base font-semibold tabular-nums"
    />
  );
}

/**
 * One more vacant place on a course: which class holds it, and — for a drawn class — at
 * which minute; a free-start class's place has none. The minute is suggested — after the class's last start, on its line's interval — and may be
 * changed, but not onto a minute somebody on the same start line already has.
 */
function AddVacancy({
  targets,
  isFree,
  className,
  suggest,
  startText,
  taken,
  disabled,
  onAdd,
}: {
  targets: string[];
  isFree: (id: string) => boolean;
  className: (id: string) => string;
  suggest: (categoryId: string) => Suggestion;
  startText: (minute: number) => string;
  taken: (categoryId: string, minute: number) => boolean;
  disabled: boolean;
  onAdd: (categoryId: string, minute: number | null) => void;
}) {
  const { t } = useFormatHost();
  const [open, setOpen] = useState(false);
  const [categoryId, setCategoryId] = useState(targets[0]);
  const [minute, setMinute] = useState("");
  const chosen = targets.includes(categoryId) ? categoryId : targets[0];
  const freeStart = isFree(chosen);
  const at = Number.parseInt(minute, 10);
  const clash = !freeStart && Number.isFinite(at) && taken(chosen, at);
  const suggestion = open && !freeStart ? suggest(chosen) : null;
  // Only while the box still holds the suggestion: a minute typed in has no reason to give.
  const why = suggestion && suggestion.minute === at ? suggestion.why : null;

  const begin = () => {
    if (!freeStart) setMinute(String(suggest(chosen).minute));
    setOpen(true);
  };

  if (!open) {
    return (
      <div className="border-t px-3 py-2">
        <Button size="sm" variant="outline" disabled={disabled} onClick={begin}>
          {t("Add a vacant place")}
        </Button>
      </div>
    );
  }
  return (
    <div className="grid gap-2 border-t px-3 py-2 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <Select
          value={chosen}
          onValueChange={(id) => {
            setCategoryId(id);
            if (!isFree(id)) setMinute(String(suggest(id).minute));
          }}
        >
          <SelectTrigger size="sm" className="w-40">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {targets.map((id) => (
              <SelectItem key={id} value={id}>
                {className(id)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {freeStart ? (
          <span className="text-xs text-muted-foreground italic">
            {t("Free start")}
          </span>
        ) : (
          <Input
            type="number"
            min="0"
            value={minute}
            onChange={(e) => setMinute(e.currentTarget.value)}
            aria-label={t("Start minute")}
            className="h-8 w-20 text-right tabular-nums"
          />
        )}
        {!freeStart && Number.isFinite(at) ? (
          <span className="inline-flex items-center gap-1 text-xs text-muted-foreground tabular-nums">
            {startText(at)}
            {why ? (
              <Tooltip content={why}>
                <button
                  type="button"
                  aria-label={why}
                  className="rounded-full text-muted-foreground hover:text-foreground"
                >
                  <InfoIcon className="size-3.5" />
                </button>
              </Tooltip>
            ) : null}
          </span>
        ) : null}
      </div>
      {clash ? (
        <p className="text-xs text-destructive">
          {t("Somebody on this start line already starts in that minute.")}
        </p>
      ) : null}
      <div className="flex gap-2">
        <Button
          size="sm"
          disabled={disabled || (!freeStart && (!Number.isFinite(at) || clash))}
          onClick={() => {
            onAdd(chosen, freeStart ? null : at);
            setOpen(false);
          }}
        >
          {t("Add")}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => setOpen(false)}>
          {t("Cancel")}
        </Button>
      </div>
    </div>
  );
}
