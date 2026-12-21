import { orderedStages } from "@/lib/stageOrder";

import { useCollection } from "../common";
import { useFormatHost } from "../context";
import { otherClasses } from "./classMovePlan";
import type { Category } from "./courseMaps";

type Doc = Record<string, unknown> & { id?: string; name?: string; vacant?: boolean };

/**
 * **Who runs a round in a class other than their own** — said above the entries, by name and
 * round, because nothing else on the screen would: each of them is listed in both classes'
 * standings with no overall, and that should be somebody's decision, not a surprise on the
 * results board. A press opens the rounds to change them.
 */
export function ClassMovers({ onOpen }: { onOpen: (entry: Doc) => void }) {
  const { t } = useFormatHost();
  const competitors = useCollection<Doc>("competitors");
  const stages = useCollection<{ id?: string; name?: string; day?: number }>("stages");
  const categories = useCollection<Category>("categories");
  const ordered = orderedStages(stages.items);
  const ids = ordered.map((s) => String(s.id));
  const moved = competitors.items
    .filter((c) => c.vacant !== true)
    .map((entry) => ({ entry, others: otherClasses(entry, ids, categories.items) }))
    .filter((one) => one.others.length > 0);
  if (moved.length === 0) return null;
  const className = (id: string) => String(categories.items.find((c) => c.id === id)?.name ?? id);
  const stageName = (id: string) => String(ordered.find((s) => s.id === id)?.name || t("Stage"));
  return (
    <div className="grid gap-1.5 rounded-md border border-sky-500/40 bg-sky-500/10 px-3 py-2 text-sm">
      <span>{t("Running a round in another class — listed in each class they run in, with no overall:")}</span>
      <div className="flex flex-wrap gap-x-4 gap-y-1">
        {moved.map(({ entry, others }) => (
          <button key={entry.id} type="button" className="text-left underline-offset-4 hover:underline" onClick={() => onOpen(entry)}>
            <span className="font-medium">{entry.name || "—"}</span>{" "}
            <span className="text-muted-foreground">
              {others.map((o) => `${stageName(o.stageId)}: ${className(o.classId)}`).join(", ")}
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}
