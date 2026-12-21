import { usePinned } from "@/lib/useStateFrom";
import { READOUTS, settledDocs } from "@/api/eventSync";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useState, type ReactNode } from "react";

import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { parseClock, toStoredClock, typedClock } from "@/lib/clockText";
import { cn } from "@/lib/utils";

import { useFormatHost } from "./context";

/**
 * The pieces every format's operating screens are built out of.
 *
 * These were copied into all five bundles, which is how three of them ended up with subtly
 * different ideas of what an error looks like. One copy now.
 */

/** One panel of a screen: a heading, a sentence about it, and what it does. */
/**
 * A panel that takes one line until it is asked for more: its title, a number beside it, and
 * the rest folded under. For what sits above a list somebody is watching — who is still out,
 * which controls can come in — where a card each was two screens of a phone before the list.
 */
export function Strip({
  title,
  count,
  tone,
  defaultOpen = true,
  children,
}: {
  title: ReactNode;
  count?: ReactNode;
  /** Something here wants looking at. */
  tone?: "warn";
  defaultOpen?: boolean;
  children?: ReactNode;
}) {
  return (
    <details open={defaultOpen} className="group rounded-lg border bg-card text-sm open:pb-2.5">
      <summary className="flex cursor-pointer list-none items-center gap-2 px-3 py-2 [&::-webkit-details-marker]:hidden">
        <span className="text-muted-foreground transition-transform group-open:rotate-90" aria-hidden>
          ›
        </span>
        <span className="font-semibold">{title}</span>
        {count !== undefined && count !== null ? (
          <span
            className={
              tone === "warn"
                ? "rounded-full bg-amber-500/15 px-1.5 text-xs font-semibold text-amber-800 tabular-nums dark:text-amber-300"
                : "rounded-full bg-muted px-1.5 text-xs font-semibold text-muted-foreground tabular-nums"
            }
          >
            {count}
          </span>
        ) : null}
      </summary>
      <div className="grid gap-2 px-3">{children}</div>
    </details>
  );
}

export function Section({
  title,
  description,
  actions,
  children,
}: {
  title: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <Card className="grid gap-4 p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold">{title}</h2>
          {description ? <p className="text-sm text-muted-foreground">{description}</p> : null}
        </div>
        {actions ?? null}
      </div>
      {children}
    </Card>
  );
}

/** A labelled input. */
export function Field({ label, children }: { label: ReactNode; children?: ReactNode }) {
  return (
    <div className="grid gap-1.5">
      <Label>{label}</Label>
      {children}
    </div>
  );
}

/**
 * A time of day, in 24 hours, **enforced as it is typed**.
 *
 * Not `<input type="time">`: that renders and edits in the *browser's* locale, so a reader
 * who had asked steel for a 24-hour clock still got `2:52 PM` in the one box they were
 * typing a time into, and nothing changes it.
 *
 * And not a plain text box either, which was the first attempt and worse than what it
 * replaced: it took anything and gave its verdict on the way out, which is after somebody
 * has stopped looking. This one cannot be made to hold a time that does not exist — digits
 * go in, the colon puts itself in, and an impossible hour or minute never lands. See
 * `typedClock` in `lib/clockText.ts`.
 *
 * 24 hours whatever the reader's clock is set to. Everywhere else a time is being *read* and
 * a 12-hour reader gets their own; here one is being *written*, and a time with a half of
 * the day beside it can be entered wrong by twelve hours. Pasting is still read generously,
 * so a `du. 2:30` copied off a results board goes in and becomes `14:30`.
 */
export function TimeInput({
  value,
  onChange,
  onBlur,
  className,
  ...rest
}: {
  value: string;
  onChange: (value: string) => void;
  onBlur?: (value: string) => void;
} & Omit<React.ComponentProps<typeof Input>, "value" | "onChange" | "onBlur" | "type">) {
  const stored = parseClock(value);
  const shown = stored === null ? value : toStoredClock(stored);
  // What is in the box while it is being typed in. `null` is "not being typed", which is
  // when the stored time is what shows.
  const [draft, setDraft] = useState<string | null>(null);

  const settle = (text: string) => {
    setDraft(null);
    if (text.trim() === "") {
      onChange("");
      onBlur?.("");
      return;
    }
    const seconds = parseClock(text);
    if (seconds === null) {
      // Half a time — `14:` — is what an unfinished one looks like, and it is left on
      // screen rather than saved or silently blanked: somebody is still looking at the box.
      setDraft(text);
      return;
    }
    const canonical = toStoredClock(seconds);
    onChange(canonical);
    onBlur?.(canonical);
  };

  return (
    <Input
      {...rest}
      className={cn("w-24 tabular-nums", className)}
      type="text"
      inputMode="numeric"
      placeholder="--:--"
      value={draft ?? shown}
      onChange={(event) => {
        const typed = event.currentTarget.value;
        const was = draft ?? shown;
        // Pasted rather than typed: anything longer than one new character, or carrying
        // something that is not a digit, is read by the generous parser instead of masked
        // character by character — which is what lets a time copied from elsewhere in the
        // application go in.
        const pasted = typed.length > was.length + 1 || /[^\d:]/u.test(typed);
        if (pasted) {
          const seconds = parseClock(typed);
          setDraft(seconds === null ? typed : toStoredClock(seconds));
          return;
        }
        setDraft(typedClock(typed, typed.length < was.length));
      }}
      onBlur={(event) => settle(event.currentTarget.value)}
      onKeyDown={(event) => {
        if (event.key === "Enter") settle(event.currentTarget.value);
      }}
    />
  );
}

/**
 * Whatever went wrong, said once.
 *
 * The server's own sentence when there is one — a format's `validate` refuses in words a
 * person can act on ("a competitor must be entered in a class"), and replacing that with
 * "request failed" throws away the only useful part.
 */
export function ErrorLine({ error }: { error?: unknown }) {
  if (!error) return null;
  const failure = error as { response?: { data?: unknown }; message?: string };
  const detail =
    typeof failure.response?.data === "string"
      ? failure.response.data
      : String(failure.message ?? error);
  return (
    <p role="alert" className="text-sm text-destructive">
      {detail}
    </p>
  );
}

/** One of this format's collections, reloaded on every tick of the shared clock. */
export interface Collection<T = Record<string, unknown>> {
  items: T[];
  loading: boolean;
  reload: () => Promise<void>;
}

/** One number per format host, so two hosts' copies of a collection are never one entry. */
const hostIds = new WeakMap<object, number>();
let nextHostId = 0;
function hostId(api: object): number {
  let id = hostIds.get(api);
  if (id === undefined) hostIds.set(api, (id = nextHostId++));
  return id;
}

/** The empty list, one array, so a screen memoised on `items` is not redone for nothing. */
const NONE: never[] = [];

/**
 * Loads one collection and follows the race.
 *
 * **One copy per screen, however many parts of it ask.** In the query cache under
 * `["plugin-data", host, eventId, formatId, name]`, so the five components of a screen that each
 * want the classes share one request, a change reloads it once (`invalidateEventData` matches
 * the key), and the host's refresh clock — which invalidates every query on its tick — follows
 * the race without a timer of its own. Keyed by host as well, because the public page mounts the
 * same screens on an API that returns published fields only, and the two must never meet.
 */
export function useCollection<T = Record<string, unknown>>(name: string): Collection<T> {
  const { api, event, formatId } = useFormatHost();
  const queryKey = ["plugin-data", `host:${hostId(api)}`, event.id, formatId, name];
  const query = useQuery({
    queryKey,
    // The event's sync holds it once it has run (`api/eventSync`); asking is for the moment
    // before, or an event nobody is syncing.
    // Waits for a first sync under way, which brings this collection with every other: asking
    // beside it fetched the runners and the start list twice each time a race was opened.
    queryFn: async () => (await settledDocs<T>(event.id, name)) ?? (await api.list<T>(name)),
    // Components mounting together share the first answer instead of asking again.
    staleTime: 2_000,
  });
  const queryClient = useQueryClient();
  // The key is its parts, so it is held by them rather than by the array made each render.
  const heldKey = usePinned(queryKey, JSON.stringify(queryKey));
  const reload = useCallback(async () => {
    await queryClient.refetchQueries({ queryKey: heldKey, exact: true });
  }, [queryClient, heldKey]);

  return { items: (query.data as T[] | undefined) ?? (NONE as T[]), loading: query.isPending, reload };
}

/** Every card read on this event, for the screens that follow the finish. */
export function useReadouts<T = Record<string, unknown>>(): T[] {
  const { api, event } = useFormatHost();
  // Shared like `useCollection`'s, and for the same reasons. A failure leaves the last answer
  // on screen — the query keeps its data — which is better than blanking a results board
  // because one request lost.
  const query = useQuery({
    queryKey: ["readouts", `host:${hostId(api)}`, event.id, "all"],
    queryFn: async () => (await settledDocs<T>(event.id, READOUTS)) ?? (await api.readouts<T>()),
    staleTime: 2_000,
  });
  return (query.data as T[] | undefined) ?? (NONE as T[]);
}

/**
 * Replaces a collection wholesale with what a format function returned.
 *
 * Wrapped as one act, so the history says what was done rather than listing the removes and
 * creates it took — and so undoing it is one decision rather than four hundred.
 */
export function useReplaceCollection() {
  const { api } = useFormatHost();
  return useCallback(
    async (
      collection: string,
      current: { id?: string }[],
      rows: unknown[],
      what: string,
    ): Promise<void> => {
      await api.operation(what, async () => {
        for (const old of current) {
          if (old.id) await api.remove(collection, old.id);
        }
        for (const row of rows) await api.create(collection, row);
      }, `${collection}.replace_all`);
    },
    [api],
  );
}

/** Accepts `m:ss`, `h:mm:ss` or plain seconds, so times can be typed the natural way. */
export function parseDuration(text: string): number | null {
  const parts = String(text)
    .trim()
    .split(":")
    .map((p) => Number.parseInt(p, 10));
  if (!parts.length || parts.some((n) => Number.isNaN(n))) return null;
  if (parts.length === 1) return parts[0];
  if (parts.length === 2) return parts[0] * 60 + parts[1];
  if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2];
  return null;
}

/** The ordinal suffix an English heat place is written with. */
export function ordinal(place: number | null | undefined): string {
  if (place == null) return "";
  if (place === 1) return "1st";
  if (place === 2) return "2nd";
  if (place === 3) return "3rd";
  return `${place}th`;
}

