import { usePinned } from "@/lib/useStateFrom";
import { useQueries, useQuery } from "@tanstack/react-query";
import { useMemo } from "react";

import { apis } from "./client";
import {
  asAPage,
  EVENTS_PATH,
  eventsQueryParams,
  type EventsQuery,
  type EventSummary,
} from "./events";
import type { MasterState } from "./master";
import { cloudBase } from "./pairing";

/**
 * How much of each side the app pulls before merging them.
 *
 * The union of two servers is a list neither of them can page: page two of the machine's
 * races plus page two of the cloud's is not page two of the two together. So inside the
 * app both sides are asked for as much as the server will give (`ListEventsParams::
 * MAX_LIMIT`) and the paging is done here, over the merged list.
 *
 * That is the old arrangement, kept deliberately and only here. It is affordable for the
 * reason the general case was not: a machine holds the handful of races joined onto it,
 * and this is one account's list rather than a deployment's. On steel_online — where the
 * list is every race ever run — the server pages, which is what this whole change is for.
 */
const MERGE_LIMIT = 200;

/**
 * Where an event is, from the app's point of view.
 *
 * `local` — on this machine and nowhere else: created here and kept here, or created here
 * and not yet pushed. `online` — the cloud has it, whether or not this machine also holds
 * a copy. `online_master` — the cloud has it and **this machine is the one running it**,
 * which is the state that decides whether writes made here are authoritative.
 */
export type EventWhere = "local" | "online" | "online_master";

/**
 * Every race this machine can reach, from both places it could be.
 *
 * ## Why this exists
 *
 * Inside steel_app the page is served by the app, so a relative `/api/events` goes to the
 * **app's own database** — see `API_BASE_URLS` in `client.ts`, where `online` means "the
 * host serving this page". That is right for almost every route the app serves and wrong
 * for exactly this one: it made the app's event list the handful of races joined onto the
 * machine, while the same account on the same deployment in a browser saw all of them.
 * There was nothing to say so, and the list simply looked short.
 *
 * So the app asks both, by address rather than by assumption: the machine, relatively, and
 * the cloud at the absolute address `/api/version` reports. Passing an absolute URL to the
 * same axios instance keeps the token interceptor and the shell guard; only the host
 * differs.
 *
 * ## What happens when the cloud cannot be reached
 *
 * The local half still renders. A venue machine with no signal is the normal case, not a
 * failure, and a list that emptied itself when the uplink dropped would be a list nobody
 * could run a race from. `cloudReachable` says which of the two is being shown so the page
 * can say "these are the races on this machine" rather than implying it is everything.
 *
 * ## Which copy wins
 *
 * The local one, where there is a choice. It is the copy the app opens when the row is
 * clicked, so showing the cloud's fields next to a row that opens the machine's would be
 * describing a different document.
 */
export function useMachineEvents(
  local: EventSummary[],
  enabled: boolean,
  query: EventsQuery = {},
) {
  // The same narrowing the machine's own list was asked for. Both halves must be filtered
  // the same way or the merge would mix "races in March" with "every race the cloud has".
  const params = query.all ? query : { ...query, page: 1, perPage: MERGE_LIMIT };
  const cloud = useQuery({
    queryKey: ["events", "cloud-direct", params],
    enabled,
    // The cloud is across a network that is often not there; a stale list beats a spinner,
    // and the list is invalidated by every mutation that could change it.
    staleTime: 30_000,
    retry: false,
    queryFn: async (): Promise<EventSummary[]> => {
      const base = await cloudBase();
      // No cloud configured. Not an error — a machine that keeps to itself is a supported
      // way to run a race — so it is an empty cloud rather than a failed query.
      if (!base) return [];
      const { data } = await apis.online.get<unknown>(`${base}${EVENTS_PATH}`, {
        // Answered or not, it ends: the machine's own races are listed either way.
        timeout: 8_000,
        params: eventsQueryParams(params),
      });
      // A cloud a release behind still answers with a bare array — see `asAPage`. The app
      // in a field is exactly where that happens.
      return asAPage(data).items;
    },
  });

  // Only the events this machine actually holds can name it as their master, so this is a
  // request per *local* event rather than per event in the list — a handful on a venue
  // machine, against however many races a club has run. An event kept local can have no
  // master at all: nothing outside the machine has heard of it.
  const mastered = local.filter((event) => !event.local_only);
  const masters = useQueries({
    queries: mastered.map((event) => ({
      queryKey: ["master", "local", event.id],
      enabled,
      staleTime: 10_000,
      retry: false,
      queryFn: async () =>
        (await apis.local.get<MasterState>(`${EVENTS_PATH}/${event.id}/master`)).data,
    })),
  });

  // `is_master` is the server's own answer to "am I the machine in charge", so asking the
  // local backend asks about this machine. Working it out here from an instance id would
  // be a second implementation of the rule that decides who may write.
  const ids = new Set<string>();
  mastered.forEach((event, index) => {
    if (masters[index]?.data?.is_master) ids.add(event.id);
  });
  // The same set for as long as it holds the same races, so what depends on it stays put.
  const masterIds = usePinned(ids, [...ids].join(","));

  return useMemo(() => {
    // Not merging, so nothing is classified. This is the whole of the fix for a bug that
    // put "Not in the cloud" on every row of steel_online: the cloud query is disabled
    // there, so `inCloud` was empty, and the list being classified *was* the cloud's — so
    // every event fell into the one branch that means "this machine has it and the cloud
    // does not". An empty map draws no badges at all, which is right on a deployment:
    // there is one place an event can be, and saying so on every row says nothing.
    if (!enabled) {
      return {
        events: local,
        where: new Map<string, EventWhere>(),
        here: new Set(local.map((event) => event.id)),
        cloudReachable: true,
        cloudPending: false,
      };
    }

    const cloudEvents = cloud.data ?? [];
    const inCloud = new Set(cloudEvents.map((event) => event.id));
    const byId = new Map<string, EventSummary>();
    // Cloud first, then local over the top: the local copy is the one a row opens.
    for (const event of cloudEvents) byId.set(event.id, event);
    for (const event of local) byId.set(event.id, event);

    const where = new Map<string, EventWhere>();
    for (const id of byId.keys()) {
      if (!inCloud.has(id)) where.set(id, "local");
      else where.set(id, masterIds.has(id) ? "online_master" : "online");
    }

    return {
      events: [...byId.values()],
      where,
      /** The ids this machine holds a copy of. A row for anything else has to fetch it. */
      here: new Set(local.map((event) => event.id)),
      /** False when the cloud could not be asked, so the page can say what it is showing. */
      cloudReachable: !cloud.isError,
      cloudPending: cloud.isPending,
    };
  }, [enabled, cloud.data, cloud.isError, cloud.isPending, local, masterIds]);
}
