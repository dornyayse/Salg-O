import { useState } from "react";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { Filter } from "@/api/grid";

import { useFormatHost } from "../context";
import { orderedStages } from "@/lib/stageOrder";

import { useCollection } from "../common";

/** A round, as much of one as choosing between them needs. */
interface Round {
  id?: string;
  name?: string;
  day?: number;
  zero_time?: string;
}

/** The sentinel for "every stage", because a Select cannot hold an empty value. */
export const ALL = "all";

/**
 * A picker over the rounds, and the filter it produces.
 *
 * **Why a picker rather than the column's own filter.** Courses and start rows are per round
 * and a series has several, so the ordinary state of these screens is "showing you three
 * stages' worth of rows at once" — which is a list nobody is reading. The column filter can
 * express it, but it is two clicks into a menu and reads as something the reader turned on
 * rather than as what the screen is showing.
 *
 * Returned as a `fixedFilter` rather than a tick-box filter for the same reason: while a
 * round is chosen it *is* the page, and clearing the filters should not quietly empty it.
 */
export function useStageFilter(options?: { through?: "courses" }): {
  chosen: string;
  control: React.ReactNode;
  filters: Filter[];
  /** More than one round, so which one a row is for is worth a column. */
  several: boolean;
  /** The round a new row belongs to: the one chosen, or the only one there is. */
  current: string | undefined;
  /** Every round, in order, as a choice: what a course file may be imported for. */
  stages: { id: string; label: string }[];
} {
  const { t } = useFormatHost();
  const rounds = useCollection<Round>("stages");
  // Only fetched for the screens that need the join. A class carries no round of its own —
  // it is a class all week — so "the classes in this stage" is the classes on a course that
  // names it, which is a question about the courses.
  const courses = useCollection<{ stage_id?: string; category_ids?: string[] }>(
    options?.through === "courses" ? "courses" : "stages",
  );
  const [chosen, setChosen] = useState(ALL);

  // The same order the rounds are in everywhere else: day, then the hour, then the id.
  const ordered = orderedStages(rounds.items);

  // One round is not a choice. A single race would otherwise get a picker offering "all" and
  // the only round there is, which is two ways of saying the same thing.
  const control =
    ordered.length > 1 ? (
      <Select value={chosen} onValueChange={setChosen}>
        <SelectTrigger size="sm" className="w-44">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={ALL}>{t("All stages")}</SelectItem>
          {ordered.map((round) => (
            <SelectItem key={round.id} value={round.id ?? ALL}>
              {round.name || t("Stage")}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    ) : null;

  let filters: Filter[] = [];
  if (chosen !== ALL) {
    if (options?.through === "courses") {
      const ids = [
        ...new Set(
          courses.items
            .filter((course) => course.stage_id === chosen)
            .flatMap((course) => course.category_ids ?? []),
        ),
      ];
      // An empty list rather than no filter: a round with no courses yet has no classes in
      // it, and showing all of them would answer a different question from the one asked.
      filters = [{ field: "id", op: "in", value: ids }];
    } else {
      filters = [{ field: "stage_id", op: "eq", value: chosen }];
    }
  }

  const several = ordered.length > 1;
  const current =
    chosen !== ALL ? chosen : several ? undefined : ordered[0]?.id;
  const stages = ordered.flatMap((round) => (round.id ? [{ id: round.id, label: round.name || t("Stage") }] : []));
  return { chosen, control, filters, several, current, stages };
}
