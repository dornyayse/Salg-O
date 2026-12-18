import * as React from "react";
import { ChevronDownIcon, ChevronRightIcon } from "lucide-react";

import { type Filter, useGridPage } from "@/api/grid";
import { fullReadoutRow } from "@/api/readouts";
import { Button } from "@/components/ui/button";
import { useTimeFormat } from "@/lib/timeFormat";

import { NO_RUNNER, requestAssign } from "./AssignReads";
import { useFormatHost } from "./context";
import { PunchTable, punchesOf } from "./Punches";
import { StrayAlert } from "./StrayAlert";

/** As many as the dialog lists; past that it says how many more the log holds. */
const SHOWN = 50;

/**
 * The finish's reads that no entry claims, behind a button in the log's toolbar.
 *
 * The log shows them too, with **Assign** where the name would be — but by the middle of a
 * round they are a few rows among hundreds, and a card read while the desk was looking the
 * other way scrolls out of sight. Asked of the server with the same filter as the log's own
 * (`round` and the reads that have no round yet), so the two can never disagree about which
 * reads are waiting.
 */
export function UnclaimedReads({ round }: { round: string | null }) {
  const { t, event, can } = useFormatHost();
  const { time, dateTime } = useTimeFormat();
  // The day as well when it is not today: a read from last week is not "13:03".
  const when = (at: Date) =>
    at.toDateString() === new Date().toDateString() ? time(at) : dateTime(at);
  const filters: Filter[] = [{ field: "result", op: "in", value: NO_RUNNER }];
  if (round !== null)
    filters.push({ field: "stage_id", op: "in", value: [round, ""] });
  const page = useGridPage(
    { kind: "readouts", eventId: event.id },
    { page: 0, size: SHOWN, filters },
    "online",
    "recent",
  );
  const rows = page.data?.rows ?? [];
  // One read open at a time, its punches fetched when opened: a grid's page leaves them out,
  // and which controls at what time is how a desk works out whose run it was.
  const [opened, setOpened] = React.useState<string | null>(null);
  const [punches, setPunches] = React.useState<
    Record<string, ReturnType<typeof punchesOf>>
  >({});
  const toggle = (row: Record<string, unknown>) => {
    const id = String(row.id ?? "");
    setOpened((now) => (now === id ? null : id));
    if (punches[id]) return;
    void fullReadoutRow(event.id, row).then((full) =>
      setPunches((all) => ({ ...all, [id]: punchesOf(full) })),
    );
  };
  const total = page.data?.total ?? 0;

  return (
    <StrayAlert
      count={total}
      label={t("Reads nobody claims")}
      title={t("Reads nobody claims")}
      description={t(
        "Cards read at the finish that no entry holds. Say whose run each was, and it goes into that runner's results.",
      )}
    >
      {(close) =>
        rows.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {t("Every read has a runner.")}
          </p>
        ) : (
          <div className="grid gap-2">
            <ul className="divide-y rounded-md border">
              {rows.map((row) => {
                const card = String(row.card_number ?? "");
                const at =
                  typeof row.read_at === "string"
                    ? new Date(row.read_at)
                    : null;
                return (
                  <li key={String(row.id)} className="px-3 py-2 text-sm">
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        className="flex cursor-pointer items-center gap-1 rounded-sm font-mono font-medium tabular-nums hover:underline"
                        aria-expanded={opened === String(row.id)}
                        title={t("See the punches")}
                        onClick={() => toggle(row)}
                      >
                        {opened === String(row.id) ? (
                          <ChevronDownIcon className="size-4" aria-hidden />
                        ) : (
                          <ChevronRightIcon className="size-4" aria-hidden />
                        )}
                        {card || "—"}
                      </button>
                      <span className="text-muted-foreground">
                        {at ? when(at) : ""}
                        {typeof row.punch_count === "number"
                          ? ` · ${t("{n} punches", { n: row.punch_count })}`
                          : ""}
                      </span>
                      {can.record ? (
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          className="ml-auto h-7"
                          onClick={() => {
                            close();
                            requestAssign({
                              id: String(row.id ?? ""),
                              card,
                              current: null,
                            });
                          }}
                        >
                          {t("Assign")}
                        </Button>
                      ) : null}
                    </div>
                    {opened === String(row.id) ? (
                      <div className="mt-2 max-h-80 overflow-y-auto rounded-md border">
                        {punches[String(row.id)] ? (
                          <PunchTable punches={punches[String(row.id)]} />
                        ) : (
                          <p className="p-3 text-muted-foreground">
                            {t("Loading…")}
                          </p>
                        )}
                      </div>
                    ) : null}
                  </li>
                );
              })}
            </ul>
            {total > rows.length ? (
              <p className="text-xs text-muted-foreground">
                {t("And {n} more in the log.", { n: total - rows.length })}
              </p>
            ) : null}
          </div>
        )
      }
    </StrayAlert>
  );
}
