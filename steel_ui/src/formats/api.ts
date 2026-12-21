import { classesKeptOnClassChange, keepReadsOnCardChange, readoutRowsForCard } from "@/api/readouts";
import { trackPending } from "@/lib/pendingWork";
import { acceptHere, compareWithServer, computeLocally, mirroredDoc, readsOnly, verifyingFormats } from "@/api/eventSync";
import * as React from "react";

import { type Backend, apis } from "@/api/client";
import type { Role } from "@/api/events";
import {
  GRID_QUERY_KEYS,
  validateGridSearch,
} from "@/components/DataGrid/urlState";
import {
  changeId,
  type ChangeIntent,
  type IntentOp,
  type MasterInfo,
  type MasterRoute,
  submitIntent,
  submitIntents,
  writesAreBlocked,
} from "@/api/master";

/**
 * The object handed to a plugin's UI module.
 *
 * Everything a plugin needs arrives here rather than being imported, which is what
 * keeps a single React instance in the page — two copies would break hooks — and lets a
 * bundle ship as plain JavaScript with no build step and no dependency on our internals.
 */
export interface PluginHostApi {
  React: typeof React;
  h: typeof React.createElement;
  ui: Record<string, unknown>;
  api: PluginDataApi;
  event: { id: string; name: string; slug: string; role: Role; demo: boolean };
  /** Pre-computed capability flags, so a plugin never re-implements the role ladder. */
  can: { manage: boolean; record: boolean; administer: boolean };
  /**
   * Translates one of the plugin's own strings.
   *
   * gettext-style: the English source sentence *is* the key, looked up in the bundle's
   * `lang/{locale}.json`. A missing key returns the source, so a bundle reads correctly
   * with no catalogue at all and an untranslated string degrades to English rather than
   * to an identifier. `{placeholder}` names in `values` are substituted after lookup.
   */
  t: (message: string, values?: Record<string, string | number>) => string;
  /** The locale the host is currently rendering in, for date and number formatting. */
  locale: string;
  /**
   * Writing a time of day or a date the way this reader asked for.
   *
   * The locale is half the answer: a reader can also force a 24-hour clock or an ISO date, and
   * a start list ignoring that would be the one table on the page disagreeing with the rest.
   *
   * **Durations are deliberately absent**: 40:10 is 40:10 in every locale and under every
   * setting, so a format keeps formatting those itself.
   */
  time: PluginTimeApi;
  /**
   * Host facilities this plugin asked for in its manifest.
   *
   * A component per feature, or absent: a format renders `features.categoryImport` if it is
   * there and shows nothing if it is not. It never checks its own declaration, and cannot obtain
   * a feature it did not declare — the server refuses the calls the component makes.
   */
  /**
   * Which stage the host is showing, and how to change it.
   *
   * The URL is the source of truth, not the format: each stage is a page at
   * `/events/{id}/stage/{stageId}` and the rail links to them as ordinary navigations, so a
   * format keeping its own "current tab" would fight them.
   *
   * `subscribe`/`get` are shaped for `useSyncExternalStore`, so the stage changes underneath the
   * mounted module rather than rebuilding it — navigating re-renders a section instead of
   * re-importing the bundle.
   */
  stage: {
    /** The stage this page is, or null on a page that is not a stage. */
    get: () => string | null;
    /** Calls back on every change; returns the unsubscribe. */
    subscribe: (onChange: () => void) => () => void;
    /** Navigates to a stage's own page, which is what lights it up in the rail. */
    open: (id: string) => void;
    /**
     * Whether the host is already offering these stages in its own navigation.
     *
     * True on a stage page, false on a plugin's own page. A plugin that draws a tab strip
     * of its own should draw it only when this is false, or the same six links appear
     * twice on one screen, one set above the other.
     */
    listed: boolean;
  };
  /**
   * Whether this is the event's public page rather than the screens it is run from.
   *
   * True when somebody opened the results link, possibly with no account. Only the stages
   * declared public are drawn, read-only.
   *
   * Distinct from `can`, whose flags are already false here: those say what the server would
   * refuse, this says what the page is *for*. A results table with every control greyed out is
   * an operating screen somebody has been locked out of, which is not what a spectator came
   * for.
   */
  public: boolean;
  /**
   * The shared clock every screen on this page refreshes on.
   *
   * See `lib/autoRefresh` for why there is one rather than one per query: a page shows a
   * plugin's table, the host's stage counts and the readiness warnings above them, and on
   * separate timers they disagree with each other within a minute. The plugin subscribes
   * and reloads its own documents; the host invalidates its own queries on the same tick.
   */
  refresh: PluginRefreshApi;
  /**
   * The parts of the URL the plugin owns — today the class a results page is showing.
   *
   * In the URL rather than in plugin state because that is what makes a class linkable,
   * bookmarkable and reachable with the back button. Shaped for `useSyncExternalStore`
   * like `stage`, and restricted to keys the host recognises.
   */
  query: PluginQueryApi;
  features: PluginHostFeatures;
  /**
   * Asks the user to confirm, resolving true if they do.
   *
   * Provided by the host so a plugin's destructive actions get the same dialog as the
   * rest of the app, rather than reaching for `window.confirm` and looking like the
   * browser instead of the product.
   */
  confirm: (options: {
    title: string;
    description?: string;
    confirmLabel?: string;
    destructive?: boolean;
  }) => Promise<boolean>;
}

/** Writing times of day and dates, as a plugin sees it. */
export interface PluginTimeApi {
  /**
   * Seconds past midnight as a clock time — how a punch is recorded and how a start time
   * leaves a plugin function. Wraps past a day, so a race that crossed midnight reads as
   * a clock rather than as 25:10.
   */
  clock: (seconds: number | null | undefined) => string;
  /** An RFC3339 timestamp as a date. */
  date: (iso: string | null | undefined) => string;
  /** An RFC3339 timestamp as a date and a time of day. */
  dateTime: (iso: string | null | undefined) => string;
}

/** The shared refresh clock, as a plugin sees it. */
export interface PluginRefreshApi {
  /** Called on every refresh, automatic or asked for. Returns the unsubscribe. */
  subscribe: (onRefresh: () => void) => () => void;
  /** Refreshes the whole page now, and restarts its countdown. */
  now: () => void;
  /** When the next refresh is due, epoch ms; null when off or paused. */
  nextAt: () => number | null;
  /** The chosen interval in ms; 0 when refreshing is switched off. */
  intervalMs: () => number;
}

/** The URL parameters a plugin owns on this page. */
export interface PluginQueryApi {
  get: (key: string) => string | null;
  set: (key: string, value: string | null) => void;
  subscribe: (onChange: () => void) => () => void;
}

/**
 * URL parameters a format may read and write. A closed set, because these end up in an address
 * somebody sends to a club, and anything that could write any key would put its own bookkeeping
 * there — every one of which the host then has to keep working.
 *
 * `class` is how a results page is shared. `day` is which stage of a series is being looked at,
 * in the URL because the times, the standings and the chase are three pages that must not
 * disagree about which day they show.
 */
export const PLUGIN_QUERY_KEYS = ["class", "day", "round", ...GRID_QUERY_KEYS] as const;

/** The search parameters a route mounting a plugin carries. */
export type PluginSearch = Partial<
  Record<(typeof PLUGIN_QUERY_KEYS)[number], string>
>;

/**
 * `validateSearch` for every route that mounts a plugin.
 *
 * TanStack drops search parameters a route did not declare, so without this the class in
 * `?class=M60` survives exactly until the next navigation. Declared once and used by every such
 * route — a link that works on the public page and dies on the operating screen is worse than one
 * that never worked. Values are bounded and coerced to strings: they arrive from whatever
 * somebody pasted.
 */
export function validatePluginSearch(
  search: Record<string, unknown>,
): PluginSearch {
  const out: PluginSearch = {};
  for (const key of PLUGIN_QUERY_KEYS) {
    const value = search[key];
    if (typeof value === "string" && value.length > 0 && value.length <= 120)
      out[key] = value;
  }
  // A grid's own state, which is longer than a class name and validated on its own terms.
  return { ...out, ...validateGridSearch(search) };
}

/** The host-provided components a plugin may render, when it asked for them. */
export interface PluginHostFeatures {
  /**
   * Import classes and their courses from a Purple Pen or OCAD file.
   *
   * Present only when the plugin's manifest declares the `category_import` host feature.
   * `onImported` fires after documents were written, so the plugin can refresh whatever
   * it was showing.
   */
  categoryImport?: React.ComponentType<{
    onImported?: () => void;
    /** Where a file's courses may go, for a format with a course per round. */
    targets?: { field: string; label: string }[];
    /**
     * The stages a file's courses may be for, for a format whose courses are documents of
     * their own per stage; `stage` is the one chosen to begin with.
     */
    stages?: { id: string; label: string }[];
    stage?: string;
  }>;
  /**
   * Invent a field of entries and the cards they would hand in, for testing.
   *
   * Present only for a global administrator, and only when the plugin declares the
   * `invent_entries` / `invent_punches` functions this drives. `onInvented` fires after
   * documents were written.
   */
  inventData?: React.ComponentType<{
    onInvented?: () => void;
    /**
     * Which half to draw.
     *
     * `entries` is a field to run the event on and belongs where entries are; `readouts`
     * is what the finish would have read and belongs at the finish. One panel showing
     * both put "invent card reads" on the entry screen, which is a screen nobody is on
     * when cards are being read. Omitted, it draws whatever the plugin declared.
     */
    show?: "entries" | "readouts";
  }>;
}

/** How an update is to be taken, where it is not as it comes. */
export interface UpdateHow {
  /** Warned about this change and going ahead (`check_change`). */
  confirmed?: boolean;
  /**
   * The entry's class in each round is as written: the caller has said which round is run
   * in which class, so the rounds already run are not put back in the old one.
   */
  classesSettled?: boolean;
}

/** A read that is nobody's run in its round: not a round they have run. */
const NOT_A_RUN = ["NOT_ENTERED", "NO_ROUND", "IGNORED", "UNASSIGNED", "UNCLAIMED", "UNCHOSEN"];

/** CRUD over one plugin's collections, plus calling its own functions. */
export interface PluginDataApi {
  list<T = unknown>(collection: string): Promise<T[]>;
  create<T = unknown>(collection: string, doc: unknown): Promise<T>;
  update<T = unknown>(collection: string, id: string, doc: unknown, how?: UpdateHow): Promise<T>;
  /**
   * The rounds an entry has a run in: a read of theirs the round has a result for. Asked of
   * the server, by their card — what a class changed mid-series has to know.
   */
  roundsRun(entry: { id?: unknown; si_card?: unknown }): Promise<string[]>;
  remove(collection: string, id: string): Promise<void>;
  call<T = unknown>(fn: string, input?: unknown): Promise<T>;
  /**
   * The whole event as one file, from the host's own route.
   *
   * Not a plugin function: what goes in it — the event, every plugin's collections, the
   * card readouts — is not one plugin's to assemble, and a backup that covered only the
   * plugin asking would be a worse file than the server can already produce. A plugin
   * offers the button; the host decides what a copy of an event is.
   */
  exportEvent(): Promise<string>;
  /**
   * Records one SI card read, through the host's own readouts route.
   *
   * Not a format collection write: a card read belongs to the event, not to the format that
   * interprets it, and steel_app syncs real ones to the same place. A format decides what was on
   * the card; the host decides what recording one means.
   */
  /**
   * Every card read for this event.
   *
   * A format receives these in `arg.readouts` when the *server* calls one of its functions; this
   * is for the interface, so a results screen can follow the finish rather than wait to be
   * told.
   */
  readouts<T = unknown>(): Promise<T[]>;
  recordReadout(readout: {
    card_number: string | null;
    punches: { control: string; timestamp: number }[];
  }): Promise<{ stored: number }>;
  /**
   * Runs `work` as **one act**, so the history records it as one thing somebody did.
   *
   * Regenerating a start list is two hundred deletes and two hundred creates: four hundred rows
   * of trail with the two hand edits either side lost in them, against one line that opens. It
   * is also the unit an undo works on — all four hundred, or none.
   *
   * Only the client knows these were one act; the server sees four hundred unrelated requests.
   * Wrap what a single button does, and nothing else.
   *
   * `command` is what the usage statistics count it as — a stable name like
   * `start_check.change_card`, the same in every language, where the label is translated
   * and may carry a runner's name.
   */
  operation<T>(label: string, work: () => Promise<T>, command?: string): Promise<T>;
  /**
   * Runs `work` with its writes counted as `command` in the usage statistics, and nothing
   * else: not one act in the history, not batched. For a button that makes a single write,
   * which would otherwise count as "an update to start_checks" like every other.
   */
  command<T>(command: string, work: () => Promise<T>): Promise<T>;
}

/** How many changes of one act wait before they are sent as a batch anyway. */
const BATCH_SIZE = 200;

/**
 * Builds the data API for one event/plugin pair.
 *
 * Every path is constructed here from ids the host controls, so a plugin cannot reach
 * another plugin's collections or another event's data by asking for them — and the
 * server re-checks the caller's role on every one of these calls regardless.
 */
/** No master: the cloud is authoritative. */
const NO_MASTER = { current: null } as const;

export function createPluginDataApi(
  eventId: string,
  pluginId: string,
  backend: Backend = "online",
  /**
   * Who is running the event, read at the moment of each write.
   *
   * A ref rather than a value, because mastership changes *while* a screen is mounted: a
   * laptop claims the event and the next thing typed must go to it. A value would mean
   * remounting on every change, losing whatever was half-typed, or writing to the wrong place
   * from a stale closure.
   *
   * `null` when the cloud is authoritative. While a machine has borrowed the race every
   * write goes through its queue, **this machine's own screens included** (`here`), so the
   * venue's changes get the merge and the receipt too — `docs/BORROWING_MASTER.md`, *One
   * door*.
   */
  masterRoute: { readonly current: MasterRoute | null } = NO_MASTER,
  /**
   * Called after anything that may have changed this plugin's documents.
   *
   * A plugin keeps its own copy of what it is showing and reloads it after a write, but
   * the *host* also reads those collections — the stage counts in the rail come from
   * them. Without this, inventing twenty entries left the rail saying nought beside a
   * screen listing twenty. The collection is named where it is known; a plugin function
   * may write anywhere, so it reports none and the host invalidates the lot.
   */
  onChanged: (collection?: string) => void = () => {},
): PluginDataApi {
  const base = `/api/events/${eventId}/plugins/${pluginId}`;
  const client = apis[backend];

  /**
   * The last version of each document this client saw.
   *
   * What makes a concurrent edit detectable: a change carries the document its author was
   * looking at, and *this* is that document — whatever `list` handed over, or what came back
   * from the last write. Remembered here rather than passed by each format, so every format gets
   * the protection without knowing the mechanism exists and none can forget. Bounded by the
   * collections themselves and dropped when the screen closes.
   */
  /**
   * The act the writes happening right now belong to, if any.
   *
   * Scoped to this format's API rather than global: a bulk flow is a sequence of awaited writes
   * from one screen, and an ambient value could be picked up by an unrelated request in
   * flight.
   */
  let current: { id: string; label: string } | null = null;

  /** The headers that file a write under the current act, if there is one. */
  /** What the writes happening now are counted as (`command`), when somebody said. */
  let currentCommand: string | null = null;
  const operationHeaders = (): Record<string, string> => ({
    ...(current
      ? {
          "X-Steel-Operation": current.id,
          // Percent-encoded: a header carries Latin-1 at most, so "Versenyző" made the
          // browser refuse the request outright, and the server reads ASCII only.
          "X-Steel-Operation-Label": encodeURIComponent(current.label),
        }
      : {}),
    ...(currentCommand ? { "X-Steel-Command": currentCommand } : {}),
  });

  const seen = new Map<string, unknown>();
  const remember = (collection: string, doc: unknown) => {
    const id = (doc as { id?: string } | null)?.id;
    if (id) seen.set(`${collection}:${id}`, doc);
  };
  // What this page read last, else what the event's sync holds (`api/eventSync`): the lists
  // come from the sync now, so an edit's base usually does too.
  // The document a write was answered with, into the event's copy at once (`api/eventSync`) —
  // a document, not a queue's receipt for one, which carries no such id.
  const accept = (collection: string, data: unknown, id?: string) => {
    const doc = data as Record<string, unknown> | null;
    if (doc && typeof doc === "object" && typeof doc.id === "string" && (id === undefined || doc.id === id))
      acceptHere(eventId, collection, doc);
  };
  const lastSeen = (collection: string, id: string) =>
    seen.get(`${collection}:${id}`) ?? mirroredDoc(eventId, collection, id);

  /**
   * Hands one change to the master and waits for it to be applied.
   *
   * Resolves with the stored document, so a caller that was writing directly a moment ago
   * carries on working. Rejects when the master refused it: a rejection is an answer, and
   * reporting "saved" for a change the master threw out lies to whoever typed it.
   *
   * A change the cloud has taken but the master has not collected resolves too — the queue is
   * ordered and the master is running, so that is latency rather than doubt, and the banner says
   * how far behind it is.
   */
  /**
   * Changes of the act in progress, waiting to go as one batch (`submitIntents`). Only while a
   * machine has borrowed the race, where every write is a queue round trip and a draw is a few
   * hundred of them. Sent before anything is read, so a flow reads its own writes, and when the
   * act ends; a refusal among them fails the act as a refused single write would.
   */
  let batch: { master: MasterRoute; ops: IntentOp[]; collections: Set<string> } | null = null;

  async function flushBatch(): Promise<void> {
    const pending = batch;
    if (!pending) return;
    batch = null;
    const { master, ops } = pending;
    const answers = await submitIntents(
      eventId,
      ops,
      master.here ? { ...master, lan_url: null } : master,
      backend,
      operationHeaders(),
    );
    pending.collections.forEach((collection) => onChanged(collection));
    const refused = answers
      .map((a) => a.intent)
      .filter((i) => i.status === "rejected" || i.status === "conflicted");
    if (refused.length > 0) {
      const first = refused[0];
      throw new Error(
        `${refused.length} of ${ops.length} changes were not made: ${first.error ?? first.decision ?? "refused"}`,
      );
    }
  }

  async function throughMaster(
    master: MasterRoute,
    op: IntentOp,
  ): Promise<unknown> {
    // Checked per write rather than at mount: the switch can be thrown mid-race, and the
    // screens rebuild only on the next poll. Refusing here means the moment it is thrown
    // is the moment writes stop, wherever the user had already got to. Never on the
    // machine running the race, which the switch does not close.
    if (!master.here && writesAreBlocked(master)) {
      throw new Error(
        `${master.instance_name} is running this event on the venue's own network and is not taking changes over the internet.`,
      );
    }
    if (current) {
      const sameRoute =
        batch &&
        batch.master.instance_id === master.instance_id &&
        batch.master.epoch === master.epoch &&
        Boolean(batch.master.here) === Boolean(master.here);
      if (batch && !sameRoute) await flushBatch();
      batch ??= { master, ops: [], collections: new Set() };
      batch.ops.push(op);
      if ("collection" in op) batch.collections.add(op.collection);
      if (batch.ops.length >= BATCH_SIZE) await flushBatch();
      // As a queued single write answers: the document as sent, under the id it will have.
      return "doc" in op ? op.doc : null;
    }
    // Here, the queue is this server's own: no detour over the venue network to itself.
    const { intent } = await submitIntent(
      eventId,
      op,
      master.here ? { ...master, lan_url: null } : master,
      backend,
      operationHeaders(),
    );
    return receipt(intent, op);
  }

  /** What a queued change's receipt means for the caller: refused and conflicted throw. */
  function receipt(intent: ChangeIntent, op: IntentOp): unknown {
    if (intent.status === "rejected") {
      throw new Error(
        intent.error ?? "the machine running this event refused the change",
      );
    }
    if (intent.status === "conflicted") {
      // Nothing was written, and saying "saved" here would leave two people each
      // believing they entered something that is not there. The reason names the fields,
      // and the change is on the list somebody can settle.
      throw new Error(
        intent.decision ?? "somebody changed the same thing at the same time",
      );
    }
    if (intent.status === "pending") {
      // Taken, not applied: the machine running the race has not collected it yet. Not
      // reported as saved — the outbox banner says it is on its way, and the person's list
      // of changes follows it. The caller gets the document as sent, under the id it will
      // have, so a screen can carry on (and a follow-up edit names a real id).
      return "doc" in op ? op.doc : null;
    }
    return intent.result ?? null;
  }

  /**
   * A direct write that met a loan this screen did not know about yet — a placement cached
   * for a few seconds, a poll not yet answered. The server says where the change belongs,
   * and it is sent there as the same change, without troubling whoever typed it. A refusal
   * that is not that (closed to the internet, mid-hand-over) is passed on as it is.
   */
  async function directOrQueued(direct: () => Promise<unknown>, op: IntentOp): Promise<unknown> {
    try {
      return await direct();
    } catch (error) {
      // **The cloud not answering never costs a write.** With nobody running the race on a
      // machine, a write goes straight to the cloud; one it did not take goes into the queue
      // and this browser's outbox instead, which keep it until a server answers. The cloud's
      // queue applies it at once when it does. An update or a removal names its record, so
      // sending it again is harmless even if the first one landed and only its answer was
      // lost; a create does not, so it goes this way only on a proxy's "the server is not
      // there" (502/503/504), never on a lost answer (docs/HISTORY.md, *Start ticks lost to a
      // cloud that answered 502*).
      if (cloudNotThere(error, op.kind !== "plugin_create")) {
        const { intent } = await submitIntent(eventId, op, null, backend, operationHeaders());
        return receipt(intent, op);
      }
      const answer = (error as { response?: { status?: number; data?: Record<string, unknown> } })
        .response;
      const data = answer?.data;
      if (answer?.status !== 409 || !data?.master || !data.queue_path || data.offline_only || data.frozen) {
        throw error;
      }
      return throughMaster({ ...(data.master as MasterInfo), here: data.use_queue === true }, op);
    }
  }

  /** A proxy answering for a cloud that is not there — or, where `orNoAnswer`, no answer at all. */
  function cloudNotThere(error: unknown, orNoAnswer: boolean): boolean {
    const status = (error as { response?: { status?: number } }).response?.status;
    if (status === undefined) return orNoAnswer && (error as { code?: string }).code !== "ERR_CANCELED";
    return status === 502 || status === 503 || status === 504;
  }

  /** A create sent through a queue names its own id, so the document can be edited — or
   *  pointed at — before the change has been applied. */
  const withId = (doc: unknown) => {
    const d = (doc ?? {}) as { id?: unknown };
    return typeof d.id === "string" && d.id ? d : { ...d, id: changeId() };
  };

  return {
    async list(collection) {
      await flushBatch();
      // Reads are not routed: every copy can answer them, and sending a list request to
      // a laptop over the venue's wifi to render a page would be slower and no fresher
      // than asking the server this client is already talking to.
      const { data } = await client.get(`${base}/data/${collection}`);
      // What was read is what the next edit will be made against.
      if (Array.isArray(data)) data.forEach((doc) => remember(collection, doc));
      return data;
    },
    create(collection, doc) {
      // Counted for the slow-work notice (`lib/pendingWork`).
      return trackPending((async () => {
      const master = masterRoute.current;
      const op: IntentOp = {
        kind: "plugin_create",
        plugin_id: pluginId,
        collection,
        doc: withId(doc),
      };
      let answered = false;
      const data = (master
        ? await throughMaster(master, op)
        : await directOrQueued(async () => {
            const { data } = await client.post(`${base}/data/${collection}`, doc, { headers: operationHeaders() });
            answered = true;
            return data;
          }, op)) as never;
      remember(collection, data);
      // Only what the server wrote: a queued change answers with what was asked for, which may
      // never happen.
      if (answered) accept(collection, data);
      onChanged(collection);
      return data;
    })());
    },
    async roundsRun(entry) {
      const card = String(entry.si_card ?? "").trim();
      if (!card) return [];
      const rows = await readoutRowsForCard(eventId, card, backend);
      return [
        ...new Set(
          rows
            .filter((row) => row.competitor_id === entry.id && row.stage_id && !NOT_A_RUN.includes(String(row.result ?? "")))
            .map((row) => String(row.stage_id)),
        ),
      ];
    },
    update(collection, id, doc, how) {
      // Counted for the slow-work notice (`lib/pendingWork`).
      return trackPending((async () => {
      // An entry's card changing — the start desk's "their card becomes this one" — keeps
      // the runs the old number gave them (`keepReadsOnCardChange`).
      const next = doc as Record<string, unknown> | null;
      if (collection === "competitors" && next && "si_card" in next) {
        const before = lastSeen(collection, id) as Record<string, unknown> | undefined;
        await keepReadsOnCardChange(eventId, id, String(before?.si_card ?? ""), String(next.si_card ?? ""), backend);
      }
      // And a class change keeps the rounds already run in their class (`classesKeptOnClassChange`).
      if (collection === "competitors" && next && "category_id" in next && !how?.classesSettled) {
        const kept = await classesKeptOnClassChange(eventId, lastSeen(collection, id) as Record<string, unknown> | undefined, next.category_id, backend);
        if (kept) doc = { ...next, round_classes: kept };
      }
      const master = masterRoute.current;
      const op: IntentOp = {
        kind: "plugin_update",
        plugin_id: pluginId,
        collection,
        doc_id: id,
        doc,
        base: lastSeen(collection, id),
      };
      let answered = false;
      const data = (master
        ? await throughMaster(master, op)
        : await directOrQueued(async () => {
            const { data } = await client.put(`${base}/data/${collection}/${id}${how?.confirmed ? "?confirmed=true" : ""}`, doc, {
              headers: operationHeaders(),
            });
            answered = true;
            return data;
          }, op)) as never;
      remember(collection, data);
      if (answered) accept(collection, data, id);
      onChanged(collection);
      return data;
    })());
    },
    remove(collection, id) {
      // Counted for the slow-work notice (`lib/pendingWork`).
      return trackPending((async () => {
      const master = masterRoute.current;
      const op: IntentOp = {
        kind: "plugin_delete",
        plugin_id: pluginId,
        collection,
        doc_id: id,
        base: lastSeen(collection, id),
      };
      let answered = false;
      if (master) {
        await throughMaster(master, op);
      } else {
        await directOrQueued(async () => {
          const answer = await client.delete(`${base}/data/${collection}/${id}`, { headers: operationHeaders() });
          answered = true;
          return answer;
        }, op);
      }
      seen.delete(`${collection}:${id}`);
      if (answered) acceptHere(eventId, collection, { deleted: id });
      onChanged(collection);
    })());
    },
    async command(command, work) {
      // The outer name wins, as the outer act does.
      if (currentCommand) return work();
      currentCommand = command;
      try {
        return await work();
      } finally {
        currentCommand = null;
      }
    },
    async operation(label, work, command) {
      // Nested acts keep the outer one: a flow that calls another flow is still the one
      // thing the person pressed, and splitting it would put half of it out of reach of
      // a single undo.
      if (current) return work();
      current = { id: changeId(), label };
      const named = command !== undefined && currentCommand === null;
      if (named) currentCommand = command;
      try {
        const result = await work();
        await flushBatch();
        return result;
      } catch (error) {
        // What the act wrote before it failed was written, as a direct write would have been.
        await flushBatch().catch(() => undefined);
        throw error;
      } finally {
        current = null;
        if (named) currentCommand = null;
      }
    },
    async exportEvent() {
      await flushBatch();
      const { data } = await client.get(`/api/events/${eventId}/export`);
      return JSON.stringify(data, null, 2);
    },
    async readouts() {
      await flushBatch();
      const { data } = await client.get(`/api/events/${eventId}/readouts`);
      return Array.isArray(data) ? data : [];
    },
    async recordReadout(readout) {
      // The same endpoint steel_app posts real cards to, and the same shape. A demo
      // station that wrote results straight into a collection would be demonstrating
      // itself rather than the finish: what is worth showing somebody is that a card
      // arrives, is matched to an entry, and is ranked by the plugin's own rules.
      // The route upserts by id and the type requires one, so the caller does not have to
      // invent it — a plugin knows what was on the card, not what this system calls a
      // record of having read it. `crypto.randomUUID` without the hyphens is the shape
      // the server generates for a real read.
      // `changeId`, not `crypto.randomUUID`, which a phone on the venue's plain-HTTP
      // address does not have.
      const id = changeId().replace(/-/g, "");
      const readouts = [{ id, ...readout }];
      // While a machine has borrowed the race this is a queued change like any other.
      const master = masterRoute.current;
      const op: IntentOp = { kind: "readout_sync", readouts };
      const data = master
        ? await throughMaster(master, op).then(() => ({ stored: 1 }))
        : await directOrQueued(
            async () => (await client.post(`/api/events/${eventId}/readouts`, { readouts })).data,
            op,
          );
      onChanged();
      return data as { stored: number };
    },
    async call(fn, input) {
      await flushBatch();
      // A function that only reads is worked out here when the event's sync holds what it
      // needs (`api/eventSync`, `docs/SYNC.md`) — no request, and no main-thread work.
      const here = await computeLocally(eventId, pluginId, fn, input ?? {});
      if (here !== undefined) {
        if (verifyingFormats()) void compareWithServer(fn, here, () => client.post(`${base}/call/${fn}`, input ?? {}));
        return here as never;
      }
      const { data } = await client.post(`${base}/call/${fn}`, input ?? {});
      // Reading is not a change: nothing to bring up to date after it.
      if (!readsOnly(eventId, pluginId, fn)) onChanged();
      return data;
    },
  };
}
