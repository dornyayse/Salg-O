import { useSuspenseQuery } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import type { EventDocument, EventInfo, RoundInfo } from "@/api/eventInfo";

/**
 * The events published to the world, and one of them.
 *
 * Separate from `api/events` because these are read **without a token**. That is not a
 * detail of the transport: the routes behind them return a different, smaller shape
 * (`steel_event::PublicEvent`) with no membership roll and no role on it, and mixing the
 * two would make it possible to reach for a field on the wrong one and only find out on
 * a page that is served to the internet.
 *
 * A signed-in caller gets the same answers, so an organiser opening the results link
 * before publishing sees the page everybody else will see afterwards.
 */

/** Mirrors `steel_event::api::PUBLIC_EVENTS_PATH`. */
export const PUBLIC_EVENTS_PATH = "/api/events/public";

/** Mirrors `steel_event::api::PublicEvent`. */
export interface PublicEvent {
  id: string;
  name: string;
  slug: string;
  /** Its rounds, from its format — the one-race route only (`docs/RACE_PAGE.md`). */
  rounds?: RoundInfo[];
  /** Venues, entry periods and links its organisers wrote — the one-race route only. */
  info?: EventInfo;
  /** Documents its organisers put up — the one-race route only. */
  documents?: EventDocument[];
  /** When its logo last changed, if it has one (`/api/avatars/event/{id}?v=…`) — the one-race route only. */
  logo?: string | null;
  /**
   * A race to practise on rather than one that happened.
   *
   * A demo event can be published — an organiser showing a club the software has a reason
   * to — so every public listing marks it. A spectator must never have to guess whether
   * the results in front of them belong to a race anybody ran.
   */
  demo?: boolean;
  created_at: string;
  schema?: {
    plugin_id: string;
    schema_id: string;
    config?: Record<string, unknown>;
  } | null;
  active_stage?: string | null;
  accepting_readouts: boolean;
  /**
   * The day the race is run, `YYYY-MM-DD`, when its format records one.
   *
   * Lifted out of the schema config by the server, because every format spells the key
   * differently and "when is this race" is asked from outside all of them. Absent when the
   * format keeps no date or the organiser left it blank — which is a real answer, not a
   * zero: a race whose day nobody has said is not a race happening today.
   */
  date?: string | null;
  /**
   * Seconds since the machine running the race last reached the cloud, when long enough to
   * matter (`VENUE_QUIET_SECONDS`) — the venue has no uplink and these are older results.
   * Only on the one-event route.
   */
  venue_quiet_seconds?: number | null;
  /** Where else the race is listed. Only on the one-event route. */
  links?: Record<string, string>;
  /** The first and last day it is run on. Only on the one-event route. */
  days?: { first: string; last: string } | null;
  visibility?: "private" | "public";
  /** The public organisations that run it. Only on the one-event route. */
  organisers?: { id: string; name: string; slug: string }[];
  /**
   * The caller's role, when they hold one (as a member, through an organisation, as an
   * administrator) — not the reading anybody has of a public race. Only on the one-event route.
   */
  role?: import("./events").Role | null;
  /** Behind a password: its page offers no sharing. */
  password_protected?: boolean;
}

/**
 * Every event anybody may read, newest first.
 *
 * Suspends for the same reason as the one below: the directory page *is* this list, and
 * the three states it was branching on by hand — pending, failed, empty — are what a
 * boundary and one emptiness check say between them.
 */
export function usePublicEvents(backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["public-events", backend],
    queryFn: async () => {
      const { data } = await apis[backend].get<unknown>(PUBLIC_EVENTS_PATH);
      // A list that is not one is an empty list, never a string to iterate.
      return asPublicPage(data).items;
    },
  });
}

/** One page of the directory, and how long it is — mirrors `steel_event::PublicEventsPage`. */
export interface PublicEventsPage {
  items: PublicEvent[];
  total: number;
}

/**
 * The directory answer, whichever shape it arrived in.
 *
 * The route answers a bare request with a bare array — the shape it has always had, for the
 * clients that are not deployed with the server — and a request that asks for a page with a
 * page. Reading an array as one page is not a guess: it is the whole list, so `total` is its
 * length. See `asAPage` in `api/events`, which is the same hinge on the signed-in list.
 */
export function asPublicPage(data: unknown): PublicEventsPage {
  if (Array.isArray(data)) return { items: data as PublicEvent[], total: data.length };
  const page = data as Partial<PublicEventsPage> | null;
  if (page && Array.isArray(page.items)) {
    return { items: page.items, total: page.total ?? page.items.length };
  }
  return { items: [], total: 0 };
}

/**
 * The directory, narrowed and paged the way the signed-in list is.
 *
 * Same parameters, same server-side index, same reasoning — see `useEvents`. Kept beside the
 * unpaged version above rather than replacing it, because the front page's board wants the
 * whole short list and this wants a page of a long one.
 */
export function usePublicEventsPage(query: PublicEventsQuery, backend: Backend = "online") {
  const params = publicEventsParams(query);
  return useSuspenseQuery({
    queryKey: ["public-events", backend, params],
    queryFn: async () => {
      const { data } = await apis[backend].get<unknown>(PUBLIC_EVENTS_PATH, { params });
      return asPublicPage(data);
    },
  });
}

/** What the directory can be narrowed by. A subset of the signed-in list's parameters. */
export interface PublicEventsQuery {
  q?: string;
  from?: string;
  to?: string;
  sort?: "recent" | "date";
  /** 1-based, the way the address bar says it. */
  page?: number;
  perPage?: number;
}

/** Races on one page of the directory. */
export const PUBLIC_EVENTS_PER_PAGE = 20;

function publicEventsParams(query: PublicEventsQuery): Record<string, string | number> {
  const perPage = query.perPage ?? PUBLIC_EVENTS_PER_PAGE;
  const params: Record<string, string | number> = { limit: perPage };
  const page = Math.max(1, query.page ?? 1);
  if (page > 1) params.offset = (page - 1) * perPage;
  if (query.q) params.q = query.q;
  if (query.from) params.from = query.from;
  if (query.to) params.to = query.to;
  if (query.sort && query.sort !== "recent") params.sort = query.sort;
  return params;
}

/**
 * One event's published face.
 *
 * Suspends, because the page around it is this event — its name is the heading — and
 * there is nothing useful to draw before it arrives. A 404 here is the honest answer for
 * both "no such event" and "not published", and the boundary above says so in one
 * sentence rather than guessing which.
 */
export function usePublicEvent(eventId: string, backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["public-event", backend, eventId],
    queryFn: async () =>
      (await apis[backend].get<PublicEvent>(`/api/events/${eventId}/public`))
        .data,
  });
}
