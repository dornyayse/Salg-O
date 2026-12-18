import { type QueryClient, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { firstSyncSettled, isSynced } from "./eventSync";
import {
  BACKOFF_SECONDS,
  forgetUnsent,
  keepUnsent,
  unsentOf,
  worthRetrying,
} from "./outbox";
import axios from "axios";

import { API_BASE_URLS, type Backend, apis, bearerToken, eventAuthorityBase, forgetEventMastership, identityHeaders } from "./client";
import { invalidateEventData } from "./eventData";
import type { JobRequest } from "./jobs";
import { changeId } from "@/lib/randomId";

/** Who is running an event right now — mirrors `steel_event::api::MasterInfo`. */
export interface MasterInfo {
  /** The fencing token. A change of epoch means the machine in charge was replaced. */
  epoch: number;
  /**
   * The period of mastership this claim is. Every change the master makes is numbered
   * inside it, and a follower's cursor names it — so a session id that has changed means
   * every copy of this event is of a different run of the race.
   */
  session_id: string;
  instance_id: string;
  instance_name: string;
  /** Where to send changes directly, when this client is on the same network. */
  lan_url?: string | null;
  /**
   * Whether this machine takes changes through the cloud at all.
   *
   * False is a race deliberately run on the venue's own network: steel_online refuses to
   * take a change for it from anybody, so every copy served from the cloud is a
   * read-only view. Not the same thing as the connection being down — that is what the
   * outbox is for — and the difference is worth showing, because one is somebody's
   * decision and the other is a fault.
   */
  accepts_cloud_changes: boolean;
  claimed_by: string;
  /** Their name or email, where the answering server knows one. */
  claimed_by_name?: string | null;
  claimed_at: string;
  expires_in_seconds: number;
  /**
   * The claim was handed to this machine and it has not answered yet. A handoff that was
   * picked up and one made to a machine that is switched off look identical for the first
   * few seconds, and only this tells them apart.
   */
  awaiting_first_heartbeat?: boolean;
  /**
   * Seconds since the machine last reported in, by the answering server's clock. A borrow
   * outlives a day of silence, so this — not the lapse — is how a machine gone quiet shows.
   */
  heard_seconds_ago?: number;
  /**
   * Where the loan is — mirrors `steel_event::master::LeasePhase`. Anything but `borrowed`
   * is the race changing hands: nobody writes directly, the borrower included.
   * `docs/BORROWING_MASTER.md`, *Changing hands*.
   */
  phase?: LeasePhase;
}

export type LeasePhase = "lending" | "borrowed" | "returning";

/**
 * Where a format's writes go while a machine has borrowed the race: its queue, and `here`
 * when that machine is the one answering this page — its own window, or a phone it serves.
 */
export type MasterRoute = MasterInfo & { here?: boolean };

/**
 * The machine running a race, as a person reads it: its name and who took the race —
 * "Google Pixel 9 Pro XL · Android 16 (Gábor)". A machine from before 0.8.40 reported its instance id as its name,
 * which is shortened rather than shown in full.
 */
export function machineLabel(
  master: { instance_name?: string | null; instance_id: string; claimed_by_name?: string | null },
  withPerson = true,
): string {
  let raw = (master.instance_name ?? "").trim();
  // Named after its id — before 0.8.40 always, since then only when nothing better was found
  // (followed by " · Windows 11"): the id is kept, shortened.
  const id = /^[0-9a-f]{32}/.exec(raw)?.[0];
  if (id) raw = id.slice(0, 8) + raw.slice(32);
  const name = raw || master.instance_id.slice(0, 8);
  const person = withPerson ? master.claimed_by_name?.trim() : "";
  return person ? `${name} (${person})` : name;
}

/** Whether the race is changing hands, when nobody may write. */
export function isChangingHands(master: MasterInfo | null | undefined): boolean {
  return Boolean(master?.phase && master.phase !== "borrowed");
}

/** Mirrors `steel_event::api::MasterState`. */
export interface MasterState {
  /** Null means the cloud is authoritative and clients write to it directly. */
  master?: MasterInfo | null;
  queue_path: string;
  /** Whether the server that answered is itself the machine in charge. */
  is_master: boolean;
  /** How many changes the master has made in this session. Compare with a follower's
   * cursor to know how far behind it is. */
  head_seq: number;
  /**
   * On a venue machine following the race, the machine it copies from as last seen —
   * `steel_event::api::FollowedMachine`. What its screens offer when the cloud is out of reach.
   */
  follows?: { instance_id: string; instance_name: string; lan_url?: string | null } | null;
}

/** How far a follower has copied — mirrors `steel_event::LogPosition`. */
export interface LogPosition {
  session_id: string;
  seq: number;
}

/** A machine copying from the master — mirrors `steel_event::Follower`. */
export interface Follower {
  client_id: string;
  kind: "app" | "cloud";
  name: string;
  cursor?: LogPosition | null;
  first_seen_at: string;
  last_seen_at: string;
  last_ack_at?: string | null;
  /** Changes it has not confirmed holding. */
  behind: number;
  /** Whether it has been heard from recently enough to still be waited for. */
  live: boolean;
}

/**
 * Who is copying this event, with steel_online kept out of the list.
 *
 * The separation is the point, not a layout choice: everyone who is not at the venue
 * reads through the cloud, so the cloud being behind means every one of them is looking
 * at a stale race. A laptop in someone's bag being behind means nothing at all.
 */
export interface FollowersResponse {
  session_id: string;
  head_seq: number;
  cloud?: Follower | null;
  apps: Follower[];
}

/** One period of mastership — mirrors `steel_event::MasterSession`. */
export interface MasterSession {
  id: string;
  epoch: number;
  instance_id: string;
  instance_name: string;
  opened_by: string;
  opened_at: string;
  closed_at?: string | null;
  ended_because?: "released" | "transferred" | "forced" | "lapsed" | null;
  last_seq: number;
}

/**
 * Where a change got to, and what was decided about it.
 *
 * Four terminal answers rather than two: `merged` means it went in *combined with*
 * somebody else's edit to the same document, and `conflicted` means nothing was written
 * because two people changed the same field and a person has to say which is right.
 */
export type IntentStatus =
  | "pending"
  | "applied"
  | "merged"
  | "rejected"
  | "conflicted"
  | "withdrawn";

/** Both sides of a disagreement — mirrors `steel_event::ConflictReport`. */
export interface ConflictReport {
  /** The fields both sides changed differently. What the question is about. */
  fields: string[];
  base: unknown;
  /** What is on the machine running the event now. */
  current: unknown;
  /** What the submitter asked for. */
  proposed: unknown;
  /** Everything not in dispute, with the master's value for the fields that are. */
  merged: unknown;
}

/** Which version a person chose — mirrors `steel_event::Take`. */
export type Take = "mine" | "theirs" | "merged" | "edited";

/** What a client asks the master to do — mirrors `steel_event::IntentOp`. */
export type IntentOp =
  | { kind: "plugin_create"; plugin_id: string; collection: string; doc: unknown }
  | {
      kind: "plugin_update";
      plugin_id: string;
      collection: string;
      doc_id: string;
      doc: unknown;
      /** The document as this client last saw it, so a concurrent edit is detected
       * rather than silently overwritten. */
      base?: unknown;
    }
  | {
      kind: "plugin_delete";
      plugin_id: string;
      collection: string;
      doc_id: string;
      base?: unknown;
    }
  | {
      /** Bulk work carried out by the machine running the race — see `api/jobs`. */
      kind: "job";
      request: JobRequest;
    }
  | {
      /** Card reads handed to the machine running the race. */
      kind: "readout_sync";
      readouts: unknown[];
    }
  | {
      /** Whose run a read was — `null` detaches it; `stage_id` absent leaves its round alone. */
      kind: "readout_assign";
      readout_id: string;
      competitor_id: string | null;
      stage_id?: string;
    }
  | {
      /** Whether a read is the one its run's result comes from; `null` asks the round. */
      kind: "readout_decide";
      readout_id: string;
      in_results: boolean | null;
    }
  | {
      /** Delete a card read — a manager's act. */
      kind: "readout_delete";
      readout_id: string;
    }
  | {
      /** A start or finish given by hand; `timestamp` `null` takes it away. */
      kind: "readout_punch";
      readout_id: string;
      /** `START`, `FINISH`, or a control's code. */
      control: string;
      timestamp: number | null;
    };

/** A queued change and where it has got to — mirrors `steel_event::ChangeIntent`. */
export interface ChangeIntent {
  id: string;
  op: IntentOp;
  submitted_by: string;
  submitted_at: string;
  status: IntentStatus;
  applied_at?: string | null;
  applied_epoch?: number | null;
  /** Where the change landed in the master's log, so a client can tell whether the copy
   * in front of it already contains its own change. */
  applied_position?: LogPosition | null;
  result?: unknown;
  error?: string | null;
  /** Both sides of the disagreement, when the status is `conflicted`. */
  conflict?: ConflictReport | null;
  /** What happened, in words: "your version was used", "combined with somebody else's
   * edit; theirs kept: name". */
  decision?: string | null;
  decided_by?: string | null;
  decided_at?: string | null;
  /** A person's answer, waiting for the machine running the event to carry it out. */
  pending_decision?: { take: Take; by: string; at: string } | null;
  /** When the machine running the race collected it from the cloud: it has it, and it can
   * no longer be withdrawn. */
  collected_at?: string | null;
  collected_epoch?: number | null;
  /** The refused change this one sends again. */
  retry_of?: string | null;
  /** When its submitter put a final answer away. */
  dismissed_at?: string | null;
  /** Kept in this browser, not yet taken by any server — see `api/outbox`. Never sent by
   * a server. */
  unsent?: boolean;
}

/**
 * Who is running this event, polled.
 *
 * Polling rather than a push: a client already looking at the event when a laptop claims it has
 * to find out somehow, and there is no socket. The interval is well inside the lease's TTL.
 *
 * **It does not answer the routing's question.** `is_master` means "is the server that just
 * answered the one running this race", which asked of the deployment is always false — the cloud
 * is never a master. Feeding that into the placement cache closes a loop: placement says `cloud`,
 * so the poll goes to the cloud, which says `is_master: false`, which writes `cloud` back, every
 * fifteen seconds. Every write then goes to the deployment and is refused with a 409, leaving the
 * machine running the race as the one client that cannot write to it.
 *
 * So the placement cache has one writer — `mastersHere`, which asks *the machine*, because the
 * question is "is it **me**" and only the machine can answer it.
 */
export function useEventMaster(eventId: string, backend: Backend = "online", enabled = true) {
  const queryClient = useQueryClient();
  return useQuery({
    queryKey: ["event-master", backend, eventId],
    // `enabled` is how the public results page opts out: who is running the race decides
    // where a *write* goes, and that page never writes. Asking would be one refused
    // request every fifteen seconds from every phone at the venue, for an answer nothing
    // on the page uses.
    enabled: enabled && Boolean(eventId),
    // While the event's sync runs it says when this moved (`api/eventSync`, its `master` tag)
    // — on the refresh clock, half a minute by default, which is too slow for a race changing
    // hands: the machine lets go on its next tick, seconds later. So while it is, ask often.
    refetchInterval: (query) =>
      isChangingHands(query.state.data?.master)
        ? CHANGING_HANDS_POLL_MS
        : backend === "online" && isSynced(eventId)
          ? false
          : 15_000,
    // Also on focus: coming back to a tab that sat open through a claim is exactly the
    // case where the client's idea of who is in charge is most likely to be wrong.
    refetchOnWindowFocus: true,
    queryFn: async () => {
      // What the event's sync brought a moment ago is the answer: a page opening asked for it
      // beside the first sync, and again after every move the sync had already carried.
      if (backend === "online") {
        await firstSyncSettled(eventId);
        const brought = queryClient.getQueryData<MasterState>(["event-master", backend, eventId]);
        if (brought && Date.now() - (adoptedAt.get(eventId) ?? 0) < FRESH_FROM_SYNC_MS) return brought;
      }
      const before = queryClient.getQueryData<MasterState>(["event-master", backend, eventId]);
      const state = (await apis[backend].get<MasterState>(`/api/events/${eventId}/master`)).data;
      leaseMoved(queryClient, eventId, before, state);
      return state;
    },
  });
}

/**
 * Who is in charge moved: where every screen writes and reads from moved with it, so they are
 * told now rather than on the next tick of the refresh clock.
 */
function leaseMoved(queryClient: QueryClient, eventId: string, before: MasterState | undefined, state: MasterState) {
  if (before && leaseKey(before.master) !== leaseKey(state.master)) {
    forgetEventMastership(eventId);
    invalidateEventData(queryClient, eventId);
    void queryClient.invalidateQueries({ queryKey: ["events"] });
  }
}

/**
 * Who runs the race, as the event's sync brought it (`master` in its answer, sent whenever it
 * moved) — taken as the answer, rather than asked for again.
 */
export function adoptMasterState(queryClient: QueryClient, eventId: string, state: MasterState) {
  const key = ["event-master", "online", eventId];
  const before = queryClient.getQueryData<MasterState>(key);
  adoptedAt.set(eventId, Date.now());
  queryClient.setQueryData(key, state);
  leaseMoved(queryClient, eventId, before, state);
}

/** When the sync last brought each event's lease state, by the handle it was asked under. */
const adoptedAt = new Map<string, number>();
/** How long what the sync brought stands in for asking. */
const FRESH_FROM_SYNC_MS = 5_000;

/** How often a race changing hands is asked about — the machine lets go on a 10 s tick. */
const CHANGING_HANDS_POLL_MS = 2_000;

/** What, of a lease, decides where a screen writes. */
function leaseKey(master: MasterInfo | null | undefined): string {
  return master ? `${master.epoch}:${master.phase ?? ""}` : "";
}

/**
 * Gives the event back to the cloud.
 *
 * The only direction mastership reverses in — there is no call that hands it to another
 * machine, because a handoff has a window where two machines both believe they are in
 * charge. `force` is an owner taking it off a machine that is still renewing.
 */
export function useReleaseMaster(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      instanceId,
      force = false,
    }: {
      eventId: string;
      instanceId?: string | null;
      force?: boolean;
    }) => {
      // Not forced: **asked back**, not released. The borrower sends up everything it
      // holds and releases once the cloud has it, so nothing is stranded on the laptop.
      // Forcing is for a machine that cannot answer, and lets go at once.
      if (!force) {
        const { data } = await apis[backend].post<MasterState>(
          `${await eventAuthorityBase(eventId)}/api/events/${eventId}/master/return`,
        );
        return data;
      }
      const params = new URLSearchParams();
      if (instanceId) params.set("instance_id", instanceId);
      params.set("force", "true");
      // Sent to the **authority**, by address, rather than to whoever answers for this
      // event. While a machine is running a race it answers for it — that is the point of
      // `cloud_local_master` — but the lease is the one thing it does not decide: it asks
      // the deployment on every tick whether it still holds the claim. A release written
      // here would be a record nothing reads, answering `200` while the machine carried on
      // heartbeating and the race stayed taken. See `eventAuthorityBase`.
      const { data } = await apis[backend].delete<MasterState>(
        `${await eventAuthorityBase(eventId)}/api/events/${eventId}/master?${params}`,
      );
      return data;
    },
    onSuccess: (_state, { eventId }) => {
      // The race goes back to the cloud, so every screen under it has to start asking the
      // cloud again — before the next thing anybody types, not when the window lapses.
      forgetEventMastership(eventId);
      void queryClient.invalidateQueries({ queryKey: ["event-master", backend] });
      void queryClient.invalidateQueries({ queryKey: ["events"] });
    },
  });
}

/**
 * This machine starts running the race: put a copy here, then take the lease.
 *
 * Two calls because they are two acts, and the first is harmless alone — a machine may hold a
 * copy of a race it is not running, which is what every follower is. Both go to the **local**
 * backend whatever the screens are reading: the machine being asked to run the race is the one
 * that served this page, and it claims the lease under its own instance id. A page cannot do
 * either itself without inventing an identity the lease would then name.
 *
 * Offered only where a machine is behind the page. In a browser on the cloud there is nothing to
 * take the race, which is what the card says instead.
 */
export function useTakeEvent() {
  const queryClient = useQueryClient();
  return useMutation({
    /** `takeOver` takes it off a machine that has gone quiet — `ClaimRequest::take_over`. */
    mutationFn: async ({ eventId, takeOver = false }: { eventId: string; takeOver?: boolean }) => {
      await apis.local.post(`/api/events/${eventId}/join`);
      const { data } = await apis.local.post<MasterState>(
        `/api/events/${eventId}/take`,
        takeOver ? { take_over: true } : undefined,
      );
      return data;
    },
    onSuccess: (_state, { eventId }) => {
      // The event has just become this machine's to answer for — `cloud_local_master` — and
      // every screen under it must stop talking to the deployment from the next request
      // onwards. Forgotten rather than left to lapse, because the moment after a claim is
      // exactly when somebody starts typing.
      forgetEventMastership(eventId);
      // Both backends: the lease was taken at the cloud, and this machine's own copy of
      // the answer is what its screens read a moment later.
      void queryClient.invalidateQueries({ queryKey: ["event-master"] });
      void queryClient.invalidateQueries({ queryKey: ["events"] });
    },
  });
}

/**
 * Opens or closes a running race to changes made over the internet.
 *
 * Answerable from anywhere a manager happens to be — the setting lives on the lease, and
 * the person who realises the race should be closed off is often not the one standing at
 * the finish. The master keeps it across its heartbeats.
 */
export function useSetCloudChanges(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ eventId, accepts }: { eventId: string; accepts: boolean }) => {
      // To the authority, as a release is: the borrower's own copy of the lease is
      // overwritten from the cloud's on its next beat.
      const { data } = await apis[backend].post<MasterState>(
        `${await eventAuthorityBase(eventId)}/api/events/${eventId}/master/cloud_changes`,
        { accepts },
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["event-master"] }),
  });
}

/**
 * Whether this client can still get a change to the master at all.
 *
 * Three states, and they are not the same:
 *
 * * no master, or a master that takes cloud changes — writable, whatever the route;
 * * a master closed to the internet whose LAN address this client has not failed to reach —
 *   writable over that address, the venue network being what the setting protects;
 * * a master closed to the internet with no usable LAN address — **read-only**: no route is
 *   left, and offering buttons that will be refused is worse than saying so.
 */
export function writesAreBlocked(master: MasterInfo | null | undefined): boolean {
  if (!master || master.accepts_cloud_changes) return false;
  const lan = master.lan_url;
  if (!lan) return true;
  return (unreachableUntil.get(lan) ?? 0) > Date.now();
}

/** The result of asking for a change while someone else is running the event. */
export interface SubmittedIntent {
  intent: ChangeIntent;
  /** Which host took it. Only `lan` means the change is already applied. */
  via: "lan" | "cloud";
}

/**
 * Hands one change to whoever is running the event.
 *
 * Tries the master's own address first when it published one — the point of a machine at the
 * finish is that the venue's network keeps working when its internet does not, and a change made
 * on the spot should not travel to another continent and back.
 *
 * Falling back to the cloud queue is not a failure: the intent carries a client-generated id, so
 * the same change over both transports is one change and the master collects whichever copy it
 * sees first. That is what makes it safe to try the LAN and give up quickly.
 */
/**
 * Masters known to be unreachable from here, and when to try them again.
 *
 * Without this every entry on a machine that cannot see the master costs the full timeout before
 * falling back — three seconds per competitor, at the busiest moment of the day, for a request
 * known to fail. One failure stands for `LAN_RETRY_MS`, then the address is retried: the reason
 * is usually somebody's wifi, and that comes back.
 */
const unreachableUntil = new Map<string, number>();

/** How long a failed master address is left alone. Short enough that a laptop coming
 *  back on the network is used again within a race's tolerance. */
const LAN_RETRY_MS = 30_000;

/**
 * How the last change actually travelled, per event.
 *
 * The point of recording it: a laptop at the venue that cannot see the master is still
 * working — its changes go up through the cloud and are collected — but that is a
 * materially different situation from writing to the machine across the room, and the
 * person using it should be told which one they are in rather than inferring it from
 * things being slow.
 */
const lastTransport = new Map<string, "lan" | "cloud">();
const transportWatchers = new Set<() => void>();

/** Subscribe to changes of transport, for `useSyncExternalStore`. */
export function watchTransport(onChange: () => void): () => void {
  transportWatchers.add(onChange);
  return () => transportWatchers.delete(onChange);
}

/** How the last change on this event reached the master, if one has been made here. */
export function transportOf(eventId: string): "lan" | "cloud" | null {
  return lastTransport.get(eventId) ?? null;
}

function noteTransport(eventId: string, via: "lan" | "cloud") {
  if (lastTransport.get(eventId) === via) return;
  lastTransport.set(eventId, via);
  transportWatchers.forEach((notify) => notify());
}

export async function submitIntent(
  eventId: string,
  op: IntentOp,
  master: MasterInfo | null | undefined,
  backend: Backend = "online",
  /** Which act this change is part of, for the history — see `PluginDataApi.operation`. */
  headers: Record<string, string> = {},
  /** The refused change this one sends again. */
  retryOf?: string,
): Promise<SubmittedIntent> {
  // The id is generated here, before anything is sent, because it is what makes a retry
  // after a lost response safe — and a lost response is precisely what happens on the
  // network this feature exists for.
  const id = changeId();
  const body = { id, ...op, ...(retryOf ? { retry_of: retryOf } : {}) };
  // Kept until some server answers, so neither a lost response nor a reload loses it.
  keepUnsent(eventId, { id, op, retry_of: retryOf, headers, saved_at: new Date().toISOString() });

  const lan = master?.lan_url;
  const skipLan = Boolean(lan && (unreachableUntil.get(lan) ?? 0) > Date.now());

  if (lan && !skipLan) {
    try {
      const { data } = await axios.post<ChangeIntent>(
        `${lan.replace(/\/$/, "")}/api/events/${eventId}/queue`,
        body,
        {
          headers: { ...identityHeaders(), ...(await authHeader(backend)), ...headers },
          // Short: a master that is not reachable on this network has to be discovered
          // quickly, not waited on. The cloud queue is right there.
          timeout: 3000,
        },
      );
      unreachableUntil.delete(lan);
      noteTransport(eventId, "lan");
      forgetUnsent(eventId, id);
      return { intent: data, via: "lan" };
    } catch {
      // Unreachable, or on another network entirely. Remember that for a moment so the
      // next entry does not pay the timeout again, and fall through.
      unreachableUntil.set(lan, Date.now() + LAN_RETRY_MS);
    }
  }

  try {
    const { data } = await apis[backend].post<ChangeIntent>(
      `/api/events/${eventId}/queue`,
      body,
      { headers },
    );
    noteTransport(eventId, "cloud");
    forgetUnsent(eventId, id);
    return { intent: data, via: "cloud" };
  } catch (error) {
    if (!worthRetrying(error)) {
      // An answer: refused, closed, frozen. Nothing to keep.
      forgetUnsent(eventId, id);
      throw error;
    }
    // No answer. It stays in this browser and goes again on its own, under the same id.
    scheduleFlush(eventId, backend);
    return {
      intent: {
        id,
        op,
        submitted_by: "",
        submitted_at: new Date().toISOString(),
        status: "pending",
        retry_of: retryOf ?? null,
        unsent: true,
      },
      via: "cloud",
    };
  }
}

/** The most changes one batch carries — `master_http::BATCH_MAX`. */
const BATCH_MAX = 500;

/**
 * Hands several changes to whoever is running the event in one request each way —
 * `POST queue/batch` — and answers with their receipts, in order.
 *
 * What a bulk act sends during a loan instead of a request per document: the same ids, the
 * same unsent store and the same LAN-then-cloud route as `submitIntent`, for a draw or an
 * import of a few hundred rows. A refusal of one change is its receipt; a batch that gets no
 * answer at all stays in this browser and goes again, a change at a time.
 */
export async function submitIntents(
  eventId: string,
  ops: IntentOp[],
  master: MasterInfo | null | undefined,
  backend: Backend = "online",
  headers: Record<string, string> = {},
): Promise<SubmittedIntent[]> {
  const out: SubmittedIntent[] = [];
  for (let start = 0; start < ops.length; start += BATCH_MAX) {
    out.push(...(await submitOneBatch(eventId, ops.slice(start, start + BATCH_MAX), master, backend, headers)));
  }
  return out;
}

async function submitOneBatch(
  eventId: string,
  ops: IntentOp[],
  master: MasterInfo | null | undefined,
  backend: Backend,
  headers: Record<string, string>,
): Promise<SubmittedIntent[]> {
  const changes = ops.map((op) => ({ id: changeId(), ...op }));
  const savedAt = new Date().toISOString();
  for (const change of changes) {
    const { id, ...op } = change;
    keepUnsent(eventId, { id, op: op as IntentOp, headers, saved_at: savedAt });
  }
  const answered = (receipts: ChangeIntent[], via: "lan" | "cloud") => {
    noteTransport(eventId, via);
    for (const change of changes) forgetUnsent(eventId, change.id);
    return receipts.map((intent) => ({ intent, via }));
  };

  const lan = master?.lan_url;
  if (lan && (unreachableUntil.get(lan) ?? 0) <= Date.now()) {
    try {
      const { data } = await axios.post<{ receipts: ChangeIntent[] }>(
        `${lan.replace(/\/$/, "")}/api/events/${eventId}/queue/batch`,
        { changes },
        { headers: { ...identityHeaders(), ...(await authHeader(backend)), ...headers }, timeout: 15_000 },
      );
      unreachableUntil.delete(lan);
      return answered(data.receipts, "lan");
    } catch {
      unreachableUntil.set(lan, Date.now() + LAN_RETRY_MS);
    }
  }

  try {
    const { data } = await apis[backend].post<{ receipts: ChangeIntent[] }>(
      `/api/events/${eventId}/queue/batch`,
      { changes },
      { headers },
    );
    return answered(data.receipts, "cloud");
  } catch (error) {
    if (!worthRetrying(error)) {
      for (const change of changes) forgetUnsent(eventId, change.id);
      throw error;
    }
    scheduleFlush(eventId, backend);
    return changes.map(({ id, ...op }) => ({
      intent: {
        id,
        op: op as IntentOp,
        submitted_by: "",
        submitted_at: savedAt,
        status: "pending",
        retry_of: null,
        unsent: true,
      },
      via: "cloud" as const,
    }));
  }
}

const flushes = new Map<string, { timer: ReturnType<typeof setTimeout>; attempt: number }>();

/**
 * Sends again whatever this browser holds for an event, oldest first, under the ids they
 * were made with. Stops at the first change that still gets no answer and tries later,
 * backing off; a change that gets any answer — taken, or refused — leaves the outbox.
 */
export async function flushUnsent(eventId: string, backend: Backend = "online"): Promise<void> {
  for (const item of unsentOf(eventId)) {
    try {
      await apis[backend].post<ChangeIntent>(
        `/api/events/${eventId}/queue`,
        { id: item.id, ...item.op, ...(item.retry_of ? { retry_of: item.retry_of } : {}) },
        { headers: item.headers },
      );
      forgetUnsent(eventId, item.id);
    } catch (error) {
      if (worthRetrying(error)) {
        scheduleFlush(eventId, backend);
        return;
      }
      forgetUnsent(eventId, item.id);
    }
  }
  flushes.delete(eventId);
}

export function scheduleFlush(eventId: string, backend: Backend = "online") {
  const current = flushes.get(eventId);
  if (current) clearTimeout(current.timer);
  const attempt = current ? current.attempt + 1 : 0;
  const wait = BACKOFF_SECONDS[Math.min(attempt, BACKOFF_SECONDS.length - 1)] * 1000;
  flushes.set(eventId, { timer: setTimeout(() => void flushUnsent(eventId, backend), wait), attempt });
}

/** An id for one change, in any browser — `lib/randomId`. Kept here for its callers. */
export { changeId };

/**
 * The Authorization header the shared client would have attached.
 *
 * Needed because a submission to the master's LAN address goes out on a bare axios call
 * rather than through `apis[backend]`, whose interceptor normally does this — the base
 * URL is only known at runtime, from the lease.
 */
async function authHeader(backend: Backend): Promise<Record<string, string>> {
  void API_BASE_URLS[backend];
  const token = await bearerToken();
  return token ? { Authorization: `Bearer ${token}` } : {};
}

/**
 * Who holds a copy of this event, and how far behind each of them is.
 *
 * Answered by the machine running the event, so this is asked of the master rather than
 * of the cloud — the cloud's own answer would be about a copy it is itself waiting for.
 * Manager and above.
 */
export function useEventFollowers(
  eventId: string,
  baseUrl: string | null | undefined,
  enabled = true,
) {
  return useQuery({
    queryKey: ["event-followers", baseUrl ?? "", eventId],
    enabled: Boolean(eventId && baseUrl && enabled),
    refetchInterval: 10_000,
    queryFn: async () => {
      const { data } = await axios.get<FollowersResponse>(
        `${baseUrl!.replace(/\/$/, "")}/api/events/${eventId}/master/followers`,
        { headers: await authHeader("online"), timeout: 4000 },
      );
      // The machine answering may be running an older steel than this page expects. Its
      // roll is then missing fields this component maps over, and the page dies for the
      // sake of one panel — so it is normalised into the shape the component was
      // written against.
      return {
        session_id: data?.session_id ?? "",
        head_seq: data?.head_seq ?? 0,
        cloud: data?.cloud ?? null,
        apps: Array.isArray(data?.apps) ? data.apps : [],
      } satisfies FollowersResponse;
    },
    // A master that cannot be reached from this browser is the ordinary case for a
    // laptop on a venue network, and not something to retry at.
    retry: false,
  });
}

/**
 * The changes waiting for a person to say which version is right.
 *
 * Polled alongside the queue depth, because a conflict is not a queue that is draining
 * slowly — it is one that will never drain until somebody answers, and until they do,
 * two people each believe they entered something that is not there.
 */
export function useEventConflicts(eventId: string, backend: Backend = "online") {
  return useQuery({
    queryKey: ["event-conflicts", backend, eventId],
    enabled: Boolean(eventId),
    refetchInterval: 10_000,
    queryFn: async () => {
      const { data } = await apis[backend].get<ChangeIntent[]>(
        `/api/events/${eventId}/queue?status=conflicted`,
      );
      // A server that does not know this route answers with something that is not a
      // list, and mapping over it would take the event page down rather than showing
      // one empty panel.
      return Array.isArray(data) ? data : [];
    },
  });
}

/**
 * Says which version wins.
 *
 * Answerable from anywhere: on the machine running the event it is carried out at once,
 * and from anywhere else it is recorded for that machine to collect — which is why a 202
 * is a success here and not a half-answer. Race data keeps one writer either way.
 */
export function useDecideIntent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      eventId,
      intentId,
      take,
      doc,
    }: {
      eventId: string;
      intentId: string;
      take: Take;
      doc?: unknown;
    }) => {
      const { data } = await apis[backend].post<ChangeIntent>(
        `/api/events/${eventId}/queue/${intentId}/decide`,
        { take, doc },
      );
      return data;
    },
    onSuccess: (_receipt, { eventId }) => {
      // A decided change may have been applied, which is the event's data moving.
      invalidateEventData(queryClient, eventId);
    },
  });
}

/** Everything still waiting for the master. Manager and above. */
export function useEventQueue(eventId: string, backend: Backend = "online") {
  return useQuery({
    queryKey: ["event-queue", backend, eventId],
    enabled: Boolean(eventId),
    refetchInterval: 10_000,
    queryFn: async () => {
      const { data } = await apis[backend].get<ChangeIntent[]>(
        `/api/events/${eventId}/queue`,
      );
      return Array.isArray(data) ? data : [];
    },
  });
}

/**
 * This person's changes still to know about on one event: waiting, to settle, refused and
 * not put away, or just applied. Polled every two seconds while anything is on its way, and
 * every half minute otherwise.
 */
export function useMyChanges(eventId: string, backend: Backend = "online", enabled = true) {
  return useQuery({
    queryKey: ["event-queue", backend, eventId, "mine"],
    enabled: Boolean(eventId) && enabled,
    refetchInterval: (query) =>
      (query.state.data ?? []).some((i) => i.status === "pending") ? 2_000 : 30_000,
    queryFn: async () => {
      const { data } = await apis[backend].get<ChangeIntent[]>(
        `/api/events/${eventId}/queue?mine=true&open=true`,
      );
      return Array.isArray(data) ? data : [];
    },
  });
}

/** The person's own acts on one of their changes: take it back, put it away, send it again. */
export function useMyChangeActions(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  const refresh = () =>
    void queryClient.invalidateQueries({ queryKey: ["event-queue", backend, eventId] });
  const withdraw = useMutation({
    mutationFn: async (intentId: string) =>
      (await apis[backend].post<ChangeIntent>(`/api/events/${eventId}/queue/${intentId}/withdraw`))
        .data,
    onSettled: refresh,
  });
  const dismiss = useMutation({
    mutationFn: async (intentId: string) =>
      (await apis[backend].post<ChangeIntent>(`/api/events/${eventId}/queue/${intentId}/dismiss`))
        .data,
    onSettled: refresh,
  });
  /**
   * The same change as a new one, linked to the refusal. The base it carries is the one it
   * was made against, so anything that moved since is merged rather than overwritten.
   */
  const resend = useMutation({
    mutationFn: async ({
      intent,
      master,
      op,
    }: {
      intent: ChangeIntent;
      master: MasterRoute | null;
      /** The change corrected, when it was edited before being sent again. */
      op?: IntentOp;
    }) => {
      const sent = await submitIntent(
        eventId,
        op ?? intent.op,
        master?.here ? { ...master, lan_url: null } : master,
        backend,
        {},
        intent.id,
      );
      await apis[backend]
        .post(`/api/events/${eventId}/queue/${intent.id}/dismiss`)
        .catch(() => undefined);
      return sent;
    },
    onSettled: () => {
      refresh();
      invalidateEventData(queryClient, eventId);
    },
  });
  return { withdraw, dismiss, resend };
}
