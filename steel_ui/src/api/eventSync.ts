import type { QueryClient, QueryKey } from "@tanstack/react-query";

import {
  computeHere,
  dropFormats,
  feedFormats,
  formatsHere,
} from "@/lib/formatsWasm";

import { apis } from "./client";
import { adoptMasterState, type MasterState } from "./master";

/**
 * **One request keeps an open event current** — `POST /api/events/{id}/sync`, `docs/SYNC.md`.
 *
 * The screens read their collections, the card reads, the event, its stages and its readiness
 * from the query cache as they always did; this fills those entries from one sync instead of
 * each refetching on every tick of the refresh clock. It keeps the event's documents here, so a
 * screen that mounts later is served from them without asking, and tells the queries worked
 * out *from* the data (grids, the format's functions) to refetch only when the data moved.
 *
 * Kept outside React: the refresh clock, the write paths and the station all reach it, and a
 * write anywhere has to land in the one copy.
 */

interface Cursor {
  n: number;
  at: string;
}

interface CollectionChange {
  cursor: Cursor;
  full?: Record<string, unknown>[];
  upserts?: Record<string, unknown>[];
  deletes?: string[];
}

interface SyncResponse {
  collections: Record<string, CollectionChange>;
  event_tag: string;
  event?: Record<string, unknown> & { id: string; slug: string };
  plugins?: unknown[];
  readiness?: unknown[];
  /** The formats' sources the server runs; equal to this page's means they may answer here. */
  formats?: string;
  /** Fingerprints of what has its own route: `master`, `jobs`. */
  tags?: Record<string, string>;
  /** Who runs the race, sent whenever its fingerprint moved from the one asked with. */
  master?: MasterState;
}

/** A tag the sync sends → the head of the query it stands for, refetched when the tag moves. */
const TAGGED: Record<string, string> = {
  master: "event-master",
  jobs: "event-jobs",
};

interface FunctionSpec {
  name: string;
  capability?: string;
  volatile?: boolean;
  register_clubs?: boolean;
}

/** The card reads, as the sync names them. */
export const READOUTS = "@readouts";

interface Mirror {
  eventId: string;
  /** Every handle the event's queries may be keyed by — its id and its slug. */
  handles: Set<string>;
  cursors: Record<string, Cursor>;
  eventTag?: string;
  tags: Record<string, string>;
  /** Collection → id → document, in arrival order. */
  docs: Map<string, Map<string, Record<string, unknown>>>;
  /** The order a collection declares, `[field, numeric]`, for listing it as the server does. */
  orders: Map<string, [string, boolean][]>;
  queryClient: QueryClient;
  /** The event as the last sync described it. */
  event?: SyncResponse["event"];
  /** The server's formats fingerprint. */
  formats?: string;
  /** Format → its functions, and the collections it declares. */
  functions: Map<string, Map<string, FunctionSpec>>;
  declared: Map<string, string[]>;
  /** Whether the event's format files a read by run order rather than under the active round. */
  byRunOrder: boolean;
  /** Card reads put here before the server has them (`addReadsHere`), by id. */
  pending: Map<string, Record<string, unknown>>;
  running?: Promise<void>;
  /**
   * Whether the last sync answered. Until one has, and whenever one fails, the event is not
   * "synced": the refresh clock and the write paths fall back to refreshing every query as
   * they did before, so a server without the route, a lost network or a refused caller costs
   * requests, never a screen that stops moving.
   */
  ok: boolean;
  again: boolean;
}

const mirrors = new Map<string, Mirror>();

/** Heads of the queries a sync fills, which the refresh clock therefore leaves alone. */
const FILLED = new Set([
  "plugin-data",
  "readouts",
  "events",
  "event-plugins",
  "event-readiness",
  ...Object.values(TAGGED),
]);

/** Starts keeping `eventId` current; returns the stop. Idempotent per event. */
export function startEventSync(
  queryClient: QueryClient,
  eventId: string,
  slug?: string,
): () => void {
  let mirror = mirrors.get(eventId);
  if (!mirror) {
    mirror = {
      eventId,
      handles: new Set([eventId, ...(slug ? [slug] : [])]),
      cursors: {},
      tags: {},
      docs: new Map(),
      orders: new Map(),
      functions: new Map(),
      declared: new Map(),
      byRunOrder: false,
      pending: new Map(),
      queryClient,
      again: false,
      ok: false,
    };
    for (const handle of mirror.handles) mirrors.set(handle, mirror);
  } else if (slug && !mirror.handles.has(slug)) {
    mirror.handles.add(slug);
    mirrors.set(slug, mirror);
  }
  const held = mirror;
  void syncEvent(eventId);
  return () => {
    for (const handle of held.handles) mirrors.delete(handle);
    dropFormats(held.eventId);
  };
}

/**
 * Forgets what every kept copy holds and asks for each afresh — when who is asking changed
 * (`docs/ACTING_AS.md`): a delta from the old cursors would leave on screen whatever the
 * previous role could read and this one cannot. Card reads made here and not yet sent stay.
 */
export function forgetEveryCopy() {
  for (const mirror of new Set(mirrors.values())) {
    mirror.cursors = {};
    mirror.tags = {};
    mirror.eventTag = undefined;
    mirror.event = undefined;
    mirror.formats = undefined;
    mirror.docs.clear();
    mirror.orders.clear();
    mirror.functions.clear();
    mirror.declared.clear();
    mirror.ok = false;
    void syncEvent(mirror.eventId);
  }
}

/** Whether `handle` (an id or a slug) is being kept current. */
export function isSynced(handle: string): boolean {
  return mirrors.get(handle)?.ok === true;
}

/**
 * Whether the refresh clock should leave this query to the sync: one of the event's own
 * queries the sync fills, or one worked out from its data, which the sync refreshes when the
 * data moves.
 */
export function syncedQuery(
  key: QueryKey,
  derived: ReadonlySet<string>,
): boolean {
  const head = key[0];
  if (typeof head !== "string" || !(FILLED.has(head) || derived.has(head)))
    return false;
  // `["events", backend, {params}]` is a list of events, not this one.
  if (head === "events" && typeof key[2] !== "string") return false;
  return key.some((part) => typeof part === "string" && isSynced(part));
}

/** What the sync holds of a collection, in the collection's own order — or `undefined`. */
export function mirroredDocs<T>(
  handle: string,
  collection: string,
): T[] | undefined {
  const mirror = mirrors.get(handle);
  if (!mirror?.ok) return undefined;
  const docs = mirror?.docs.get(collection);
  return docs
    ? (ordered(mirror!, collection, [...docs.values()]) as T[])
    : undefined;
}

/** Resolves once the event's first sync is done, if one is under way — at once otherwise. */
export async function firstSyncSettled(handle: string): Promise<void> {
  if (!mirrors.has(handle)) await new Promise((resolve) => setTimeout(resolve, 0));
  const mirror = mirrors.get(handle);
  if (mirror && !mirror.ok && mirror.running) await mirror.running.catch(() => undefined);
}

/**
 * [`mirroredDocs`], waiting for the event's first sync when one is under way — so a screen
 * opening with the page reads the copy that sync brings rather than asking for the
 * collection on its own beside it, which every page load did for every collection it showed.
 * `undefined` when the event is not synced or the sync failed: ask the server.
 *
 * The event shell starts the sync in an effect, and React runs a child's effects before its
 * parent's, so a screen may ask first: it is given one turn for the shell to register.
 */
export async function settledDocs<T>(handle: string, collection: string): Promise<T[] | undefined> {
  await firstSyncSettled(handle);
  return mirroredDocs<T>(handle, collection);
}

/**
 * Whether a call only reads — a function a write would not follow. Such a call is not a change,
 * so it does not bring a sync after it.
 */
export function readsOnly(
  handle: string,
  formatId: string,
  fn: string,
): boolean {
  const spec = mirrors.get(handle)?.functions.get(formatId)?.get(fn);
  return Boolean(
    spec && (spec.capability === "read" || spec.capability === "public"),
  );
}

/**
 * A call worked out in this page from the event's own copy (`lib/formatsWasm`), or `undefined`
 * to ask the server. Only a function that reads (and is not `volatile`, nor handed the
 * register's clubs, which this page does not hold), only once every collection its format
 * declares and the card reads are here, and only when this page's formats are the server's.
 */
export async function computeLocally(
  handle: string,
  formatId: string,
  fn: string,
  input: unknown,
): Promise<unknown> {
  const mirror = mirrors.get(handle);
  const spec = mirror?.functions.get(formatId)?.get(fn);
  if (
    !mirror?.ok ||
    !mirror.event ||
    !spec ||
    !readsOnly(handle, formatId, fn) ||
    spec.volatile ||
    spec.register_clubs
  )
    return undefined;
  const declared = mirror.declared.get(formatId) ?? [];
  if (!declared.every((c) => mirror.docs.has(c)) || !mirror.docs.has(READOUTS))
    return undefined;
  if (!mirror.formats || (await formatsHere()) !== mirror.formats)
    return undefined;
  return computeHere(mirror.eventId, callOf(mirror, formatId, fn, input));
}

/** `localStorage["steel.formats.verify"] = "1"`: every call worked out here is asked of the server too. */
export function verifyingFormats(): boolean {
  try {
    return localStorage.getItem("steel.formats.verify") === "1";
  } catch {
    return false;
  }
}

/** Logs where this page's answer and the server's differ — the check that the two are one code. */
export async function compareWithServer(
  fn: string,
  here: unknown,
  server: () => Promise<{ data: unknown }>,
) {
  const canonical = (v: unknown): unknown =>
    Array.isArray(v)
      ? v.map(canonical)
      : v && typeof v === "object"
        ? Object.fromEntries(
            Object.keys(v)
              .sort()
              .map((k) => [k, canonical((v as Record<string, unknown>)[k])]),
          )
        : v;
  const { data } = await server();
  const a = JSON.stringify(canonical(here));
  const b = JSON.stringify(canonical(data));
  if (a === b) console.info(`[formats] ${fn}: same as the server`);
  else
    console.warn(`[formats] ${fn}: differs from the server`, {
      here,
      server: data,
    });
}

/** One document as the sync holds it — what an edit is made against when nothing else read it. */
export function mirroredDoc(
  handle: string,
  collection: string,
  id: string,
): Record<string, unknown> | undefined {
  return mirrors.get(handle)?.docs.get(collection)?.get(id);
}

/** Listeners by event handle, kept apart from the mirrors so one can subscribe before a sync starts. */
/**
 * `local` is true for a change only this page has made so far (`addReadsHere`): what reads from
 * the copy may follow it, what asks the server should wait for the sync that brings it there.
 */
/**
 * `local`: only this page has made the change so far. `first`: this is the copy arriving, not
 * the race moving — what was asked of the server a moment ago beside it is as new as it is.
 */
type ChangeListener = (moved: string[], local: boolean, first: boolean) => void;
const changeListeners = new Map<string, Set<ChangeListener>>();

/**
 * Runs when the event's data moved, with the collections that did. Returns the unsubscribe.
 * May be called before the event's sync starts — a screen's effects run before the shell's.
 */
export function onEventDataChanged(
  handle: string,
  listener: ChangeListener,
): () => void {
  let held = changeListeners.get(handle);
  if (!held) changeListeners.set(handle, (held = new Set()));
  const set = held;
  set.add(listener);
  return () => {
    set.delete(listener);
    if (set.size === 0) changeListeners.delete(handle);
  };
}

/**
 * Brings the event's copy up to date now. Calls made while one is running are one more run
 * after it, never a queue of them: what is wanted is "current", not "once per caller".
 */
export function syncEvent(handle: string): Promise<void> {
  const mirror = mirrors.get(handle);
  if (!mirror) return Promise.resolve();
  if (mirror.running) {
    mirror.again = true;
    return mirror.running;
  }
  mirror.running = (async () => {
    try {
      do {
        mirror.again = false;
        await once(mirror);
        mirror.ok = true;
      } while (mirror.again);
    } catch {
      // Said by falling back (`ok`), not thrown: every caller fires and forgets, and the next
      // tick asks again.
      mirror.ok = false;
    } finally {
      mirror.running = undefined;
    }
  })();
  return mirror.running;
}

async function once(mirror: Mirror) {
  const { data } = await apis.online.post<SyncResponse>(
    `/api/events/${mirror.eventId}/sync`,
    {
      cursors: mirror.cursors,
      event_tag: mirror.eventTag,
      master_tag: mirror.tags.master,
    },
  );
  const qc = mirror.queryClient;
  const ofEvent = (key: QueryKey) =>
    key.some((part) => typeof part === "string" && mirror.handles.has(part));

  mirror.formats = data.formats;
  if (data.event) {
    mirror.event = data.event;
    mirror.handles.add(data.event.id);
    mirror.handles.add(data.event.slug);
    for (const handle of mirror.handles) mirrors.set(handle, mirror);
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "events" &&
          typeof queryKey[2] === "string" &&
          ofEvent(queryKey),
      },
      data.event,
    );
  }
  if (data.plugins) {
    learnOrders(mirror, data.plugins);
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "event-plugins" && ofEvent(queryKey),
      },
      data.plugins,
    );
  }
  if (data.readiness) {
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "event-readiness" && ofEvent(queryKey),
      },
      data.readiness,
    );
  }
  mirror.eventTag = data.event_tag;
  // What has its own route is asked again only when its fingerprint moved — and only of the
  // server this sync talked to (a machine's own answer is keyed `local`).
  // Who runs the race came with the answer when it moved: taken as it is, not asked for again.
  // An event is answered under its id, whichever handle the page opened it by.
  if (data.master) for (const handle of mirror.handles) adoptMasterState(qc, handle, data.master);
  for (const [name, value] of Object.entries(data.tags ?? {})) {
    const head = TAGGED[name];
    if (name === "master" && data.master) {
      mirror.tags[name] = value;
      continue;
    }
    if (head && mirror.tags[name] !== undefined && mirror.tags[name] !== value)
      void qc.invalidateQueries({
        predicate: ({ queryKey }) =>
          queryKey[0] === head && queryKey[1] === "online" && ofEvent(queryKey),
      });
    mirror.tags[name] = value;
  }

  const moved = Object.keys(data.collections);
  const first = Object.keys(mirror.cursors).length === 0;
  for (const [name, change] of Object.entries(data.collections)) {
    const held = change.full
      ? new Map<string, Record<string, unknown>>()
      : (mirror.docs.get(name) ?? new Map());
    for (const doc of change.full ?? change.upserts ?? [])
      held.set(String(doc.id ?? ""), doc);
    for (const id of change.deletes ?? []) held.delete(id);
    // A card read this page stored and the server has not answered for yet stays: the server's
    // copy replaces it when it comes, and nothing else may drop it in between.
    if (name === READOUTS)
      for (const [id, read] of mirror.pending) {
        if (held.has(id)) mirror.pending.delete(id);
        else held.set(id, read);
      }
    mirror.docs.set(name, held);
    mirror.cursors[name] = change.cursor;
    publish(mirror, name);
  }
  if (moved.length > 0) changed(mirror, moved, false, first);
}

/** One collection of the copy, out to the worker and to the query entries that show it. */
function publish(mirror: Mirror, name: string) {
  const qc = mirror.queryClient;
  const ofEvent = (key: QueryKey) =>
    key.some((part) => typeof part === "string" && mirror.handles.has(part));
  const held =
    mirror.docs.get(name) ?? new Map<string, Record<string, unknown>>();
  // In the order the server hands a format its documents — by id — so an answer worked out
  // here is the server's to the last tie.
  feedFormats(
    mirror.eventId,
    name,
    [...held.entries()]
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([, d]) => d),
  );
  const list = ordered(mirror, name, [...held.values()]);
  if (name === READOUTS) {
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "readouts" &&
          queryKey[3] === "all" &&
          ofEvent(queryKey),
      },
      list,
    );
    // The rail's count and the plain list (`api/readouts`) are the same reads.
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "readouts" &&
          queryKey[1] === "online" &&
          queryKey[3] === "count" &&
          ofEvent(queryKey),
      },
      list.length,
    );
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "readouts" &&
          queryKey[1] === "online" &&
          queryKey.length === 3 &&
          ofEvent(queryKey),
      },
      list,
    );
  } else {
    qc.setQueriesData(
      {
        predicate: ({ queryKey }) =>
          queryKey[0] === "plugin-data" &&
          queryKey.at(-1) === name &&
          ofEvent(queryKey),
      },
      list,
    );
  }
}

/** Tells whoever follows the event's data that `moved` moved. */
function changed(mirror: Mirror, moved: string[], local = false, first = false) {
  const called = new Set<ChangeListener>();
  for (const handle of mirror.handles)
    for (const listener of changeListeners.get(handle) ?? [])
      if (!called.has(listener)) {
        called.add(listener);
        listener(moved, local, first);
      }
}

/**
 * Card reads this page is about to send, put into the copy at once — **optimistically**: the
 * finish list, the still-out count and the results move the moment the card is read, and a slip
 * can be worked out before the server has answered (`readRowsHere`). Stamped as the server will
 * stamp them (`stamp_round`, and `read_at` when the station gave none); a read whose punches
 * the copy already holds for that card is left out, as the server keeps the first. The server's
 * copy replaces each when the next sync brings it.
 */
export function addReadsHere(handle: string, reads: Record<string, unknown>[]) {
  const mirror = mirrors.get(handle);
  const held = mirror?.docs.get(READOUTS);
  if (!mirror || !held) return;
  const byRunOrder = mirror.byRunOrder;
  const active = (mirror.event as { active_stage?: string } | undefined)
    ?.active_stage;
  // **The server's rule, exactly**: the card, and each punch's time and control in order
  // (`SiReadout::fingerprint`). The punches as JSON text was close and not the same — a copy
  // back from the server can carry them in another shape — and an identical re-read then sat
  // here under an id the server never stored, which the desk was asked to assign.
  const fingerprint = (r: Record<string, unknown>) =>
    `${String(r.card_number ?? "")}|${((r.punches as { timestamp?: unknown; control?: unknown }[] | undefined) ?? [])
      .map((p) => `${String(p.timestamp ?? "")}:${String(p.control ?? "")}`)
      .join(",")}`;
  const known = new Set([...held.values()].map(fingerprint));
  let added = false;
  for (const read of reads) {
    const id = String(read.id ?? "");
    if (!id || held.has(id) || known.has(fingerprint(read))) continue;
    // `read_at` on the read itself, which is then sent: the server keeps a time it is given, so
    // the slip worked out here and the server's row say the same instant. The round is the
    // server's to stamp (somebody may have just changed it), so only the copy gets that.
    if (read.read_at == null) read.read_at = new Date().toISOString();
    const stamped: Record<string, unknown> = { ...read };
    if (stamped.stage_id == null && !byRunOrder && active)
      stamped.stage_id = active;
    held.set(id, stamped);
    mirror.pending.set(id, stamped);
    added = true;
  }
  if (!added) return;
  publish(mirror, READOUTS);
  changed(mirror, [READOUTS], true);
}

/**
 * Takes back card reads {@link addReadsHere} put in that the server then refused — the event
 * not taking reads, this caller not allowed to record. A read only queued (no network, a loan)
 * is not refused and stays: it is on its way.
 */
export function dropReadsHere(handle: string, ids: string[]) {
  const mirror = mirrors.get(handle);
  const held = mirror?.docs.get(READOUTS);
  if (!mirror || !held) return;
  let dropped = false;
  for (const id of ids) {
    if (!mirror.pending.has(id)) continue;
    mirror.pending.delete(id);
    held.delete(id);
    dropped = true;
  }
  if (!dropped) return;
  publish(mirror, READOUTS);
  changed(mirror, [READOUTS], true);
}

/**
 * A document the server just answered a write with, into the copy now rather than at the next
 * sync — or, with `deleted`, one it just removed. The sync that follows says the same thing.
 */
export function acceptHere(handle: string, collection: string, doc: Record<string, unknown> | { deleted: string }) {
  const mirror = mirrors.get(handle);
  const held = mirror?.docs.get(collection);
  if (!mirror || !held) return;
  if ("deleted" in doc && typeof doc.deleted === "string" && Object.keys(doc).length === 1) {
    held.delete(doc.deleted);
  } else {
    const id = String((doc as Record<string, unknown>).id ?? "");
    if (!id) return;
    held.set(id, doc as Record<string, unknown>);
    mirror.pending.delete(id);
  }
  publish(mirror, collection);
  changed(mirror, [collection]);
}

/**
 * One card's reads as the readout grid's rows, with the format's reading of each — what a slip
 * is printed from — worked out from the copy, or `undefined` to ask the server
 * (`POST …/readouts/query`). The same conditions as {@link computeLocally}.
 */
export async function readRowsHere(
  handle: string,
  cardNumber: string,
): Promise<Record<string, unknown>[] | undefined> {
  const mirror = mirrors.get(handle);
  const formatId = (mirror?.event?.schema as { plugin_id?: string } | undefined)
    ?.plugin_id;
  if (!mirror?.ok || !mirror.event || !formatId || !mirror.functions.has(formatId))
    return undefined;
  const declared = mirror.declared.get(formatId) ?? [];
  if (!declared.every((c) => mirror.docs.has(c)) || !mirror.docs.has(READOUTS))
    return undefined;
  if (!mirror.formats || (await formatsHere()) !== mirror.formats)
    return undefined;
  const rows = await computeHere(
    mirror.eventId,
    callOf(mirror, formatId, "@read_rows", { card_number: cardNumber }),
  );
  return Array.isArray(rows) ? (rows as Record<string, unknown>[]) : undefined;
}

/** A call as the worker takes it: the event, the format's config and the input. */
function callOf(mirror: Mirror, formatId: string, fn: string, input: unknown) {
  const event = mirror.event!;
  const schema = event.schema as
    | {
        plugin_id?: string;
        schema_id?: string;
        config?: Record<string, unknown>;
      }
    | undefined;
  return {
    format: formatId,
    function: fn,
    event: {
      id: event.id,
      name: event.name,
      slug: event.slug,
      schema: schema?.schema_id ?? null,
    },
    config: schema?.plugin_id === formatId ? (schema.config ?? {}) : {},
    input: input ?? {},
  };
}

/** The declared order of each collection, and each format's functions and collections. */
function learnOrders(mirror: Mirror, plugins: unknown[]) {
  type Summary = {
    id: string;
    manifest?: {
      routes_readouts_by_run_order?: boolean;
      functions?: FunctionSpec[];
      collections?: {
        name: string;
        order?: string[];
        columns?: { field: string; kind?: string }[];
      }[];
    };
  };
  const schemaFormat = (
    mirror.event?.schema as { plugin_id?: string } | undefined
  )?.plugin_id;
  for (const plugin of plugins as Summary[]) {
    if (plugin.id === schemaFormat)
      mirror.byRunOrder = Boolean(
        plugin.manifest?.routes_readouts_by_run_order,
      );
    mirror.functions.set(
      plugin.id,
      new Map((plugin.manifest?.functions ?? []).map((f) => [f.name, f])),
    );
    mirror.declared.set(
      plugin.id,
      (plugin.manifest?.collections ?? []).map((c) => c.name),
    );
    for (const spec of plugin.manifest?.collections ?? []) {
      if (!spec.order?.length) continue;
      const numeric = (f: string) =>
        spec.columns?.some((c) => c.field === f && c.kind === "number") ??
        false;
      mirror.orders.set(
        spec.name,
        spec.order.map((f) => [f, numeric(f)]),
      );
    }
  }
}

/** A collection in the order it declares — as the server lists it (`sort_by_fields`). */
function ordered(
  mirror: Mirror,
  collection: string,
  docs: Record<string, unknown>[],
) {
  const by = mirror.orders.get(collection);
  if (!by) return docs;
  const key = (doc: Record<string, unknown>) =>
    by.map(([field, numeric]) => {
      const v = doc[field];
      if (v === null || v === undefined)
        return numeric ? Number.MAX_SAFE_INTEGER : "";
      return typeof v === "number" ? v : String(v);
    });
  return [...docs].sort((a, b) => {
    const ka = key(a);
    const kb = key(b);
    for (let i = 0; i < ka.length; i++) {
      const x = ka[i];
      const y = kb[i];
      if (x === y) continue;
      if (typeof x === "number" && typeof y === "number") return x - y;
      return String(x) < String(y) ? -1 : 1;
    }
    return 0;
  });
}
