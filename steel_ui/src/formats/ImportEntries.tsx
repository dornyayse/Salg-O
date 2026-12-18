import { useState } from "react";

import { type RegistryHit, matchRegister, registerPatch, withSource } from "@/api/registry";
import { Button } from "@/components/ui/button";

import { useFormatHost } from "./context";
import { ErrorLine } from "./common";
import { FILE_INPUT_CLASS } from "./table";

/**
 * An entry list from the rest of the sport, in the entries grid's own toolbar.
 *
 * Classes named in the file that the event does not have are created first, because a
 * competitor needs the id of the class they entered; the whole thing is one operation, so an
 * import that turns out to be the wrong file is one press to undo.
 *
 * A re-import **updates** the people already entered rather than entering them twice — the
 * comparing is `steel_formats::exchange::plan_import`.
 */
export function ImportEntries({
  close,
}: {
  close: () => void;
}) {
  const { api, t, event } = useFormatHost();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [summary, setSummary] = useState<string | null>(null);

  const importFile = async (file: File) => {
    setBusy(true);
    setSummary(null);
    try {
      const xml = await file.text();
      const plan = await api.call<{
        categories?: { name: string }[];
        /** Existing classes, given the entry system's id for them (`iof_id`). */
        category_updates?: { id: string; changes: Record<string, unknown> }[];
        create?: Record<string, unknown>[];
        update?: { id: string; changes: Record<string, unknown>; category_name?: string }[];
        unchanged?: number;
        kept_cards?: number;
        /** Entries emptied into vacant places, as whole documents — see `plan_import`. */
        replace?: ({ id: string } & Record<string, unknown>)[];
        /** Newcomers put into a vacant place of their class. */
        filled?: number;
        /** People moved to another class, into a vacant place there. */
        moved?: number;
        source?: string;
      }>("import_entries", { xml });
      const missing = plan.categories ?? [];
      const existing = await api.list<{ id: string; name: string } & Record<string, unknown>>(
        "categories",
      );
      const byName = new Map<string, string>(existing.map((c) => [String(c.name).trim(), c.id]));
      // Whole documents, because `update` replaces: the file's changes go on top of what is
      // stored, so a status set at the desk survives a re-import.
      const held = new Map<string, Record<string, unknown>>(
        (await api.list<{ id: string }>("competitors")).map((c) => [c.id, c]),
      );

      // Everybody the file brings, as they will be stored — the new ones and the changed ones —
      // looked up in the register, so what the file left blank can come from there.
      const source = plan.source ?? "IOF XML";
      const incoming: Record<string, unknown>[] = [
        ...(plan.create ?? []),
        ...(plan.update ?? []).map((u) => ({ ...held.get(u.id), ...u.changes })),
      ];
      let found: Record<string, RegistryHit> = {};
      let registerMissing = false;
      try {
        found = await matchRegister(
          event.id,
          incoming.map((person, i) => ({
            key: String(i),
            name: `${String(person.last_name ?? "")} ${String(person.first_name ?? "")}`.trim() || String(person.name ?? ""),
            club: blank(person.club) ? null : String(person.club),
            birth_year: typeof person.birth_year === "number" ? person.birth_year : null,
            person_id: blank(person.person_id) ? null : String(person.person_id),
          })),
        );
      } catch {
        // No register where this event lives (a venue machine): the file alone is imported.
        registerMissing = true;
      }
      // A card the register offers is not given to a second entry.
      const cards = new Set(
        [...held.values(), ...incoming].map((p) => String(p.si_card ?? "").trim()).filter(Boolean),
      );
      let matched = 0;
      /** The file's values, with the register's where the file had none, and where they came from. */
      const complete = (person: Record<string, unknown>, i: number): Record<string, unknown> => {
        let next: Record<string, unknown> = { ...person, data_source: withSource(person.data_source, source) };
        const hit = found[String(i)];
        if (!hit) return next;
        const offered = registerPatch(hit, REGISTER_FIELDS);
        const filling = Object.fromEntries(Object.entries(offered).filter(([field]) => blank(person[field])));
        if (typeof filling.si_card === "string") {
          if (cards.has(filling.si_card.trim())) delete filling.si_card;
          else cards.add(filling.si_card.trim());
        }
        matched += 1;
        next = { ...next, ...filling, data_source: withSource(next.data_source, hit.source) };
        return next;
      };

      let created = 0;
      let updated = 0;
      let skipped = 0;
      await api.operation(t("Imported an entry list"), async () => {
        for (const category of missing) {
          const made = await api.create<{ id: string }>("categories", category);
          byName.set(String(category.name).trim(), made.id);
        }
        // Whole documents again: `update` replaces, and a class is more than its id.
        for (const change of plan.category_updates ?? []) {
          const current = existing.find((c) => c.id === change.id);
          if (current) await api.update("categories", change.id, { ...current, ...change.changes });
        }
        for (const [i, { category_name, ...given }] of (plan.create ?? []).entries()) {
          const person = complete(given, i);
          const categoryId = byName.get(String(category_name).trim());
          // A class that could not be created — a name the format refused. Counted rather
          // than dropped quietly: a missing entry is somebody not on the list on the day.
          if (!categoryId) {
            skipped += 1;
            continue;
          }
          // What the file left blank is left out rather than written as an empty field.
          const fields = Object.fromEntries(
            Object.entries(person).filter(([, value]) => value !== null && value !== undefined && value !== ""),
          );
          await api.create("competitors", { ...fields, category_id: categoryId });
          created += 1;
        }
        // Before the updates: the place somebody leaves is emptied first, so their card is never
        // held by two entries at once.
        for (const { id, ...doc } of plan.replace ?? []) {
          await api.update("competitors", id, { id, ...doc });
        }
        const offset = plan.create?.length ?? 0;
        for (const [i, change] of (plan.update ?? []).entries()) {
          const current = held.get(change.id);
          if (!current) {
            skipped += 1;
            continue;
          }
          const next = complete({ ...current, ...change.changes }, offset + i);
          if (change.category_name) {
            const categoryId = byName.get(String(change.category_name).trim());
            if (!categoryId) {
              skipped += 1;
              continue;
            }
            next.category_id = categoryId;
          }
          await api.update("competitors", change.id, next);
          updated += 1;
        }
      }, "entries.import");
      setError(null);
      const kept = plan.kept_cards ?? 0;
      setSummary(
        [
          t(
            "Added {created}, updated {updated}, unchanged {unchanged}, skipped {skipped}. Created {categories} categories.",
            {
              created,
              updated,
              unchanged: plan.unchanged ?? 0,
              skipped,
              categories: missing.length,
            },
          ),
          registerMissing
            ? t("The register could not be reached, so nothing was looked up in it.")
            : t("{matched} of them were found in the register, which filled in what the file left blank.", {
                matched,
              }),
          (plan.filled ?? 0) + (plan.moved ?? 0) > 0
            ? t("{filled} took a vacant place in their category, {moved} moved to another category into one.", {
                filled: plan.filled ?? 0,
                moved: plan.moved ?? 0,
              })
            : null,
          kept > 0
            ? t(
                "{kept} card numbers were left as they are, because those runners have already been read on them.",
                { kept },
              )
            : null,
        ]
          .filter(Boolean)
          .join(" "),
      );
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
        aria-label={t("Entry list")}
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          // Cleared so choosing the same file twice fires a change event again.
          e.currentTarget.value = "";
          if (file) void importFile(file);
        }}
      />
      <p className="text-xs text-muted-foreground">
        {t(
          "Categories named in the file are created if the event does not have them. People already entered — found by their entry id, their SI card or their name — are updated from the file rather than entered twice; nobody is removed, and a status set here is kept. Each person is also looked up in the competitor register, which fills in what the file left blank.",
        )}
      </p>
      {summary ? <p className="text-sm">{summary}</p> : null}
      <ErrorLine error={error} />
      <div className="flex gap-2">
        <Button variant="ghost" onClick={close}>
          {summary ? t("Done") : t("Close")}
        </Button>
      </div>
    </div>
  );
}

const blank = (value: unknown) => value === null || value === undefined || String(value).trim() === "";

/** What the register may fill on an imported entry, where the file left it blank. */
const REGISTER_FIELDS: ReadonlySet<string> = new Set(["si_card", "birth_year", "club", "sex", "register_id", "person_id"]);
