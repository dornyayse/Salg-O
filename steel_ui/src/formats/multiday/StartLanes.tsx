import { PlusIcon, Trash2Icon } from "lucide-react";
import { useState } from "react";

import { useConfirm } from "@/components/Confirm";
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
import { Input } from "@/components/ui/input";
import { hexId } from "@/lib/randomId";
import { cn } from "@/lib/utils";

import { useFormatHost } from "../context";
import {
  type LaneClass,
  type LaneDraft,
  type LanePreset,
  proposedLanes,
  type StartLane,
} from "./laneClasses";

/**
 * **Arranging a round's start lanes**: which classes each person at the start ticks off.
 *
 * One card per lane, every class a chip in each: pressed in a lane it is that lane's — and no
 * other's, so a class is never called at two tables. Two shortcuts fill the lanes from what
 * the classes say (women and men; timed and free start) and the rest is pressing chips. Saved
 * as one act, for every device at the start.
 */
export function StartLanesDialog({
  stageId,
  lanes,
  classes,
  runners,
  close,
  onSaved,
}: {
  stageId: string;
  /** The round's lanes as they are saved. */
  lanes: StartLane[];
  /** The classes run in this round. */
  classes: LaneClass[];
  /** How many start in each class, by class id. */
  runners: Map<string, number>;
  close: () => void;
  onSaved: () => Promise<void> | void;
}) {
  const { api, t } = useFormatHost();
  const confirm = useConfirm();
  const [drafts, setDrafts] = useState<LaneDraft[]>(() =>
    lanes.map((lane) => ({
      id: String(lane.id),
      name: String(lane.name ?? ""),
      category_ids: (lane.category_ids ?? []).filter((id) => classes.some((c) => c.id === id)),
    })),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const fresh = (name: string, category_ids: string[] = []): LaneDraft => ({
    id: `${stageId}-${hexId().slice(0, 12)}`,
    name,
    category_ids,
  });
  const fill = async (kind: LanePreset) => {
    if (drafts.length > 0) {
      const yes = await confirm({
        title: t("Replace the lanes?"),
        description: t("The lanes arranged so far are replaced by the proposed ones. Nothing is saved until you press Save."),
        confirmLabel: t("Replace"),
      });
      if (!yes) return;
    }
    setDrafts(
      proposedLanes(kind, classes, {
        women: t("Women"),
        men: t("Men"),
        other: t("Other classes"),
        free: t("Free start"),
        timed: t("With a start time"),
      }).map((lane) => fresh(lane.name, lane.category_ids)),
    );
  };
  /** Pressed in a lane: the class is that lane's alone; pressed again, nobody's. */
  const toggle = (laneId: string, classId: string) =>
    setDrafts((all) =>
      all.map((lane) => {
        const has = lane.category_ids.includes(classId);
        if (lane.id !== laneId) return has ? { ...lane, category_ids: lane.category_ids.filter((c) => c !== classId) } : lane;
        return { ...lane, category_ids: has ? lane.category_ids.filter((c) => c !== classId) : [...lane.category_ids, classId] };
      }),
    );

  const placed = new Set(drafts.flatMap((lane) => lane.category_ids));
  const loose = classes.filter((c) => !placed.has(String(c.id)));
  const unnamed = drafts.some((lane) => !lane.name.trim());
  const count = (ids: string[]) => ids.reduce((n, id) => n + (runners.get(id) ?? 0), 0);

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.operation(
        t("Arranged the start lanes"),
        async () => {
          const kept = new Set(drafts.map((lane) => lane.id));
          for (const lane of lanes) {
            if (!kept.has(String(lane.id))) await api.remove("start_lanes", String(lane.id));
          }
          for (const [order, lane] of drafts.entries()) {
            await api.update("start_lanes", lane.id, {
              id: lane.id,
              stage_id: stageId,
              name: lane.name.trim(),
              order,
              category_ids: lane.category_ids,
            });
          }
        },
        "start_lanes.arrange",
      );
      await onSaved();
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && close()}>
      <DialogContent className="max-h-[92dvh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{t("Start lanes")}</DialogTitle>
          <DialogDescription>
            {t("Share the classes out among the people at the start. Each device then chooses the lane it serves and sees only that lane's runners.")}
          </DialogDescription>
        </DialogHeader>

        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={() => void fill("sex")}>
            {t("Women and men")}
          </Button>
          <Button size="sm" variant="outline" onClick={() => void fill("free")}>
            {t("Timed and free start")}
          </Button>
          <Button size="sm" variant="outline" onClick={() => setDrafts((all) => [...all, fresh("")])}>
            <PlusIcon className="size-4" aria-hidden />
            {t("Empty lane")}
          </Button>
        </div>

        {drafts.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {t("No lanes yet: every device at the start sees every runner.")}
          </p>
        ) : null}

        <div className="grid gap-3">
          {drafts.map((lane) => (
            <section key={lane.id} className="grid gap-2 rounded-md border p-3">
              <div className="flex items-center gap-2">
                <Input
                  value={lane.name}
                  placeholder={t("Name of the lane")}
                  aria-label={t("Name of the lane")}
                  aria-invalid={!lane.name.trim()}
                  className="h-9 font-medium"
                  onChange={(e) => {
                    const name = e.currentTarget.value;
                    setDrafts((all) => all.map((l) => (l.id === lane.id ? { ...l, name } : l)));
                  }}
                />
                <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
                  {t("{n} runners", { n: count(lane.category_ids) })}
                </span>
                <Button
                  size="icon"
                  variant="ghost"
                  className="size-9 shrink-0"
                  aria-label={t("Remove the lane")}
                  onClick={() => setDrafts((all) => all.filter((l) => l.id !== lane.id))}
                >
                  <Trash2Icon className="size-4" aria-hidden />
                </Button>
              </div>
              <div className="flex flex-wrap gap-1.5">
                {classes.map((c) => {
                  const id = String(c.id);
                  const here = lane.category_ids.includes(id);
                  const elsewhere = !here && placed.has(id);
                  return (
                    <button
                      key={id}
                      type="button"
                      aria-pressed={here}
                      onClick={() => toggle(lane.id, id)}
                      className={cn(
                        "min-h-9 cursor-pointer rounded-full border px-3 text-sm transition-colors",
                        here
                          ? "border-primary bg-primary text-primary-foreground"
                          : elsewhere
                            ? "border-dashed text-muted-foreground/60"
                            : "hover:bg-muted",
                      )}
                    >
                      {c.name || id}
                    </button>
                  );
                })}
              </div>
            </section>
          ))}
        </div>

        {drafts.length > 0 && loose.length > 0 ? (
          <p className="text-sm text-amber-700 dark:text-amber-300">
            {t("In no lane, so only a device serving every lane sees them: {classes}", {
              classes: loose.map((c) => c.name || c.id).join(", "),
            })}
          </p>
        ) : null}

        <RequestError error={error} />
        <DialogFooter>
          <Button variant="ghost" disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button disabled={busy || unnamed} loading={busy} onClick={() => void save()}>
            {t("Save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
