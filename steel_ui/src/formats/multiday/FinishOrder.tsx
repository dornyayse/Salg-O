import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowDownIcon, ArrowUpIcon, ListOrderedIcon } from "lucide-react";
import { useState } from "react";

import { invalidateEventData } from "@/api/eventData";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { asDuration } from "../duration";
import { type PublicRowData } from "../ResultsBoard";
import { isTeamRace, type PublicTeam } from "../teamRows";


/** One runner's number in the judge's order (`finish_orders`): `{stage}-{competitor}`. */
interface Order {
  id?: string;
  stage_id?: string;
  competitor_id?: string;
  order?: number;
}

interface Board {
  classes?: { id?: string; name?: string }[];
  rows?: PublicRowData[];
  teams?: PublicTeam[];
  team_form?: string;
}

/**
 * Runners of one class on the same second, in the order the results have them. Between teams it is
 * the teams, each by its last runner, whose crossing is the one judged (V 21.2.3).
 */
function tiesOf(board: Board | undefined): PublicRowData[][] {
  const groups = new Map<string, PublicRowData[]>();
  const rows: PublicRowData[] = isTeamRace(board?.team_form)
    ? (board?.teams ?? []).map((team) => ({
        class_id: team.class_id,
        name: team.name,
        status: team.status,
        time_seconds: team.time_seconds,
        competitor_id: team.members?.at(-1)?.competitor_id,
      }))
    : (board?.rows ?? []);
  for (const row of rows) {
    if (row.status !== "OK" || row.time_seconds == null || !row.competitor_id) continue;
    const key = `${row.class_id}|${row.time_seconds}`;
    groups.set(key, [...(groups.get(key) ?? []), row]);
  }
  return [...groups.values()].filter((group) => group.length > 1);
}

/**
 * **Who crossed the line first, where the seconds are the same.** In a mass start or a chase the
 * place is the order across the line, which a clock reading whole seconds cannot say; in an
 * interval start equal times share a place, and nobody opens this. Offered only while the round
 * has such runners. The order parts equal times and nothing else (`helpers::rank_rows`).
 */
export function FinishOrder({ stageId }: { stageId: string }) {
  const { api, event, t, can } = useFormatHost();
  const orders = useCollection<Order>("finish_orders");
  const [open, setOpen] = useState(false);
  const board = useQuery({
    queryKey: ["event-runs", event.id, "finish-order", stageId],
    queryFn: () => api.call<Board>("public_view", { stage: "stage_results", stage_id: stageId }),
    enabled: can.record && stageId !== "",
    staleTime: 2_000,
  });
  const held = new Set(orders.items.filter((o) => o.stage_id === stageId).map((o) => String(o.competitor_id)));
  const ties = tiesOf(board.data);
  if (!can.record || ties.length === 0) return null;
  return (
    <>
      <Button size="sm" variant="outline" onClick={() => setOpen(true)}>
        <ListOrderedIcon className="size-4" aria-hidden />
        {t("Finish order…")}
      </Button>
      {open ? (
        <FinishOrderDialog
          stageId={stageId}
          ties={ties}
          held={held}
          className={(id) => board.data?.classes?.find((c) => c.id === id)?.name ?? ""}
          close={() => setOpen(false)}
        />
      ) : null}
    </>
  );
}

function FinishOrderDialog({ stageId, ties, held, className, close }: {
  stageId: string;
  ties: PublicRowData[][];
  held: Set<string>;
  className: (id: string | undefined) => string;
  close: () => void;
}) {
  const { api, event, t } = useFormatHost();
  const queryClient = useQueryClient();
  const [groups, setGroups] = useState(ties);
  const [touched, setTouched] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const move = (group: number, from: number, by: number) => {
    setGroups((now) =>
      now.map((rows, i) => {
        if (i !== group) return rows;
        const next = [...rows];
        const [row] = next.splice(from, 1);
        next.splice(from + by, 0, row!);
        return next;
      }),
    );
    setTouched((now) => new Set(now).add(group));
  };
  const inOrder = (group: PublicRowData[]) => group.every((row) => held.has(String(row.competitor_id)));
  const idOf = (row: PublicRowData) => `${stageId}-${row.competitor_id}`;

  const run = async (label: string, work: () => Promise<void>, done: () => void) => {
    setBusy(true);
    setError(null);
    try {
      await api.operation(label, work, "results.finish_order");
      invalidateEventData(queryClient, event.id);
      done();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  const save = () =>
    run(
      t("Finish order entered"),
      async () => {
        for (const [i, group] of groups.entries()) {
          if (!touched.has(i)) continue;
          for (const [at, row] of group.entries()) {
            const id = idOf(row);
            await api.update("finish_orders", id, {
              id,
              stage_id: stageId,
              competitor_id: row.competitor_id,
              order: at + 1,
            });
          }
        }
      },
      close,
    );
  const share = (group: PublicRowData[]) =>
    run(
      t("Finish order removed"),
      async () => {
        for (const row of group) if (held.has(String(row.competitor_id))) await api.remove("finish_orders", idOf(row));
      },
      close,
    );

  return (
    <Dialog open onOpenChange={(isOpen) => !isOpen && !busy && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("Finish order")}</DialogTitle>
          <DialogDescription>
            {t(
              "These runners have the same time. In a mass start or a chasing start, put them in the order they crossed the line. In an interval start they share the place: leave them as they are.",
            )}
          </DialogDescription>
        </DialogHeader>
        <div className="grid max-h-[60vh] gap-4 overflow-y-auto">
          {groups.map((group, i) => (
            <section key={`${group[0]?.class_id}-${group[0]?.time_seconds}`} className="grid gap-1">
              <div className="flex items-center justify-between gap-2 text-sm">
                <span className="font-medium">
                  {className(group[0]?.class_id)} · {asDuration(group[0]?.time_seconds)}
                </span>
                {inOrder(group) ? (
                  <Button size="sm" variant="ghost" disabled={busy} onClick={() => void share(group)}>
                    {t("Share the place")}
                  </Button>
                ) : null}
              </div>
              <ol className="grid gap-1">
                {group.map((row, at) => (
                  <li key={row.competitor_id} className="flex items-center gap-2 rounded-md border px-2 py-1 text-sm">
                    <span className="w-6 text-right tabular-nums text-muted-foreground">{at + 1}.</span>
                    <span className="min-w-0 flex-1 truncate">
                      {row.name}
                      {row.club ? <span className="text-muted-foreground"> · {row.club}</span> : null}
                    </span>
                    <Button
                      size="icon"
                      variant="ghost"
                      disabled={busy || at === 0}
                      aria-label={t("Move {name} up", { name: row.name ?? "" })}
                      onClick={() => move(i, at, -1)}
                    >
                      <ArrowUpIcon className="size-4" aria-hidden />
                    </Button>
                    <Button
                      size="icon"
                      variant="ghost"
                      disabled={busy || at === group.length - 1}
                      aria-label={t("Move {name} down", { name: row.name ?? "" })}
                      onClick={() => move(i, at, 1)}
                    >
                      <ArrowDownIcon className="size-4" aria-hidden />
                    </Button>
                  </li>
                ))}
              </ol>
              {!inOrder(group) && !touched.has(i) ? (
                <Button
                  size="sm"
                  variant="outline"
                  className="justify-self-start"
                  disabled={busy}
                  onClick={() => setTouched((now) => new Set(now).add(i))}
                >
                  {t("This order is right")}
                </Button>
              ) : null}
            </section>
          ))}
        </div>
        <RequestError error={error} />
        <div className="flex justify-end gap-2">
          <Button variant="ghost" disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button disabled={busy || touched.size === 0} loading={busy} onClick={() => void save()}>
            {t("Save")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
