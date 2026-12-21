import { useCallback } from "react";

import { useAssignReadout } from "@/api/readouts";

import { type Filter, useGridPage } from "@/api/grid";
import { Button } from "@/components/ui/button";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { StrayAlert } from "../StrayAlert";

/**
 * Enters a read's runner for the round it was read in — the fix for a `NOT_ENTERED` read:
 * somebody in for Saturday alone, at the desk on Sunday with their card. After it the read
 * counts like anybody's.
 */
export function useEnterForRound(): (row: Record<string, unknown>) => Promise<void> {
  const { api } = useFormatHost();
  const competitors = useCollection<{ id: string; stage_ids?: string[] }>("competitors");
  return useCallback(
    async (row: Record<string, unknown>) => {
      const stage = String(row.stage_id ?? "");
      const entry = competitors.items.find((c) => c.id === String(row.competitor_id ?? ""));
      if (!stage || !entry) return;
      const rounds = [...(entry.stage_ids ?? []).filter((id) => id !== stage), stage];
      await api.update("competitors", entry.id, { ...entry, stage_ids: rounds });
      await competitors.reload();
    },
    [api, competitors],
  );
}

/**
 * **Reads from runners not entered for their round**, beside the reads nobody claims — and
 * only when there are some, since on almost every day there are none. The log says it on the
 * row too, but a row among three hundred scrolls away while the runner is still standing
 * there.
 */
export function NotEnteredReads({ round }: { round: string | null }) {
  const { t, event, can } = useFormatHost();
  const enter = useEnterForRound();
  const filters: Filter[] = [{ field: "result", op: "in", value: ["NOT_ENTERED"] }];
  if (round !== null) filters.push({ field: "stage_id", op: "in", value: [round] });
  const page = useGridPage({ kind: "readouts", eventId: event.id }, { page: 0, size: 50, filters }, "online", "recent");
  const rows = page.data?.rows ?? [];
  const total = page.data?.total ?? 0;
  if (total === 0) return null;
  return (
    <StrayAlert
      count={total}
      label={t("Not entered in this round")}
      title={t("Reads from runners not entered in their round")}
      description={t(
        "These cards belong to entries that do not run the round they were read in. Enter the runner for the round and the read counts; if the card was somebody else's today, assign it to them from the log.",
      )}
    >
      {() => (
        <ul className="divide-y rounded-md border">
          {rows.map((row) => (
            <li key={String(row.id)} className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
              <span className="font-mono tabular-nums">{String(row.card_number ?? "")}</span>
              <span className="font-medium">{String(row.competitor ?? "")}</span>
              <span className="text-muted-foreground">{String(row.stage ?? "")}</span>
              {can.record ? (
                <Button type="button" size="sm" variant="outline" className="ml-auto h-7" onClick={() => void enter(row).then(() => page.refetch())}>
                  {t("Enter for this round")}
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </StrayAlert>
  );
}

/**
 * Moves a read to the round its start puts it in (`likely_stage`) — two rounds on one day,
 * a morning card read with the finish already on the afternoon. Keeps it the runner's own.
 */
export function useMoveToLikelyRound(): (row: Record<string, unknown>) => Promise<void> {
  const { event } = useFormatHost();
  const assign = useAssignReadout();
  return useCallback(
    async (row: Record<string, unknown>) => {
      const stage = String(row.likely_stage ?? "");
      const who = String(row.competitor_id ?? "");
      if (!stage || !who) return;
      await assign.mutateAsync({ eventId: event.id, readoutId: String(row.id ?? ""), competitorId: who, stageId: stage });
    },
    [assign, event.id],
  );
}

/**
 * **Mispunches that are a clean run of another class's course** (`likely_class`) — somebody
 * who went out in another class and told nobody. Only when there are some. Counting the
 * round in that class is `onCount`'s: the rounds' dialog, with its map and its minute.
 */
export function OtherCourseReads({ round, onCount }: { round: string | null; onCount: (row: Record<string, unknown>) => void }) {
  const { t, event, can } = useFormatHost();
  const filters: Filter[] = [{ field: "likely_class_name", op: "not_empty", value: null }];
  if (round !== null) filters.push({ field: "stage_id", op: "in", value: [round] });
  const page = useGridPage({ kind: "readouts", eventId: event.id }, { page: 0, size: 50, filters }, "online", "recent");
  const rows = page.data?.rows ?? [];
  const total = page.data?.total ?? 0;
  if (total === 0) return null;
  return (
    <StrayAlert
      count={total}
      label={t("Ran another class's course")}
      title={t("Runs that fit another class's course")}
      description={t(
        "A mispunch on their own course, and a clean run of another class's: they went out in that class. Count the round in it — the other rounds stay as they are, and there is no overall across two classes.",
      )}
    >
      {() => (
        <ul className="divide-y rounded-md border">
          {rows.map((row) => (
            <li key={String(row.id)} className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
              <span className="font-mono tabular-nums">{String(row.card_number ?? "")}</span>
              <span className="font-medium">{String(row.competitor ?? "")}</span>
              <span className="text-muted-foreground">
                {String(row.category ?? "")} → {String(row.likely_class_name ?? "")}
              </span>
              {can.manage && row.competitor_id ? (
                <Button type="button" size="sm" variant="outline" className="ml-auto h-7" onClick={() => onCount(row)}>
                  {t("Count this round in {class}…", { class: String(row.likely_class_name ?? "") })}
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </StrayAlert>
  );
}

/**
 * **Reads whose start puts them in another round** than the one they were filed under — only
 * when there are some, beside the other two counters.
 */
export function WrongRoundReads({ round }: { round: string | null }) {
  const { t, event, can } = useFormatHost();
  const move = useMoveToLikelyRound();
  const filters: Filter[] = [{ field: "likely_stage_name", op: "not_empty", value: null }];
  if (round !== null) filters.push({ field: "stage_id", op: "in", value: [round] });
  const page = useGridPage({ kind: "readouts", eventId: event.id }, { page: 0, size: 50, filters }, "online", "recent");
  const rows = page.data?.rows ?? [];
  const total = page.data?.total ?? 0;
  if (total === 0) return null;
  return (
    <StrayAlert
      count={total}
      label={t("Read into another round than its start")}
      title={t("Reads whose start puts them in another round")}
      description={t(
        "These cards were read into one round, but their start time is in another round of the same day — a morning run read with the finish already on the afternoon. Move each to the round it was run in.",
      )}
    >
      {() => (
        <ul className="divide-y rounded-md border">
          {rows.map((row) => (
            <li key={String(row.id)} className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
              <span className="font-mono tabular-nums">{String(row.card_number ?? "")}</span>
              <span className="font-medium">{String(row.competitor ?? "")}</span>
              <span className="text-muted-foreground">
                {String(row.stage ?? "")} → {String(row.likely_stage_name ?? "")}
              </span>
              {can.record && row.competitor_id ? (
                <Button type="button" size="sm" variant="outline" className="ml-auto h-7" onClick={() => void move(row).then(() => page.refetch())}>
                  {t("Move to {round}", { round: String(row.likely_stage_name ?? "") })}
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </StrayAlert>
  );
}
