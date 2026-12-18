import { useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

import { useFormatHost } from "../context";
import { ErrorLine } from "../common";
import { FILE_INPUT_CLASS } from "../table";

/** One class of the file, as `read_class_ids` planned it. */
interface FileClass {
  name: string;
  iof_id: string;
  /** The event's class it was matched onto by name, if any. */
  category_id: string | null;
}

interface Plan {
  creator?: string | null;
  event?: string | null;
  classes: FileClass[];
  categories: { id: string; name: string; iof_id: string }[];
}

/** The picker's choice for a file class that goes onto none of the event's. */
const SKIP = "";

/**
 * The entry system's class ids, read off any IOF XML list and put onto the event's classes.
 *
 * An exported start list carries each class's `iof_id` so that system can match it; classes
 * made by hand, or before the import kept the id, have none. The file's classes are matched by
 * name (`read_class_ids`), and the table is the place to put one onto another class or to
 * correct the id before anything is written. One operation, so one press undoes it.
 */
export function ImportClassIds({ close }: { close: () => void }) {
  const { api, t } = useFormatHost();
  const [plan, setPlan] = useState<Plan | null>(null);
  // The file class's name → the event's class it goes onto, and the id it writes there.
  const [onto, setOnto] = useState<Record<string, string>>({});
  const [ids, setIds] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [summary, setSummary] = useState<string | null>(null);

  const read = async (file: File) => {
    setBusy(true);
    setSummary(null);
    try {
      const answer = await api.call<Plan>("read_class_ids", { xml: await file.text() });
      setPlan(answer);
      setOnto(Object.fromEntries(answer.classes.map((c) => [c.name, c.category_id ?? SKIP])));
      setIds(Object.fromEntries(answer.classes.map((c) => [c.name, c.iof_id])));
      setError(null);
    } catch (err) {
      setPlan(null);
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const held = new Map((plan?.categories ?? []).map((c) => [c.id, c]));
  // Which event class a row already goes onto, so no two rows write one class.
  const takenBy = new Map<string, string>();
  for (const c of plan?.classes ?? []) if (onto[c.name]) takenBy.set(onto[c.name], c.name);
  const writes = (plan?.classes ?? [])
    .map((c) => ({ name: c.name, to: onto[c.name] ?? SKIP, id: (ids[c.name] ?? "").trim() }))
    .filter((w) => w.to !== SKIP && w.id !== "" && held.get(w.to)?.iof_id !== w.id);

  const write = async () => {
    if (writes.length === 0) return;
    setBusy(true);
    try {
      // Whole documents: `update` replaces, and a class is more than its id.
      const current = new Map(
        (await api.list<{ id: string } & Record<string, unknown>>("categories")).map((c) => [c.id, c]),
      );
      let changed = 0;
      await api.operation(t("Set the categories' IOF ids"), async () => {
        for (const w of writes) {
          const doc = current.get(w.to);
          if (!doc) continue;
          await api.update("categories", w.to, { ...doc, iof_id: w.id });
          changed += 1;
        }
      }, "categories.iof_ids");
      setSummary(t("{count} categories were given their IOF id.", { count: changed }));
      setPlan(null);
      setError(null);
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid gap-3">
      <input
        type="file"
        accept=".xml,application/xml,text/xml"
        disabled={busy}
        className={FILE_INPUT_CLASS}
        aria-label={t("IOF XML file")}
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          // Cleared so choosing the same file twice fires a change event again.
          e.currentTarget.value = "";
          if (file) void read(file);
        }}
      />
      {summary ? <p className="text-sm">{summary}</p> : null}
      <ErrorLine error={error} />

      {plan ? (
        <div className="grid gap-3 rounded-md border p-3">
          {plan.creator || plan.event ? (
            <p className="text-xs text-muted-foreground">
              {[plan.event, plan.creator].filter(Boolean).join(" · ")}
            </p>
          ) : null}
          {plan.classes.length === 0 ? (
            <p className="text-sm">{t("The file names no categories.")}</p>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full border-collapse text-sm">
                <thead>
                  <tr className="border-b text-left text-[0.7rem] uppercase tracking-wide text-muted-foreground">
                    <th className="py-1.5 pr-3 font-medium">{t("In the file")}</th>
                    <th className="py-1.5 pr-3 font-medium">{t("Category")}</th>
                    <th className="py-1.5 pr-3 font-medium">{t("IOF id")}</th>
                    <th className="py-1.5 pr-3 font-medium">{t("Now")}</th>
                  </tr>
                </thead>
                <tbody>
                  {plan.classes.map((c) => {
                    const to = onto[c.name] ?? SKIP;
                    const id = ids[c.name] ?? "";
                    const now = to ? (held.get(to)?.iof_id ?? "") : "";
                    const changes = to !== SKIP && id.trim() !== "" && now !== id.trim();
                    return (
                      <tr key={c.name} className={`border-b last:border-b-0 ${to ? "" : "opacity-50"}`}>
                        <td className="py-1.5 pr-3 font-medium">{c.name}</td>
                        <td className="py-1.5 pr-3">
                          <select
                            className="h-8 max-w-[11rem] rounded-md border border-input bg-background px-2 text-sm"
                            value={to}
                            aria-label={t("Category for {name}", { name: c.name })}
                            onChange={(e) => {
                              const value = e.currentTarget.value;
                              setOnto((current) => ({ ...current, [c.name]: value }));
                            }}
                          >
                            <option value={SKIP}>{t("— leave out —")}</option>
                            {plan.categories.map((category) => {
                              const other = takenBy.get(category.id);
                              const taken = other !== undefined && other !== c.name;
                              return (
                                <option key={category.id} value={category.id} disabled={taken}>
                                  {taken
                                    ? t("{name} (taken by {other})", { name: category.name, other })
                                    : category.name}
                                </option>
                              );
                            })}
                          </select>
                        </td>
                        <td className="py-1.5 pr-3">
                          <Input
                            className="h-8 w-28 font-mono"
                            value={id}
                            disabled={!to}
                            aria-label={t("IOF id for {name}", { name: c.name })}
                            onChange={(e) => {
                              const value = e.currentTarget.value;
                              setIds((current) => ({ ...current, [c.name]: value }));
                            }}
                          />
                        </td>
                        <td className="py-1.5 pr-3 font-mono text-xs text-muted-foreground">
                          {now || "—"}
                          {changes ? (
                            <Badge className="ml-1.5 bg-emerald-600 text-white hover:bg-emerald-600">
                              {t("changes")}
                            </Badge>
                          ) : null}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={write} disabled={busy || writes.length === 0} loading={busy}>
              {t("Set {count} IOF ids", { count: writes.length })}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setPlan(null)} disabled={busy}>
              {t("Cancel")}
            </Button>
          </div>
        </div>
      ) : null}

      <div className="flex gap-2">
        <Button variant="ghost" onClick={close}>
          {summary ? t("Done") : t("Close")}
        </Button>
      </div>
    </div>
  );
}
