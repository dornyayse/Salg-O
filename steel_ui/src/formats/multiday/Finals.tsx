import { ShuffleIcon } from "lucide-react";
import { useState } from "react";

import { useEvent } from "@/api/events";
import { useStartJob } from "@/api/jobs";
import { JobProgress } from "@/components/JobProgress";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { orderedStages } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { asDuration } from "../duration";
import { enters } from "./rounds";
import { classIn, enterable, type SplitCategory, splitsOn } from "./stageClasses";

interface Stage {
  id?: string;
  name?: string;
  date?: string;
  zero_time?: string;
  kind?: string;
  finals_made?: boolean;
  /** `final`: made from the final before it. */
  finals_from?: string;
  finals_by_hand?: Record<string, string>;
}

interface CategoryDoc extends SplitCategory {
  position?: number;
  final_size?: number | null;
  final_only?: boolean;
  ko_from?: string;
  [key: string]: unknown;
}

interface Entry {
  id?: string;
  category_id?: string;
  vacant?: boolean;
  stage_ids?: string[];
  round_classes?: Record<string, string>;
}

/** One runner in a preview: of a heat, or of a final with what they qualified by. */
interface Runner {
  id: string;
  name: string;
  club?: string;
  ranking?: number | null;
  heat?: number | null;
  /** The final they ran before, where this one is made from it. */
  from?: string | null;
  place?: number | null;
  time_seconds?: number | null;
  by_hand?: boolean;
  moved?: boolean;
}

interface Plan {
  plan: {
    category_id: string;
    name: string;
    entrants: number;
    moved?: number;
    /** The category has run this stage already: it is left as it was run, unless asked (`again`). */
    run?: boolean;
    groups: { name: string; letter?: string; runners: Runner[] }[];
    /** A knock-out whose runners choose their heats: who has not yet, in the order they choose. */
    choosing?: Runner[];
    out?: { id: string; name: string; club?: string; absent?: boolean }[];
  }[];
  operations: unknown[];
}

/**
 * **From the qualification to the finals.** A qualification's categories are divided into heats
 * once the entries are closed, and the finals are made from its results — both shown before they
 * are done, both able to be done again, which moves only whom a change has touched
 * (`multiday::splits`). What is decided here by hand is kept, and holds the next time too.
 */
export function Finals() {
  const { t } = useFormatHost();
  const stages = orderedStages(useCollection<Stage>("stages").items);
  const pairs = stages
    .map((stage, i) => ({
      qualification: stage,
      finals: madeFrom(stages.slice(i + 1)),
    }))
    .filter((pair) => pair.qualification.kind === "qualification");
  if (pairs.length === 0) {
    return <p className="text-sm text-muted-foreground">{t("No stage is a qualification. Say which one is on the Settings page.")}</p>;
  }
  return (
    <div className="grid gap-6">
      {pairs.map((pair) => (
        <Pair key={pair.qualification.id} {...pair} />
      ))}
    </div>
  );
}

/** What a qualification leads to: its finals, or every knock-out round up to the next one. */
function madeFrom(after: Stage[]): Stage[] {
  const next = after.findIndex((s) => s.kind === "qualification");
  const until = next < 0 ? after : after.slice(0, next);
  const rounds = until.filter((s) => s.kind === "knockout");
  if (rounds.length > 0) return rounds;
  // Its final, and any made from the final before it.
  return until.filter((s) => s.kind === "final").filter((s, i) => i === 0 || s.finals_from === "final");
}

function Pair({ qualification, finals }: { qualification: Stage; finals: Stage[] }) {
  const { api, event, t, can } = useFormatHost();
  const categories = useCollection<CategoryDoc>("categories");
  const entries = useCollection<Entry>("competitors");
  /** The stage whose heats or finals are being looked at. */
  const [preview, setPreview] = useState<Stage | null>(null);
  const knockout = finals.some((s) => s.kind === "knockout");
  // Where the first of each heat run the final, it has no size to set.
  const sized = useEvent(event.id).data.schema?.config?.finals_rule !== "places";
  const [job, setJob] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const qualifies = String(qualification.id);
  const bases = enterable(categories.items).sort(
    (a, b) => (a.position ?? Infinity) - (b.position ?? Infinity) || String(a.name).localeCompare(String(b.name)),
  );

  const change = async (category: CategoryDoc, patch: Partial<CategoryDoc>) => {
    setError(null);
    try {
      const { id, ...doc } = category;
      await api.update("categories", String(id), { ...doc, ...patch });
    } catch (err) {
      setError(err);
    }
  };
  /** The heats there will probably be, so a course file can name them before entries close. */
  const planHeats = async (category: CategoryDoc, count: number) => {
    setError(null);
    try {
      const plan = await api.call<{ operations: { doc: Record<string, unknown> & { id: string } }[] }>("draw_heats", {
        stage_id: qualifies,
        category_ids: [category.id],
        planned: { [String(category.id)]: count },
      });
      await api.operation(t("Planned heats of {name}", { name: category.name ?? "" }), async () => {
        for (const { doc } of plan.operations) await api.update("categories", doc.id, doc);
      });
    } catch (err) {
      setError(err);
    }
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          {qualification.name}
          {finals.map((s) => ` → ${s.name}`).join("")}
        </CardTitle>
        <CardDescription>
          {knockout
            ? t("Draw the heats when the entries are closed. Make each round when the one before it is over: its start list is made with it.")
            : finals.length > 0
            ? t("Draw the heats when the entries are closed; make the finals when the qualification is over. How many run in each is in the settings, under Heats and finals.")
            : t("There is no final after this stage yet. Make a later stage a final on the Settings page.")}
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-4">
        {job ? <JobProgress eventId={event.id} jobId={job} onClose={() => setJob(null)} /> : null}
        {can.manage ? (
          <div className="flex flex-wrap gap-2">
            <Button variant={finals.some((s) => s.finals_made) ? "outline" : "default"} onClick={() => setPreview(qualification)}>{t("Draw the heats…")}</Button>
            {finals.map((final) => (
              <Button key={final.id} variant={final.finals_made ? "outline" : "default"} onClick={() => setPreview(final)}>
                {knockout
                  ? t("Heats of {stage}…", { stage: final.name ?? "" })
                  : finals.length > 1
                    ? t("Make the finals: {stage}…", { stage: final.name ?? "" })
                  : final.finals_made
                    ? t("Make the finals again…")
                    : t("Make the finals…")}
              </Button>
            ))}
          </div>
        ) : null}
        <RequestError error={error} />
        <div className="overflow-x-auto">
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b text-left text-xs text-muted-foreground">
                <th className="py-2 pr-3 font-medium">{t("Category")}</th>
                <th className="py-2 pr-3 text-right font-medium">{t("Entries")}</th>
                <th className="py-2 pr-3 font-medium">{qualification.name}</th>
                {finals.map((s) => (
                  <th key={s.id} className="py-2 pr-3 font-medium">{s.name}</th>
                ))}
                {knockout ? (
                  <th className="py-2 font-medium">{t("Knock-out from")}</th>
                ) : (
                  <>
                    {sized ? <th className="py-2 pr-3 font-medium">{t("Size of a final")}</th> : null}
                    <th className="py-2 font-medium">{t("Straight to the final")}</th>
                  </>
                )}
              </tr>
            </thead>
            <tbody>
              {bases.map((category) => {
                const id = String(category.id);
                const mine = entries.items.filter((e) => e.category_id === id && e.vacant !== true);
                const on = (stage: Stage) => {
                  const here = String(stage.id);
                  const splits = splitsOn(categories.items, id, here);
                  const running = mine.filter((e) => enters(e, here));
                  const list = splits.length > 0 ? (stage.kind === "final" ? [...splits].reverse() : splits) : [category];
                  // Nobody knows who runs a round before it is made.
                  if (stage.kind === "knockout" && !stage.finals_made) return [];
                  return list.map((c) => ({ name: String(c.name), count: running.filter((e) => classIn(e, here) === String(c.id)).length }));
                };
                const heats = splitsOn(categories.items, id, qualifies).length;
                return (
                  <tr key={id} className="border-b align-top last:border-0">
                    <th scope="row" className="py-2 pr-3 text-left font-medium">{category.name}</th>
                    <td className="py-2 pr-3 text-right tabular-nums">{mine.length}</td>
                    <td className="py-2 pr-3">
                      {category.final_only ? <span className="text-muted-foreground">—</span> : <Groups groups={on(qualification)} />}
                      {can.manage && !category.final_only && mine.length === 0 ? (
                        <label className="mt-1 flex items-center gap-2 text-xs text-muted-foreground">
                          {t("Heats expected")}
                          <NumberCell value={heats || 1} min={1} max={26} onCommit={(n) => void planHeats(category, n ?? 1)} />
                        </label>
                      ) : null}
                    </td>
                    {finals.map((s) => (
                      <td key={s.id} className="py-2 pr-3"><Groups groups={on(s)} /></td>
                    ))}
                    {knockout ? (
                      <td className="py-2">
                        <select
                          aria-label={`${t("Knock-out from")}: ${category.name}`}
                          className="h-8 rounded border bg-card px-1 text-sm"
                          disabled={!can.manage}
                          value={category.ko_from ?? ""}
                          onChange={(e) => void change(category, { ko_from: e.currentTarget.value })}
                        >
                          <option value="">{t("By the entries")}</option>
                          <option value="quarter">{t("Quarter-finals")}</option>
                          <option value="semi">{t("Semi-finals")}</option>
                          <option value="final">{t("The final")}</option>
                        </select>
                      </td>
                    ) : (
                    <>
                    {sized ? <td className="py-2 pr-3">
                      <NumberCell
                        value={category.final_size ?? null}
                        min={2}
                        max={200}
                        disabled={!can.manage}
                        placeholder="—"
                        onCommit={(n) => void change(category, { final_size: n })}
                      />
                    </td> : null}
                    <td className="py-2">
                      <input
                        type="checkbox"
                        className="size-4 accent-primary"
                        aria-label={`${t("Straight to the final")}: ${category.name}`}
                        checked={category.final_only === true}
                        disabled={!can.manage}
                        onChange={(e) => void change(category, { final_only: e.currentTarget.checked })}
                      />
                    </td>
                    </>
                    )}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </CardContent>
      {preview ? (
        <Preview
          key={preview.id}
          which={preview === qualification || preview.id === qualification.id ? "heats" : "finals"}
          stage={preview}
          close={() => setPreview(null)}
          started={(id) => {
            setPreview(null);
            setJob(id);
          }}
        />
      ) : null}
    </Card>
  );
}

function Groups({ groups }: { groups: { name: string; count: number }[] }) {
  return (
    <div className="flex flex-wrap gap-1.5">
      {groups.map((g) => (
        <span key={g.name} className={cn("rounded border px-1.5 py-0.5 text-xs whitespace-nowrap", g.count === 0 && "text-muted-foreground")}>
          {g.name} <strong className="tabular-nums">{g.count}</strong>
        </span>
      ))}
    </div>
  );
}

/** A number written when it is left, not at every key. */
function NumberCell({ value, min, max, disabled, placeholder, onCommit }: {
  value: number | null;
  min: number;
  max: number;
  disabled?: boolean;
  placeholder?: string;
  onCommit: (value: number | null) => void;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const commit = () => {
    if (typed === null) return;
    const n = typed.trim() === "" ? null : Math.min(max, Math.max(min, Math.round(Number(typed)) || min));
    setTyped(null);
    if (n !== value) onCommit(n);
  };
  return (
    <Input
      type="number"
      className="h-8 w-20"
      min={min}
      max={max}
      disabled={disabled}
      placeholder={placeholder}
      value={typed ?? value ?? ""}
      onChange={(e) => setTyped(e.currentTarget.value)}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && commit()}
    />
  );
}

/** What drawing the heats or making the finals would do, put right by hand where it has to be. */
function Preview({ which, stage, close, started }: {
  which: "heats" | "finals";
  stage: Stage;
  close: () => void;
  started: (jobId: string) => void;
}) {
  const { api, event, t } = useFormatHost();
  const startJob = useStartJob(event.id);
  const heats = which === "heats";
  const knockout = stage.kind === "knockout";
  const [seed, setSeed] = useState<number | null>(null);
  const [moves, setMoves] = useState<Record<string, string>>(stage.finals_by_hand ?? {});
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [again, setAgain] = useState(false);
  const input = heats ? { stage_id: stage.id, ...(seed === null ? {} : { seed }) } : { stage_id: stage.id, moves, ...(again ? { again } : {}) };
  const asked = JSON.stringify(input);
  const [shown, setShown] = useState<string | null>(null);
  if (shown !== asked) {
    setShown(asked);
    api.call<Plan>(heats ? "draw_heats" : "make_finals", input).then(
      (next) => {
        setPlan(next);
        setError(null);
      },
      (err: unknown) => setError(err),
    );
  }
  const apply = async () => {
    setError(null);
    try {
      const job = await startJob.mutateAsync({
        kind: "plugin_function",
        plugin_id: "multiday",
        function: heats ? "draw_heats" : "make_finals",
        input,
        label: knockout
          ? t("Made the heats of {stage}", { stage: stage.name ?? "" })
          : heats ? t("Drew the heats of {stage}", { stage: stage.name ?? "" }) : t("Made the finals of {stage}", { stage: stage.name ?? "" }),
      });
      started(job.id);
    } catch (err) {
      setError(err);
    }
  };
  const move = (id: string, to: string) => setMoves((now) => ({ ...now, [id]: to }));
  const changes = plan?.operations.length ?? 0;
  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogContent className="sm:max-w-5xl">
        <DialogHeader>
          <DialogTitle>
            {heats || knockout ? t("Heats of {stage}", { stage: stage.name ?? "" }) : t("Finals of {stage}", { stage: stage.name ?? "" })}
          </DialogTitle>
          <DialogDescription>
            {heats
              ? t("Nothing is written until you apply it. Drawing again gives the same heats unless the entries have changed.")
              : knockout
                ? t("Nothing is written until you apply it. A runner can be put in another heat, or promoted; that is kept when the round is made again.")
                : t("Nothing is written until you apply it. A runner can be put in another final, or taken out; that is kept when the finals are made again.")}
          </DialogDescription>
        </DialogHeader>
        <div className="grid max-h-[65vh] gap-5 overflow-y-auto">
          {(plan?.plan ?? []).map((category) => (
            <section key={category.category_id} className="grid gap-2">
              <h3 className="text-sm font-semibold">
                {category.name} <span className="font-normal text-muted-foreground">{t("{count} runners", { count: category.entrants })}</span>
              </h3>
              {category.run ? (
                <p className={cn("text-sm", category.moved ? "text-amber-700 dark:text-amber-300" : "text-muted-foreground")}>
                  {!category.moved
                    ? t("This category has run the stage already.")
                    : again
                      ? t("This category has run the stage already: {count} runners would be moved between heats or finals that are over.", { count: category.moved })
                      : t("This category has run the stage already and stays as it was run. By the results there are now, {count} runners would be elsewhere.", { count: category.moved })}
                </p>
              ) : null}
              <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
                {category.groups.map((group) => (
                  <div key={group.name} className="min-w-0 rounded-md border p-2">
                    <p className="mb-1 flex justify-between text-sm font-medium">
                      {group.name} <span className="tabular-nums">{group.runners.length}</span>
                    </p>
                    <ol className="grid max-h-64 gap-0.5 overflow-y-auto text-xs">
                      {group.runners.map((runner) => (
                        <li key={runner.id} className={cn("flex items-center gap-1.5 rounded px-1", runner.moved && !heats && stage.finals_made && "bg-amber-50 dark:bg-amber-950/40")}>
                          <span className="min-w-0 flex-1 truncate">
                            {runner.name}
                            {runner.club ? <span className="text-muted-foreground"> · {runner.club}</span> : null}
                          </span>
                          {heats ? (
                            runner.ranking ? <span className="text-muted-foreground tabular-nums">#{runner.ranking}</span> : null
                          ) : (
                            <>
                              <span className="shrink-0 text-muted-foreground tabular-nums">
                                {runner.place
                                  ? `${runner.from || runner.heat ? `${runner.from || runner.heat}/` : ""}${runner.place}. ${asDuration(runner.time_seconds)}`
                                  : t("no result")}
                              </span>
                              <MoveTo
                                runner={runner}
                                now={group.letter ?? "A"}
                                letters={category.groups.map((g) => g.letter ?? "A")}
                                byHand={moves[runner.id] !== undefined}
                                onMove={(to) => move(runner.id, to)}
                                onUndo={() => setMoves(({ [runner.id]: _gone, ...rest }) => rest)}
                              />
                            </>
                          )}
                        </li>
                      ))}
                    </ol>
                  </div>
                ))}
                {category.choosing?.length ? (
                  <div className="min-w-0 rounded-md border border-primary p-2 sm:col-span-2 lg:col-span-3">
                    <p className="mb-1 flex justify-between text-sm font-medium">
                      {t("Choosing, in this order")} <span className="tabular-nums">{category.choosing.length}</span>
                    </p>
                    <ol className="grid gap-1 text-xs">
                      {category.choosing.slice(0, 6).map((runner, i) => (
                        <li key={runner.id} className={cn("flex flex-wrap items-center gap-1.5 px-1", i === 0 ? "text-sm font-medium" : "text-muted-foreground")}>
                          <span className="min-w-0 truncate">
                            {runner.name} · {runner.heat}/{runner.place}.
                          </span>
                          {i === 0
                            ? category.groups.map((group) => {
                                // Six in each; a seventh only while there are more runners than places.
                                const extra = category.groups.reduce((n, g) => n + g.runners.length, 0) + (category.choosing?.length ?? 0) - category.groups.length * 6;
                                const sevens = category.groups.filter((g) => g.runners.length > 6).length;
                                const full = group.runners.length >= (sevens < extra ? 7 : Math.max(6, 0));
                                return (
                                  <Button key={group.letter} size="sm" variant="outline" className="h-7" disabled={full} onClick={() => move(runner.id, group.letter ?? "1")}>
                                    {group.letter} ({group.runners.length})
                                  </Button>
                                );
                              })
                            : null}
                        </li>
                      ))}
                    </ol>
                  </div>
                ) : null}
                {category.out?.length ? (
                  <div className="min-w-0 rounded-md border border-dashed p-2">
                    <p className="mb-1 flex justify-between text-sm font-medium text-muted-foreground">
                      {knockout ? t("Knocked out") : t("In no final")} <span className="tabular-nums">{category.out.length}</span>
                    </p>
                    <ol className="grid max-h-64 gap-0.5 overflow-y-auto text-xs">
                      {category.out.map((runner) => (
                        <li key={runner.id} className="flex items-center gap-1.5 px-1">
                          <span className="min-w-0 flex-1 truncate">
                            {runner.name}
                            {runner.absent ? <span className="text-muted-foreground"> · {t("did not start")}</span> : null}
                          </span>
                          <button
                            type="button"
                            className="underline"
                            onClick={() =>
                              move(
                                runner.id,
                                (knockout
                                  ? [...category.groups].sort((a, b) => a.runners.length - b.runners.length)[0]
                                  : category.groups.at(-1)
                                )?.letter ?? "A",
                              )
                            }
                          >
                            {knockout ? t("Promote") : t("Put in the last final")}
                          </button>
                        </li>
                      ))}
                    </ol>
                  </div>
                ) : null}
              </div>
            </section>
          ))}
          {plan && plan.plan.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              {heats
                ? t("Nobody is entered for this stage yet.")
                : knockout
                  ? t("No category runs this round: their fields go straight to a later one.")
                  : t("The qualification has no runners yet.")}
            </p>
          ) : null}
        </div>
        <RequestError error={error} />
        <DialogFooter className="items-center">
          {heats ? (
            <Button type="button" variant="outline" className="mr-auto" onClick={() => setSeed(Math.floor(Math.random() * 900_000) + 100_000)}>
              <ShuffleIcon aria-hidden />
              {t("Draw differently")}
            </Button>
          ) : null}
          {plan?.plan.some((category) => category.run && category.moved) ? (
            <label className="mr-auto flex cursor-pointer items-center gap-2 text-sm">
              <input type="checkbox" className="size-4" checked={again} onChange={(e) => setAgain(e.currentTarget.checked)} />
              {t("Change what has been run as well")}
            </label>
          ) : null}
          <span className="text-sm text-muted-foreground">
            {plan ? (changes === 0 ? t("Nothing would change.") : t("{count} changes", { count: changes })) : null}
          </span>
          <Button type="button" variant="ghost" onClick={close}>
            {t("Cancel")}
          </Button>
          <Button type="button" disabled={!plan || changes === 0 || startJob.isPending} loading={startJob.isPending} onClick={() => void apply()}>
            {t("Apply")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function MoveTo({ runner, now, letters, byHand, onMove, onUndo }: {
  runner: Runner;
  now: string;
  letters: string[];
  byHand: boolean;
  onMove: (to: string) => void;
  onUndo: () => void;
}) {
  const { t } = useFormatHost();
  return (
    <select
      aria-label={t("Final of {name}", { name: runner.name })}
      value={now}
      onChange={(e) => (e.currentTarget.value === "__undo" ? onUndo() : onMove(e.currentTarget.value))}
      className={cn("h-6 shrink-0 rounded border bg-card px-0.5 text-xs", byHand && "border-amber-500 font-semibold")}
    >
      {letters.map((letter) => (
        <option key={letter} value={letter}>{letter}</option>
      ))}
      <option value="out">{t("none")}</option>
      {byHand ? <option value="__undo">{t("by the result again")}</option> : null}
    </select>
  );
}
