import { useState } from "react";

import { Button } from "@/components/ui/button";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { enters } from "./rounds";
import { classIn } from "./stageClasses";

interface Row {
  id?: string;
  stage_id?: string;
  category_id?: string;
  competitor_id?: string | null;
  start_minute?: number;
  method?: string;
}

interface Entry {
  id?: string;
  name?: string;
  category_id?: string;
  vacant?: boolean;
  stage_ids?: string[];
  round_classes?: Record<string, string>;
}

/**
 * **Where a drawn round and its entries have come apart** — an entry taken off the round
 * after the draw still holds a minute on it, and one put on the round after the draw has
 * none. The server already leaves the first off every list a runner or the start sees; what
 * is left is the organiser's list, and the second case, which nothing can fix but a minute.
 *
 * A late entry takes **a spare place in their class** first — the minute a map was printed
 * for, which is what a spare place is — and the spare place goes, its map now theirs. With
 * none left they go after the last start in their class, one interval on (the class's own gap
 * between its last two starts, else a minute), rather than a redraw that would move everybody
 * who has already been told their time.
 */
export function StartListGaps({ stageId, rows, entries, onChanged }: {
  stageId: string;
  rows: Row[];
  entries: Entry[];
  onChanged: () => void;
}) {
  const { api, t, can } = useFormatHost();
  const categories = useCollection<{ id?: string; free_start?: boolean | string }>("categories");
  const [busy, setBusy] = useState(false);
  if (rows.length === 0 || !can.manage) return null;
  const byId = new Map(entries.map((e) => [String(e.id), e]));
  const free = new Set(
    categories.items.filter((c) => c.free_start === true || c.free_start === "true").map((c) => String(c.id)),
  );
  const listed = new Set(rows.map((r) => String(r.competitor_id ?? "")));
  const stale = rows.filter((r) => {
    const entry = byId.get(String(r.competitor_id ?? ""));
    return entry !== undefined && !enters(entry, stageId);
  });
  const unlisted = entries.filter(
    (e) => !e.vacant && enters(e, stageId) && !free.has(classIn(e, stageId)) && !listed.has(String(e.id)),
  );
  if (stale.length === 0 && unlisted.length === 0) return null;

  const run = async (label: string, work: () => Promise<void>) => {
    setBusy(true);
    try {
      await api.operation(label, work);
      onChanged();
    } finally {
      setBusy(false);
    }
  };

  const removeStale = () =>
    run(t("Removed starts of entries not in this round"), async () => {
      for (const row of stale) if (row.id) await api.remove("start_list", row.id);
    });

  // This round's spare places by class, each with the row that holds its minute.
  const spares = new Map<string, { entry: Entry; row: Row }[]>();
  for (const row of rows) {
    const entry = byId.get(String(row.competitor_id ?? ""));
    if (!entry?.vacant || !enters(entry, stageId)) continue;
    const cls = String(row.category_id ?? classIn(entry, stageId));
    spares.set(cls, [...(spares.get(cls) ?? []), { entry, row }]);
  }
  for (const held of spares.values()) held.sort((a, b) => (a.row.start_minute ?? 0) - (b.row.start_minute ?? 0));

  const placeUnlisted = () =>
    run(t("Late entries placed on the start list"), async () => {
      const nextIn = new Map<string, number>();
      for (const entry of unlisted) {
        const cls = classIn(entry, stageId);
        const spare = spares.get(cls)?.shift();
        if (spare?.row.id && spare.entry.id) {
          await api.update("start_list", spare.row.id, { ...spare.row, competitor_id: entry.id, method: "late" });
          await api.remove("competitors", spare.entry.id);
          continue;
        }
        let next = nextIn.get(cls);
        if (next === undefined) {
          const minutes = rows
            .filter((r) => String(r.category_id) === cls && typeof r.start_minute === "number")
            .map((r) => r.start_minute as number)
            .sort((a, b) => a - b);
          const last = minutes.at(-1);
          const gap = minutes.length > 1 ? Math.max(1, last! - minutes.at(-2)!) : 1;
          next = last === undefined ? 0 : last + gap;
          nextIn.set(cls, next);
          nextIn.set(`${cls}:gap`, gap);
        }
        await api.create("start_list", {
          stage_id: stageId,
          category_id: cls,
          competitor_id: entry.id,
          start_minute: next,
          method: "late",
        });
        nextIn.set(cls, next + (nextIn.get(`${cls}:gap`) ?? 1));
      }
    });

  return (
    <div className="grid gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
      {stale.length > 0 ? (
        <div className="flex flex-wrap items-center gap-2">
          <span>
            {t("{n} on this list no longer run this round: {names}", {
              n: stale.length,
              names: stale.map((r) => byId.get(String(r.competitor_id))?.name || "—").join(", "),
            })}
          </span>
          <Button type="button" size="sm" variant="outline" className="ml-auto h-7" disabled={busy} onClick={() => void removeStale()}>
            {t("Take them off the list")}
          </Button>
        </div>
      ) : null}
      {unlisted.length > 0 ? (
        <div className="flex flex-wrap items-center gap-2">
          <span>
            {t("{n} entered for this round have no start time: {names}", {
              n: unlisted.length,
              names: unlisted.map((e) => e.name || "—").join(", "),
            })}
          </span>
          <Button type="button" size="sm" variant="outline" className="ml-auto h-7" disabled={busy} onClick={() => void placeUnlisted()}>
            {t("Add them after their class")}
          </Button>
        </div>
      ) : null}
    </div>
  );
}
