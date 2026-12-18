import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";

import { useOnRefresh } from "@/lib/autoRefresh";
import { useNow } from "@/lib/now";
import { cn } from "@/lib/utils";

import { Section, useCollection } from "../common";
import { useFormatHost } from "../context";
import { timeOfDay } from "../table";

/** `steel_formats::multiday::stage::collect_controls`; times are seconds of the day. */
interface Plan {
  limit_seconds: number | null;
  out?: number;
  unknown?: number;
  last?: { until: number; name?: string; category_id?: string } | null;
  controls: { control: string; until: number | null; out: number }[];
}

/** In the cache under `readouts`, so a card read moves it at once, as it does the list of who is out. */
export function useControlPlan(stageId: string) {
  const { api, event } = useFormatHost();
  const query = useQuery({
    queryKey: ["readouts", "collect-controls", event.id, stageId],
    queryFn: () => api.call<Plan>("collect_controls", { stage_id: stageId }),
    enabled: Boolean(stageId),
    placeholderData: keepPreviousData,
  });
  const refetch = query.refetch;
  useOnRefresh(useCallback(() => void refetch(), [refetch]), event.id, true);
  return query;
}

/**
 * The time of day on this device, in seconds, a minute at a time. Start times are a clock
 * time at the venue and the person reading this list is standing at it, so the device's own
 * clock is the right one to subtract from.
 */
export function useSecondsOfDay(): number {
  const read = () => {
    const d = new Date();
    return d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds();
  };
  const [now, setNow] = useState(read);
  useEffect(() => {
    const timer = setInterval(() => setNow(read()), 30_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/** To the minute, and never early: a runner may still come in the minute their time runs out. */
const clock = (seconds: number) => timeOfDay(Math.ceil(seconds / 60) * 60).slice(0, 5);

/**
 * **When the crew can fetch the controls**: a control is free once everybody who may still come to
 * it is home or over the time limit, so the far corner only one course visits can go hours before
 * the rest. Before the race it is the plan for the crew. Over the limit with a runner still out is
 * not free but somebody to look for, and is said apart.
 */
export function CollectControls({ stageId }: { stageId: string }) {
  const { t, can } = useFormatHost();
  const plan = useControlPlan(stageId).data;
  const stages = useCollection<{ id?: string; date?: string }>("stages");
  const categories = useCollection<{ id?: string; name?: string }>("categories");
  const now = useSecondsOfDay();
  const d = new Date(useNow(60_000));
  if (!plan) return null;
  const { controls, last, unknown = 0, out = 0 } = plan;
  if (plan.limit_seconds === null) {
    return can.manage ? (
      <p className="text-sm text-muted-foreground">
        {t("With a time limit in the stage's settings, this page says when each control can be collected.")}
      </p>
    ) : null;
  }
  if (controls.length === 0) return null;

  // The clock means something on the day itself; on any other this is a plan.
  const today = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  const running = stages.items.find((s) => s.id === stageId)?.date === today;
  const past = (until: number) => running && until <= now;
  const free = controls.filter((c) => c.until === null);
  const overdue = controls.filter((c) => c.until !== null && past(c.until));
  const later = new Map<string, string[]>();
  for (const c of [...controls].sort((a, b) => (a.until ?? 0) - (b.until ?? 0))) {
    if (c.until === null || past(c.until)) continue;
    later.set(clock(c.until), [...(later.get(clock(c.until)) ?? []), c.control]);
  }
  const codes = (list: string[]) => list.join(", ");
  const row = (key: string, when: string, list: string[], tone?: string) => (
    <div key={key} className={cn("contents", tone)}>
      <dt className="font-medium tabular-nums">{when}</dt>
      <dd className="min-w-0 tabular-nums">{codes(list)}</dd>
    </div>
  );
  return (
    <Section title={t("Collecting the controls")}>
      <p className="text-sm">
        {!last
          ? t("Nobody is out: every control can be collected.")
          : past(last.until)
            ? t("Everybody's time is up, and {count} are not back. Find out where they are before the last controls go.", { count: out })
            : t("The last runner's time is up at {time} ({name}, {class}).", {
                time: clock(last.until),
                name: last.name ?? "",
                class: categories.items.find((c) => c.id === last.category_id)?.name ?? "",
              })}
      </p>
      {unknown > 0 ? (
        <p className="text-sm text-amber-700 dark:text-amber-300">
          {t("{count} entries have no start time and no card read: the times below do not count them.", { count: unknown })}
        </p>
      ) : null}
      {last ? (
        <dl className="grid max-h-60 grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1 overflow-y-auto text-sm">
          {free.length > 0 ? row("free", t("Can go now"), free.map((c) => c.control), "text-primary") : null}
          {overdue.length > 0 ? row("overdue", t("Time up, runner missing"), overdue.map((c) => c.control), "text-rose-700 dark:text-rose-300") : null}
          {[...later].map(([when, list]) => row(when, when, list))}
        </dl>
      ) : null}
    </Section>
  );
}
