import { Card } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { asDuration } from "./duration";
import { type PublicRowData, type PublicSplit } from "./ResultsBoard";

/**
 * The split times of one class, as the sport reads them.
 *
 * # What a split table is for
 *
 * A results list answers "who won". A split table answers the question everybody asks
 * *afterwards*: where did it happen. Somebody who finished fourth wants to know which leg
 * cost them the podium; a coach wants to see which control the whole field lost time on.
 * Neither is answerable from a finish time, and both are obvious the moment the legs are
 * laid out side by side with a place on each of them.
 *
 * So every leg carries **two ranks**: the runner's position on that leg alone, and their
 * position overall at that point in the course. The first is where the race was won and
 * lost; the second is what the race looked like while it was still being run.
 *
 * # Two shapes, because a matrix does not fit a phone
 *
 * From `md` up this is the ordinary thing: runners down, controls across, one cell per leg.
 * It is wide by nature — a twenty-control course is twenty columns — so it scrolls sideways
 * with the runner's name held still, which is the only column you cannot lose without the
 * table becoming unreadable.
 *
 * Below `md` that shape is hopeless: twenty columns on a 390px screen is either four legible
 * columns and a scroll nobody discovers, or twenty illegible ones. So a phone gets the same
 * data transposed — one card per runner, legs down the card — which is a shape a thumb can
 * actually read at a finish. Not a cut-down version: every leg, both ranks, the extra punches
 * too.
 *
 * # Ranks are worked out here
 *
 * The published rows carry each leg's time and nothing about how it compares, because a rank
 * is a fact about a *field* rather than about a runner and the field is what this component
 * is holding. Computing it here also means it is right for whatever subset is on screen.
 */

/** One leg, with the two places worked out for it. */
export interface RankedLeg extends PublicSplit {
  /** Position on this leg alone, 1 being fastest. Absent when the leg has no time. */
  legPlace?: number;
  /** Position overall at this control. Absent when the runner has no time there yet. */
  atPlace?: number;
}

/**
 * A control the course actually has, in the order it is run.
 *
 * Exported, with [`controlsOf`] and [`rank`] below, for the printable sheet — which lays
 * the same legs out for paper. A rank is a fact about a field and working it out twice is
 * how a printout comes to disagree with the screen it was printed from.
 */
export interface Control {
  order: number;
  label: string;
  /** The run-in — the last control to the line — which is named rather than numbered. */
  finish?: boolean;
  /** Not the same control for everybody: the course has variations or free order here. */
  mixed?: boolean;
}

/**
 * The controls of the course, from whichever rows have been read so far.
 *
 * Taken from every row rather than the first: the leader may have mispunched and the field's
 * legs are what the course is. A control is identified by its **order**, not its code — a
 * course can visit the same control twice, and two visits are two columns.
 */
export function controlsOf(rows: PublicRowData[]): Control[] {
  const byOrder = new Map<number, { label: string; finish: boolean }>();
  const others = new Map<number, Set<string>>();
  for (const row of rows) {
    for (const leg of row.splits ?? []) {
      // `null` is a punch that answered nothing owed — a neighbouring control taken by
      // mistake. It belongs to the runner who made it, not to the course, so it never
      // becomes a column. It still appears on that runner's card.
      if (leg.order == null) continue;
      others.set(leg.order, (others.get(leg.order) ?? new Set()).add(leg.finish ? "FINISH" : String(leg.control ?? "")));
      if (!byOrder.has(leg.order)) {
        byOrder.set(leg.order, {
          label: leg.control ?? String(leg.order),
          finish: leg.finish === true,
        });
      }
    }
  }
  return [...byOrder.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([order, seen]) => {
      // Variations and free order: the runners are not at one control here, and are told apart.
      const codes = [...(others.get(order) ?? [])].filter((code) => code !== "FINISH");
      const mixed = (others.get(order)?.size ?? 0) > 1;
      return { order, label: mixed ? codes.sort().join("/") : seen.label, finish: seen.finish && !mixed, mixed };
    });
}

/**
 * Every runner's legs, each with its place on that leg and its place overall.
 *
 * Only rows that actually ran are ranked. A runner still out on the course has legs worth
 * showing and no business being ranked against people who have finished — and a disqualified
 * one keeps their legs too, because the leg where it went wrong is exactly what somebody is
 * looking for.
 */
export function rank(rows: PublicRowData[], controls: Control[]): Map<PublicRowData, RankedLeg[]> {
  const ranked = new Map<PublicRowData, RankedLeg[]>();
  for (const row of rows) ranked.set(row, (row.splits ?? []).map((leg) => ({ ...leg })));

  for (const control of controls) {
    // One pass per control, over the runners who have a time at it.
    const legTimes: { legs: RankedLeg[]; leg: RankedLeg }[] = [];
    for (const legs of ranked.values()) {
      const leg = legs.find((l) => l.order === control.order);
      if (leg) legTimes.push({ legs, leg });
    }

    const place = (
      pick: (leg: RankedLeg) => number | null | undefined,
      set: (leg: RankedLeg, at: number) => void,
    ) => {
      const timed = legTimes
        .filter(({ leg }) => typeof pick(leg) === "number")
        .sort((a, b) => (pick(a.leg) as number) - (pick(b.leg) as number));
      let at = 0;
      let previous: number | null = null;
      timed.forEach(({ leg }, index) => {
        const value = pick(leg) as number;
        // Equal times share a place, and the next one skips — 1, 2, 2, 4 — which is how
        // every results list in the sport reads.
        if (previous === null || value !== previous) at = index + 1;
        previous = value;
        set(leg, at);
      });
    };

    // Where the runners are not all at one control, a place at it says nothing: their legs are
    // compared below, with whoever ran the same one.
    if (control.mixed) continue;
    place(
      (leg) => leg.seconds,
      (leg, at) => {
        leg.atPlace = at;
      },
    );
  }
  // **A leg is from one control to another**, wherever on the course it came: the same leg run
  // in two variations is one comparison, and two legs that only share a column are none.
  const byLeg = new Map<string, RankedLeg[]>();
  const forked = controls.some((control) => control.mixed);
  for (const legs of ranked.values()) {
    let from = "START";
    for (const leg of legs) {
      if (leg.order == null) continue;
      const to = leg.finish ? "FINISH" : String(leg.control ?? "");
      const key = forked ? `${from}>${to}` : String(leg.order);
      if (typeof leg.split_seconds === "number") byLeg.set(key, [...(byLeg.get(key) ?? []), leg]);
      from = to;
    }
  }
  for (const legs of byLeg.values()) {
    const times = legs.map((leg) => leg.split_seconds as number);
    for (const leg of legs) leg.legPlace = 1 + times.filter((time) => time < (leg.split_seconds as number)).length;
  }
  return ranked;
}

/** A place, shown the way a split table shows one: small, beside the time. */
function Place({ at, best }: { at?: number; best?: boolean }) {
  if (at == null) return null;
  return (
    <span
      className={cn(
        "ml-1 align-super text-[0.65em]",
        best ? "font-semibold text-primary" : "text-muted-foreground",
      )}
    >
      {at}
    </span>
  );
}

/** One leg's two lines: the time at the control, and the leg that got there. */
function Leg({ leg, t }: { leg: RankedLeg; t: (m: string) => string }) {
  return (
    <div className="tabular-nums">
      <div className="whitespace-nowrap">
        {asDuration(leg.seconds)}
        <Place at={leg.atPlace} best={leg.atPlace === 1} />
      </div>
      <div className="whitespace-nowrap text-xs text-muted-foreground">
        {asDuration(leg.split_seconds)}
        <Place at={leg.legPlace} best={leg.legPlace === 1} />
      </div>
      {leg.order === null ? (
        <div className="text-[0.65rem] text-muted-foreground" title={t("not on the course")}>
          {t("extra punch")}
        </div>
      ) : null}
    </div>
  );
}

export function SplitTimes({
  rows: everybody,
  t,
}: {
  rows: PublicRowData[];
  t: (message: string) => string;
}) {
  // Only the runners who have legs to show.
  //
  // A class is mostly people who have not started yet, and on a split table each of them is a
  // row of dashes as wide as the course. Fifteen of those pushed the three runners who had
  // actually run off the bottom of the screen — the table filled up with the absence of
  // information. They are on the results list, which is where "still to come" belongs.
  const rows = everybody.filter((row) => (row.splits?.length ?? 0) > 0);
  const waiting = everybody.length - rows.length;

  const controls = controlsOf(rows);
  if (controls.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {t("No splits yet. They appear as cards are read.")}
      </p>
    );
  }
  const ranked = rank(rows, controls);

  return (
    <>
      {/* The matrix, from `md` up. `overflow-x-auto` on the card rather than the page: a
          twenty-control course is wider than any screen, and the page itself must never
          scroll sideways — that is what turns one wide table into a broken layout. */}
      <Card className="hidden gap-0 overflow-x-auto py-0 md:block">
        <table className="w-full text-sm">
          <thead>
            <tr className="border-b text-left text-xs text-muted-foreground uppercase">
              {/* Held still while the controls scroll past. Losing the name is losing the
                  only thing that says whose row you are reading. */}
              <th className="sticky left-0 z-10 bg-card px-2 py-2 font-medium">
                {t("Runner")}
              </th>
              <th className="px-2 py-2 text-right font-medium">{t("Time")}</th>
              {controls.map((control) => (
                <th key={control.order} className="px-2 py-2 text-right font-medium">
                  {control.finish ? (
                    // Named, not numbered: the run-in is a leg of the course rather than a
                    // post on it, and "21 FINISH" reads as a control somebody had to find.
                    <span className="text-foreground">{t("Finish")}</span>
                  ) : (
                    <>
                      <span className="text-muted-foreground">{control.order}</span>{" "}
                      <span className="text-foreground">{control.label}</span>
                    </>
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, index) => {
              const legs = ranked.get(row) ?? [];
              return (
                <tr key={index} className="border-b align-top">
                  <th
                    scope="row"
                    className="sticky left-0 z-10 bg-card px-2 py-2 text-left font-medium whitespace-nowrap"
                  >
                    <span className="mr-2 text-muted-foreground tabular-nums">
                      {row.place ?? ""}
                    </span>
                    {row.name}
                  </th>
                  <td className="px-2 py-2 text-right tabular-nums">
                    {row.status === "OK" ? asDuration(row.time_seconds) : ""}
                  </td>
                  {controls.map((control) => {
                    const leg = legs.find((l) => l.order === control.order);
                    return (
                      <td key={control.order} className="px-2 py-2 text-right">
                        {leg ? (
                          <>
                            {control.mixed ? (
                              <div className="text-[0.65rem] text-muted-foreground">{leg.finish ? t("Finish") : leg.control}</div>
                            ) : null}
                            <Leg leg={leg} t={t} />
                          </>
                        ) : (
                          // Not "0:00": a control this runner has no time for is one they
                          // have not reached or did not punch, and a zero would read as a
                          // leg they ran instantly.
                          <span className="text-muted-foreground">—</span>
                        )}
                      </td>
                    );
                  })}
                </tr>
              );
            })}
          </tbody>
        </table>
      </Card>

      {/* A phone gets the same data turned on its side: one card per runner, legs down it.
          Twenty columns on a 390px screen is either four legible ones behind a scroll nobody
          finds, or twenty nobody can read. */}
      <div className="grid gap-3 md:hidden">
        {rows.map((row, index) => {
          const legs = ranked.get(row) ?? [];
          return (
            <Card key={index} className="gap-0 py-0">
              <div className="flex items-baseline justify-between gap-2 border-b px-3 py-2">
                <span className="min-w-0 truncate font-medium">
                  <span className="mr-2 text-muted-foreground tabular-nums">
                    {row.place ?? ""}
                  </span>
                  {row.name}
                </span>
                <span className="shrink-0 tabular-nums">
                  {row.status === "OK" ? asDuration(row.time_seconds) : ""}
                </span>
              </div>
              {legs.length === 0 ? (
                <p className="px-3 py-2 text-xs text-muted-foreground">
                  {t("No splits yet. They appear as cards are read.")}
                </p>
              ) : (
                <ul className="divide-y">
                  {legs.map((leg, i) => (
                    <li
                      key={i}
                      className="flex items-baseline justify-between gap-3 px-3 py-1.5 text-sm"
                    >
                      <span className="min-w-0 truncate">
                        {/* The run-in is named rather than numbered here too — see the
                            column headings above. */}
                        {leg.finish ? (
                          <span className="font-medium">{t("Finish")}</span>
                        ) : (
                          <>
                            <span className="mr-2 text-muted-foreground tabular-nums">
                              {leg.order ?? "+"}
                            </span>
                            <span className={cn(leg.order === null && "text-muted-foreground")}>
                              {leg.control ?? leg.stage_name ?? ""}
                            </span>
                          </>
                        )}
                      </span>
                      <span className="flex shrink-0 items-baseline gap-3 tabular-nums">
                        <span className="text-muted-foreground">
                          {asDuration(leg.split_seconds)}
                          <Place at={leg.legPlace} best={leg.legPlace === 1} />
                        </span>
                        <span className="w-16 text-right">
                          {asDuration(leg.seconds)}
                          <Place at={leg.atPlace} best={leg.atPlace === 1} />
                        </span>
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </Card>
          );
        })}
      </div>

      {/* Said, rather than left as a shorter table than the results list. Somebody counting
          names would otherwise wonder which fifteen went missing. */}
      {waiting > 0 ? (
        <p className="text-xs text-muted-foreground">
          {t("{n} more have not been read yet.").replace("{n}", String(waiting))}
        </p>
      ) : null}

      {/* Said once, under the table, rather than as a legend nobody reads first: the small
          number beside a time is the only part of this that is not self-evident. */}
      <p className="text-xs text-muted-foreground">
        {t(
          "The small number is the place: beside the upper time, the place overall at that control; beside the lower one, the place on that leg alone.",
        )}
      </p>
    </>
  );
}
