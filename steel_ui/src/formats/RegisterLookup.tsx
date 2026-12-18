import { useStateFrom } from "@/lib/useStateFrom";
import * as React from "react";
import { SearchIcon } from "lucide-react";

import { type RegistryHit, registerPatch, registerSource, useEventRegisters, useRegisterSearch } from "@/api/registry";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

import { useFormatHost } from "./context";

/**
 * A search in the competitor register at the top of the entry dialog: type a name, a club or
 * a card, pick the person, and their name, club, card and year are written into the form —
 * only the fields the form has, and only what the register knows. The register is the
 * deployment's (`super-admin/registry`), searched on the server that holds the event.
 *
 * Nothing is saved by picking: the form is filled, and saving is still the person's press.
 */
export function RegisterLookup({
  draft,
  patch,
  fields,
}: {
  draft: Record<string, unknown>;
  patch: (fields: Record<string, unknown>) => void;
  fields: ReadonlySet<string>;
}) {
  const { t, event } = useFormatHost();
  const [typed, setTyped] = React.useState("");
  const [query, setQuery] = React.useState("");
  const [picked, setPicked] = React.useState<RegistryHit | null>(null);
  React.useEffect(() => {
    const timer = setTimeout(() => setQuery(typed), 250);
    return () => clearTimeout(timer);
  }, [typed]);
  const search = useRegisterSearch(event.id, query);
  const registers = useEventRegisters(event.id);
  const hits = query.trim().length >= 2 && typed.trim().length >= 2 ? (search.data ?? []) : [];
  // The first hit is highlighted whenever the query changes.
  const [active, setActive] = useStateFrom(0, query);

  // Said only while the form still holds them: the dialog stays open for the next entry.
  const filled = picked !== null && Object.entries(registerPatch(picked, fields)).every(([f, v]) => draft[f] === v);

  const pick = (hit: RegistryHit) => {
    patch({ ...registerPatch(hit, fields), ...registerSource(hit, fields, draft) });
    setPicked(hit);
    setTyped("");
    setQuery("");
  };

  // The competition uses no register: nothing to search.
  if (registers.length === 0) return null;

  return (
    <div className="grid gap-1.5">
      <div className="relative">
        <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden />
        <Input
          value={typed}
          onChange={(e) => setTyped(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (hits.length === 0) return;
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((i) => Math.min(hits.length - 1, i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((i) => Math.max(0, i - 1));
            } else if (e.key === "Enter") {
              e.preventDefault();
              pick(hits[active] ?? hits[0]);
            }
          }}
          aria-label={t("Search the register")}
          placeholder={t("Search the register: name, club or card")}
          className="h-9 pl-8"
          role="combobox"
          aria-expanded={hits.length > 0}
          aria-controls="register-hits"
          autoComplete="off"
        />
      </div>
      {hits.length > 0 ? (
        <ul id="register-hits" role="listbox" className="max-h-56 divide-y overflow-y-auto rounded-md border text-sm">
          {hits.map((hit, i) => (
            <li key={hit.id} role="option" aria-selected={i === active}>
              <button
                type="button"
                onClick={() => pick(hit)}
                onMouseEnter={() => setActive(i)}
                className={cn(
                  "grid w-full gap-0.5 px-3 py-2 text-left",
                  i === active ? "bg-accent text-accent-foreground" : "hover:bg-accent/60",
                )}
              >
                <span className="font-medium">{hit.name}</span>
                <span className="text-xs text-muted-foreground">
                  {[hit.club, hit.birth_year, hit.si_card ? `SI ${hit.si_card}` : null, hit.source]
                    .filter((part) => part !== null && part !== "")
                    .join(" · ")}
                </span>
              </button>
            </li>
          ))}
        </ul>
      ) : query.trim().length >= 2 && typed.trim().length >= 2 && search.isFetched && !search.isFetching ? (
        <p className="text-xs text-muted-foreground">
          {search.isError ? t("The register cannot be searched here.") : t("Nobody in the register by that.")}
        </p>
      ) : picked && filled ? (
        <p className="text-xs text-muted-foreground">
          {t("Filled from {source}: {name}. Check it and save.", { source: picked.source, name: picked.name })}
        </p>
      ) : null}
    </div>
  );
}
