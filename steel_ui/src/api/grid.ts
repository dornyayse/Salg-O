import {
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import { invalidateEventData } from "./eventData";
import { settledDocs } from "./eventSync";
import { type IntentOp, type MasterInfo, changeId, submitIntent } from "./master";
import { classesKeptOnClassChange, keepReadsOnCardChange } from "@/api/readouts";

/**
 * One page of a collection, and the columns it is made of.
 *
 * Mirrors `steel_event::grid_query` and `steel_event::plugin_manifest::ColumnSpec`. The
 * browser never holds more than a page: the sorting, filtering, grouping and searching
 * all happen on the server, which is the whole point — a race with two thousand entries
 * used to send two thousand documents to a phone to show fifty.
 */

export type ColumnKind =
  | "text"
  | "number"
  | "duration"
  | "clock"
  /** `2026-11-22` — mirrors `ColumnKind::Date`. */
  | "date"
  | "boolean"
  | "select"
  | "reference"
  /** Several ids from one collection, stored as an array — mirrors `ColumnKind::References`. */
  | "references"
  | "list";

export type Capability = "public" | "read" | "record" | "manage" | "administer";

export interface ColumnOption {
  value: string;
  label: string;
}

export interface ColumnReference {
  collection: string;
  label_field: string;
  /** What an id whose document was removed reads as — "deleted category". */
  gone?: string;
  /** What a document with an empty label reads as — "vacant place". */
  unnamed?: string;
  /** A `references` column whose order is its meaning — a start row's classes. */
  ordered?: boolean;
  /** Documents with something in this field are named, and never offered to pick. */
  not_with?: string;
}

/** A collection's names by id, and which of them are only ever read (`not_with`). */
export class ReferenceLabels extends Map<string, string> {
  readonly unpickable = new Set<string>();
}

/** Mirrors `steel_event::plugin_manifest::ColumnSpec`. */
export interface ColumnSpec {
  field: string;
  label: string;
  kind: ColumnKind;
  /** Absent means nobody edits this column — a computed place, an elapsed time. */
  edit?: Capability;
  sortable?: boolean;
  filterable?: boolean;
  groupable?: boolean;
  searchable?: boolean;
  /** Keeps its value for the next new record — the registration desk keeping the class. */
  sticky?: boolean;
  /** The editor offers what is already in this column, and takes something new. */
  suggest?: boolean;
  /** Starts hidden: the reader turns it on in the column chooser. */
  default_hidden?: boolean;
  /** What an empty cell means, where empty is an answer — an entry's rounds: every round. */
  empty_label?: string;
  /** Shown only while this collection holds two or more documents (an event's rounds). */
  only_with_several?: string;
  /** 0 heads the card on a narrow screen; the rest follow until the width runs out. */
  priority: number;
  options?: ColumnOption[];
  reference?: ColumnReference;
  /** Numbered from 1 among the rows sharing this field; the editor offers the free numbers. */
  numbered_within?: string;
  /** Came from a source and may be corrected; the first correction keeps the source's value. */
  keeps_original?: boolean;
}

/**
 * What the source gave a `keeps_original` cell that has since been corrected by hand, or
 * `undefined` when it has not — the server keeps it under the row's `originals`.
 */
export function originalOf(column: ColumnSpec, row: Record<string, unknown>): unknown {
  if (!column.keeps_original) return undefined;
  const originals = row.originals;
  if (!originals || typeof originals !== "object") return undefined;
  const original = (originals as Record<string, unknown>)[column.field];
  if (original === undefined || String(original ?? "") === String(row[column.field] ?? "")) return undefined;
  return original;
}

export type Direction = "asc" | "desc";
export type FilterOp =
  | "eq"
  | "ne"
  | "contains"
  | "gt"
  | "lt"
  | "empty"
  | "not_empty"
  /** One of a list — the tick-box filter. An empty list means no filter, not no rows. */
  | "in";

export interface SortBy {
  field: string;
  dir: Direction;
}

export interface Filter {
  field: string;
  op: FilterOp;
  value?: unknown;
}

export interface GridQuery {
  page?: number;
  size?: number;
  sort?: SortBy[];
  q?: string;
  filters?: Filter[];
  group?: string;
}

export interface GroupCount {
  key: string;
  count: number;
}

export interface GridPage {
  rows: Record<string, unknown>[];
  /** Rows matching before paging — what "showing 1–50 of 812" needs. */
  total: number;
  page: number;
  size: number;
  groups?: GroupCount[];
  /**
   * The columns these rows are made of, as the server defines them.
   *
   * Taken from the response rather than from the manifest the client may also hold, so
   * there is one source for what a column is and it is the same one that just enforced
   * it — and so the host's card reads, whose columns exist only in Rust, work through the
   * identical path.
   */
  columns: ColumnSpec[];
}

/**
 * Where a grid gets its rows.
 *
 * Two shapes because two things are gridded: a plugin's collection, and the host's own
 * card reads. Everything above this — the component, the editors, the toolbar — is
 * identical for both, which is what stops the readouts grid being a fifth hand-built list.
 */
export type GridSource =
  | {
      kind: "collection";
      eventId: string;
      pluginId: string;
      collection: string;
    }
  | { kind: "readouts"; eventId: string }
  /** The deployment's register of competitors, read-only. No event, so `eventId` is empty. */
  | { kind: "registry"; eventId: "" }
  /** One of the administrators' lists, read-only — `steel_event::api::SUPER_ADMIN_GRID_QUERY_PATH`. */
  | { kind: "admin"; list: AdminGridList; eventId: "" };

/** The administrators' lists the grid can show. */
export type AdminGridList = "users" | "organisations" | "events";

/** Mirrors `steel_event::api::SUPER_ADMIN_GRID_QUERY_PATH`, less its `{list}/query`. */
export const ADMIN_GRID_PATH = "/api/super-admin/grid";

/** Mirrors `steel_event::api::SUPER_ADMIN_REGISTRY_PATH`. */
export const REGISTRY_PATH = "/api/super-admin/registry";

function queryPath(source: GridSource, mode: GridMode): string {
  const leaf = mode === "recent" ? "recent" : "query";
  if (source.kind === "registry") return `${REGISTRY_PATH}/query`;
  if (source.kind === "admin") return `${ADMIN_GRID_PATH}/${source.list}/query`;
  return source.kind === "collection"
    ? `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}/${leaf}`
    : `/api/events/${source.eventId}/readouts/${leaf}`;
}

/**
 * Which of the two questions a grid is asking.
 *
 * `query` is "show me this collection, the way I have arranged it". `recent` is "what has
 * just happened here" — the change trail's order, which no arrangement of the documents can
 * produce, and the one thing somebody wants immediately after an edit moved a row out of
 * the view they were looking at.
 */
export type GridMode = "query" | "recent";

/** The field a recent row carries its own timestamp in. Mirrors `grid_query::MODIFIED_AT`. */
export const MODIFIED_AT = "_modified_at";

/** The collection a source writes to, as `invalidateEventData` narrows by it. */
function sourceCollection(source: GridSource): string {
  return source.kind === "collection" ? source.collection : source.kind;
}

/** The key everything about one source hangs off. */
export function gridKey(source: GridSource, backend: Backend = "online") {
  if (source.kind === "registry") return ["grid", backend, "registry"];
  if (source.kind === "admin") return ["grid", backend, "admin", source.list];
  return source.kind === "collection"
    ? ["grid", backend, source.eventId, source.pluginId, source.collection]
    : ["grid", backend, source.eventId, "readouts"];
}

/**
 * One page.
 *
 * `keepPreviousData` on purpose: without it, every page turn and every keystroke of a
 * search blanks the table and jumps the scroll position, which reads as the page breaking
 * rather than as it thinking.
 */
export function useGridPage(
  source: GridSource,
  query: GridQuery,
  backend: Backend = "online",
  mode: GridMode = "query",
) {
  return useQuery({
    queryKey: [...gridKey(source, backend), mode, query],
    placeholderData: keepPreviousData,
    // The `signal` is what makes an optimistic edit land *immediately*: a write cancels the
    // page requests first, so a refetch already on its way cannot arrive afterwards and
    // undo it — and without passing this through, "cancel" can only mean "wait for it to
    // finish", which put the round trip back in front of the typing it was removing.
    queryFn: async ({ signal }) => {
      // A recent page takes what it can honour: no sort, no grouping, but the search and
      // the filters are the reader's question and it answers them like any other page.
      const body =
        mode === "recent"
          ? {
              page: query.page,
              size: query.size,
              q: query.q,
              filters: query.filters,
            }
          : query;
      const { data } = await apis[backend].post<GridPage>(
        queryPath(source, mode),
        body,
        {
          signal,
        },
      );
      return data;
    },
  });
}

/**
 * Puts a change into every cached page that is showing the record, before the server has
 * answered.
 *
 * The point is not speed for its own sake — it is that a cell somebody has just typed into
 * should not flick back to its old value for the length of a request. `update` returns the
 * new document, or `null` to remove the row.
 *
 * Returns the previous cache contents so the caller can put them back if the write fails:
 * an optimistic update that cannot be undone is just a lie with better timing.
 */
function patchCachedRows(
  queryClient: ReturnType<typeof useQueryClient>,
  key: unknown[],
  id: string,
  update: (row: Record<string, unknown>) => Record<string, unknown> | null,
) {
  const previous = queryClient.getQueriesData<GridPage>({ queryKey: key });
  queryClient.setQueriesData<GridPage>({ queryKey: key }, (page) => {
    if (!page?.rows?.some((row) => row.id === id)) return page;
    const rows: Record<string, unknown>[] = [];
    let removed = 0;
    for (const row of page.rows) {
      if (row.id !== id) {
        rows.push(row);
        continue;
      }
      const next = update(row);
      if (next) rows.push(next);
      else removed += 1;
    }
    // The total follows a removal: "showing 1–50 of 812" with 811 left is the kind of
    // wrong that only shows up as somebody counting entries at a registration desk.
    return { ...page, rows, total: page.total - removed };
  });
  return previous;
}

/** Puts back what {@link patchCachedRows} replaced, when the write turns out to have failed. */
/**
 * Rewrites every cached page of one grid at once, for a change whose outcome the screen
 * knows before the server says so — a class moved, and the rest renumbered. `update` is
 * handed each page's rows and the query that page answers, so it can put them back in that
 * query's order. Returns the pages as they were, for `restoreCachedRows`.
 */
export function rearrangeCachedRows(
  queryClient: ReturnType<typeof useQueryClient>,
  source: GridSource,
  update: (rows: Record<string, unknown>[], query: GridQuery | undefined) => Record<string, unknown>[],
  backend: Backend = "online",
) {
  const previous = queryClient.getQueriesData<GridPage>({ queryKey: gridKey(source, backend) });
  for (const [key, page] of previous) {
    if (!page?.rows) continue;
    // `[...gridKey, mode, query]` — see `useGridPage`.
    const query = key[gridKey(source, backend).length + 1] as GridQuery | undefined;
    queryClient.setQueryData<GridPage>(key, { ...page, rows: update(page.rows, query) });
  }
  return previous;
}

export function restoreCachedRows(
  queryClient: ReturnType<typeof useQueryClient>,
  previous: [readonly unknown[], GridPage | undefined][] | undefined,
) {
  for (const [key, page] of previous ?? []) {
    queryClient.setQueryData(key, page);
  }
}

/**
 * A grid's write, or — where a machine is running the race and the server says the change
 * belongs in its queue (409 with `master` and `queue_path`) — the same change sent there.
 *
 * Every write during a loan goes through the queue, the machine's own included
 * (`docs/BORROWING_MASTER.md`, *The rule: one door*). The format screens' writes did this
 * already (`formats/api.ts`); the grid's did not, so adding a class on the phone running the
 * race was refused with "changes go through its queue". A refusal that is not that — closed
 * to the internet, mid hand-over — is passed on as it is.
 */
async function directOrQueued<T>(
  eventId: string,
  backend: Backend,
  direct: () => Promise<T>,
  op: () => Promise<IntentOp>,
): Promise<T | unknown> {
  try {
    return await direct();
  } catch (error) {
    const answer = (error as { response?: { status?: number; data?: Record<string, unknown> } }).response;
    const data = answer?.data;
    if (answer?.status !== 409 || !data?.master || !data.queue_path || data.offline_only || data.frozen) throw error;
    const master = data.master as MasterInfo;
    // Here, the queue is this server's own: no detour over the venue network to itself.
    const route = data.use_queue === true ? { ...master, lan_url: null } : master;
    const sent = await op();
    const { intent } = await submitIntent(eventId, sent, route, backend);
    if (intent.status === "rejected") throw new Error(intent.error ?? "the machine running this event refused the change");
    if (intent.status === "conflicted") throw new Error(intent.decision ?? "somebody changed the same thing at the same time");
    // Pending: taken, not yet applied — the outbox says it is on its way.
    if (intent.status === "pending") return "doc" in sent ? sent.doc : null;
    return intent.result ?? null;
  }
}

/** The stored document — not the grid's row, which carries computed columns — as a queued edit's base. */
async function storedDoc(source: GridSource & { kind: "collection" }, id: string, backend: Backend) {
  const { data } = await apis[backend].get<Record<string, unknown>[]>(
    `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}`,
  );
  return (Array.isArray(data) ? data : []).find((d) => d.id === id) ?? null;
}

/**
 * Changes one field of one record.
 *
 * A `PATCH` rather than a whole-document write, because that is what carries the column's
 * own permission: the server checks the caller may edit *this field*, not merely that they
 * may write the collection.
 */
export function usePatchCell(source: GridSource, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    onMutate: async ({ id, field, value }) => {
      // In flight requests would land after the optimistic write and undo it.
      await queryClient.cancelQueries({ queryKey: gridKey(source, backend) });
      return {
        previous: patchCachedRows(
          queryClient,
          gridKey(source, backend),
          id,
          (row) => ({
            ...row,
            [field]: value,
          }),
        ),
      };
    },
    onError: (_error, _variables, context) => {
      restoreCachedRows(queryClient, context?.previous);
    },
    mutationFn: async ({
      id,
      field,
      value,
      confirmed,
    }: {
      id: string;
      field: string;
      value: unknown;
      /** Warned about this change and going ahead. */
      confirmed?: boolean;
    }) => {
      if (source.kind !== "collection") {
        throw new Error(
          "only a plugin collection can be edited a field at a time",
        );
      }
      if (source.collection === "competitors" && field === "si_card") {
        const before = await storedDoc(source, id, backend);
        await keepReadsOnCardChange(source.eventId, id, String(before?.si_card ?? ""), String(value ?? ""), backend);
      }
      // A class changed after a round was run: written whole, with the rounds already run
      // recorded in the class they were run in (`classesKeptOnClassChange`) — a field no
      // column declares, which a one-field write cannot carry.
      if (source.collection === "competitors" && field === "category_id") {
        const before = await storedDoc(source, id, backend);
        const kept = await classesKeptOnClassChange(source.eventId, before, value, backend);
        if (before && kept) {
          return (
            await apis[backend].put(
              `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}/${id}${confirmed ? "?confirmed=true" : ""}`,
              { ...before, category_id: value, round_classes: kept, id },
            )
          ).data;
        }
      }
      return directOrQueued(
        source.eventId,
        backend,
        async () =>
          (
            await apis[backend].patch(
              `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}/${id}${confirmed ? "?confirmed=true" : ""}`,
              { field, value },
            )
          ).data,
        async () => {
          const base = await storedDoc(source, id, backend);
          return {
            kind: "plugin_update",
            plugin_id: source.pluginId,
            collection: source.collection,
            doc_id: id,
            doc: { ...(base ?? {}), [field]: value, id },
            base: base ?? undefined,
          };
        },
      );
    },
    // On the way out either way: a failed write has to go back to what the server holds,
    // and a successful one has to pick up whatever else changed with it.
    onSettled: () => {
      invalidateEventData(
        queryClient,
        source.eventId,
        sourceCollection(source),
      );
    },
  });
}

/** Creates or replaces a whole record — what the row dialog saves. */
export function useSaveRow(source: GridSource, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    // Only an edit is applied ahead of the answer. A new record has no id yet, and one
    // invented here would have to be reconciled with the server's — for the sake of
    // showing a row half a second earlier.
    onMutate: async ({ id, doc }) => {
      if (!id) return {};
      await queryClient.cancelQueries({ queryKey: gridKey(source, backend) });
      return {
        previous: patchCachedRows(
          queryClient,
          gridKey(source, backend),
          id,
          (row) => ({
            ...row,
            ...doc,
          }),
        ),
      };
    },
    onError: (_error, _variables, context) => {
      restoreCachedRows(queryClient, context?.previous);
    },
    mutationFn: async ({
      id,
      doc,
      confirmed,
    }: {
      id?: string;
      doc: Record<string, unknown>;
      /** Warned about this change and going ahead. */
      confirmed?: boolean;
    }) => {
      if (source.kind !== "collection") {
        throw new Error("only a plugin collection can be written this way");
      }
      if (id && source.collection === "competitors" && "si_card" in doc) {
        const before = await storedDoc(source, id, backend);
        await keepReadsOnCardChange(source.eventId, id, String(before?.si_card ?? ""), String(doc.si_card ?? ""), backend);
      }
      if (id && source.collection === "competitors" && "category_id" in doc) {
        const kept = await classesKeptOnClassChange(source.eventId, await storedDoc(source, id, backend), doc.category_id, backend);
        if (kept) doc = { ...doc, round_classes: kept };
      }
      const base = `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}`;
      return directOrQueued(
        source.eventId,
        backend,
        async () =>
          (id
            ? await apis[backend].put(`${base}/${id}${confirmed ? "?confirmed=true" : ""}`, { ...doc, id })
            : await apis[backend].post(base, doc)
          ).data,
        async (): Promise<IntentOp> =>
          id
            ? {
                kind: "plugin_update",
                plugin_id: source.pluginId,
                collection: source.collection,
                doc_id: id,
                doc: { ...doc, id },
                base: (await storedDoc(source, id, backend)) ?? undefined,
              }
            : // A create sent through a queue names its own id, so it can be edited before applied.
              { kind: "plugin_create", plugin_id: source.pluginId, collection: source.collection, doc: { ...doc, id: changeId() } },
      );
    },
    onSettled: () => {
      invalidateEventData(
        queryClient,
        source.eventId,
        sourceCollection(source),
      );
    },
  });
}

/** Removes one record. Bulk removal goes through a job instead — see `DataGrid`. */
export function useDeleteRow(source: GridSource, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    onMutate: async (id: string) => {
      await queryClient.cancelQueries({ queryKey: gridKey(source, backend) });
      return {
        previous: patchCachedRows(
          queryClient,
          gridKey(source, backend),
          id,
          () => null,
        ),
      };
    },
    onError: (_error, _variables, context) => {
      restoreCachedRows(queryClient, context?.previous);
    },
    mutationFn: async (id: string) => {
      const path =
        source.kind === "collection"
          ? `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}/${id}`
          : `/api/events/${source.eventId}/readouts/${id}`;
      if (source.kind !== "collection") {
        await apis[backend].delete(path);
        return;
      }
      await directOrQueued(
        source.eventId,
        backend,
        () => apis[backend].delete(path),
        async () => ({
          kind: "plugin_delete",
          plugin_id: source.pluginId,
          collection: source.collection,
          doc_id: id,
          base: (await storedDoc(source, id, backend)) ?? undefined,
        }),
      );
    },
    onSettled: () => {
      invalidateEventData(
        queryClient,
        source.eventId,
        sourceCollection(source),
      );
    },
  });
}

/**
 * Creates the record a `reference` column points at, and returns its id.
 *
 * A class typed at the registration desk that does not exist yet: the alternative is
 * leaving the entry half-typed, going to the classes screen, adding it, and coming back to
 * find the row. Only the label field is set — everything else that class needs has a
 * default or is filled in later, and a dialog demanding a course length before an entry can
 * be taken is a dialog that gets a wrong length typed into it.
 */
export function useCreateReference(
  eventId: string,
  pluginId: string,
  column: ColumnSpec | undefined,
  backend: Backend = "online",
) {
  const queryClient = useQueryClient();
  const reference = column?.reference;
  return useMutation({
    mutationFn: async (name: string) => {
      if (!reference) throw new Error("this column points at nothing");
      const { data } = await apis[backend].post<{ id?: string }>(
        `/api/events/${eventId}/plugins/${pluginId}/data/${reference.collection}`,
        { [reference.label_field ?? "name"]: name },
      );
      return typeof data?.id === "string" ? data.id : null;
    },
    onSuccess: () => {
      // The new one has to appear in the list the picker is showing, and in every other
      // grid on the page that names the same collection.
      invalidateEventData(queryClient, eventId, reference?.collection);
    },
  });
}

/** One value of a column, and how many rows hold it. Mirrors `grid_query::ValueCount`. */
export interface ValueCount {
  value: string;
  count: number;
}

/**
 * What is actually in one column, commonest first.
 *
 * Feeds both the tick-box filter and a `suggest` column's editor. Kept fresh for a minute
 * rather than on every render: it changes when somebody adds a club, which is not something
 * that happens between two keystrokes, and the list is read every time a filter is opened.
 */
export function useColumnValues(
  source: GridSource,
  field: string | null,
  backend: Backend = "online",
) {
  return useQuery({
    queryKey: [...gridKey(source, backend), "values", field],
    enabled: Boolean(field),
    staleTime: 60_000,
    queryFn: async () => {
      const path =
        source.kind === "registry"
          ? `${REGISTRY_PATH}/values`
          : source.kind === "admin"
            ? `${ADMIN_GRID_PATH}/${source.list}/values`
          : source.kind === "collection"
            ? `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}/values`
            : `/api/events/${source.eventId}/readouts/values`;
      const { data } = await apis[backend].post<{ values: ValueCount[] }>(
        path,
        { field },
      );
      return data.values ?? [];
    },
  });
}

/**
 * The whole collection, for a grid with a `numbered_within` column: which numbers are taken
 * depends on the row's group, so it is answered here rather than per row by the server.
 * Under `gridKey`, so a save that refreshes the grid refreshes this.
 */
export function useCollectionDocs(source: GridSource, enabled: boolean) {
  return useQuery({
    queryKey: [...gridKey(source), "docs"],
    enabled: enabled && source.kind === "collection",
    queryFn: async () => {
      if (source.kind !== "collection") return [];
      // The page's copy of the race where it keeps one (`api/eventSync`).
      const held = await settledDocs<Record<string, unknown>>(source.eventId, source.collection);
      if (held) return held;
      const { data } = await apis.online.get<Record<string, unknown>[]>(
        `/api/events/${source.eventId}/plugins/${source.pluginId}/data/${source.collection}`,
      );
      return data ?? [];
    },
  });
}

/**
 * The numbers a row may take: every gap below the highest the others hold, then the next.
 * Taken 2, 3, 5, 6 offers 1, 4 and 7.
 */
export function freeNumbers(taken: number[]): { gaps: number[]; next: number } {
  const held = new Set(taken.filter((n) => Number.isInteger(n) && n >= 1));
  const next = Math.max(0, ...held) + 1;
  const gaps: number[] = [];
  for (let n = 1; n < next; n++) if (!held.has(n)) gaps.push(n);
  return { gaps, next };
}

/**
 * The documents every reference column on a grid needs, to show names instead of ids.
 *
 * Deliberately the whole (small) collection: a class list is tens of rows, it is needed for
 * every row on the page and for the editor's tick-list, and paging it would mean a request
 * per cell. The rule this bends — never fetch a whole collection — is about the *listed*
 * collection, which is the one that grows with the size of the race.
 *
 * **Every column, not the first one.** This used to take a single `ColumnSpec`, and the grid
 * handed it `columns.find(kind === "reference")` — so a grid with two of them showed names in
 * one and raw ids in the other, silently and only in the second. Multiday's courses have
 * exactly that shape: the round they belong to, and the classes that run them.
 *
 * Keyed by target collection, because two columns pointing at the same one are one fetch.
 */
export function useReferenceLabels(
  eventId: string,
  pluginId: string,
  columns: ColumnSpec[] | undefined,
  backend: Backend = "online",
) {
  const wanted = [
    ...new Map(
      (columns ?? [])
        .filter((c) => c.kind === "reference" || c.kind === "references")
        .flatMap((c) =>
          c.reference ? [[c.reference.collection, c.reference] as const] : [],
        ),
    ).values(),
  ];
  const key = wanted
    .map((r) => `${r.collection}:${r.label_field ?? "name"}`)
    .sort();

  return useQuery({
    queryKey: ["grid-reference", backend, eventId, pluginId, key],
    enabled: Boolean(eventId && pluginId) && wanted.length > 0,
    staleTime: 60_000,
    queryFn: async () => {
      const byCollection = new Map<string, ReferenceLabels>();
      await Promise.all(
        wanted.map(async (reference) => {
          // The names a column points at are in the page's copy of the race, where it keeps one.
          const held = backend === "online" ? await settledDocs<Record<string, unknown>>(eventId, reference.collection) : undefined;
          const data =
            held ??
            (
              await apis[backend].get<Record<string, unknown>[]>(
                `/api/events/${eventId}/plugins/${pluginId}/data/${reference.collection}`,
              )
            ).data;
          const labels = new ReferenceLabels();
          const notWith = (columns ?? []).find((c) => c.reference?.collection === reference.collection && c.reference.not_with)?.reference?.not_with;
          for (const doc of data ?? []) {
            const id = doc.id;
            if (typeof id !== "string") continue;
            if (notWith && doc[notWith]) labels.unpickable.add(id);
            const label = doc[reference.label_field ?? "name"];
            // Empty is kept as empty: the column may say what an unnamed one is called
            // (`unnamed`), and failing that the reader is shown the id.
            // A number is a label too — a start row is named by its number.
            labels.set(
              id,
              typeof label === "string" ? label.trim() : typeof label === "number" ? String(label) : "",
            );
          }
          byCollection.set(reference.collection, labels);
        }),
      );
      return byCollection;
    },
  });
}
