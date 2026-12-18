import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";

import { ErrorLine, Section, useCollection } from "../common";
import { useFormatHost } from "../context";
import { RegisterFill } from "../RegisterFill";
import { exportFileName } from "../table";
import { download } from "./download";
import { enters } from "./rounds";
import { classIn, enterable, type SplitCategory } from "./stageClasses";

interface Entry {
  id?: string;
  name?: string;
  category_id?: string;
  vacant?: boolean;
  iof_id?: string;
  stage_ids?: string[];
  round_classes?: Record<string, string>;
}

const FILLS = ["iof_id"];

/** What the IOF's system calls an elite class, by how the category is named here; none for others. */
function rankedAs(name: string): string | null {
  const elite = /^([FMNWD])\s*(21|20|18)\s*E$/i.exec(name.trim());
  return elite ? `${/[FM]/i.test(elite[1]) ? "M" : "W"}${elite[2]}E` : null;
}

/**
 * **Results for the IOF's world ranking**, beside the list MTFSZ takes and apart from it
 * (`exchange::export_world_ranking`): the elite classes alone, under the names they have in IOF
 * Eventor, by IOF id. Who has none cannot be in the file, so they are named before it is made.
 */
export function WorldRankingExport({ stageId, stage }: { stageId: string; stage?: string | null }) {
  const { api, t, can, event } = useFormatHost();
  const categories = useCollection<SplitCategory & { name?: string }>("categories");
  const entries = useCollection<Entry>("competitors");
  const [names, setNames] = useState<Record<string, string>>({});
  const [chosen, setChosen] = useState<Record<string, boolean>>({});
  const [filling, setFilling] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const here = entries.items.filter((e) => e.vacant !== true && enters(e, stageId));
  const running = new Set(here.map((e) => classIn(e, stageId)));
  const bases = new Set(enterable(categories.items).map((c) => c.id));
  // A category run in finals goes as those: the A final is the race the ranking is of.
  const offered = categories.items
    .filter((c) => running.has(String(c.id)))
    .map((c) => {
      const base = bases.has(c.id) ? c : (categories.items.find((b) => b.id === c.base) ?? c);
      return { id: String(c.id), name: String(c.name ?? ""), as: rankedAs(String(base.name ?? "")) };
    });
  const picked = offered.filter((c) => chosen[c.id] ?? c.as !== null);
  const missing = here.filter((e) => picked.some((c) => c.id === classIn(e, stageId)) && !String(e.iof_id ?? "").trim());

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      const xml = await api.call<string>("export_world_ranking", {
        stage_id: stageId,
        classes: picked.map((c) => ({ category_id: c.id, name: (names[c.id] ?? c.as ?? c.name).trim() })),
      });
      download(exportFileName([event.name, stage], "world-ranking.xml"), xml);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section
      title={t("World ranking")}
      description={t("For a world ranking event: the results to upload to IOF Eventor. Each class has to have the name it has there.")}
    >
      {offered.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("Nobody is entered for this stage yet.")}</p>
      ) : (
        <ul className="grid max-h-72 gap-1.5 overflow-y-auto">
          {offered.map((category) => {
            const on = picked.includes(category);
            return (
              <li key={category.id} className="flex min-h-9 flex-wrap items-center gap-3 text-sm">
                <label className="flex min-w-28 cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="size-4"
                    checked={on}
                    onChange={(e) => {
                      const now = e.currentTarget.checked;
                      setChosen((was) => ({ ...was, [category.id]: now }));
                    }}
                  />
                  {category.name}
                </label>
                {on ? (
                  <Input
                    className="h-8 w-36"
                    aria-label={t("{class} in IOF Eventor", { class: category.name })}
                    value={names[category.id] ?? category.as ?? category.name}
                    onChange={(e) => {
                      const name = e.currentTarget.value;
                      setNames((was) => ({ ...was, [category.id]: name }));
                    }}
                  />
                ) : null}
              </li>
            );
          })}
        </ul>
      )}
      {missing.length > 0 ? (
        <div className="grid justify-items-start gap-2 text-sm text-amber-700 dark:text-amber-300">
          <p>
            {t("{count} runners have no IOF id and will not be in the file: {names}", {
              count: missing.length,
              names: missing.slice(0, 8).map((e) => e.name ?? "").join(", ") + (missing.length > 8 ? " …" : ""),
            })}
          </p>
          {can.manage ? (
            <Button type="button" size="sm" variant="outline" onClick={() => setFilling(true)}>
              {t("Find IOF ids in the register…")}
            </Button>
          ) : null}
        </div>
      ) : null}
      <div>
        <Button type="button" variant="outline" disabled={busy || picked.length === 0} loading={busy} onClick={() => void save()}>
          {t("Results for the world ranking, as IOF XML")}
        </Button>
      </div>
      <ErrorLine error={error} />
      {filling ? (
        <Dialog open onOpenChange={(open) => !open && setFilling(false)}>
          <DialogContent>
            <DialogHeader>
              <DialogTitle>{t("IOF ids from the register")}</DialogTitle>
            </DialogHeader>
            <RegisterFill
              close={() => {
                setFilling(false);
                void entries.reload();
              }}
              fields={FILLS}
              sourced
            />
          </DialogContent>
        </Dialog>
      ) : null}
    </Section>
  );
}
