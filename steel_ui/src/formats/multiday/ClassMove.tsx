import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";

import { invalidateEventData } from "@/api/eventData";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { orderedStages } from "@/lib/stageOrder";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { orderedCategories } from "./categoryOrder";
import { goesAhead, type MoveData, planRound, type RoundPlan, roundWrites, settled } from "./classMovePlan";
import type { Category, Course, StartRow, Vacancy } from "./courseMaps";
import { enters } from "./rounds";
import { clockSeconds, clockText } from "./startClock";
import { classIn, enterable } from "./stageClasses";

type Doc = Record<string, unknown> & { id?: string; category_id?: unknown; round_classes?: unknown; stage_ids?: unknown };
interface Stage {
  id?: string;
  name?: string;
  day?: number;
  zero_time?: string;
}

/** Somebody to be run in another class: who, and what is already known of where and when. */
export interface MoveRequest {
  entry: Doc;
  /** The class asked for, where the asking was a class picked. */
  to?: string;
  /** The rounds asked for; otherwise the ones not run yet. */
  rounds?: string[];
}

/**
 * **Which rounds somebody runs in another class, and what each takes** — the one place a
 * class is changed once a round is drawn, its maps are counted, or there is more than one
 * round to mean. Each round says what happens there before anything is written
 * (`classMovePlan.ts`), and the whole of it is one act in the history.
 */
export function ClassMoveDialog({ request, onClose }: { request: MoveRequest; onClose: () => void }) {
  const { api, t, can, event } = useFormatHost();
  const queryClient = useQueryClient();
  const stages = useCollection<Stage>("stages");
  const courses = useCollection<Course>("courses");
  const categories = useCollection<Category & { position?: number }>("categories");
  const competitors = useCollection<Doc>("competitors");
  const startList = useCollection<StartRow>("start_list");

  const id = String(request.entry.id ?? "");
  const entry = competitors.items.find((c) => c.id === id) ?? request.entry;
  const card = String(entry.si_card ?? "");
  const run = useQuery({
    queryKey: ["rounds-run", event.id, id, card],
    queryFn: () => api.roundsRun({ id, si_card: card }),
    staleTime: 0,
  });

  const rounds = orderedStages(stages.items).filter((s) => s.id && enters(entry, String(s.id)));
  const [to, setTo] = useState(request.to ?? "");
  const [picked, setPicked] = useState<Set<string> | null>(request.rounds ? new Set(request.rounds) : null);
  const [spareOf, setSpareOf] = useState<Record<string, string>>({});
  const [mapFound, setMapFound] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<unknown>(null);

  const loading =
    run.isPending || stages.loading || courses.loading || categories.loading || competitors.loading || startList.loading;
  const ranIn = new Set(run.data ?? []);
  // Unless told otherwise, from now on: the rounds still to be run.
  const ticked = picked ?? new Set(rounds.map((s) => String(s.id)).filter((s) => rounds.length === 1 || !ranIn.has(s)));
  const data: MoveData = {
    courses: courses.items,
    categories: categories.items,
    competitors: competitors.items,
    startList: startList.items,
  };
  const className = (cid: string) => String(categories.items.find((c) => c.id === cid)?.name ?? cid);
  const plans = new Map<string, RoundPlan>(
    to && !loading ? rounds.map((s) => [String(s.id), planRound(entry, String(s.id), to, ranIn.has(String(s.id)), data)]) : [],
  );
  const going = rounds.map((s) => String(s.id)).filter((s) => ticked.has(s) && plans.has(s) && goesAhead(plans.get(s)!, mapFound));
  const short = rounds.some((s) => ticked.has(String(s.id)) && plans.get(String(s.id))?.outcome.kind === "short");

  const clock = (stage: Stage, minute: number | null | undefined) => {
    if (minute === null || minute === undefined) return "";
    const zero = clockSeconds(stage.zero_time);
    return zero === null ? `${minute}′` : clockText(zero + minute * 60);
  };
  const chosenSpare = (stageId: string, spares: Vacancy[]) => spares.find((v) => v.key === spareOf[stageId]) ?? spares[0];

  const says = (stage: Stage, plan: RoundPlan): string => {
    const o = plan.outcome;
    switch (o.kind) {
      case "same":
        return t("Already in {class} here", { class: className(to) });
      case "split":
        return t("{class} is run in heats or finals here: place them from there", { class: className(to) });
      case "plain":
        return t("Nothing in the way");
      case "relabel":
        return o.minute === null ? t("The same course") : t("The same course: keeps the start at {time}", { time: clock(stage, o.minute) });
      case "trade": {
        const spare = chosenSpare(plan.stageId, o.spares);
        const minute = spare.row?.start_minute ?? o.late;
        return minute === null || minute === undefined
          ? t("Trades places with a spare place: its map is theirs")
          : t("Trades places with a spare place: starts at {time}", { time: clock(stage, minute) });
      }
      case "late":
        if (o.minute === null)
          return o.left === null ? t("Nothing in the way") : t("No spare place; {left} maps left over", { left: o.left });
        return o.left === null
          ? t("No spare place: starts late, at {time}", { time: clock(stage, o.minute) })
          : t("No spare place; {left} maps left over: starts late, at {time}", { left: o.left, time: clock(stage, o.minute) });
      case "short":
        if (!mapFound) return t("No spare place and no map left for {class}: stays in {from}", { class: className(to), from: className(plan.from) });
        return o.minute === null
          ? t("No map left for {class}: one more than was printed", { class: className(to) })
          : t("No map left for {class}: one more than was printed, starting late at {time}", { class: className(to), time: clock(stage, o.minute) });
      case "stays":
        return o.minute === null
          ? t("Already run: counted in {class}", { class: className(to) })
          : t("Already run: counted in {class}, with the start at {time}", { class: className(to), time: clock(stage, o.minute) });
    }
  };

  const save = async () => {
    setBusy(true);
    setFailed(null);
    try {
      await api.operation(
        t("{name} runs in {class}", { name: String(entry.name ?? ""), class: className(to) }),
        async () => {
          const inRound: Record<string, string> = {};
          for (const stage of rounds) {
            const stageId = String(stage.id);
            const plan = plans.get(stageId);
            const moves = plan && going.includes(stageId);
            inRound[stageId] = moves ? to : classIn(entry, stageId);
            if (!plan || !moves) continue;
            const spare = plan.outcome.kind === "trade" ? chosenSpare(stageId, plan.outcome.spares) : undefined;
            for (const write of roundWrites(entry, plan, to, spare, data)) {
              if (write.op === "create") await api.create(write.collection, write.doc);
              else if (write.op === "remove") await api.remove(write.collection, write.id!);
              // Asked about already, round by round: a spare place changing class is part of it.
              else await api.update(write.collection, write.id!, write.doc, { confirmed: true, classesSettled: true });
            }
          }
          // As it stands now: a form saved a moment ago may have changed the rest of them.
          const fresh = (await api.list<Doc>("competitors")).find((c) => c.id === id) ?? entry;
          await api.update(
            "competitors",
            id,
            settled(fresh, stages.items.map((s) => String(s.id)), inRound, categories.items),
            { confirmed: true, classesSettled: true },
          );
        },
        "entries.class_by_round",
      );
      await Promise.all([competitors.reload(), startList.reload()]);
      invalidateEventData(queryClient, event.id);
      onClose();
    } catch (error) {
      setFailed(error);
    } finally {
      setBusy(false);
    }
  };

  const several = rounds.length > 1;
  const toggle = (stageId: string) => {
    const next = new Set(ticked);
    if (next.has(stageId)) next.delete(stageId);
    else next.add(stageId);
    setPicked(next);
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("{name}: which class, in which round", { name: String(entry.name ?? "") })}</DialogTitle>
          <DialogDescription>
            {several
              ? t(
                  "Each round is run in one class, and a round run in another has its own result there: the days are listed in each class, with no overall. After a draw they trade places with a spare place of the other class, so nobody else moves.",
                )
              : t("After a draw they trade places with a spare place of the other class, so nobody else moves.")}
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-3 text-sm">
          <label className="flex flex-wrap items-center gap-2">
            <span className="text-muted-foreground">{t("Class")}</span>
            <Select value={to} onValueChange={setTo}>
              <SelectTrigger size="sm" className="w-44">
                <SelectValue placeholder={t("Choose a class")} />
              </SelectTrigger>
              <SelectContent>
                {orderedCategories(enterable(categories.items)).map((c) => (
                  <SelectItem key={String(c.id)} value={String(c.id)}>
                    {c.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          {several ? (
            <div className="flex flex-wrap gap-2">
              <Button type="button" size="sm" variant="outline" className="h-7" onClick={() => setPicked(new Set(rounds.map((s) => String(s.id))))}>
                {t("Every round")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="outline"
                className="h-7"
                onClick={() => setPicked(new Set(rounds.map((s) => String(s.id)).filter((s) => !ranIn.has(s))))}
              >
                {t("The rounds still to be run")}
              </Button>
            </div>
          ) : null}
          <ul className="grid divide-y rounded-md border">
            {rounds.map((stage) => {
              const stageId = String(stage.id);
              const plan = plans.get(stageId);
              const on = ticked.has(stageId);
              const outcome = plan?.outcome;
              const blocked = plan && on && !goesAhead(plan, mapFound);
              return (
                <li key={stageId} className="grid gap-1 px-3 py-2">
                  <label className="flex flex-wrap items-center gap-2">
                    {several ? (
                      <input type="checkbox" className="size-4 accent-primary" checked={on} onChange={() => toggle(stageId)} />
                    ) : null}
                    <span className="font-medium">{stage.name || t("Stage")}</span>
                    <span className="text-muted-foreground">{className(classIn(entry, stageId))}</span>
                    {ranIn.has(stageId) ? <Badge variant="secondary">{t("run")}</Badge> : null}
                  </label>
                  {plan && on ? (
                    <div className={several ? "pl-6" : undefined}>
                      <p className={blocked ? "text-xs text-destructive" : "text-xs text-muted-foreground"}>{says(stage, plan)}</p>
                      {outcome?.kind === "trade" && outcome.spares.filter((v) => v.row).length > 1 ? (
                        <Select value={chosenSpare(stageId, outcome.spares).key} onValueChange={(key) => setSpareOf({ ...spareOf, [stageId]: key })}>
                          <SelectTrigger size="sm" className="mt-1 w-56" aria-label={t("Which spare place")}>
                            <SelectValue />
                          </SelectTrigger>
                          <SelectContent>
                            {outcome.spares
                              .filter((v) => v.row)
                              .map((v) => (
                                <SelectItem key={v.key} value={v.key}>
                                  {t("{class}, start at {time}", { class: className(String(v.row?.category_id ?? "")), time: clock(stage, v.row?.start_minute) })}
                                </SelectItem>
                              ))}
                          </SelectContent>
                        </Select>
                      ) : null}
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
          {short ? (
            can.manage ? (
              <label className="flex items-start gap-2">
                <input type="checkbox" className="mt-0.5 size-4 accent-primary" checked={mapFound} onChange={(e) => setMapFound(e.currentTarget.checked)} />
                <span>{t("I will find them a map: go past the count where none is left")}</span>
              </label>
            ) : (
              <p className="text-xs text-muted-foreground">{t("Only an organiser can go past the count of maps.")}</p>
            )
          ) : null}
          {failed ? <RequestError error={failed} /> : null}
        </div>
        <div className="flex justify-end gap-2">
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button disabled={busy || loading || !to || going.length === 0} loading={busy} onClick={() => void save()}>
            {t("Move")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
