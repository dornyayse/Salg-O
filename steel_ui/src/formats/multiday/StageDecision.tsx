import { useCallback, useState, type ReactNode } from "react";

import type { RowAction } from "@/components/DataGrid/DataGrid";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

import { useCollection } from "../common";
import { useFormatHost } from "../context";

/** What was decided of one runner in one stage (`stage_decisions`): `{stage}-{competitor}`. */
interface Decision {
  id?: string;
  stage_id?: string;
  competitor_id?: string;
  status?: string;
  adjust_seconds?: number | null;
}

/** Why, under the decision's id, read by the race's crew alone (`decision_reasons`). */
interface Reason {
  id?: string;
  reason?: string;
}

export interface AskedDecision {
  stageId: string;
  competitorId: string;
  name: string;
}

/**
 * **A decision about one runner in one stage**: disqualified, retired or not started there, or
 * seconds on their time — a heat's referee, a jumped start. The other stages stand, which the
 * entry's own "Organiser's decision" does not leave them. Offered on a card read and on whoever is
 * still out.
 */
export function useStageDecisions(): { rowActions: (row: Record<string, unknown>) => RowAction[]; dialog: ReactNode } {
  const { t, can } = useFormatHost();
  const [asked, setAsked] = useState<AskedDecision | null>(null);
  const rowActions = useCallback(
    (row: Record<string, unknown>): RowAction[] =>
      can.record && row.competitor_id && row.stage_id
        ? [
            {
              key: "stage-decision",
              label: t("Decision for this stage…"),
              run: () => setAsked({ stageId: String(row.stage_id), competitorId: String(row.competitor_id), name: String(row.competitor ?? "") }),
            },
          ]
        : [],
    [can.record, t],
  );
  return { rowActions, dialog: asked ? <StageDecisionDialog asked={asked} close={() => setAsked(null)} /> : null };
}

export function StageDecisionDialog({ asked, close }: { asked: AskedDecision; close: () => void }) {
  const { t } = useFormatHost();
  const decisions = useCollection<Decision>("stage_decisions");
  const reasons = useCollection<Reason>("decision_reasons");
  const stages = useCollection<{ id?: string; name?: string }>("stages");
  const held = decisions.items.find((d) => d.stage_id === asked.stageId && d.competitor_id === asked.competitorId);
  const stage = stages.items.find((s) => s.id === asked.stageId)?.name ?? "";
  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{[asked.name, stage].filter(Boolean).join(" · ")}</DialogTitle>
          <DialogDescription>
            {t("It holds for this stage alone; the runner's other stages stand. To take somebody out of the whole competition, use the organiser's decision on their entry.")}
          </DialogDescription>
        </DialogHeader>
        {decisions.loading || reasons.loading ? null : (
          <DecisionForm asked={asked} held={held} why={reasons.items.find((r) => r.id === held?.id)?.reason ?? ""} close={close} />
        )}
      </DialogContent>
    </Dialog>
  );
}

function DecisionForm({ asked, held, why, close }: { asked: AskedDecision; held: Decision | undefined; why: string; close: () => void }) {
  const { api, t } = useFormatHost();
  const [status, setStatus] = useState(held?.status ?? "");
  const [seconds, setSeconds] = useState(held?.adjust_seconds ? String(held.adjust_seconds) : "");
  const [reason, setReason] = useState(why);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const adjust = Number(seconds.trim() || 0);
  const whole = Number.isInteger(adjust);
  const nothing = status === "" && adjust === 0;

  const save = async () => {
    setBusy(true);
    setError(null);
    const id = held?.id ?? `${asked.stageId}-${asked.competitorId}`;
    try {
      await api.operation(
        t("Decision about {name}", { name: asked.name }),
        async () => {
          const of = { id, stage_id: asked.stageId, competitor_id: asked.competitorId };
          if (nothing) await api.remove("stage_decisions", id);
          // Out of the stage, there is no time to change.
          else await api.update("stage_decisions", id, { ...of, status, ...(status === "" ? { adjust_seconds: adjust } : {}) });
          const said = nothing ? "" : reason.trim();
          if (said) await api.update("decision_reasons", id, { ...of, reason: said });
          else if (why) await api.remove("decision_reasons", id);
        },
        "readout.stage_decision",
      );
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const choices: [string, string][] = [
    ["", t("As the card says")],
    ["DSQ", t("Disqualified")],
    ["DNF", t("Retired")],
    ["DNS", t("Did not start")],
  ];
  return (
    <form
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <fieldset className="grid gap-2">
        <legend className="sr-only">{t("Decision")}</legend>
        {choices.map(([value, label]) => (
          <label key={value} className="flex cursor-pointer items-center gap-3 text-sm">
            <input type="radio" name="stage-decision" className="size-4" checked={status === value} onChange={() => setStatus(value)} />
            {label}
          </label>
        ))}
      </fieldset>
      {status === "" ? (
        <div className="grid gap-1.5">
          <Label htmlFor="decision-seconds">{t("Seconds on the time")}</Label>
          <Input
            id="decision-seconds"
            inputMode="numeric"
            className="w-32 tabular-nums"
            placeholder="0"
            value={seconds}
            aria-invalid={!whole}
            onChange={(e) => setSeconds(e.currentTarget.value)}
          />
          <p className="text-xs text-muted-foreground">{t("A penalty, for a jumped start say; with a minus sign, time given back.")}</p>
        </div>
      ) : null}
      <div className="grid gap-1.5">
        <Label htmlFor="decision-reason">{t("Reason")}</Label>
        <Input id="decision-reason" value={reason} onChange={(e) => setReason(e.currentTarget.value)} />
        <p className="text-xs text-muted-foreground">{t("Only the race's crew can read it.")}</p>
      </div>
      <RequestError error={error} />
      <DialogFooter>
        <Button type="button" variant="ghost" disabled={busy} onClick={close}>
          {t("Cancel")}
        </Button>
        <Button type="submit" disabled={busy || !whole || (nothing && !held)} loading={busy}>
          {nothing && held ? t("Take the decision back") : t("Save")}
        </Button>
      </DialogFooter>
    </form>
  );
}
