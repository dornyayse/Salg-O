import { useQuery } from "@tanstack/react-query";
import { CheckIcon, PlusIcon, SearchIcon, XIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useMyOrgs } from "@/api/acting";
import { onCloud, PUBLIC_ORGS_PATH, type PublicOrgSummary } from "@/api/orgs";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";

interface Choice {
  id: string;
  name: string;
  short_name?: string;
  mine: boolean;
}

/** The clubs a race can be put on by: the person's own, then every public one. */
export function useOrganiserChoices(): Choice[] {
  const mine = useMyOrgs(true);
  const known = useQuery({
    queryKey: ["public-orgs"] as const,
    queryFn: async () => (await (await onCloud()).get<PublicOrgSummary[]>(PUBLIC_ORGS_PATH)).data,
  });
  return useMemo<Choice[]>(() => {
    const own = (mine.data ?? []).map((o) => ({ id: o.id, name: o.name, short_name: o.short_name, mine: true }));
    const others = (known.data ?? [])
      .filter((o) => !own.some((m) => m.id === o.id))
      .map((o) => ({ id: o.id, name: o.name, short_name: o.short_name, mine: false }));
    return [...own, ...others];
  }, [mine.data, known.data]);
}

/**
 * The clubs putting a race on — often more than one (`Event::organisers`). The person's own
 * organisations first, then every public one; a private club they are not in is not theirs
 * to name, and the server refuses it too. Names only: who may do what is set on the race's
 * access tab.
 */
export function OrganisersPicker({
  value,
  onChange,
  id,
}: {
  value: string[];
  onChange: (next: string[]) => void;
  id?: string;
}) {
  const intl = useIntl();
  const choices = useOrganiserChoices();
  const byId = new Map(choices.map((c) => [c.id, c]));
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const needle = q.trim().toLowerCase();
  const offered = choices.filter(
    (c) => !needle || c.name.toLowerCase().includes(needle) || c.short_name?.toLowerCase().includes(needle),
  );
  const toggle = (orgId: string) =>
    onChange(value.includes(orgId) ? value.filter((v) => v !== orgId) : [...value, orgId]);

  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap items-center gap-1.5">
        {value.map((orgId) => {
          const org = byId.get(orgId);
          return (
            <span key={orgId} className="inline-flex items-center gap-1 rounded-md border bg-muted/40 py-0.5 pr-1 pl-2 text-sm">
              {org?.name ?? orgId.slice(0, 8)}
              {org?.short_name ? <span className="font-mono text-xs text-muted-foreground">{org.short_name}</span> : null}
              <button
                type="button"
                className="grid size-5 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
                aria-label={intl.formatMessage(
                  { defaultMessage: "Remove {name}", description: "Organisers picker: remove one organiser" },
                  { name: org?.name ?? orgId },
                )}
                onClick={() => toggle(orgId)}
              >
                <XIcon className="size-3.5" aria-hidden />
              </button>
            </span>
          );
        })}
        <Popover open={open} onOpenChange={setOpen}>
          <PopoverTrigger asChild>
            <Button id={id} type="button" variant="outline" size="sm" className="h-7">
              <PlusIcon aria-hidden />
              <FormattedMessage defaultMessage="Add an organiser" description="Organisers picker: opens the list of clubs" />
            </Button>
          </PopoverTrigger>
          <PopoverContent align="start" className="w-80 p-2">
            <div className="relative mb-2">
              <SearchIcon className="pointer-events-none absolute top-1/2 left-2 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden />
              <Input
                autoFocus
                value={q}
                onChange={(e) => setQ(e.target.value)}
                className="h-8 pl-8"
                placeholder={intl.formatMessage({ defaultMessage: "Search clubs", description: "Organisers picker: search box" })}
              />
            </div>
            <ul className="max-h-64 overflow-y-auto">
              {offered.map((c, i) => (
                <li key={c.id}>
                  {/* Where the person's own end and everybody's begin. */}
                  {!c.mine && (i === 0 || offered[i - 1].mine) ? <div className="my-1 border-t" /> : null}
                  <button
                    type="button"
                    onClick={() => toggle(c.id)}
                    className="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-sm hover:bg-accent"
                  >
                    <CheckIcon className={cn("size-4 shrink-0", value.includes(c.id) ? "opacity-100" : "opacity-0")} aria-hidden />
                    <span className="min-w-0 flex-1 truncate">{c.name}</span>
                    {c.short_name ? <span className="font-mono text-xs text-muted-foreground">{c.short_name}</span> : null}
                  </button>
                </li>
              ))}
              {offered.length === 0 ? (
                <li className="px-2 py-1.5 text-sm text-muted-foreground">
                  <FormattedMessage defaultMessage="No club matches." description="Organisers picker: nothing found" />
                </li>
              ) : null}
            </ul>
          </PopoverContent>
        </Popover>
      </div>
    </div>
  );
}
