import { useQuery } from "@tanstack/react-query";
import { PlusIcon, TriangleAlertIcon, XIcon } from "lucide-react";
import { useMemo, useState } from "react";

import { useStartJob } from "@/api/jobs";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { FileButton } from "../FileButton";

interface Check {
  together: { class: string; first: string; second: string }[];
  short: { class: string; interval: number; minimum: number }[];
  /** The rulebook the intervals are measured by. */
  rules: string;
}

/**
 * What the stored list does not keep to (`check_start_list`): club-mates one after another on a
 * course, and intervals under the rules'. Nothing is said of a list that keeps to both.
 */
export function StartListCheck({ stageId }: { stageId: string }) {
  const { api, event, t } = useFormatHost();
  const check = useQuery({
    queryKey: ["event-runs", event.id, "start-list-check", stageId],
    queryFn: () => api.call<Check>("check_start_list", { stage_id: stageId }),
    staleTime: 2_000,
  });
  const { together = [], short = [], rules = "" } = check.data ?? {};
  if (together.length === 0 && short.length === 0) return null;
  return (
    <div className="grid gap-1 rounded-md border border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-900 dark:text-amber-100">
      {together.length > 0 ? (
        <p className="flex gap-2">
          <TriangleAlertIcon className="mt-0.5 size-4 shrink-0" aria-hidden />
          <span>
            {t("{count} pairs of club-mates start one after another on the same course: {names}.", {
              count: together.length,
              names: together
                .slice(0, 3)
                .map((pair) => `${pair.first} – ${pair.second} (${pair.class})`)
                .join(", ") + (together.length > 3 ? " …" : ""),
            })}
          </span>
        </p>
      ) : null}
      {short.length > 0 ? (
        <p className="flex gap-2">
          <TriangleAlertIcon className="mt-0.5 size-4 shrink-0" aria-hidden />
          <span>
            {t("Shorter intervals than the rules ask for ({rules}): {classes}.", {
              rules,
              classes: short.map((s) => t("{class} {interval} min, at least {minimum}", { class: s.class, interval: s.interval, minimum: s.minimum })).join("; "),
            })}
          </span>
        </p>
      ) : null}
    </div>
  );
}

/** Reads a ranking onto the entries, for the red group and the seeding of heats. */
export function RankingImport({ onStarted }: { onStarted: (jobId: string) => void }) {
  const { api, event, t } = useFormatHost();
  const entries = useCollection<{ ranking?: number; world_ranking?: number }>("competitors");
  const startJob = useStartJob(event.id);
  const [found, setFound] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const ranked = entries.items.filter((e) => e.ranking).length;
  const world = entries.items.filter((e) => e.world_ranking).length;
  const read = async (file: File, list: "year" | "world") => {
    setError(null);
    try {
      const input = { text: await file.text(), list };
      const plan = await api.call<{ ranked: unknown[]; unknown: number }>("read_ranking", input);
      setFound(t("{count} entries found on the list; {unknown} people on it are not entered.", { count: plan.ranked.length, unknown: plan.unknown }));
      if (plan.ranked.length === 0) return;
      const job = await startJob.mutateAsync({ kind: "plugin_function", plugin_id: "multiday", function: "read_ranking", input, label: t("Read a ranking") });
      onStarted(job.id);
    } catch (err) {
      setError(err);
    }
  };
  return (
    <div className="grid gap-2 rounded-md border p-3">
      <p className="text-sm">
        {t("{ranked} entries have a ranking place, {world} a world ranking place.", { ranked, world })}
      </p>
      <div className="flex flex-wrap gap-2">
        <FileButton accept=".csv,.txt,text/csv,text/plain" onFile={(file) => void read(file, "year")}>
          {t("Read the ranking…")}
        </FileButton>
        <FileButton accept=".csv,.txt,text/csv,text/plain" onFile={(file) => void read(file, "world")}>
          {t("Read the world ranking…")}
        </FileButton>
      </div>
      <p className="text-xs text-muted-foreground">
        {t("A CSV file whose first line names its columns: Name, and where it has them Rank, Id and Birth year.")}
      </p>
      {found ? <p className="text-sm">{found}</p> : null}
      <RequestError error={error} />
    </div>
  );
}

interface Link {
  id?: string;
  clubs?: string[];
}

/**
 * **Clubs that count as one** when club-mates are kept apart: a club and its youth club, say.
 * The organiser's judgement, kept where only managers read it (`club_links`).
 */
export function ClubLinks({ close }: { close: () => void }) {
  const { api, t } = useFormatHost();
  const links = useCollection<Link>("club_links");
  const entries = useCollection<{ club?: string; vacant?: boolean }>("competitors");
  const clubs = useMemo(
    () => [...new Set(entries.items.map((e) => (e.club ?? "").trim()).filter(Boolean))].sort((a, b) => a.localeCompare(b)),
    [entries.items],
  );
  const [pair, setPair] = useState<[string, string]>(["", ""]);
  const [error, setError] = useState<unknown>(null);
  const act = async (work: () => Promise<unknown>) => {
    setError(null);
    try {
      await work();
      await links.reload();
      setPair(["", ""]);
    } catch (err) {
      setError(err);
    }
  };
  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("Clubs that count as one")}</DialogTitle>
          <DialogDescription>
            {t("The draw keeps their runners apart as if they were club-mates. Only the race's managers see this list; no start list or export mentions it.")}
          </DialogDescription>
        </DialogHeader>
        <ul className="grid gap-2">
          {links.items.map((link) => (
            <li key={link.id} className="flex items-center gap-2 rounded-md border px-3 py-1.5 text-sm">
              <span className="min-w-0 flex-1">{(link.clubs ?? []).join(" = ")}</span>
              <Button size="icon" variant="ghost" aria-label={t("Remove this link")} onClick={() => void act(() => api.remove("club_links", String(link.id)))}>
                <XIcon aria-hidden />
              </Button>
            </li>
          ))}
        </ul>
        <div className="grid gap-2 sm:grid-cols-[1fr_1fr_auto] sm:items-end">
          {([0, 1] as const).map((i) => (
            <div key={i} className="grid min-w-0 gap-1.5">
              <Label htmlFor={`link-${i}`}>{i === 0 ? t("Club") : t("counts as one with")}</Label>
              <Select value={pair[i]} onValueChange={(club) => setPair((now) => (i === 0 ? [club, now[1]] : [now[0], club]))}>
                <SelectTrigger id={`link-${i}`} className="w-full min-w-0">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {clubs
                    .filter((club) => club !== pair[1 - i])
                    .map((club) => (
                      <SelectItem key={club} value={club}>
                        {club}
                      </SelectItem>
                    ))}
                </SelectContent>
              </Select>
            </div>
          ))}
          <Button type="button" variant="outline" disabled={!pair[0] || !pair[1]} onClick={() => void act(() => api.create("club_links", { clubs: pair }))}>
            <PlusIcon aria-hidden />
            {t("Link")}
          </Button>
        </div>
        <RequestError error={error} />
        <DialogFooter>
          <Button type="button" onClick={close}>
            {t("Done")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
