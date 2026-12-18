import {
  useMutation,
  useQueryClient,
  useSuspenseInfiniteQuery,
  useSuspenseQuery,
} from "@tanstack/react-query";

import type { OrgRole } from "@/api/orgs";
import { type Backend, apis } from "./client";
import { invalidateEventData } from "./eventData";
import { hexId } from "@/lib/randomId";

/**
 * The audit trail of one event — mirrors `steel_event::audit`.
 *
 * Manager and above; the server answers anyone else with a 404, the same way it answers
 * a request for an event they have no role on.
 */
export const CHANGES_SUFFIX = "changes";

/** Which part of an event a change touched — mirrors `steel_event::ChangeSource`. */
export type ChangeSource =
  | { kind: "event" }
  | { kind: "readouts" }
  | { kind: "plugin"; plugin_id: string; collection: string };

/** Who made a change — mirrors `steel_event::ChangeActor`. No email, by design. */
export interface ChangeActor {
  uid: string;
  name: string | null;
  picture: string | null;
}

/** One recorded change — mirrors `steel_event::ChangeRecord`. */
export interface ChangeRecord {
  namespace: string;
  change_key: string;
  /** RFC3339 with nanoseconds. */
  timestamp: string;
  applied_at: string | null;
  source: ChangeSource;
  /** Key of the document that changed. */
  target: string;
  /** Storage-level operation: `set`, `set_path`, `delete`, `arr_append`, … */
  method: string;
  path: string | null;
  /** The semantic name of the operation, e.g. `rename_event`. */
  op: string | null;
  actor: ChangeActor | null;
  /** The organisation the actor acted as, and their role in it (`docs/ACTING_AS.md`). */
  acting_org?: string | null;
  acting_org_role?: OrgRole | null;
  /** For a change made by undoing an act: which act it undid. */
  reverted_operation?: string | null;
  prev_value: unknown;
  new_value: unknown;
}

/** One page of the trail — mirrors `steel_event::ChangePage`. */
export interface ChangePage {
  entries: ChangeRecord[];
  /** Whether older entries follow — `total` is exact only once there are none. Missing before 0.8.91. */
  more?: boolean;
  /** Everything the caller may see, before paging — so "of {total}" is honest. */
  total: number;
  limit: number;
  offset: number;
}

/** Entries per page. Mirrors `steel_event::audit::DEFAULT_LIMIT`. */
export const PAGE_SIZE = 50;

/**
 * One page of an event's audit trail, newest first.
 *
 * Suspends, like every other query here. Callers that page through the trail should
 * change the offset inside a `startTransition` — React then keeps the current page on
 * screen while the next one loads instead of dropping back to the fallback.
 */
export function useEventChanges(
  eventId: string,
  { limit = PAGE_SIZE, offset = 0 }: { limit?: number; offset?: number } = {},
  backend: Backend = "online",
) {
  return useSuspenseQuery({
    queryKey: ["event-changes", backend, eventId, limit, offset],
    queryFn: async () => {
      const { data } = await apis[backend].get<ChangePage>(
        `/api/events/${eventId}/${CHANGES_SUFFIX}`,
        { params: { limit, offset } },
      );
      return data;
    },
  });
}

// ---- the history as the acts that made it -----------------------------------

/** Mirrors `steel_event::audit::OPERATIONS_SUFFIX`. */
export const OPERATIONS_SUFFIX = "operations";

/**
 * One act and the changes it made — mirrors `steel_event::OperationRecord`.
 *
 * The unit a person reads history in: "Imported the entry list", once, rather than the
 * ninety writes it took. `entries` is a sample when `truncated`; the flat view filtered
 * by `operation` has all of them.
 */
export interface OperationRecord {
  id: string;
  label: string | null;
  actor: ChangeActor | null;
  /** The organisation the actor acted as, and their role in it (`docs/ACTING_AS.md`). */
  acting_org?: string | null;
  acting_org_role?: OrgRole | null;
  /** What it was done from — `app/windows`, `web/chrome/android` (`lib/deviceCode`). */
  device?: string;
  /**
   * How it reached this server, when a machine running the race sent it up: which push, from
   * which machine, when it was made there, and the queued change it carried out — mirrors
   * `steel_event::OperationRecord::synced`.
   */
  synced?: { push: string; from?: string | null; at?: string | null; intent?: string | null; submitted?: string | null; collected?: string | null };
  started_at: string;
  ended_at: string;
  changes: number;
  sources: ChangeSource[];
  entries: ChangeRecord[];
  truncated: boolean;
}

/** Mirrors `steel_event::OperationPage`. */
export interface OperationPage {
  operations: OperationRecord[];
  /** Whether older acts follow — `total` is exact only once there are none. Missing before 0.8.89. */
  more?: boolean;
  total: number;
  limit: number;
  offset: number;
}

/** What an undo did — mirrors `steel_event::RevertReport`. */
export interface RevertReport {
  operation: string;
  reverted: number;
  /** The act the undo was itself recorded as. Undoing *that* redoes the original. */
  recorded_as: string;
}

/** Narrows the history, the way `git log`'s filters do. */
export interface ChangeFilter {
  actor?: string;
  since?: string;
  until?: string;
  plugin?: string;
  collection?: string;
  target?: string;
  operation?: string;
}

/** One page of the history grouped into acts, newest first. */
export function useEventOperations(
  eventId: string,
  {
    limit = PAGE_SIZE,
    offset = 0,
    filter = {},
  }: { limit?: number; offset?: number; filter?: ChangeFilter } = {},
  backend: Backend = "online",
) {
  return useSuspenseQuery({
    queryKey: ["event-operations", backend, eventId, limit, offset, filter],
    queryFn: async () => {
      const { data } = await apis[backend].get<OperationPage>(
        `/api/events/${eventId}/${OPERATIONS_SUFFIX}`,
        { params: { limit, offset, ...filter } },
      );
      return data;
    },
  });
}

/**
 * Undoes one act, all of it or none.
 *
 * The server refuses (409) when any document it touched has been edited since, because
 * undoing on top of somebody else's work would take that work with it. The refusal names
 * the documents that moved, so the person can go and look before deciding.
 */
export function useRevertOperation(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    // `label` names the undo in the history ("Undo: Runner changed: Kiss Anna") — the server
    // records only that it was a revert. Percent-encoded as every act's label is (`formats/api`).
    // `within`, the act's first and last change as the history showed them, lets the server
    // read only that stretch of the history to find it.
    mutationFn: async ({
      eventId,
      operationId,
      label,
      within,
    }: {
      eventId: string;
      operationId: string;
      label?: string;
      within?: { since: string; until: string };
    }) => {
      const { data } = await apis[backend].post<RevertReport>(
        `/api/events/${eventId}/${OPERATIONS_SUFFIX}/${operationId}/revert`,
        undefined,
        {
          params: within,
          ...(label ? { headers: { "X-Steel-Operation": hexId(), "X-Steel-Operation-Label": encodeURIComponent(label) } } : {}),
        },
      );
      return data;
    },
    // The history gained an entry and the data changed under every screen of the event.
    onSuccess: (_report, { eventId }) => invalidateEventData(queryClient, eventId),
  });
}

// ---- who last touched what, and what changed when ---------------------------

/** Mirrors `steel_event::audit::BLAME_SUFFIX` / `DIFF_SUFFIX`. */
export const BLAME_SUFFIX = "blame";
export const DIFF_SUFFIX = "diff";

/** Who last set one field — mirrors `steel_event::BlameLine`. */
export interface BlameLine {
  field: string;
  value: unknown;
  actor: ChangeActor | null;
  /** The organisation the actor acted as, and their role in it (`docs/ACTING_AS.md`). */
  acting_org?: string | null;
  acting_org_role?: OrgRole | null;
  timestamp: string | null;
  operation: string | null;
  operation_label: string | null;
  /** True when the field arrived with the document rather than being changed later. */
  original: boolean;
}

/** Mirrors `steel_event::Blame`. */
export interface Blame {
  target: string;
  source: ChangeSource;
  value: unknown;
  fields: BlameLine[];
}

/** What happened to one document across a window — mirrors `steel_event::DocumentDiff`. */
export interface DocumentDiff {
  target: string;
  source: ChangeSource;
  change: "added" | "changed" | "removed" | "unchanged";
  before: unknown;
  after: unknown;
  fields: string[];
  actors: ChangeActor[];
  changes: number;
}

/** Mirrors `steel_event::Diff`. */
export interface Diff {
  since: string | null;
  until: string | null;
  documents: DocumentDiff[];
  /** Changes folded into the whole window's documents, not only this page's. */
  changes: number;
  /** Documents in the whole window. Absent from a server older than paging. */
  total: number;
}

/**
 * Who last set each field of one document.
 *
 * The question a race asks out loud — *this start time is wrong, who put it there?* — and
 * the trail has always held the answer; this is it read the way it is asked.
 */
export function useBlame(eventId: string, target: string, backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["event-blame", backend, eventId, target],
    queryFn: async () => {
      const { data } = await apis[backend].get<Blame>(
        `/api/events/${eventId}/${BLAME_SUFFIX}/${target}`,
      );
      return data;
    },
  });
}

/** Documents per page of the diff — a handful, newest touched first, with more on request. */
export const DIFF_PAGE_SIZE = 5;

/**
 * What changed between two moments, one line per document, a page at a time.
 *
 * Paged by the server, newest-touched first, so a twelve-hour window during a race is five
 * documents to send and draw rather than every competitor. A document touched again while the
 * pages are open moves to the front and could reappear on a later page; the view drops the
 * repeat.
 */
export function useDiff(
  eventId: string,
  filter: ChangeFilter,
  backend: Backend = "online",
) {
  return useSuspenseInfiniteQuery({
    queryKey: ["event-diff", backend, eventId, filter],
    initialPageParam: 0,
    queryFn: async ({ pageParam }) => {
      const { data } = await apis[backend].get<Diff>(`/api/events/${eventId}/${DIFF_SUFFIX}`, {
        params: { ...filter, limit: DIFF_PAGE_SIZE, offset: pageParam },
      });
      return data;
    },
    getNextPageParam: (last, _pages, lastOffset) => {
      const next = lastOffset + last.documents.length;
      return last.documents.length > 0 && next < last.total ? next : undefined;
    },
  });
}
