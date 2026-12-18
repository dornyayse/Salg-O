import { useNow } from "@/lib/now";
import { useEffect, useMemo, useRef, useState } from "react";
import { useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { ArrowUpIcon, FilterIcon, HighlighterIcon, RefreshCwIcon, Undo2Icon, XIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { OPERATIONS_SUFFIX, type OperationPage, type OperationRecord } from "@/api/changes";
import { apis, forView } from "@/api/client";
import { useEvent } from "@/api/events";
import { usePluginCollection } from "@/api/plugins";
import { useUserNames } from "@/api/users";
import { HistoryGraph, type HistoryRow, type Lane, type Person } from "@/components/ChangeHistoryDiagram";
import { ChangeButtons } from "@/components/ChangeDetails";
import { ReferenceTicks } from "@/components/DataGrid/cells";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { describe } from "@/components/EventHistory";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useDeviceLabel, useHistoryVocabulary, useRecordName } from "@/components/historyVocabulary";
import { changesOf, documentName, isObject, kindOf, sayChange, shortValue, type Vocabulary } from "@/lib/historyDiff";

/** How many acts a page of the graph holds: a dialog's worth. */
const GRAPH_PAGE = 20;

/** Colours for the people in a race's history, as the front page's example colours its three. */
const PALETTE = [
  { dot: "fill-violet-500", text: "text-violet-600 dark:text-violet-400" },
  { dot: "fill-rose-500", text: "text-rose-600 dark:text-rose-400" },
  { dot: "fill-amber-500", text: "text-amber-600 dark:text-amber-400" },
  { dot: "fill-sky-500", text: "text-sky-600 dark:text-sky-400" },
  { dot: "fill-teal-500", text: "text-teal-600 dark:text-teal-400" },
  { dot: "fill-fuchsia-500", text: "text-fuchsia-600 dark:text-fuchsia-400" },
  { dot: "fill-lime-600", text: "text-lime-700 dark:text-lime-400" },
  { dot: "fill-orange-500", text: "text-orange-600 dark:text-orange-400" },
];

/** The same colour for the same person on every page: picked by their id, not their place. */
function colourOf(uid: string) {
  let hash = 0;
  for (const ch of uid) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return PALETTE[hash % PALETTE.length];
}

/**
 * The names of the race's runners, classes and courses by id, so a change of `competitor_id` reads
 * as the person. The same small collections the screens already hold (`usePluginCollection`), so
 * this is mostly answered from the page's copy of the race.
 */
function useDocumentNames(eventId: string): Map<string, string> {
  const { data: event } = useEvent(eventId);
  const plugin = event.schema?.plugin_id;
  const competitors = usePluginCollection(eventId, plugin, "competitors");
  const categories = usePluginCollection(eventId, plugin, "categories");
  const courses = usePluginCollection(eventId, plugin, "courses");
  // Rounds too: a start check or a card read names the round it was in.
  const stages = usePluginCollection(eventId, plugin, "stages");
  const names = new Map<string, string>();
  for (const list of [competitors.data, categories.data, courses.data, stages.data])
    for (const doc of list ?? []) {
      const id = (doc as { id?: unknown }).id;
      const name = documentName(doc);
      if (typeof id === "string" && name) names.set(id, name);
    }
  return names;
}

/**
 * **An act that changed nothing**: every change it recorded wrote back what was there. Saving
 * settings as they were no longer records anything (`EventStore::set_schema_config`); the ones
 * recorded before that are left out of the graph rather than shown as changes.
 */
export function changedNothing(operation: OperationRecord): boolean {
  return (
    !operation.truncated &&
    operation.entries.length > 0 &&
    operation.entries.every((entry) => kindOf(entry) === "changed" && changesOf(entry).length === 0)
  );
}

/**
 * **The fields a record added or removed is described by** — in which class, from which club,
 * on which card, with which number and start, and where the entry came from — in this order.
 * Only these: a birth year, a sex, an import's ids say nothing about what happened.
 */
const RECORD_FIELDS = [
  "by_card",
  "at",
  "stage_id",
  "times",
  "category_id",
  "category_ids",
  "club",
  "si_card",
  "bib",
  "start_minute",
  "start_offset_seconds",
  "course_id",
  "team_id",
  "data_source",
  "status",
  "controls",
  "length",
  "length_m",
  "climb_m",
];

/**
 * A record's telling fields, as "Kategória: Női 21" lines. An entry that came from no import
 * says it was entered by hand, because "where did this runner come from" is the question a
 * new line in the entry list raises.
 */
function fieldsOf(doc: unknown, collection: string, words: Vocabulary, byHand: string, locale?: string): string[] {
  if (!isObject(doc)) return [];
  const lines = RECORD_FIELDS.filter((key) => {
    const value = doc[key];
    return value !== null && value !== undefined && value !== "" && value !== false && !(Array.isArray(value) && !value.length);
  }).map((key) => `${words.field(key) ?? key}: ${key === "at" ? clockOf(doc[key], locale) : shortValue(doc[key], words)}`);
  if (collection === "competitors" && !doc.data_source) lines.push(`${words.field("data_source") ?? "data_source"}: ${byHand}`);
  return lines;
}

/** A moment as a clock reads it — "13:07:52" — or the value as it is when it is not one. */
function clockOf(value: unknown, locale?: string): string {
  const at = typeof value === "string" ? new Date(value) : null;
  return at && !Number.isNaN(at.getTime())
    ? at.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit", second: "2-digit" })
    : String(value);
}

/**
 * Who or what a record is, for its title: its own name, else the runner it is about (a start
 * check names one by id), else the card it is about (an unknown card has nobody).
 */
function recordTitleName(doc: unknown, words?: Vocabulary): string | null {
  const own = documentName(doc);
  if (own || !isObject(doc)) return own;
  if (typeof doc.competitor_id === "string") {
    const runner = words?.id(doc.competitor_id);
    if (runner) return runner;
  }
  for (const key of ["card", "by_card"]) if (typeof doc[key] === "string" && doc[key]) return doc[key] as string;
  return null;
}

/**
 * **What to call an act** in the graph. The client's own label when it gave one; otherwise, for
 * a single record of a format's collection saved or removed — which the history names only
 * "Document saved" — the kind of record, what happened to it, and its name: "Induló
 * hozzáadva: Kiss Anna". Anything else as the history page names it.
 */
function titleOf(
  operation: OperationRecord,
  intl: ReturnType<typeof useIntl>,
  recordName: (collection: string) => string,
  words?: Vocabulary,
): string {
  // An undo recorded with no name of its own — from the old acts list, the API or an
  // assistant — says it is one and names the record as any other write would.
  // A push the server labelled in its own words, before a change carried its own act.
  const synced = operation.label?.match(/^Synced from (.+)$/);
  if (synced)
    return intl.formatMessage(
      { defaultMessage: "Synchronized from {machine}", description: "History title: changes a machine sent up, recorded before each kept its own act" },
      { machine: shortMachine(synced[1]) },
    );
  const undo = operation.entries.length > 0 && operation.entries.every((e) => e.op === "revert_operation");
  if (undo && !operation.label) {
    const what = titleOf({ ...operation, entries: operation.entries.map((e) => ({ ...e, op: "plugin_write" })) }, intl, recordName, words);
    return intl.formatMessage({ defaultMessage: "Undo: {what}", description: "History: the label an undo is recorded under, naming what it undid" }, { what });
  }
  // A format's own save or delete, written here or sent up by a machine running the race.
  const generic = operation.entries.every((e) => ["plugin_write", "plugin_delete", "master_sync", "master_sync_delete"].includes(e.op ?? ""));
  const [entry] = operation.entries;
  if (operation.label || !generic || !entry || entry.source.kind !== "plugin") return describe(operation, intl);
  const collection = entry.source.collection;
  const thing = recordName(collection);
  if (operation.changes > 1) {
    return intl.formatMessage(
      { id: "hMany1", defaultMessage: "{thing}: {count, plural, one {# record} other {# records}} saved", description: "History title: several records of one kind saved in one act" },
      { thing, count: operation.changes },
    );
  }
  const name = recordTitleName(entry.new_value ?? entry.prev_value, words) ?? "";
  const kind = kindOf(entry);
  const values = { thing, name };
  if (kind === "created")
    return name
      ? intl.formatMessage({ defaultMessage: "{thing} added: {name}", description: "History title: one record added, with its name" }, values)
      : intl.formatMessage({ defaultMessage: "{thing} added", description: "History title: one record added" }, values);
  if (kind === "deleted")
    return name
      ? intl.formatMessage({ defaultMessage: "{thing} removed: {name}", description: "History title: one record removed, with its name" }, values)
      : intl.formatMessage({ defaultMessage: "{thing} removed", description: "History title: one record removed" }, values);
  return name
    ? intl.formatMessage({ defaultMessage: "{thing} changed: {name}", description: "History title: one record changed, with its name" }, values)
    : intl.formatMessage({ defaultMessage: "{thing} changed", description: "History title: one record changed" }, values);
}

/** How many changes the lines under an act name before saying how many more. */
const DETAIL_LINES = 4;

/**
 * **What an act did, from what to what**, a line per change: "Jurek Nándor István · Kategória:
 * Férfi 21 → Férfi 35", "Sorsolási kulcs: 865630 → 224243", "hozzáadva: Nagy Béla". From the
 * changes the history carries for it (a sample, for a large act), worked out by
 * `lib/historyDiff`; the last line says how many more there are.
 */
function detailOf(
  operation: OperationRecord,
  intl: ReturnType<typeof useIntl>,
  words: Vocabulary,
  recordName: (collection: string) => string,
): string[] {
  // **A large act made of records added or removed** — a draw, a plan, an import — reads as
  // what it made, by kind, rather than a list of nameless "added" lines.
  const bulk =
    operation.changes > DETAIL_LINES &&
    operation.entries.every((entry) => kindOf(entry) !== "changed" && entry.source.kind === "plugin");
  if (bulk) {
    const kinds = [...new Set(operation.entries.map((entry) => (entry.source.kind === "plugin" ? recordName(entry.source.collection) : "")))].filter(Boolean);
    return [
      intl.formatMessage(
        { id: "hBulk1", defaultMessage: "{count, plural, one {# record} other {# records}}: {kinds}", description: "History graph detail: a large act, by how many records and of which kinds" },
        { count: operation.changes, kinds: kinds.join(", ") },
      ),
    ];
  }
  const lines: string[] = [];
  let left = 0;
  const add = (line: string) => (lines.length < DETAIL_LINES ? lines.push(line) : left++);
  for (const entry of operation.entries) {
    const name = documentName(entry.new_value ?? entry.prev_value);
    const kind = kindOf(entry);
    // A single record added or removed: the title names it, so the lines say what it held.
    if (kind !== "changed" && operation.changes === 1 && entry.source.kind === "plugin") {
      const byHand = intl.formatMessage({ defaultMessage: "entered by hand", description: "History: an entry that came from no import" });
      for (const line of fieldsOf(kind === "created" ? entry.new_value : entry.prev_value, entry.source.collection, words, byHand, intl.locale))
        add(line);
      continue;
    }
    // A card read: its card and how many punches, rather than "added: 2111270".
    if (kind === "created" && entry.source.kind === "readouts") {
      const read = (entry.new_value ?? {}) as { card_number?: unknown; punches?: unknown };
      add(
        intl.formatMessage(
          { id: "hRead1", defaultMessage: "SI card {card} · {punches, plural, one {# punch} other {# punches}}", description: "History detail: a card read in, its card number and punch count" },
          { card: String(read.card_number ?? "—"), punches: Array.isArray(read.punches) ? read.punches.length : 0 },
        ),
      );
      continue;
    }
    if (kind !== "changed") {
      add(
        kind === "created"
          ? name
            ? intl.formatMessage({ defaultMessage: "added: {name}", description: "History graph detail: a document was created" }, { name })
            : intl.formatMessage({ defaultMessage: "added", description: "History graph detail: a document with no name was created" })
          : name
            ? intl.formatMessage({ defaultMessage: "removed: {name}", description: "History graph detail: a document was deleted" }, { name })
            : intl.formatMessage({ defaultMessage: "removed", description: "History graph detail: a document with no name was deleted" }),
      );
      continue;
    }
    for (const change of changesOf(entry)) {
      const said = sayChange(change, words, entry.source.kind === "event");
      add(name && !entry.path && operation.changes > 1 ? `${name} · ${said}` : said);
    }
  }
  left += Math.max(0, operation.changes - operation.entries.length);
  if (left > 0)
    lines.push(
      intl.formatMessage(
        { defaultMessage: "…and {count} more", description: "History graph detail: changes of an act not listed" },
        { count: left },
      ),
    );
  return lines;
}

/**
 * An act's id as a history shows it: its first eight characters. A write made before acts had
 * ids is named after its change instead (`change:…`), which has no such head — so it is
 * shortened to a hash of the whole, the same every time it is shown.
 */
function shortId(id: string): string {
  if (!id.startsWith("change:")) return id.slice(0, 8);
  let hash = 0x811c9dc5;
  for (const ch of id) hash = Math.imul(hash ^ ch.charCodeAt(0), 0x01000193) >>> 0;
  return hash.toString(16).padStart(8, "0");
}

/**
 * A machine's name as a row says it: what comes before its system — "debian" of "debian ·
 * Debian GNU/Linux 13 (trixie)" (`steel_event::machine_name`). The whole name is on the take-over
 * row, under who.
 */
function shortMachine(name: string): string {
  return name.split(" · ")[0] || name;
}

/** One spell of a machine holding the race — mirrors `steel_event::loans::Loan`. */
interface Loan {
  epoch: number;
  instance_id: string;
  instance_name: string;
  taken_by: string;
  taken_at: string;
  returned_at?: string | null;
}

/** How often the newest acts are asked for again while the history is open. */
const HEAD_REFRESH_MS = 15_000;

/** One page of acts, newest first, from `offset`. */
async function operationsPage(eventId: string, offset: number): Promise<OperationPage> {
  const { data } = await apis.online.get<OperationPage>(`/api/events/${eventId}/${OPERATIONS_SUFFIX}`, {
    params: { limit: GRAPH_PAGE, offset },
    ...forView("changes-page"),
  });
  return data;
}

/**
 * **A race's own history as the front page draws it** — the same graph (`HistoryGraph`), newest
 * first, scrolled rather than paged. Manager and up, as the history page is.
 *
 * Two queries, so keeping the top fresh never re-reads what has been scrolled through:
 *
 * * **The head** — the newest page — asked for again every quarter minute and whenever this
 *   page writes (its key is under `event-operations`, which `invalidateEventData` refreshes).
 *   A change made anywhere appears on top by itself.
 * * **The tail** — older pages, fetched as the bottom of the list comes into view.
 *
 * The tail is paged by offset while the head grows, so a page may repeat acts already shown:
 * the list is joined by id, which makes a repeat harmless and leaves no gap.
 *
 * Every act is on the online writer's lane: what the cloud keeps says who did what and when,
 * but not where — a laptop's spell in charge is not recorded on it yet.
 */
export function EventHistoryGraph({ eventId }: { eventId: string }) {
  const now = useNow();
  const intl = useIntl();
  const head = useQuery({
    queryKey: ["event-operations", "online", eventId, "graph-head"],
    queryFn: () => operationsPage(eventId, 0),
    refetchInterval: HEAD_REFRESH_MS,
  });
  const tail = useInfiniteQuery({
    queryKey: ["event-operations", "online", eventId, "graph-tail"],
    initialPageParam: GRAPH_PAGE,
    queryFn: ({ pageParam }) => operationsPage(eventId, pageParam),
    getNextPageParam: (last) =>
      last.operations.length && (last.more ?? last.offset + last.operations.length < last.total)
        ? last.offset + last.operations.length
        : undefined,
    // Asked for when the bottom comes into view, not with the page.
    enabled: false,
  });

  // Joined by id, newest first: the head first, then every older page.
  const operations = useMemo(() => {
    const seen = new Set<string>();
    const all: OperationRecord[] = [];
    for (const page of [head.data, ...(tail.data?.pages ?? [])])
      for (const operation of page?.operations ?? [])
        if (!seen.has(operation.id)) {
          seen.add(operation.id);
          all.push(operation);
        }
    return all.sort((a, b) => b.ended_at.localeCompare(a.ended_at));
  }, [head.data, tail.data]);
  // Exact only from the page that reached the end (`more: false`); the first page's is a
  // lower bound once the history is longer than a page.
  const total = tail.data?.pages.at(-1)?.total ?? head.data?.total ?? 0;
  const more = tail.data ? tail.hasNextPage : (head.data?.more ?? total > GRAPH_PAGE);

  // When a machine held the race (`steel_event::loans`): what the take-overs and hand-backs
  // are drawn from. A server older than the record answers 404, which is simply none.
  const loans = useQuery({
    queryKey: ["event-operations", "online", eventId, "loans"],
    queryFn: async () =>
      (await apis.online.get<Loan[]>(`/api/events/${eventId}/master/loans`, forView("changes-page")).catch(() => ({ data: [] as Loan[] }))).data,
    refetchInterval: HEAD_REFRESH_MS,
  });
  // When each change queued online was asked for and collected by the machine — recorded on
  // the change itself since 0.8.81 (`synced.submitted`, `synced.collected`); for one recorded
  // before, asked of the queue, which still holds both.
  const uncollected = operations.some((o) => o.synced?.intent && !(o.synced.collected && o.synced.submitted));
  const queue = useQuery({
    queryKey: ["event-operations", "online", eventId, "collected"],
    queryFn: async () =>
      (await apis.online.get<{ id: string; submitted_at: string; collected_at?: string | null }[]>(`/api/events/${eventId}/queue`, forView("changes-page")).catch(() => ({ data: [] }))).data,
    enabled: uncollected,
    staleTime: HEAD_REFRESH_MS,
  });
  const queued = useMemo(() => new Map((queue.data ?? []).map((i) => [i.id, i])), [queue.data]);
  const names = useDocumentNames(eventId);
  const words = useHistoryVocabulary(names);
  const deviceLabel = useDeviceLabel();
  const recordName = useRecordName();
  // The names the history page and the members list show, rather than whatever the change
  // log happened to carry — which, for somebody whose profile it never copied, is nothing.
  // Who has changed the race, from what — kept by the server (`history_authors`), so the
  // filter lists everybody, not only those on the pages loaded so far.
  const authors = useQuery({
    queryKey: ["event-operations", "online", eventId, "authors"],
    queryFn: async () =>
      (await apis.online.get<{ uid?: string; device?: string; last_at: string }[]>(`/api/events/${eventId}/history/authors`, forView("changes-page")).catch(() => ({ data: [] }))).data,
    refetchInterval: HEAD_REFRESH_MS,
  });
  const { nameFor } = useUserNames(
    [
      ...operations.flatMap((operation) => (operation.actor ? [operation.actor.uid] : [])),
      ...(loans.data ?? []).map((loan) => loan.taken_by),
      ...(authors.data ?? []).flatMap((author) => (author.uid ? [author.uid] : [])),
    ],
  );

  // The bottom of the list, watched: in view, the next older page is fetched.
  const bottom = useRef<HTMLDivElement | null>(null);
  const fetchingTail = tail.isFetching;
  useEffect(() => {
    const target = bottom.current;
    if (!target || !more) return;
    const watcher = new IntersectionObserver(
      (seen) => {
        if (!seen.some((entry) => entry.isIntersecting) || fetchingTail) return;
        if (tail.data) void tail.fetchNextPage();
        else void tail.refetch();
      },
      { rootMargin: "400px" },
    );
    watcher.observe(target);
    return () => watcher.disconnect();
  }, [more, fetchingTail, tail]);

  // **Marked changes**: an arrow pressed marks what it carried, until it is pressed again,
  // another is, the toolbar's button clears it or Esc does.
  const [picked, setPicked] = useState<{ key: string; ids: string[]; changes: number } | null>(null);
  // **Whose acts, from what**: the person-and-device pairs ticked, or none for everybody's.
  const [only, setOnly] = useState<string[]>([]);
  useEffect(() => {
    if (!picked) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setPicked(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [picked]);

  // **Going to the act an undo undid**: marked, and scrolled to — older pages fetched first
  // while it is not among those loaded, given up on when there are none left.
  const [seeking, setSeeking] = useState<string | null>(null);
  // The act to scroll to once it is marked: an object each time, so the same act twice scrolls
  // twice.
  const [scrollTo, setScrollTo] = useState<{ id: string } | null>(null);
  const found = seeking ? operations.find((operation) => operation.id === seeking) : undefined;
  if (seeking && found) {
    setPicked({ key: `undid:${seeking}`, ids: [seeking], changes: found.changes });
    setSeeking(null);
    setScrollTo({ id: seeking });
  } else if (seeking && !tail.isFetching && !more) {
    setSeeking(null);
  }
  useEffect(() => {
    if (!seeking || found || tail.isFetching || !more) return;
    if (tail.data) void tail.fetchNextPage();
    else void tail.refetch();
  }, [seeking, found, more, tail]);
  useEffect(() => {
    if (!scrollTo) return;
    requestAnimationFrame(() =>
      document.querySelector(`[data-act="${CSS.escape(scrollTo.id)}"]`)?.scrollIntoView({ behavior: "smooth", block: "center" }),
    );
  }, [scrollTo]);

  if (head.isPending) return null;
  if (total === 0) return null;

  const person = (operation: OperationRecord): Person => {
    const actor = operation.actor;
    if (!actor) return { name: "Salg-O", dot: "fill-muted-foreground", text: "text-muted-foreground" };
    return { name: actor.name || nameFor(actor.uid) || actor.uid.slice(0, 8), ...colourOf(actor.uid) };
  };
  const today = new Date(now).toDateString();
  const dayOf = (at: Date) =>
    at.toDateString() === today
      ? intl.formatMessage({ defaultMessage: "today", description: "History graph: the day column for an act made today" })
      : at.toLocaleDateString(intl.locale, { month: "short", day: "numeric" });
  const clock = (at: Date) => at.toLocaleTimeString(intl.locale, { hour: "2-digit", minute: "2-digit" });

  // **Every act at the time it was made, on the lane it was made on.** A change a machine
  // running the race sent up carries where it came from (`synced`): made at the machine, it is
  // on the machine's lane; queued online and carried out there, on the synced lane. Either way
  // at the moment it was made, not the moment it arrived. Anything else was written here.
  //
  // **Queued online** means the cloud's queue held it and the machine collected it from there.
  // A queue id alone does not say so: during a loan a helper on the venue network writes
  // through the machine's own queue too, and that change never left the tent until it was
  // pushed.
  const collectedOf = (operation: OperationRecord): string | undefined => {
    const mark = operation.synced;
    return mark?.collected ?? (mark?.intent ? (queued.get(mark.intent)?.collected_at ?? undefined) : undefined);
  };
  const laneOf = (operation: OperationRecord): Lane =>
    operation.synced ? (collectedOf(operation) ? "synced" : "host") : "online";
  // A change queued online was made when it was asked for, before the machine collected and
  // carried it out — so above the arrow that took it down, not below.
  const timeOf = (operation: OperationRecord) => {
    const mark = operation.synced;
    const asked = collectedOf(operation)
      ? (mark?.submitted ?? (mark?.intent ? queued.get(mark.intent)?.submitted_at : undefined))
      : undefined;
    return new Date(asked ?? mark?.at ?? operation.ended_at);
  };
  const shown = operations
    .filter((operation) => !changedNothing(operation))
    .sort((a, b) => timeOf(b).getTime() - timeOf(a).getTime());

  /** An arrow between the machine and the online copy: a push up, or a collection down. */
  type Arrow = { way: "push" | "collect"; at: Date; count: number; acked: number; from: string };
  /** A row, with the act it draws (`op`) or, for an arrow, which one and what it carried. */
  type Item = { at: Date; row: HistoryRow; op?: string; arrow?: { key: string; ids: string[]; changes: number } };
  // Where an act was made and how it travelled, in a sentence, for its details.
  const whereSaid = (operation: OperationRecord): string => {
    const machine = shortMachine(operation.synced?.from ?? "");
    const lane = laneOf(operation);
    if (lane === "synced")
      return intl.formatMessage(
        { defaultMessage: "Asked for online, collected and carried out by {machine}, which sent it back up", description: "History details: a change queued online and carried out by the machine running the race" },
        { machine },
      );
    if (lane === "host")
      return intl.formatMessage(
        { defaultMessage: "Made at {machine} while it ran the race, then sent up", description: "History details: a change made at the machine running the race" },
        { machine },
      );
    return intl.formatMessage({ defaultMessage: "Made online", description: "History details: a change written straight to the online copy" });
  };
  // Which undo reversed which act, among those loaded — an undo is newer than what it undid,
  // so it is loaded first.
  const undoneByOf = new Map<string, string>();
  for (const operation of operations)
    for (const entry of operation.entries)
      if (entry.reverted_operation && !undoneByOf.has(entry.reverted_operation)) undoneByOf.set(entry.reverted_operation, operation.id);
  // An act's id as a link to it: ↩ to what an undo undid, ↪ to the undo that reversed it.
  const GoTo = ({ id, way }: { id: string; way: "undid" | "undoneBy" }) => (
    <button
      type="button"
      onClick={() => setSeeking(id)}
      className="cursor-pointer font-mono text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
      title={
        way === "undid"
          ? intl.formatMessage({ defaultMessage: "Show the act this undid", description: "History: tooltip of the id of the act an undo undid" })
          : intl.formatMessage({ defaultMessage: "Show the undo that reversed this", description: "History: tooltip of the id of the undo that reversed an act" })
      }
    >
      {way === "undid" ? "↩" : "↪"} {shortId(id)}
    </button>
  );
  // The person-and-device pairs for the filter: the server's list, and any pair on the pages
  // loaded that it has not caught up with.
  const whoKey = (operation: OperationRecord) => `${operation.actor?.uid ?? ""}|${operation.device ?? ""}`;
  const pairs = new Map<string, { uid: string; device: string }>();
  for (const author of authors.data ?? []) pairs.set(`${author.uid ?? ""}|${author.device ?? ""}`, { uid: author.uid ?? "", device: author.device ?? "" });
  for (const operation of operations)
    if (!pairs.has(whoKey(operation))) pairs.set(whoKey(operation), { uid: operation.actor?.uid ?? "", device: operation.device ?? "" });
  const whoOptions = [...pairs].map(([key, { uid, device }]) => {
    const who: Person = uid
      ? { name: nameFor(uid) || uid.slice(0, 8), ...colourOf(uid) }
      : { name: "Salg-O", dot: "fill-muted-foreground", text: "text-muted-foreground" };
    const from =
      deviceLabel(device || undefined) ??
      intl.formatMessage({ defaultMessage: "unknown device", description: "History filter: a change recorded without the device it came from" });
    return {
      value: key,
      label: `${who.name} · ${from}`,
      badge: (
        <svg viewBox="0 0 10 10" className="size-2.5 shrink-0" aria-hidden>
          <circle cx={5} cy={5} r={5} className={who.dot} />
        </svg>
      ),
    };
  }).sort((a, b) => a.label.localeCompare(b.label, intl.locale));
  const chosenWho = new Set(only);
  const visible = only.length ? shown.filter((operation) => chosenWho.has(whoKey(operation))) : shown;
  const visibleIds = new Set(visible.map((operation) => operation.id));
  // **One row per act**, however many in a row look alike: the page is the long, exact
  // record; the synchronization dialog is where a stretch is summed up.
  const items: Item[] = visible.map((operation) => {
    const title = titleOf(operation, intl, recordName, words);
    // An undo names the act it undid, which a press goes to.
    const undid = operation.entries.find((entry) => entry.reverted_operation)?.reverted_operation ?? null;
    // …and an act a later undo reversed says so, naming that undo.
    const undoneBy = undoneByOf.get(operation.id) ?? null;
    const at = timeOf(operation);
    const lane = laneOf(operation);
    return {
      at,
      op: operation.id,
      row: {
        kind: "change",
        id: shortId(operation.id),
        // The act's real id, to copy (a hash stands in for a change recorded with none).
        ids: { full: operation.id },
        at: clock(at),
        // The day in its own column: "ma", or the date — a time alone reads as this morning.
        day: dayOf(at),
        who: person(operation),
        // What it was made from, where that was recorded.
        where: deviceLabel(operation.device),
        lane,
        // Each mark beside its own word, so "Visszavont:" keeps its cross and the undo arrow
        // stays with "Visszavonás" however the two combine.
        what: (
          <>
            {undoneBy ? (
              <span className="whitespace-nowrap">
                <XIcon className="mr-0.5 inline size-3.5 align-[-2px] text-rose-500" aria-hidden />
                <FormattedMessage defaultMessage="Undone:" description="History: prefix of an act that a later undo reversed" />{" "}
              </span>
            ) : null}
            {undid ? <Undo2Icon className="mr-0.5 inline size-3.5 align-[-2px] text-rose-500" aria-hidden /> : null}
            {title}
            {undid ? <>{" "}<GoTo id={undid} way="undid" /></> : null}
            {undoneBy ? <>{" "}<GoTo id={undoneBy} way="undoneBy" /></> : null}
          </>
        ),
        iconsInTitle: true,
        detail: detailOf(operation, intl, words, recordName),
        actions: (
          <ChangeButtons
            eventId={eventId}
            operation={operation}
            act={{ title, who: person(operation).name, device: deviceLabel(operation.device), where: whereSaid(operation), words, recordName }}
          />
        ),
        undo: operation.entries.some((entry) => entry.op === "revert_operation"),
        undone: Boolean(undoneBy),
      },
    };
  });

  // **Each push, as an arrow** from the machine's lane to the synced copy, when it arrived:
  // the changes it carried, counted.
  // A change that was queued online comes back up in a push too, but nothing new travels: the
  // online copy already had the request, and learns only that it was carried out. Those are
  // counted apart, as acknowledged.
  const pushes = new Map<string, { at: Date; count: number; acked: number; from: string; ids: string[] }>();
  for (const operation of shown) {
    const mark = operation.synced;
    if (!mark?.push) continue;
    const arrived = new Date(operation.ended_at);
    const seen = pushes.get(mark.push);
    const acked = Boolean(collectedOf(operation));
    pushes.set(mark.push, {
      at: seen && seen.at > arrived ? seen.at : arrived,
      count: (seen?.count ?? 0) + (acked ? 0 : operation.changes),
      acked: (seen?.acked ?? 0) + (acked ? operation.changes : 0),
      from: mark.from ?? "",
      ids: [...(seen?.ids ?? []), operation.id],
    });
  }
  // **Each collection, as an arrow the other way**: the changes queued online that the machine
  // took down in one go, drawn when it took them.
  const collections = new Map<string, { at: Date; count: number; acked?: number; from: string; ids: string[] }>();
  for (const operation of shown) {
    const mark = operation.synced;
    const at = collectedOf(operation);
    if (!mark || !at) continue;
    const key = `${at}|${mark.from ?? ""}`;
    const seen = collections.get(key);
    collections.set(key, {
      at: new Date(at),
      count: (seen?.count ?? 0) + operation.changes,
      from: mark.from ?? "",
      ids: [...(seen?.ids ?? []), operation.id],
    });
  }
  const arrowRow = (arrow: Arrow): HistoryRow => {
    const values = { time: clock(arrow.at), machine: shortMachine(arrow.from), count: arrow.count, acked: arrow.acked };
    if (arrow.way === "collect")
      return {
        kind: "sync",
        from: "synced",
        to: "host",
        what: intl.formatMessage(
          { id: "hColl1", defaultMessage: "{time} · {machine} picked up {count, plural, one {# change} other {# changes}} waiting in the cloud", description: "History graph: the machine running the race took down changes queued online, in one go" },
          values,
        ),
      };
    if (!arrow.count)
      return {
        kind: "sync",
        from: "host",
        to: "synced",
        what: intl.formatMessage(
          { id: "hAck1", defaultMessage: "{time} · {machine} recorded {acked, plural, one {# change} other {# changes}} made in the cloud", description: "History graph: a push carrying only changes queued online, which the machine reports done — nothing new goes up" },
          values,
        ),
      };
    const pushed = intl.formatMessage(
      { id: "hPush1", defaultMessage: "{time} · {machine} sent up {count, plural, one {# change} other {# changes}}", description: "History graph: one push of changes from the machine running the race to the online copy" },
      values,
    );
    const acked = arrow.acked
      ? " · " +
        intl.formatMessage(
          { id: "hAck3", defaultMessage: "{acked, plural, one {recorded # made in the cloud} other {recorded # made in the cloud}}", description: "History graph: after a push's count, how many of the changes it carried were only reported done (queued online)" },
          values,
        )
      : "";
    return { kind: "sync", from: "host", to: "synced", what: pushed + acked };
  };
  for (const [way, arrows] of [["push", pushes], ["collect", collections]] as const)
    for (const [key, arrow] of arrows) {
      if (!arrow.ids.some((id) => visibleIds.has(id))) continue;
      items.push({
        at: arrow.at,
        arrow: { key: `${way}:${key}`, ids: arrow.ids, changes: arrow.count + (arrow.acked ?? 0) },
        row: arrowRow({ way, at: arrow.at, count: arrow.count, acked: arrow.acked ?? 0, from: arrow.from }),
      });
    }

  // **The race leaving and coming home**, from the cloud's record of who held it (loans):
  // only within what has been loaded, so a page further down does not draw a spell twice.
  const oldestShown = shown.length ? timeOf(shown.at(-1)!) : new Date(now);
  const within = (at: Date) => !more || at >= oldestShown;
  for (const loan of loans.data ?? []) {
    const taker = { name: nameFor(loan.taken_by) || loan.taken_by.slice(0, 8), ...colourOf(loan.taken_by) };
    const taken = new Date(loan.taken_at);
    if (within(taken)) {
      // The machine starts from the online copy: everything, down, the moment it takes over.
      items.push({
        at: new Date(taken.getTime() + 1),
        row: {
          kind: "sync",
          from: "synced",
          to: "host",
          what: intl.formatMessage(
            { defaultMessage: "{time} · {machine} copied the race from the cloud", description: "History graph: the machine that took the race copies all of it from the online copy" },
            { time: clock(taken), machine: shortMachine(loan.instance_name) },
          ),
        },
      });
      items.push({
        at: taken,
        row: {
          kind: "take",
          id: "",
          at: clock(taken),
          who: taker,
          where: loan.instance_name,
          what: intl.formatMessage({ defaultMessage: "Took the race onto {machine}", description: "History graph: a machine took the race" }, { machine: shortMachine(loan.instance_name) }),
        },
      });
    }
    if (loan.returned_at && within(new Date(loan.returned_at)))
      items.push({
        at: new Date(loan.returned_at),
        row: {
          kind: "handback",
          id: "",
          at: clock(new Date(loan.returned_at)),
          who: taker,
          where: loan.instance_name,
          what: intl.formatMessage({ id: "hBack1", defaultMessage: "{machine} gave the race back to the cloud", description: "History graph: the race handed back to the cloud" }, { machine: shortMachine(loan.instance_name) }),
        },
      });
  }
  // Every arrow on its own, as every act is.
  const merged = items.sort((a, b) => b.at.getTime() - a.at.getTime());
  const marked = new Set(picked?.ids);
  const rows: HistoryRow[] = merged.map(({ row, op, arrow }) => {
    if (row.kind === "change" && op && marked.has(op)) return { ...row, marked: true };
    if (row.kind === "sync" && arrow)
      return {
        ...row,
        picked: picked?.key === arrow.key,
        onPick: () => setPicked((now) => (now?.key === arrow.key ? null : arrow)),
      };
    return row;
  });

  return (
    <div className="grid gap-2">
      {/* **The page's tools, under the bar** while the history scrolls — as the start check
          keeps its own. For now one: clearing what an arrow marked. */}
      <div className="sticky top-[calc(var(--bar-offset)+0.5rem)] z-30 flex w-fit items-center gap-0.5 rounded-full border bg-background/95 p-1 shadow-lg backdrop-blur">
        <Popover>
          <Tooltip content={intl.formatMessage({ defaultMessage: "Show only some people and devices", description: "History toolbar: tooltip of the person-and-device filter" })}>
            <span className="inline-flex">
              <PopoverTrigger asChild>
                <Button
                  type="button"
                  size="icon"
                  variant="ghost"
                  className={cn("relative size-8 rounded-full", only.length && "bg-primary text-primary-foreground hover:bg-primary/90 hover:text-primary-foreground")}
                  aria-label={intl.formatMessage({ defaultMessage: "Show only some people and devices", description: "History toolbar: tooltip of the person-and-device filter" })}
                >
                  <FilterIcon className="size-4" aria-hidden />
                  {only.length ? (
                    <span className="absolute -top-1 -right-1 grid size-4 place-items-center rounded-full bg-foreground text-[10px] text-background tabular-nums">{only.length}</span>
                  ) : null}
                </Button>
              </PopoverTrigger>
            </span>
          </Tooltip>
          <PopoverContent align="start" className="w-[28rem] max-w-[90vw] p-0">
            <ReferenceTicks value={only} options={whoOptions} ordered={false} onCommit={(next) => setOnly(next as string[])} />
          </PopoverContent>
        </Popover>
        <Tooltip
          content={
            picked
              ? intl.formatMessage(
                  { id: "hMark2", defaultMessage: "Clear marking ({count, plural, one {# change} other {# changes}})", description: "History toolbar: tooltip of the button clearing what an arrow marked, with how many" },
                  { count: picked.changes },
                )
              : intl.formatMessage({ defaultMessage: "Press an arrow to mark what it carried", description: "History toolbar: nothing is marked; how to mark" })
          }
        >
          <span className="inline-flex">
            <Button
              type="button"
              size="icon"
              variant="ghost"
              className="size-8 rounded-full"
              disabled={!picked}
              onClick={() => setPicked(null)}
              aria-label={intl.formatMessage({ defaultMessage: "Clear marking", description: "History toolbar: removes the marking an arrow made" })}
            >
              <HighlighterIcon className={cn("size-4", picked && "text-amber-600")} aria-hidden />
            </Button>
          </span>
        </Tooltip>
      </div>
      <div className="flex items-center justify-end gap-2 text-xs text-muted-foreground">
        <span aria-live="polite">
          {head.isFetching ? (
            <FormattedMessage defaultMessage="Looking for newer changes…" description="History graph: the newest changes are being asked for" />
          ) : (
            <FormattedMessage
              defaultMessage="Newest changes appear on top by themselves · checked {time}"
              description="History graph: the list refreshes itself; when it last did"
              values={{ time: new Date(head.dataUpdatedAt).toLocaleTimeString(intl.locale) }}
            />
          )}
        </span>
        <Button size="icon" variant="ghost" className="size-7" onClick={() => void head.refetch()} disabled={head.isFetching}
          title={intl.formatMessage({ defaultMessage: "Check for newer changes now", description: "History graph: refresh button" })}
          aria-label={intl.formatMessage({ defaultMessage: "Check for newer changes now", description: "History graph: refresh button" })}>
          <RefreshCwIcon className={cn("size-3.5", head.isFetching && "animate-spin")} aria-hidden />
        </Button>
      </div>
      <HistoryGraph rows={rows} continuesBelow={more} />
      <div ref={bottom} className="py-3 text-center text-xs text-muted-foreground">
        {more ? (
          fetchingTail ? (
            <FormattedMessage defaultMessage="Loading older changes…" description="History graph: older changes are loading" />
          ) : (
            <Button size="sm" variant="ghost" onClick={() => void (tail.data ? tail.fetchNextPage() : tail.refetch())}>
              <FormattedMessage defaultMessage="Load older changes" description="History graph: button loading the next older changes" />
            </Button>
          )
        ) : (
          <FormattedMessage
            id="hEnd01"
            defaultMessage="{count, plural, one {# change} other {# changes}} · the beginning of this race's history"
            description="History graph: the end of the list, with how many changes there are"
            values={{ count: total }}
          />
        )}
      </div>
      <ScrollToTop />
    </div>
  );
}

/** A race's content column, when it is the thing that scrolls (from `lg` up). */
function scrollingColumn(): HTMLElement | null {
  const column = document.getElementById("event-content");
  return column && getComputedStyle(column).overflowY === "auto" ? column : null;
}

/** A button back to the top, once the page has been scrolled a screen or so down. */
function ScrollToTop() {
  const intl = useIntl();
  const [shown, setShown] = useState(false);
  useEffect(() => {
    // What scrolls the page: a race's own content column from `lg` up, the window otherwise.
    const column = scrollingColumn();
    const target: HTMLElement | Window = column ?? window;
    const follow = () => setShown((column ? column.scrollTop : window.scrollY) > window.innerHeight);
    follow();
    target.addEventListener("scroll", follow, { passive: true });
    return () => target.removeEventListener("scroll", follow);
  }, []);
  if (!shown) return null;
  const label = intl.formatMessage({ defaultMessage: "Back to the newest changes", description: "History graph: scroll-to-top button" });
  return (
    <Button
      size="icon"
      variant="secondary"
      className="fixed right-4 bottom-20 z-20 size-10 rounded-full shadow-md lg:bottom-6"
      onClick={() => (scrollingColumn() ?? window).scrollTo({ top: 0, behavior: "smooth" })}
      title={label}
      aria-label={label}
    >
      <ArrowUpIcon className="size-5" aria-hidden />
    </Button>
  );
}


/** How many groups the synchronization dialog shows, newest first. */
const SYNC_GROUPS = 10;
/** How many of the newest acts it reads to find them. */
const SYNC_ACTS = 200;
/** How many it asks for on a refresh, to add to those it holds. */
const SYNC_REFRESH = 50;

/**
 * **The race's latest stretches between synchronizations**, for the synchronization dialog:
 * the changes made on one lane in a row — online, at the machine running the race, or asked
 * for online and carried out there — as one row each, with how many, when and by whom, and
 * between them the arrows of the race being kept in step: the machine taking the race and
 * handing it back, its pushes up and its collections down, those of one way in a row as one.
 * The newest [`SYNC_GROUPS`] stretches, no ids: each change is the changes page's, which the
 * dialog links to.
 */
export function SyncHistory({ eventId }: { eventId: string }) {
  const now = useNow();
  const intl = useIntl();
  // **Kept, and added to**: the acts already read stay in the cache between openings, and a
  // refresh asks only for the newest page, merged in by id — a new act added, one that grew
  // (a push bringing more of it) replaced. Only when a whole page is new, and so more may
  // have come than it holds, is the lot read again.
  const queryClient = useQueryClient();
  const recentKey = ["event-operations", "online", eventId, "sync-recent"];
  const recent = useQuery({
    queryKey: recentKey,
    queryFn: async (): Promise<OperationPage> => {
      const held = queryClient.getQueryData<OperationPage>(recentKey);
      const read = async (limit: number) =>
        (await apis.online.get<OperationPage>(`/api/events/${eventId}/${OPERATIONS_SUFFIX}`, { params: { limit, offset: 0 }, ...forView("sync-dialog") })).data;
      if (!held) return read(SYNC_ACTS);
      const newest = await read(SYNC_REFRESH);
      const known = new Set(held.operations.map((o) => o.id));
      if (newest.operations.length === SYNC_REFRESH && !newest.operations.some((o) => known.has(o.id))) return read(SYNC_ACTS);
      const fresh = new Map(newest.operations.map((o) => [o.id, o]));
      const operations = [...newest.operations, ...held.operations.filter((o) => !fresh.has(o.id))]
        .sort((a, b) => b.ended_at.localeCompare(a.ended_at))
        .slice(0, SYNC_ACTS);
      return { ...newest, operations, limit: SYNC_ACTS };
    },
    refetchInterval: HEAD_REFRESH_MS,
    gcTime: 60 * 60_000,
  });
  const loans = useQuery({
    queryKey: ["event-operations", "online", eventId, "loans"],
    queryFn: async () =>
      (await apis.online.get<Loan[]>(`/api/events/${eventId}/master/loans`, forView("sync-dialog")).catch(() => ({ data: [] as Loan[] }))).data,
    refetchInterval: HEAD_REFRESH_MS,
  });
  const operations = (recent.data?.operations ?? []).filter((operation) => !changedNothing(operation));
  const queue = useQuery({
    queryKey: ["event-operations", "online", eventId, "collected"],
    queryFn: async () =>
      (await apis.online.get<{ id: string; submitted_at: string; collected_at?: string | null }[]>(`/api/events/${eventId}/queue`, forView("sync-dialog")).catch(() => ({ data: [] }))).data,
    enabled: operations.some((o) => o.synced?.intent && !(o.synced.collected && o.synced.submitted)),
    staleTime: HEAD_REFRESH_MS,
  });
  const queued = new Map((queue.data ?? []).map((i) => [i.id, i]));
  const { nameFor } = useUserNames([
    ...operations.flatMap((o) => (o.actor ? [o.actor.uid] : [])),
    ...(loans.data ?? []).map((loan) => loan.taken_by),
  ]);
  if (!operations.length) return null;

  const clock = (at: Date) => at.toLocaleTimeString(intl.locale, { hour: "2-digit", minute: "2-digit" });
  const today = new Date(now).toDateString();
  const stamp = (at: Date) =>
    at.toDateString() === today ? clock(at) : `${at.toLocaleDateString(intl.locale, { month: "short", day: "numeric" })} ${clock(at)}`;
  const span = (first: Date, last: Date) => (stamp(first) === stamp(last) ? stamp(last) : `${stamp(first)} – ${stamp(last)}`);
  const personOf = (uid: string | undefined, name?: string | null): Person =>
    uid
      ? { name: name || nameFor(uid) || uid.slice(0, 8), ...colourOf(uid) }
      : { name: "Salg-O", dot: "fill-muted-foreground", text: "text-muted-foreground" };

  // The same reading of a synced change as the changes page's.
  const collectedOf = (o: OperationRecord) =>
    o.synced?.collected ?? (o.synced?.intent ? (queued.get(o.synced.intent)?.collected_at ?? undefined) : undefined);
  const laneOf = (o: OperationRecord): Lane => (o.synced ? (collectedOf(o) ? "synced" : "host") : "online");
  const timeOf = (o: OperationRecord) => {
    const asked = collectedOf(o) ? (o.synced?.submitted ?? (o.synced?.intent ? queued.get(o.synced.intent)?.submitted_at : undefined)) : undefined;
    return new Date(asked ?? o.synced?.at ?? o.ended_at);
  };

  // The acts and the race's comings and goings, newest first; the arrows go with the groups
  // holding what they carried, below.
  type Moment = { at: Date; kind: "act"; operation: OperationRecord } | { at: Date; kind: "edge"; row: HistoryRow };
  const moments: Moment[] = operations.map((operation) => ({ at: timeOf(operation), kind: "act", operation }));
  const oldest = timeOf(operations.at(-1)!);
  for (const loan of loans.data ?? []) {
    const who = personOf(loan.taken_by);
    const taken = new Date(loan.taken_at);
    if (taken >= oldest)
      moments.push({
        at: taken,
        kind: "edge",
        row: { kind: "take", id: "", at: stamp(taken), who, where: loan.instance_name, what: intl.formatMessage({ defaultMessage: "Took the race onto {machine}", description: "History graph: a machine took the race" }, { machine: shortMachine(loan.instance_name) }) },
      });
    if (loan.returned_at && new Date(loan.returned_at) >= oldest)
      moments.push({
        at: new Date(loan.returned_at),
        kind: "edge",
        row: { kind: "handback", id: "", at: stamp(new Date(loan.returned_at)), who, where: loan.instance_name, what: intl.formatMessage({ id: "hBack1", defaultMessage: "{machine} gave the race back to the cloud", description: "History graph: the race handed back to the cloud" }, { machine: shortMachine(loan.instance_name) }) },
      });
  }
  moments.sort((a, b) => b.at.getTime() - a.at.getTime());

  // Acts of one lane in a row are one group; a take-over or hand-back ends one. Stop once the
  // groups are all there.
  type Arrow = { way: "push" | "confirm" | "collect"; first: Date; last: Date; count: number; from: string };
  type Group = { tag: "group"; lane: Lane; first: Date; last: Date; changes: number; people: Map<string, Person>; arrows: Arrow[] };
  const out: (Group | HistoryRow)[] = [];
  const groupOf = new Map<string, Group>();
  let groups = 0;
  for (const moment of moments) {
    if (moment.kind === "edge") {
      if (groups === SYNC_GROUPS) break;
      out.push(moment.row);
      continue;
    }
    const last = out.at(-1);
    const lane = laneOf(moment.operation);
    const who = personOf(moment.operation.actor?.uid, moment.operation.actor?.name);
    let group: Group;
    if (last && "tag" in last && last.tag === "group" && last.lane === lane) {
      group = last;
      group.first = moment.at;
      group.changes += moment.operation.changes;
      group.people.set(who.name, who);
    } else {
      if (groups === SYNC_GROUPS) break;
      groups += 1;
      group = { tag: "group", lane, first: moment.at, last: moment.at, changes: moment.operation.changes, people: new Map([[who.name, who]]), arrows: [] };
      out.push(group);
    }
    groupOf.set(moment.operation.id, group);
  }
  while (out.length && !("tag" in out.at(-1)!)) out.pop();

  // Each push and collection, onto the group holding what it carried — one arrow per way and
  // machine for a group, spanning when they happened.
  for (const o of operations) {
    const group = groupOf.get(o.id);
    const mark = o.synced;
    if (!group || !mark) continue;
    const add = (way: Arrow["way"], at: Date) => {
      const from = mark.from ?? "";
      const arrow = group.arrows.find((a) => a.way === way && a.from === from);
      if (!arrow) group.arrows.push({ way, first: at, last: at, count: o.changes, from });
      else {
        if (at < arrow.first) arrow.first = at;
        if (at > arrow.last) arrow.last = at;
        arrow.count += o.changes;
      }
    };
    // What was asked for online goes back up only as done — as the changes page says it.
    if (mark.push) add(group.lane === "synced" ? "confirm" : "push", new Date(o.ended_at));
    const collected = collectedOf(o);
    if (collected) add("collect", new Date(collected));
  }

  const arrowRow = (arrow: Arrow): HistoryRow =>
    arrow.way === "confirm"
      ? {
          kind: "sync",
          from: "host",
          to: "synced",
          what: intl.formatMessage(
            { id: "hAckUp1", defaultMessage: "{span} · {machine} recorded {count, plural, one {# change} other {# changes}} made in the cloud", description: "Synchronization dialog: the pushes reporting a stretch of changes queued online done, as one arrow" },
            { span: span(arrow.first, arrow.last), machine: shortMachine(arrow.from), count: arrow.count },
          ),
        }
      : arrow.way === "push"
      ? {
          kind: "sync",
          from: "host",
          to: "synced",
          what: intl.formatMessage(
            { id: "hUp1", defaultMessage: "{span} · {machine} sent up {count, plural, one {# change} other {# changes}}", description: "Synchronization dialog: the pushes of a stretch up to the online copy, as one arrow" },
            { span: span(arrow.first, arrow.last), machine: shortMachine(arrow.from), count: arrow.count },
          ),
        }
      : {
          kind: "sync",
          from: "synced",
          to: "host",
          what: intl.formatMessage(
            { id: "hDown1", defaultMessage: "{span} · {machine} picked up {count, plural, one {# change} other {# changes}} waiting in the cloud", description: "Synchronization dialog: the collections of a stretch down from the online copy, as one arrow" },
            { span: span(arrow.first, arrow.last), machine: shortMachine(arrow.from), count: arrow.count },
          ),
        };
  const rows: HistoryRow[] = out.flatMap((item): HistoryRow[] => {
    if (!("tag" in item)) return [item];
    // Newest first: the push back up above the collection that brought the changes down.
    const arrows = [...item.arrows].sort((a, b) => b.last.getTime() - a.last.getTime()).map(arrowRow);
    return [
      ...arrows,
      {
        kind: "group",
        lane: item.lane,
        span: span(item.first, item.last),
        people: [...item.people.values()],
        what: intl.formatMessage(
          { id: "hGroup1", defaultMessage: "{count, plural, one {# change} other {# changes}}", description: "Synchronization dialog: how many changes one stretch on one lane made" },
          { count: item.changes },
        ),
      },
    ];
  });

  return (
    <div className="grid gap-2">
      <HistoryGraph rows={rows} continuesBelow={groups === SYNC_GROUPS || (recent.data?.more ?? (recent.data?.total ?? 0) > operations.length)} />
      <div className="flex justify-center">
        <Button asChild size="sm" variant="outline">
          <Link to="/events/$eventId/changes" params={{ eventId }}>
            <FormattedMessage defaultMessage="All changes" description="Synchronization dialog: button to the race's full history" />
          </Link>
        </Button>
      </div>
    </div>
  );
}
