/**
 * Dropping every cached answer that was computed from one event's documents.
 *
 * The same documents are cached under several keys — a grid page (`grid`), a whole collection
 * for the rail's counts and the bar (`plugin-data`), the readiness checks, the reference
 * pickers, the history — and a write that refreshed only the key its own screen reads left
 * the others showing the old number: "600" beside Entries after every entry was removed. So
 * every road that writes an event's data ends here rather than naming the keys it remembers.
 *
 * Event-wide on purpose, except for the whole-collection lists: a count on one grid is the
 * size of a set in another collection (vacant places, entries per class), so "only the
 * collection I wrote" is wrong for grids, and a grid is one page. The whole-collection lists
 * can be big and are narrowed to the collection written when the caller knows it.
 */
import type { QueryClient } from "@tanstack/react-query";

import { isSynced, syncEvent } from "./eventSync";

/** Query-key heads whose answers come from an event's documents or card reads. */
export const EVENT_DATA = new Set([
  "grid",
  "grid-reference",
  "plugin-data",
  "event-readiness",
  "invent-categories",
  "readouts",
  "event-operations",
  "event-changes",
  "event-diff",
  "event-blame",
  "event-runs",
  "public-event",
  "handover",
  "event-queue",
  "event-conflicts",
]);

export function invalidateEventData(
  queryClient: QueryClient,
  eventId: string,
  /** The one collection written, when that is all that was. */
  collection?: string,
) {
  // An event kept current by its sync is asked once what moved, and what is worked out from
  // its data refreshes when the answer says so (`api/eventSync`) — not every query at once.
  if (isSynced(eventId)) {
    void syncEvent(eventId);
    return;
  }
  void queryClient.invalidateQueries({
    predicate: ({ queryKey }) => {
      const head = queryKey[0];
      if (typeof head !== "string" || !EVENT_DATA.has(head) || !queryKey.includes(eventId)) {
        return false;
      }
      // ["plugin-data", backend, eventId, pluginId, collection]
      return !(collection && head === "plugin-data" && queryKey[4] !== collection);
    },
  });
}

/**
 * Dropping every list an event appears in, for a write that changes whether or how it
 * appears: created, renamed, deleted, made public or private, imported.
 *
 * The signed-in list is not the only one. The public calendar, the administrators' list and
 * an organisation's page each carry events too, and a rename that refreshed only the first
 * left the old name on the other three.
 */
export function invalidateEventLists(queryClient: QueryClient) {
  const lists = ["events", "public-events", "public-event", "admin-events", "admin-overview", "org-profile"];
  for (const head of lists) {
    void queryClient.invalidateQueries({ queryKey: [head] });
  }
}
