import * as React from "react";

import { type RegistryHit, matchRegister, registerPatch, withSource } from "@/api/registry";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";

import { useFormatHost } from "./context";

type Entry = Record<string, unknown> & { id?: string };

/** What filling found for one entry: who it is in the register, and what it would write. */
interface Fill {
  entry: Entry;
  hit: RegistryHit;
  patch: Record<string, unknown>;
  /** The entry's register id named nobody the register still holds, and this replaces it. */
  relinked?: boolean;
}

/** The ids a register person is known by: what an entry's register id may hold. */
const idsOf = (hit: RegistryHit) => [hit.source_id, hit.hof_id, hit.mtfsz_id].filter((id): id is string => !blank(id));

/** A register id somebody corrected by hand, which is theirs and not the register's to re-link. */
const corrected = (entry: Entry) => {
  const originals = entry.originals as Record<string, unknown> | undefined;
  return originals?.register_id !== undefined && String(originals.register_id) !== String(entry.register_id ?? "");
};

const blank = (value: unknown) => value === null || value === undefined || String(value).trim() === "";

function nameOf(entry: Entry): string {
  const parts = [entry.last_name, entry.first_name].filter((p) => !blank(p)).map(String);
  return (parts.length > 0 ? parts.join(" ") : String(entry.name ?? "")).trim();
}

/**
 * Every entry the register knows for certain, with what it is missing filled in: the card,
 * the year, the club — never anything already written. Certain means one person of that
 * name, or one in the entry's club among several (`registry::match_people`); a card another
 * entry already holds is left out rather than given twice. Previewed, then written as one
 * operation, so one press undoes it.
 */
export function RegisterFill({
  close,
  fields,
  sourced = false,
}: {
  close: () => void;
  fields: string[];
  /** The format's entries keep a `data_source`, which says the register filled them. */
  sourced?: boolean;
}) {
  const { api, t, event } = useFormatHost();
  const [fills, setFills] = React.useState<Fill[] | null>(null);
  const [asked, setAsked] = React.useState(0);
  const [lost, setLost] = React.useState(0);
  const [error, setError] = React.useState<unknown>(null);
  const [busy, setBusy] = React.useState(false);

  React.useEffect(() => {
    let live = true;
    (async () => {
      const entries = await api.list<Entry>("competitors");
      // Missing something, or holding a register id — which may name somebody the register no
      // longer has, after its source was reset or imported again under other ids.
      const relinking = fields.includes("register_id");
      const linked = (e: Entry) => relinking && !blank(e.register_id) && !corrected(e);
      const wanting = entries.filter(
        (e) => e.id && e.vacant !== true && nameOf(e) && (fields.some((f) => blank(e[f])) || linked(e)),
      );
      const found = wanting.length
        ? await matchRegister(
            event.id,
            wanting.map((e) => ({
              key: String(e.id),
              name: nameOf(e),
              club: blank(e.club) ? null : String(e.club),
              person_id: blank(e.person_id) ? null : String(e.person_id),
              register_id: blank(e.register_id) ? null : String(e.register_id),
            })),
          )
        : {};
      const held = new Set(entries.map((e) => String(e.si_card ?? "").trim()).filter(Boolean));
      const out: Fill[] = [];
      let lost = 0;
      for (const entry of wanting) {
        const hit = found[String(entry.id)];
        if (!hit) {
          if (linked(entry)) lost += 1;
          continue;
        }
        const offered = registerPatch(hit, new Set(fields));
        const patch = Object.fromEntries(Object.entries(offered).filter(([field]) => blank(entry[field])));
        if (typeof patch.si_card === "string" && held.has(patch.si_card.trim())) delete patch.si_card;
        if (typeof patch.si_card === "string") held.add(patch.si_card.trim());
        const relinked = linked(entry) && !idsOf(hit).includes(String(entry.register_id).trim()) && !blank(hit.source_id);
        if (relinked) patch.register_id = hit.source_id;
        if (Object.keys(patch).length > 0) out.push({ entry, hit, patch, relinked });
      }
      if (live) {
        setAsked(wanting.length);
        setLost(lost);
        setFills(out);
      }
    })().catch((err: unknown) => live && setError(err));
    return () => {
      live = false;
    };
  }, [api, event.id, fields]);

  const apply = async () => {
    if (!fills?.length) return;
    setBusy(true);
    setError(null);
    try {
      await api.operation(
        t("Filled {count} entries from the register", { count: fills.length }),
        async () => {
          for (const { entry, hit, patch, relinked } of fills) {
            await api.update("competitors", String(entry.id), {
              ...entry,
              ...patch,
              // The register speaking for itself, so the new id is the original rather than an
              // edit of the old one (`keeps_original`).
              ...(relinked
                ? { originals: { ...(entry.originals as Record<string, unknown> | undefined), register_id: patch.register_id } }
                : {}),
              ...(sourced ? { data_source: withSource(entry.data_source, hit.source) } : {}),
            });
          }
        },
        "entries.fill_from_register",
      );
      close();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const label: Record<string, string> = {
    si_card: t("SI card"),
    birth_year: t("Birth year"),
    club: t("Club"),
    sex: t("Gender"),
    person_id: t("Entry id"),
    register_id: t("Register id"),
    iof_id: t("IOF id"),
  };
  const counts = fields
    .map((f) => ({ f, n: fills?.filter((x) => f in x.patch).length ?? 0 }))
    .filter((c) => c.n > 0);

  return (
    <div className="grid gap-3">
      {fills === null && !error ? (
        <p className="text-sm text-muted-foreground">{t("Looking the entries up in the register…")}</p>
      ) : fills !== null ? (
        <>
          <p className="text-sm">
            {fills.length === 0
              ? t("Nothing to fill: of {asked} entries missing something, the register is sure of none.", { asked })
              : t("{count} of {asked} entries missing something can be filled from the register.", {
                  count: fills.length,
                  asked,
                })}
          </p>
          {fills.some((f) => f.relinked) ? (
            <p className="text-sm">
              {t("{count} entries hold a register id the register no longer has, and are re-linked to the person it now holds.", {
                count: fills.filter((f) => f.relinked).length,
              })}
            </p>
          ) : null}
          {lost > 0 ? (
            <p className="text-sm text-amber-700 dark:text-amber-400">
              {t("{count} entries hold a register id nobody in the register has, and the register is not sure who they are. Correct them by hand in the Register id column, or leave them.", {
                count: lost,
              })}
            </p>
          ) : null}
          {counts.length > 0 ? (
            <p className="text-sm text-muted-foreground">
              {counts.map((c) => `${label[c.f] ?? c.f}: ${c.n}`).join(" · ")}
            </p>
          ) : null}
          {fills.length > 0 ? (
            <ul className="max-h-72 divide-y overflow-y-auto rounded-md border text-sm">
              {fills.map(({ entry, hit, patch }) => (
                <li key={String(entry.id)} className="grid gap-0.5 px-3 py-2">
                  <span className="font-medium">{nameOf(entry)}</span>
                  <span className="text-xs text-muted-foreground">
                    {Object.entries(patch)
                      .map(([field, value]) => `${label[field] ?? field}: ${field === "sex" ? (value === "M" ? t("Male") : t("Female")) : String(value)}`)
                      .join(" · ")}
                    {` — ${hit.source}`}
                  </span>
                </li>
              ))}
            </ul>
          ) : null}
          <p className="text-xs text-muted-foreground">
            {t(
              "Only what an entry is missing is written, and only where the register has exactly one person of that name (or one in the entry's club). A card another entry holds is not given twice.",
            )}
          </p>
        </>
      ) : null}
      <RequestError error={error} />
      <div className="flex gap-2">
        <Button type="button" disabled={busy || !fills?.length} loading={busy} onClick={() => void apply()}>
          {busy ? t("Filling…") : t("Fill {count} entries", { count: fills?.length ?? 0 })}
        </Button>
        <Button type="button" variant="ghost" onClick={close}>
          {t("Close")}
        </Button>
      </div>
    </div>
  );
}
