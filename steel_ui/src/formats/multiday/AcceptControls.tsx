import { useCallback, useState, type ReactNode } from "react";

import { fullReadoutRow } from "@/api/readouts";
import type { RowAction } from "@/components/DataGrid/DataGrid";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

import { useCollection } from "../common";
import { useFormatHost } from "../context";

/** One accepted control (`control_credits`): `{stage}-{competitor}-{control}`. */
interface Credit {
  id?: string;
  stage_id?: string;
  competitor_id?: string;
  control?: string;
  comment?: string;
}

interface Leg {
  order?: number | null;
  control?: string;
  missed?: boolean;
  excused?: boolean;
}

interface Asked {
  stageId: string;
  competitorId: string;
  name: string;
  /** The controls the run went past, in course order, and whether each is accepted already. */
  legs: { control: string; order: number; accepted: boolean }[];
}

const creditId = (stageId: string, competitorId: string, control: string) =>
  `${stageId}-${competitorId}-${control}`;

/**
 * **Accepting a control the station did not record**, for one runner in one round: the
 * station failed them, and a pin punch on the map or a marshal says they were there. Offered
 * on a read of a mispunched run — and on one already let off something, to take it back.
 *
 * The control stays on their course and their splits (marked accepted); it is only not owed.
 * A control that failed for everybody is taken out of the round instead, among the stage's corrections
 * ("Controls taken out"). See `stage::credited_controls` and `stage::void_controls`.
 */
export function useAcceptControls(): { rowActions: (row: Record<string, unknown>) => RowAction[]; dialog: ReactNode } {
  const { event, t, can } = useFormatHost();
  const [asked, setAsked] = useState<Asked | null>(null);

  const open = useCallback(
    (row: Record<string, unknown>) => {
      void fullReadoutRow(event.id, row).then((full) => {
        const legs = (Array.isArray(full.splits) ? (full.splits as Leg[]) : [])
          .filter((leg) => leg.missed === true && leg.control)
          .map((leg) => ({ control: String(leg.control), order: Number(leg.order ?? 0), accepted: leg.excused === true }));
        setAsked({
          stageId: String(full.stage_id ?? row.stage_id ?? ""),
          competitorId: String(full.competitor_id ?? row.competitor_id ?? ""),
          name: String(full.competitor ?? row.competitor ?? ""),
          legs,
        });
      });
    },
    [event.id],
  );

  const rowActions = useCallback(
    (row: Record<string, unknown>): RowAction[] => {
      if (!can.record || !row.competitor_id || !row.stage_id) return [];
      // A mispunch is the run this is for; an OK one may be OK because of an accepted control,
      // which is how it is taken back. The dialog says when there is nothing to accept.
      if (!["MP", "OK"].includes(String(row.result ?? ""))) return [];
      return [{ key: "accept-control", label: t("Accept a missing control…"), run: open }];
    },
    [can.record, t, open],
  );

  return {
    rowActions,
    dialog: asked ? <AcceptControlsDialog asked={asked} close={() => setAsked(null)} /> : null,
  };
}

function AcceptControlsDialog({ asked, close }: { asked: Asked; close: () => void }) {
  const { api, t } = useFormatHost();
  const credits = useCollection<Credit>("control_credits");
  const mine = credits.items.filter((c) => c.stage_id === asked.stageId && c.competitor_id === asked.competitorId);
  const [picked, setPicked] = useState<Set<string>>(
    () => new Set(asked.legs.filter((leg) => leg.accepted).map((leg) => leg.control)),
  );
  const [comment, setComment] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const toggle = (control: string) =>
    setPicked((now) => {
      const next = new Set(now);
      if (next.has(control)) next.delete(control);
      else next.add(control);
      return next;
    });

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const held = new Set(mine.map((c) => String(c.control ?? "")));
      const adding = [...picked].filter((control) => !held.has(control));
      const removing = mine.filter((c) => !picked.has(String(c.control ?? "")));
      if (adding.length > 0 || removing.length > 0) {
        await api.operation(
          t("Accepted missing controls for {name}", { name: asked.name }),
          async () => {
            for (const control of adding) {
              const id = creditId(asked.stageId, asked.competitorId, control);
              await api.update("control_credits", id, {
                id,
                stage_id: asked.stageId,
                competitor_id: asked.competitorId,
                control,
                ...(comment.trim() ? { comment: comment.trim() } : {}),
                at: new Date().toISOString(),
              });
            }
            for (const credit of removing) await api.remove("control_credits", String(credit.id));
          },
          "readout.accept_control",
        );
      }
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(isOpen) => !isOpen && !busy && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("Accept a missing control: {name}", { name: asked.name })}</DialogTitle>
          <DialogDescription>
            {t(
              "Tick a control the station did not record but the runner did visit — a pin punch on the map, a marshal who saw them. It is accepted for this runner in this round only. A control that failed for everybody is taken out of the round among the stage's corrections instead, on the Settings page.",
            )}
          </DialogDescription>
        </DialogHeader>
        {asked.legs.length === 0 ? (
          <p className="text-sm text-muted-foreground">{t("This run is not missing any control.")}</p>
        ) : (
          <ul className="grid gap-2">
            {asked.legs.map((leg) => (
              <li key={`${leg.order}-${leg.control}`}>
                <label className="flex items-center gap-3 text-sm">
                  <input
                    type="checkbox"
                    className="size-4"
                    checked={picked.has(leg.control)}
                    onChange={() => toggle(leg.control)}
                  />
                  <span className="tabular-nums">
                    {t("{order}. control ({code})", { order: leg.order, code: leg.control })}
                  </span>
                  {mine.find((c) => c.control === leg.control)?.comment ? (
                    <span className="truncate text-muted-foreground">
                      {mine.find((c) => c.control === leg.control)?.comment}
                    </span>
                  ) : null}
                </label>
              </li>
            ))}
          </ul>
        )}
        {asked.legs.length > 0 ? (
          <div className="grid gap-1.5">
            <Label htmlFor="accept-comment">{t("Proof")}</Label>
            {/* The kinds of proof the rules take, a press each; anything else is typed. */}
            <div className="flex flex-wrap gap-1.5">
              {[t("Pin punch on the map"), t("The control unit's own log"), t("A control official saw them"), t("The control was damaged or missing")].map((proof) => (
                <Button key={proof} type="button" size="sm" variant={comment === proof ? "default" : "outline"} className="h-7" onClick={() => setComment(proof)}>
                  {proof}
                </Button>
              ))}
            </div>
            <Input
              id="accept-comment"
              value={comment}
              placeholder={t("Pin punch on the map")}
              onChange={(e) => setComment(e.currentTarget.value)}
            />
          </div>
        ) : null}
        <RequestError error={error} />
        <div className="flex justify-end gap-2">
          <Button variant="ghost" disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          {asked.legs.length > 0 ? (
            <Button disabled={busy} loading={busy} onClick={() => void save()}>
              {t("Save")}
            </Button>
          ) : null}
        </div>
      </DialogContent>
    </Dialog>
  );
}
