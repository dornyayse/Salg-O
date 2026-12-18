import { TimerResetIcon } from "lucide-react";

import { useConfirm } from "@/components/Confirm";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import { isVacancy } from "./courseMaps";
import { rememberedLead } from "./startClock";

/**
 * **Demo only: a round set going now.** Its date becomes today and its zero a whole minute
 * such that the earliest runner of a drawn class not yet dealt with at the start was due at
 * the previous minute — a start under way, so a demonstration can run the start and the
 * finish against the clock on the wall, whenever it happens. Offered beside a round on the
 * Stages screen and in the Start check's settings: one button, one arithmetic.
 */

interface Stage {
  id?: string;
  /** Only on a stage stored before stages had dates. Dropped here, as on any save. */
  day?: number;
}

/** `YYYY-MM-DD` for a local date. */
function isoDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

interface StartRow {
  competitor_id?: string;
  stage_id?: string;
  start_minute?: number;
}

interface StartCheckRow extends StartRow {
  status?: string;
}

interface Runner {
  id?: string;
  category_id?: string;
  [field: string]: unknown;
}

interface Category {
  id?: string;
  free_start?: boolean | string;
}

/**
 * The minute, after zero, the start has got to: **the first runner nobody has dealt with
 * after the last drawn minute somebody was** — a late start's own minute first, as
 * `api/startTicks.ts` reads it. Stragglers left unticked further back (somebody who never
 * came and was never marked) do not pull the round back to them; the start has moved on, and
 * they are the start check's to settle. Where nobody has been dealt with yet, the first
 * runner. `null` when nobody is left after that point.
 * A free-start class is left out: its runners go whenever they are ready, so a minute 0
 * stored against one says nothing about when the start is busy. So is a vacant place: a
 * start-list row nobody will ever turn up for.
 */
function nextStartMinute(
  stageId: string,
  rows: StartRow[],
  checks: StartCheckRow[],
  runners: Runner[],
  categories: Category[],
): number | null {
  const free = new Set(
    categories
      .filter((c) => c.free_start === true || c.free_start === "true")
      .map((c) => c.id),
  );
  const skipped = new Set(
    runners
      .filter((r) => (r.category_id && free.has(r.category_id)) || isVacancy(r))
      .map((r) => r.id),
  );
  const minutes = new Map<string, number>();
  const drawn = new Map<string, number>();
  for (const row of rows) {
    if (row.stage_id === stageId && row.competitor_id && typeof row.start_minute === "number") {
      if (!minutes.has(row.competitor_id)) minutes.set(row.competitor_id, row.start_minute);
      if (!drawn.has(row.competitor_id)) drawn.set(row.competitor_id, row.start_minute);
    }
  }
  const dealtWith = new Set<string>();
  for (const check of checks) {
    if (check.stage_id !== stageId || !check.competitor_id) continue;
    if (typeof check.start_minute === "number") minutes.set(check.competitor_id, check.start_minute);
    if (check.status) dealtWith.add(check.competitor_id);
  }
  // By the drawn minute: a late start moved to the end of the round says nothing about how
  // far the start has got.
  let reached = -1;
  for (const id of dealtWith) {
    const minute = drawn.get(id);
    if (minute !== undefined && !skipped.has(id) && minute > reached) reached = minute;
  }
  let next: number | null = null;
  for (const [id, minute] of minutes) {
    if (dealtWith.has(id) || skipped.has(id) || minute <= reached) continue;
    if (next === null || minute < next) next = minute;
  }
  return next;
}

type DataApi = ReturnType<typeof useFormatHost>["api"];

/**
 * Sets the round going now: today, with the next runner the one **the start is calling this
 * minute** — their start `lead` minutes away, the start check's "Szólítás" — so the start
 * check opens on them highlighted. The stage as it was stored, with its new date and zero.
 */
export async function setRoundToNow<T extends Stage>(api: DataApi, stage: T, lead = rememberedLead()) {
  const [rows, checks, runners, categories] = await Promise.all([
    api.list<StartRow>("start_list"),
    api.list<StartCheckRow>("start_checks"),
    api.list<Runner>("competitors"),
    api.list<Category>("categories"),
  ]);
  const next = nextStartMinute(stage.id ?? "", rows, checks, runners, categories) ?? 0;
  const now = new Date();
  const minuteNow = now.getHours() * 60 + now.getMinutes();
  // Never before midnight: a zero time has no yesterday.
  const zero = Math.max(0, minuteNow + lead - next);
  const zeroTime = `${String(Math.floor(zero / 60)).padStart(2, "0")}:${String(zero % 60).padStart(2, "0")}`;
  const { day: _day, ...rest } = stage;
  await api.update("stages", stage.id ?? "", { ...rest, date: isoDate(now), zero_time: zeroTime });
}

/** The button: `−3`, as the person who asked for it named it. */
export function SetToNowButton({
  stage,
  onDone,
  onError,
  className,
  disabled,
  lead,
}: {
  stage: Stage;
  disabled?: boolean;
  /** The start check's call-up lead, when the page holds it; this device's otherwise. */
  lead?: number;
  onDone?: () => void | Promise<void>;
  onError?: (error: unknown) => void;
  className?: string;
}) {
  const { api, t } = useFormatHost();
  const confirm = useConfirm();
  return (
    <Button
      type="button"
      size="sm"
      variant="demo"
      className={cn(
        "h-8 shrink-0 gap-1 rounded-full px-2.5 text-xs font-semibold tabular-nums shadow-sm hover:text-demo",
        className,
      )}
      title={t("Set to now: today, with the next runner being called now")}
      aria-label={t("Set to now")}
      disabled={disabled}
      onClick={async () => {
        // On a touch screen or a narrow one it asks first: there it sits under a thumb beside
        // the row, and one stray tap rewrites the round's date and zero time.
        if (
          window.matchMedia("(pointer: coarse), (width < 48rem)").matches &&
          !(await confirm({
            title: t("Set this round going now?"),
            description: t("Its date becomes today, and its zero time moves so the next runner is being called now."),
            confirmLabel: t("Set to now"),
          }))
        )
          return;
        try {
          await setRoundToNow(api, stage, lead);
          await onDone?.();
        } catch (err) {
          onError?.(err);
        }
      }}
    >
      <TimerResetIcon className="size-4" aria-hidden />
      −3
    </Button>
  );
}
