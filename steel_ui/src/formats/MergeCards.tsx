import * as React from "react";
import { useQuery } from "@tanstack/react-query";

import { type Filter, useGridPage } from "@/api/grid";
import { fullReadoutRow, useAssignReadout, useDecideReadout, usePunchReadout } from "@/api/readouts";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";

import { useFormatHost } from "./context";
import { punchesOf } from "./Punches";
import { timeOfDay } from "./table";

const MARKERS = new Set(["START", "FINISH", "CHECK", "CLEAR"]);

/**
 * **A second card's punches, added to a read** — somebody who carried two contactless cards,
 * where the first one read is missing punches the second holds: the two are one punching
 * record (IOF 20.7). The controls the other card has and this read lacks go onto this read as
 * punches given by hand (`added_punches`, which `as_run` puts among the card's own by time);
 * both cards' reads stay as they were read, and the other is theirs and set aside, so it is
 * not a second run to choose between.
 */
export function MergeCards({ read, onClose }: { read: Record<string, unknown>; onClose: () => void }) {
  const { t, event, api } = useFormatHost();
  const punch = usePunchReadout();
  const assign = useAssignReadout();
  const decide = useDecideReadout();
  const [chosen, setChosen] = React.useState<string | null>(null);
  const [busy, setBusy] = React.useState(false);
  const [failed, setFailed] = React.useState<unknown>(null);

  const id = String(read.id ?? "");
  const who = String(read.competitor_id ?? "");
  const stage = String(read.stage_id ?? "");
  // The round's other reads, newest first: the second card is read straight after the first.
  const filters: Filter[] = stage ? [{ field: "stage_id", op: "in", value: [stage, ""] }] : [];
  const page = useGridPage({ kind: "readouts", eventId: event.id }, { page: 0, size: 50, filters }, "online", "recent");
  // Somebody else's run is not this runner's second card.
  const others = (page.data?.rows ?? []).filter((row) => row.id !== id && (!row.competitor_id || row.competitor_id === who));

  const both = useQuery({
    queryKey: ["readouts", "merge", event.id, id, chosen],
    enabled: chosen !== null,
    queryFn: async () => {
      const other = others.find((row) => row.id === chosen);
      const [mine, theirs] = await Promise.all([fullReadoutRow(event.id, read), fullReadoutRow(event.id, other ?? { id: chosen })]);
      const held = new Set(punchesOf(mine).map((p) => String(p.control ?? "")));
      // One punch a control: the first the other card has of each this read lacks.
      const seen = new Set<string>();
      return punchesOf(theirs).filter((p) => {
        const control = String(p.control ?? "");
        if (!control || MARKERS.has(control) || held.has(control) || seen.has(control)) return false;
        seen.add(control);
        return true;
      });
    },
  });
  const adds = both.data ?? [];

  const merge = async () => {
    if (!chosen) return;
    setBusy(true);
    setFailed(null);
    try {
      await api.operation(
        t("A second card's punches added to {name}'s read", { name: String(read.competitor ?? "") }),
        async () => {
          for (const p of adds) {
            await punch.mutateAsync({ eventId: event.id, readoutId: id, control: String(p.control), timestamp: p.timestamp ?? null });
          }
          const other = others.find((row) => row.id === chosen);
          if (who && other && !other.competitor_id) {
            await assign.mutateAsync({ eventId: event.id, readoutId: chosen, competitorId: who, stageId: stage || undefined });
          }
          await decide.mutateAsync({ eventId: event.id, readoutId: chosen, inResults: false });
        },
        "finish.merge_cards",
      );
      onClose();
    } catch (error) {
      setFailed(error);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("A second card's punches: {name}", { name: String(read.competitor ?? "") })}</DialogTitle>
          <DialogDescription>
            {t(
              "For somebody who carried two contactless cards: the controls the other card holds and this read lacks are added to this read. Both cards stay as they were read, and the other read is set aside.",
            )}
          </DialogDescription>
        </DialogHeader>
        {others.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("No other read in this round is theirs or nobody's. Read the second card first.")}</p>
        ) : (
          <ul className="grid max-h-56 divide-y overflow-y-auto rounded-md border text-sm">
            {others.map((row) => (
              <li key={String(row.id)}>
                <label className="flex cursor-pointer items-center gap-3 px-3 py-2">
                  <input type="radio" name="merge-card" className="size-4 accent-primary" checked={chosen === row.id} onChange={() => setChosen(String(row.id))} />
                  <span className="font-mono tabular-nums">{String(row.card_number ?? "—")}</span>
                  <span className="min-w-0 flex-1 truncate text-muted-foreground">
                    {row.competitor ? String(row.competitor) : t("Nobody's card")}
                    {" · "}
                    {t("{n} punches", { n: Number(row.punch_count ?? 0) })}
                  </span>
                </label>
              </li>
            ))}
          </ul>
        )}
        {chosen && !both.isPending ? (
          adds.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t("That card holds no control this read lacks.")}</p>
          ) : (
            <p className="text-sm">
              {t("Added to this read:")}{" "}
              <span className="font-mono tabular-nums">{adds.map((p) => `${p.control} (${timeOfDay(p.timestamp)})`).join(", ")}</span>
            </p>
          )
        ) : null}
        {failed ? <RequestError error={failed} /> : null}
        <div className="flex justify-end gap-2">
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button disabled={busy || !chosen || both.isPending || adds.length === 0} loading={busy} onClick={() => void merge()}>
            {t("Add the punches")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
