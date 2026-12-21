import { useMutation, useQuery, useQueryClient, useSuspenseQuery } from "@tanstack/react-query";

import { onAMachine } from "@/lib/environment";

import { type Backend, apis, cloudBase, rememberEventPlacement } from "./client";
import type { EnsureReport } from "./plugins";
import { invalidateEventData, invalidateEventLists } from "./eventData";
import { asPublicPage, PUBLIC_EVENTS_PATH } from "@/api/publicEvents";

/** Base path of the event collection — mirrors `steel_event::EVENTS_PATH`. */
export const EVENTS_PATH = "/api/events";

/**
 * Roles, ordered from least to most capable — mirrors `steel_event::rbac::Role`.
 *
 * The order matters: capability checks below compare positions in this array, the same
 * way the server compares the derived `Ord` on its enum.
 */
export const ROLES = ["viewer", "timekeeper", "manager", "owner"] as const;

export type Role = (typeof ROLES)[number];

/** One membership row — mirrors `steel_event::EventMember`. */
export interface EventMember {
  uid: string;
  role: Role;
}

/** An event plus the caller's own role — mirrors `steel_event::EventSummary`. */
export interface EventSummary {
  id: string;
  name: string;
  slug: string;
  role: Role;
  members: EventMember[];
  /** Invited by email, not yet claimed. Empty unless the caller administers the event. */
  invitations?: EventInvitation[];
  /** Access granted through organisation membership — mirrors `steel_event::OrgGrant`. */
  org_grants: OrgGrant[];
  /** Who it is organised by (`Event::organiser_ids`) — names, not access (`org_grants`). */
  organisers?: string[];
  /** Public events are readable by any signed-in user; writing still needs a role. */
  visibility: "private" | "public";
  /** Public, but its results read only with a password (`steel_event::event_password`). */
  password_protected?: boolean;
  /** Those passwords, any of which opens the results — sent to an owner only. */
  public_passwords?: string[];
  /** The one a printed slip carries, for anybody with a role (the finish prints it). */
  slip_password?: string;
  /** The caller reaches this event only as a deployment administrator (`SuperAdmin.tsx`). */
  as_super_admin?: boolean;
  /**
   * An event to practise on rather than run.
   *
   * Decided once, at creation. It is what opens the invented-data tools to everybody with
   * a role — the people who need to practise are exactly the ones who are not
   * administrators — and it is why the server refuses to make this event public.
   */
  demo: boolean;
  /**
   * Where it went, while it is archived out of the live database (`docs/ARCHIVING.md`): its
   * results are read from the archive, everything else answers 409 until it is brought back.
   */
  archived?: { at: string; keys: number; bytes: number; by: string } | null;
  /** Whether this event stays on the machine it was made on and never reaches the cloud. */
  local_only?: boolean;
  /**
   * Which stage card reads are landing in, if the format has more than one.
   *
   * Set by the organiser rather than inferred: one card carries a competitor's
   * qualification and their final, and which run is which is a fact about the afternoon.
   */
  active_stage?: string | null;
  /** The day the race is run, `YYYY-MM-DD`, when its format records one. */
  date?: string | null;
  /** The first and last day it is run on, as its rounds say. */
  days?: { first: string; last: string } | null;
  /** The steel version that created it; absent before versions were recorded. */
  created_version?: string | null;
  /** The newest version its data was migrated to. */
  migrated_version?: string | null;
  /** Every migration run on it, oldest first. */
  migrations?: MigrationRecord[];
  /** The competitor registers it uses, by source; empty when none. */
  registers?: string[];
  /** The preset its settings were filled from when it was created. */
  preset?: { id: string; name: string } | null;
  /** Its own slip — `steel_event::event::SlipTemplate`; absent, the format's template prints. */
  print_template?: { html: string; doc?: unknown } | null;
  /** The cards the invented station hands round where cards are not tied to entries. */
  demo_cards?: string[];
  /** Updates that could not run by themselves when it was opened, and why. */
  migration_blocked?: BlockedMigration[];
  /** Whether the finish is taking card reads at all. */
  accepting_readouts?: boolean;
  /** When it was created, RFC3339. Empty for events that predate it being recorded. */
  created_at?: string;
  /**
   * When anybody last wrote to it or anything in it — an entry, a card read, a result.
   *
   * Only filled in by the list route, which reads every activity record in one scan;
   * fetching one event on its own leaves it empty rather than paying for a lookup that
   * page does not use.
   */
  touched_at?: string;
  /** The plugin schema this event runs — mirrors `steel_event::EventSchemaBinding`. */
  schema: EventSchemaBinding | null;
  /** Its pages elsewhere, by kind — `steel_event::event::LINK_KINDS`. Absent when none. */
  links?: Partial<Record<EventLinkKind, string>>;
}

/** What an event was created as, and the answers its organiser gave. */
export interface EventSchemaBinding {
  plugin_id: string;
  schema_id: string;
  config: Record<string, unknown>;
}

/** A config field a schema asks for — mirrors `steel_event::plugin_manifest::ConfigField`. */
export interface ConfigField {
  key: string;
  label: string;
  kind: "text" | "number" | "boolean" | "time" | "date" | "select" | "registers" | "columns";
  help: string | null;
  default: unknown;
  required: boolean;
  /** With a `description`, the question is asked as cards. */
  options: ConfigOption[];
  /**
   * Another field's key and the value it must hold for this one to be asked.
   *
   * A question that only exists once another has been answered a particular way — a last
   * day, which a one-day race does not have. The format declares it; see
   * `steel_formats::ConfigField::shown_when`.
   */
  shown_when?: [string, unknown] | null;
  /**
   * Asked on the card of the answer `shown_when` names, behind its "Settings" button, rather
   * than in the list — `steel_formats::ConfigField::on_card`.
   */
  on_card?: boolean;
  /**
   * Other words for the label and cards while the event's `key` answers `value` — a question
   * about cards asked about people where cards are not tied to runners
   * (`steel_formats::ConfigField::reworded`).
   */
  reworded?: {
    key: string;
    value: string;
    label: string;
    options: ConfigOption[];
  } | null;
  /** Left blank, the server picks a random number — `steel_formats::ConfigField::generated`. */
  generated?: boolean;
  /** Asked behind "Advanced settings". */
  advanced?: boolean;
  /** Asked when creating the event only; not stored, not a setting. */
  creation_only?: boolean;
  /** A `columns` question's grids and their columns — `steel_formats::GridColumns`. */
  grids?: GridColumns[];
  /** Which of the schema's steps asks it; none is the last. */
  step?: string;
  /** A round may answer it for itself — `steel_formats::ConfigField::per_stage`. */
  per_stage?: boolean;
}

/** One answer of a question. */
export interface ConfigOption {
  value: string;
  label: string;
  description?: string | null;
  /** The answer as part of a sentence — `steel_formats::SummaryLine`. */
  phrase?: string | null;
}

/** One grid of a `columns` question. */
export interface GridColumns {
  collection: string;
  label: string;
  columns: {
    field: string;
    label: string;
    default_hidden: boolean;
    locked: boolean;
    /** Nobody types in it. */
    readonly?: boolean;
    /** steel works it out. */
    computed?: boolean;
    /** Why and how, in the format's words. */
    about?: string | null;
  }[];
}

/** One migration run on an event — mirrors `steel_event::event::MigrationRecord`. */
export interface MigrationRecord {
  id: string;
  label: string;
  changelog: string;
  version?: string | null;
  from_version?: string | null;
  run_by_version: string;
  at: string;
  /** Who ran it; empty when steel did, on opening the event. */
  by: string;
  operation_id: string;
  documents_written: number;
  notes: string[];
}

/** A migration that needs somebody to change something first — `steel_event::migrate::Blocked`. */
export interface BlockedMigration {
  id: string;
  label: string;
  describe: string;
  reasons: string[];
}

/** One event format on offer — mirrors `steel_event::api::EventSchemaOption`. */
export interface EventSchemaOption {
  plugin_id: string;
  plugin_name: string;
  plugin_version: string;
  id: string;
  name: string;
  description: string | null;
  config: ConfigField[];
  /** What an event on this format grants its organising club, when the format says. */
  default_access?: import("./plugins").DefaultOrgGrant | null;
  /** Locale tags the providing bundle ships a catalogue for. */
  locales?: string[];
  /** Whether the create-event form offers it, marks it unfinished, or leaves it out. */
  offer?: "offered" | "work_in_progress" | "hidden";
  /** The steps its questions are asked in — `steel_formats::SettingStep`. */
  steps?: { id: string; label: string; question: string }[];
  /** What an event on it will do, `{key}` standing for an answer's phrase. */
  summary?: { text: string; when?: [string, string[]][] }[];
  /** What each answer of the rules question sets the others to — `steel_formats::RuleSets`. */
  rule_sets?: { key: string; sets: Record<string, Record<string, unknown>> } | null;
}

/** The schema chosen when creating an event, with the organiser's raw answers. */
export interface EventSchemaSelection {
  plugin_id: string;
  schema_id: string;
  config: Record<string, unknown>;
}

/** "Anyone at or above `min_org_role` in `org_id` acts as `event_role` here." */
export interface OrgGrant {
  org_id: string;
  min_org_role: string;
  event_role: Role;
}

/** Whether a role may edit the event. Mirrors `Role::can_manage`. */
export function canManage(role: Role) {
  return ROLES.indexOf(role) >= ROLES.indexOf("manager");
}

/** Whether a role may record what happens at the finish. Mirrors `Role::can_record`. */
export function canRecord(role: Role) {
  return ROLES.indexOf(role) >= ROLES.indexOf("timekeeper");
}

/** Whether a role may change membership or delete. Mirrors `Role::can_administer`. */
export function canAdminister(role: Role) {
  return ROLES.indexOf(role) >= ROLES.indexOf("owner");
}

/**
 * These mirror the server's rules so the UI can hide what would be refused. They are
 * not the enforcement — every route re-derives the caller's role from storage — so a
 * mismatch here is a cosmetic bug, never a security hole.
 */
/** One answer of the events list, remembered for the app's routing. */
export async function fetchEventsPage(
  backend: Backend,
  params: Record<string, string | number>,
  publicOnly = false,
): Promise<EventsPage> {
  if (publicOnly) {
    // The published directory, for somebody not signed in: the same narrowing and order, and
    // rows shaped as the signed-in list's, read-only — nobody holds a role on them here.
    // From a machine this is the cloud's directory: asked for a while, and done without when
    // it does not answer — the machine's own races are listed above it either way.
    let data: unknown;
    try {
      ({ data } = await apis[backend].get<unknown>(PUBLIC_EVENTS_PATH, { params, ...(onAMachine() ? { timeout: 6_000 } : {}) }));
    } catch (error) {
      if (!onAMachine()) throw error;
      return { total: 0, items: [] };
    }
    const page = asPublicPage(data);
    return {
      total: page.total,
      items: page.items.map(
        (event) =>
          ({
            ...event,
            role: "viewer",
            members: [],
            // Its public organisers, so the row names them as it does a signed-in one's.
            organisers: (event.organisers ?? []).map((org) => org.id),
            org_grants: [],
            visibility: "public",
            local_only: false,
            touched_at: "",
          }) as unknown as EventSummary,
      ),
    };
  }
  const { data } = await apis[backend].get<unknown>(EVENTS_PATH, { params });
  const page = asAPage(data);
  for (const event of page.items) rememberEventPlacement(event.id, event.local_only);
  return page;
}

/**
 * Every event of a period, **assembled a month at a time** when `months` is given: each month
 * is its own cached request (clipped to the period's ends), so widening the period by a month
 * fetches that month and takes the rest from what is already here. One suspending query all
 * the same, so a page deferring it keeps its rows on screen while the new month arrives.
 * Without `months` (an open-ended period) it is one request, as `useEvents`.
 */
export function useEventsInPeriod(
  backend: Backend,
  query: EventsQuery,
  months: string[] | null,
  /** Not signed in: the published directory rather than the caller's list. */
  publicOnly = false,
) {
  const queryClient = useQueryClient();
  const params = eventsQueryParams(query);
  const whose = publicOnly ? "public" : "mine";
  return useSuspenseQuery({
    queryKey: ["events", backend, whose, months ? "months" : "whole", params],
    queryFn: async (): Promise<EventsPage> => {
      if (!months) return fetchEventsPage(backend, params, publicOnly);
      const parts = await Promise.all(
        months.map((month) => {
          const [year, mm] = month.split("-").map(Number);
          const first = `${month}-01`;
          const last = `${month}-${String(new Date(year, mm, 0).getDate()).padStart(2, "0")}`;
          const part = eventsQueryParams({
            ...query,
            all: true,
            from: query.from && query.from > first ? query.from : first,
            to: query.to && query.to < last ? query.to : last,
          });
          return queryClient.fetchQuery({
            queryKey: ["events", backend, whose, part],
            queryFn: () => fetchEventsPage(backend, part, publicOnly),
            // Fresh enough to reuse while the period is widened; invalidated like every list.
            staleTime: 60_000,
          });
        }),
      );
      return {
        items: parts.flatMap((part) => part.items),
        total: parts.reduce((sum, part) => sum + part.total, 0),
      };
    },
  });
}

export function useEvents(backend: Backend = "online", query: EventsQuery = {}) {
  const params = eventsQueryParams(query);
  return useSuspenseQuery({
    // The query is part of the key, so each page and each filter is its own cache entry
    // and going back to one is instant.
    queryKey: ["events", backend, params],
    queryFn: async () => {
      const { data } = await apis[backend].get<unknown>(EVENTS_PATH, { params });
      const page = asAPage(data);
      // Every list is also the answer to "where does each of these live", which is what
      // the routing in `api/client` needs and what saves it a request per event.
      for (const event of page.items) rememberEventPlacement(event.id, event.local_only);
      return page;
    },
  });
}

/**
 * How the list is narrowed and paged — mirrors `steel_event::api::ListEventsParams`.
 *
 * All of it is the *server's* job now. It used to be the interface's: the server sent
 * every event the caller could see and this file sliced twenty rows out of it, which cost
 * the whole deployment's events to render a screenful. The half that cannot come back here
 * is paging itself — the second page of "everything" is not the second page of "March", so
 * a filter applied after paging would page the wrong list.
 */
export interface EventsQuery {
  /** Free text over name and slug. */
  q?: string;
  visibility?: "public" | "private";
  /** Inclusive `YYYY-MM-DD` bounds on the day the race is run. */
  from?: string;
  to?: string;
  sort?: EventsSort;
  /** Organisation ids: events any of them holds a grant on. */
  orgs?: string[];
  /** Format ids (`multiday`). */
  formats?: string[];
  /**
   * Every match rather than a page — a calendar showing a stretch of dates. The server answers
   * up to its ceiling (`ListEventsParams::ALL_LIMIT`) and says the true `total`.
   */
  all?: boolean;
  /** 1-based, the way the address bar says it. */
  page?: number;
  perPage?: number;
  /** `false` leaves practice events out (`demo=false`); absent keeps them. */
  demo?: boolean;
  /** Only the races the caller has a part in: their own and their organisations'. */
  involved?: boolean;
}

/** The two questions a list of races gets asked — mirrors `event_index::EventSort`. */
export type EventsSort = "recent" | "date" | "date_asc";

/** One page of events and the length of the list — mirrors `steel_event::EventsPage`. */
export interface EventsPage {
  items: EventSummary[];
  total: number;
}

/**
 * The list answer, whichever shape it arrived in.
 *
 * Paging changed this route from a bare array to `{items, total}`, and the two ends of the
 * API are **not deployed together**: a desktop app updates itself on its own schedule and
 * an Android one is installed by hand, so the machine somebody is standing at can be a
 * release behind the cloud it is asking — or ahead of it, which is this direction. The
 * server answers the old shape to a caller that sends no parameters, which covers the other.
 *
 * Reading an array as a one-page answer is not a guess: it is what the old route promised,
 * the whole list, so `total` is its length and there is no second page. Anything else at all
 * reads as empty rather than throwing — an events list is the screen somebody reaches for a
 * race they are about to run, and a shape nobody predicted should cost them a row, not the
 * page.
 */
export function asAPage(data: unknown): EventsPage {
  if (Array.isArray(data)) return { items: data as EventSummary[], total: data.length };
  const page = data as Partial<EventsPage> | null;
  if (page && Array.isArray(page.items)) {
    return { items: page.items, total: page.total ?? page.items.length };
  }
  return { items: [], total: 0 };
}

/**
 * Events on one page unless the reader picks another size. A hundred, so the default view —
 * a month around today — is one page, as it is on the federation's list, which does not page.
 */
export const EVENTS_PER_PAGE = 100;

/**
 * The query string for one page. Empty values are left out rather than sent blank, so the
 * cache key for "no filter" is one key and not one per way of spelling it.
 */
export function eventsQueryParams(query: EventsQuery): Record<string, string | number> {
  const params: Record<string, string | number> = {};
  if (query.all) {
    params.all = "true";
  } else {
    const perPage = query.perPage ?? EVENTS_PER_PAGE;
    params.limit = perPage;
    const page = Math.max(1, query.page ?? 1);
    if (page > 1) params.offset = (page - 1) * perPage;
  }
  if (query.q) params.q = query.q;
  if (query.visibility) params.visibility = query.visibility;
  if (query.from) params.from = query.from;
  if (query.to) params.to = query.to;
  if (query.sort && query.sort !== "recent") params.sort = query.sort;
  if (query.orgs?.length) params.orgs = [...query.orgs].sort().join(",");
  if (query.formats?.length) params.formats = [...query.formats].sort().join(",");
  if (query.demo === false) params.demo = "false";
  if (query.involved) params.involved = "true";
  return params;
}

/**
 * One event, as the pages under `/events/$eventId` see it.
 *
 * A separate request rather than a lookup in the list: an event page reached by URL
 * should not have to load every event the caller can see first, and the server's 404
 * for "no role on it" is the answer the page needs to render.
 *
 * The key extends the list's, so the `["events", backend]` invalidation every mutation
 * already performs refreshes this too — a rename made on the settings page updates the
 * header above it without a second invalidation to remember.
 */
export function useEvent(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useSuspenseQuery({
    queryKey: ["events", backend, eventId],
    // Long enough for the answer put under the race's other name (below) to be found there
    // by the screens mounting in the same moment; a write or the sync still replaces it at once.
    staleTime: 5_000,
    queryFn: async () => {
      // Asked again while already open — the refresh clock, a write — is not opening it, and
      // the server records an opening as a write of its own.
      const refresh = queryClient.getQueryData(["events", backend, eventId]) !== undefined;
      const { data } = await apis[backend].get<EventSummary>(`${EVENTS_PATH}/${eventId}`, {
        params: refresh ? { refresh: true } : undefined,
      });
      rememberEventPlacement(data.id, data.local_only);
      // **One race, two names**: the address says its slug and the screens under it its id.
      // The answer is put under the other name too, so the second asker finds it there
      // instead of asking for the same race again.
      for (const name of [data.id, data.slug]) {
        if (name && name !== eventId && queryClient.getQueryData(["events", backend, name]) === undefined) {
          queryClient.setQueryData(["events", backend, name], data);
        }
      }
      return data;
    },
  });
}

/**
 * Fetches a cloud event onto **this machine**, so its screens can open it.
 *
 * The app's list shows races the machine holds and races only the cloud has — see
 * `api/machineEvents`. Opening one of the second kind used to be a 404: every event screen
 * reads the server that served the page, and that machine had never heard of it.
 *
 * Join is the documented way in (`steel_event::join`) and copies the event document and
 * nothing else; the sync loop brings the rest. It is *not* taking the race — that claims
 * the lease and is a decision somebody makes at the finish, with its own button.
 * Idempotent, so a second press on a race already here is harmless.
 *
 * **Joining is not the same as being able to open it**, and the fetch below is why. The
 * cloud decides whether to hand the document over; the machine then decides, separately
 * and from the document alone, whether this account has a role on it. Those two answers
 * differ for a **global administrator**: the cloud gives them every event because
 * administrators bypass per-event roles there, and the machine — which authorises against
 * the stored membership and its own configuration — gives them a 404 on anything they are
 * not actually a member of. Without this check that arrived as the event page's generic
 * "something went wrong", on a race the list had just offered.
 */
export function useJoinEvent() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (eventId: string) => {
      await apis.local.post(`${EVENTS_PATH}/${eventId}/join`);
      // Asked of the machine, as the page will ask a moment later. Better to find out
      // here, where there is somewhere to say it, than on a blank error page.
      await apis.local.get<EventSummary>(`${EVENTS_PATH}/${eventId}`);
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/**
 * Every event format the installed plugins advertise.
 *
 * Read before creating an event: the format is what gives an event its collections,
 * rules and screens, so it is chosen up front rather than added later.
 */
export function useEventSchemas(backend: Backend = "online") {
  return useSuspenseQuery({
    queryKey: ["event-schemas", backend],
    queryFn: async () => {
      const { data } = await apis[backend].get<EventSchemaOption[]>("/api/event-schemas");
      return data;
    },
  });
}

/**
 * The address to create a cloud event at, which inside the app is not the relative one.
 *
 * `apis.online` means "the host serving this page" (`API_BASE_URLS`), and inside steel_app
 * that host is the machine. Every route the app serves is answered there, which is right
 * everywhere except when the request is specifically *not* meant for this machine — and
 * creating an event with "Keep it on this machine" unticked is exactly that. A relative
 * POST put it in the machine's own database, the one place the person had just said not to
 * put it. It was not even wrong loudly: the event was created, it opened, and it was
 * simply not in the cloud, which nobody finds out until a colleague cannot see it.
 *
 * `api/machineEvents` already solved the reading half of this and this is the writing half,
 * asked the same way: `cloudBase()` returns the address `/api/version` reports, and `""` on
 * a deployment, where relative is the correct answer.
 *
 * Refusing when there is no address is the point of the check. `cloudBase()` answers `""`
 * both for "you are the cloud" and for "this machine has no cloud", and on a machine the
 * second one silently means the machine again.
 */
async function theCloudsAddress(): Promise<string> {
  const base = await cloudBase();
  if (base || !onAMachine()) return base;
  throw new Error("this machine has no deployment to create an event in");
}

/** Creates an event on a schema; the caller becomes its owner. */
export function useCreateEvent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      name,
      schema,
      organisationId,
      organisationIds = [],
      demo = false,
      localOnly = false,
      presetId = null,
      stages = [],
      sideCategories,
    }: {
      name: string;
      /** The rounds it starts with, as their documents; none is the preset's. */
      stages?: Record<string, unknown>[];
      /** The preset the settings were filled from, recorded on the event. */
      presetId?: string | null;
      schema: EventSchemaSelection | null;
      /** The organising club, so the chosen format can seat it on the new event. */
      organisationId?: string | null;
      /** Every club putting it on (`Event::organisers`); those the creator is in are seated. */
      organisationIds?: string[];
      /** Create it to practise on: invented data for everybody, and always private. */
      demo?: boolean;
      /**
       * Keep it on this machine: never synced, never in the directory.
       *
       * Only meaningful with `backend: "local"` — the cloud refuses it, because an event
       * created there that no machine will sync is one nobody can reach.
       */
      localOnly?: boolean;
      /** Whether a championship starts with the categories usually run beside it; not said, it does. */
      sideCategories?: boolean;
    }) => {
      const { data } = await apis[backend].post<EventSummary>(
        `${backend === "online" ? await theCloudsAddress() : ""}${EVENTS_PATH}`,
        {
          name,
          schema,
          organisation_id: organisationId || organisationIds[0] || null,
          organisation_ids: organisationIds,
          demo,
          local_only: localOnly,
          preset_id: presetId || null,
          stages,
          ...(sideCategories === undefined ? {} : { side_categories: sideCategories }),
        },
      );
      return data;
    },
    // The prefix, not `["events", backend]`. An event created in the cloud from inside the
    // app belongs in two lists — the cloud's, and the merged one the app's page builds
    // from both (`api/machineEvents`, keyed `["events", "cloud-direct"]`) — and naming one
    // backend refreshed neither of the others.
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/**
 * Sets where card reads land, and whether they land at all.
 *
 * One call for both, because they are one decision at the desk: closing the finish to move
 * from one round to the next is a single action, not two.
 */
export function useSetReadoutRouting(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      id,
      activeStage,
      acceptingReadouts,
    }: {
      id: string;
      activeStage: string | null;
      acceptingReadouts: boolean;
    }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/readouts_into`, {
        active_stage: activeStage,
        accepting_readouts: acceptingReadouts,
      });
      return data;
    },
    onSuccess: (event) => {
      queryClient.invalidateQueries({ queryKey: ["events", backend] });
      queryClient.invalidateQueries({ queryKey: ["events", backend, event.id] });
    },
  });
}

/** Renames an event. Requires manager or owner. */
export function useRenameEvent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, name }: { id: string; name: string }) => {
      const { data } = await apis[backend].patch<EventSummary>(`${EVENTS_PATH}/${id}`, { name });
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/** The places a race can link to — `steel_event::event::LINK_KINDS`, in the order shown. */
export const EVENT_LINK_KINDS = ["e_nevezes", "mtfsz_admin", "livelox"] as const;
export type EventLinkKind = (typeof EVENT_LINK_KINDS)[number];

/** Replaces an event's links; one left empty is removed. Requires manager. */
export function useSetEventLinks(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, links }: { id: string; links: Partial<Record<EventLinkKind, string>> }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/links`, { links });
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/** Names the clubs putting a race on (`PUT …/organisers`) — names only, not access. */
export function useSetEventOrganisers(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, organisers }: { id: string; organisers: string[] }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/organisers`, { organisers });
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/** What changing a setting would do to what the event holds — format-authored, translated by the client. */
export interface SettingConsequence {
  key: string;
  message: string;
  values?: Record<string, unknown>;
}

/** What saving the settings would store, and its consequences. */
export interface EventSettingsCheck {
  config: Record<string, unknown>;
  consequences: SettingConsequence[];
}

/** Asks what saving these settings would do, without saving. Requires manager. */
export function useCheckEventSettings(backend: Backend = "online") {
  return useMutation({
    mutationFn: async ({ id, config, rounds = {} }: {
      id: string;
      config: Record<string, string>;
      /** What rounds are to answer for themselves, by round id. */
      rounds?: Record<string, Record<string, unknown> | null>;
    }) => {
      const { data } = await apis[backend].post<EventSettingsCheck>(
        `${EVENTS_PATH}/${id}/settings/check`,
        { config, rounds },
      );
      return data;
    },
  });
}

/**
 * Saves the event's settings. Refused (409) while there are consequences and `confirmed` is
 * not set. Every view reads them, so everything is refetched.
 */
export function useSaveEventSettings(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      id,
      config,
      confirmed,
      presetId,
      rounds = {},
    }: {
      id: string;
      config: Record<string, string>;
      confirmed: boolean;
      rounds?: Record<string, Record<string, unknown>>;
      /** A new base, when it changed. */
      presetId?: string;
    }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/settings`, {
        config,
        confirmed,
        preset_id: presetId,
        rounds,
      });
      return data;
    },
    onSuccess: (_, { id }) =>
      Promise.all([
        invalidateEventLists(queryClient),
        invalidateEventData(queryClient, id),
        // Settings decide which screens the event has and which columns its grids show.
        queryClient.invalidateQueries({ queryKey: ["event-plugins"] }),
      ]),
  });
}

/** Sets the competition's own slip, or (`null`) puts it on the format's template. Manager. */
export function useSetEventPrintTemplate(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, template }: { id: string; template: { html: string; doc?: unknown } | null }) => {
      const path = `${EVENTS_PATH}/${id}/print-template`;
      // None is the format's slip: a delete, since an empty body is not JSON.
      const { data } =
        template === null
          ? await apis[backend].delete<EventSummary>(path)
          : await apis[backend].put<EventSummary>(path, template);
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/**
 * Sets the cards the invented station hands round — on the event, so every device and
 * everybody rehearsing it draws from one list. Shown at once; put back if the server refuses.
 * Timekeeper.
 */
export function useSetDemoCards(eventId: string, backend: Backend = "online") {
  const queryClient = useQueryClient();
  const key = ["events", backend, eventId];
  return useMutation({
    mutationFn: async (cards: string[]) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${eventId}/demo-cards`, cards);
      return data;
    },
    onMutate: (cards) => {
      const before = queryClient.getQueryData<EventSummary>(key);
      if (before) queryClient.setQueryData<EventSummary>(key, { ...before, demo_cards: cards });
      return { before };
    },
    onError: (_error, _cards, context) => {
      if (context?.before) queryClient.setQueryData(key, context.before);
    },
    onSuccess: (data) => queryClient.setQueryData(key, data),
  });
}

/** A deleted race in the bin, as its owners see it (`steel_event::bin::BinnedSummary`). */
export interface BinnedRace {
  id: string;
  name: string;
  slug: string;
  deleted_at: string;
  deleted_by: string;
  /** When it is deleted for good. */
  purge_at: string;
}

/** The races in the bin the caller may restore: their own, or every one for an administrator. */
export function useBin() {
  return useQuery({
    queryKey: ["event-bin"],
    queryFn: async () => (await apis.online.get<BinnedRace[]>(`${EVENTS_PATH}/bin`)).data,
  });
}

/** Takes a race out of the bin, its data with it. */
export function useRestoreFromBin() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => (await apis.online.post<EventSummary>(`${EVENTS_PATH}/bin/${id}/restore`)).data,
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["event-bin"] });
      invalidateEventLists(queryClient);
    },
  });
}

/** Deletes a race in the bin for good, now rather than when its ninety days are up. */
export function usePurgeFromBin() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      await apis.online.delete(`${EVENTS_PATH}/bin/${id}`);
    },
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["event-bin"] }),
  });
}

/** Brings an archived race back into the live database (`archive::ensure_live`). */
export function useBringBack(eventId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      const { data } = await apis.online.post<EventSummary>(`${EVENTS_PATH}/${eventId}/archive/return`);
      return data;
    },
    onSuccess: (data) => {
      queryClient.setQueryData(["events", "online", eventId], data);
      invalidateEventLists(queryClient);
      invalidateEventData(queryClient, eventId);
    },
  });
}

/** Makes an event a demo, or a demo a real race. Requires owner. */
export function useSetEventDemo(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, demo }: { id: string; demo: boolean }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/demo`, { demo });
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/** Mirrors `steel_event::demo_expiry::DemoExpiry`. */
export interface DemoExpiry {
  demo: boolean;
  /** When the demo deletes itself; absent when it never will. */
  deletes_at?: string;
  forever: boolean;
  lifetime_days: number;
}

/**
 * When a demo deletes itself (`steel_event::demo_expiry`) — answered by the deployment, where
 * the cleanup runs; a machine's own server has no such route, and the query then fails quietly.
 */
export function useDemoExpiry(eventId: string, enabled: boolean) {
  return useQuery({
    queryKey: ["demo-expiry", eventId],
    queryFn: async () => (await apis.online.get<DemoExpiry>(`${EVENTS_PATH}/${eventId}/demo-expiry`)).data,
    enabled,
    retry: false,
  });
}

/** Keep a demo for ever (or not), or at least `extend_days` from now. Managers. */
export function useChangeDemoExpiry(eventId: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (change: { forever?: boolean; extend_days?: number }) =>
      (await apis.online.put<DemoExpiry>(`${EVENTS_PATH}/${eventId}/demo-expiry`, change)).data,
    onSuccess: (answer) => queryClient.setQueryData(["demo-expiry", eventId], answer),
  });
}

/** Deletes an event. Requires owner. */
export function useDeleteEvent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      await apis[backend].delete(`${EVENTS_PATH}/${id}`);
    },
    onSuccess: () => {
      invalidateEventLists(queryClient);
      void queryClient.invalidateQueries({ queryKey: ["event-bin"] });
    },
  });
}

/**
 * Deletes a race from wherever it actually lives, rather than from whichever server
 * happens to have served the page.
 *
 * [`useDeleteEvent`] asks one backend and is right on every screen that is already inside
 * an event — that page was opened from a server, so the copy it is showing is that
 * server's. The events *list* is the one place the two can differ: inside steel_app it
 * merges the machine's races with the cloud's, and a relative `DELETE` there goes to the
 * app's own database — which, for a race that only exists in the cloud, does not have it.
 * The row would report a 404 for a race the list is drawing.
 *
 * So the caller says which of the two the row is, and this asks that one. Only a race the
 * merge classified as `local` — not in the cloud at all — is the machine's to delete;
 * everything else is the cloud's, including a race this machine is currently mastering.
 * That last one is deliberately *sent* rather than hidden: the deployment refuses to
 * delete a mastered race (`master_http::require_writable`), and a refusal that names the
 * reason is better than a menu item that quietly is not there.
 */
export function useDeleteEventWhereItLives() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, machineOnly }: { id: string; machineOnly?: boolean }) => {
      if (machineOnly) {
        await apis.local.delete(`${EVENTS_PATH}/${id}`);
        return;
      }
      // Empty on steel_online, where it resolves to this origin — the cloud is the host.
      const base = await cloudBase();
      await apis.online.delete(`${base}${EVENTS_PATH}/${id}`);
    },
    // Both halves of the merged list, and the cloud-direct query behind it. Narrowing this
    // to one backend would leave the deleted race on screen in the app until something
    // else happened to refetch.
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/**
 * Copies a whole race into a new **demo** event owned by the caller — to practise a re-import
 * or a redraw on without going near the race. Manager and above, on the server the race lives
 * on, as for deleting. Mirrors `steel_event::export_http::duplicate_event`.
 */
export function useDuplicateEvent() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, name, machineOnly }: { id: string; name: string; machineOnly?: boolean }) => {
      const path = `${EVENTS_PATH}/${id}/duplicate`;
      if (machineOnly) return (await apis.local.post<{ id: string; slug: string; name: string }>(path, { name })).data;
      const base = await cloudBase();
      return (await apis.online.post<{ id: string; slug: string; name: string }>(`${base}${path}`, { name })).data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/** Grants or changes a member's role. Requires owner. */
export function useSetMember(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, uid, role }: { id: string; uid: string; role: Role }) => {
      const { data } = await apis[backend].put<EventSummary>(
        `${EVENTS_PATH}/${id}/members/${encodeURIComponent(uid)}`,
        { role },
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["events", backend] }),
  });
}

/** Revokes a member's role. Requires owner. */
export function useRemoveMember(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, uid }: { id: string; uid: string }) => {
      const { data } = await apis[backend].delete<EventSummary>(
        `${EVENTS_PATH}/${id}/members/${encodeURIComponent(uid)}`,
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["events", backend] }),
  });
}

/**
 * Somebody invited by email who has not claimed it — mirrors
 * `steel_event::EventInvitation`.
 */
export interface EventInvitation {
  email: string;
  role: Role;
  invited_by: string;
  created_at: string;
}

/** What the server says about an invitation it has just recorded. */
export interface InvitationCreated {
  event: EventSummary;
  /** The name steel has for that address, when it has seen it. */
  existing_user?: string | null;
  account_exists: boolean;
  email_verified: boolean;
}

/**
 * Invites an address to this event. Requires owner.
 *
 * Membership is keyed by uid and a uid does not exist until its owner has signed in once,
 * so this is the only way to give access to somebody who has not used steel yet. The
 * invitation waits in the event until a verified address claims it — this afternoon, or
 * next week when they finally make an account.
 */
export function useInviteToEvent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, email, role }: { id: string; email: string; role: Role }) => {
      const { data } = await apis[backend].post<InvitationCreated>(
        `${EVENTS_PATH}/${id}/invitations`,
        { email, role },
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["events", backend] }),
  });
}

/** Withdraws a pending invitation. Requires owner. */
export function useRevokeEventInvitation(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, email }: { id: string; email: string }) => {
      const { data } = await apis[backend].delete<EventSummary>(
        `${EVENTS_PATH}/${id}/invitations/${encodeURIComponent(email)}`,
      );
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["events", backend] }),
  });
}

/** Grants an event role to an organisation role. Requires owner. */
export function useSetOrgGrant(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      id,
      orgId,
      minOrgRole,
      eventRole,
    }: {
      id: string;
      orgId: string;
      minOrgRole: string;
      eventRole: Role;
    }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/org_grants`, {
        org_id: orgId,
        min_org_role: minOrgRole,
        event_role: eventRole,
      });
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["events", backend] }),
  });
}

/** Withdraws an organisation's grant. Requires owner. */
export function useRemoveOrgGrant(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, orgId }: { id: string; orgId: string }) => {
      const { data } = await apis[backend].delete<EventSummary>(`${EVENTS_PATH}/${id}/org_grants`, {
        data: { org_id: orgId },
      });
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["events", backend] }),
  });
}

/** Makes an event public or private. Requires owner. */
export function useSetEventVisibility(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, visibility }: { id: string; visibility: "private" | "public" }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/visibility`, {
        visibility,
      });
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

/** Puts a public event's results behind a password, changes it, or (null) takes it away. Owners. */
export function useSetEventPassword(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ id, passwords }: { id: string; passwords: string[] }) => {
      const { data } = await apis[backend].put<EventSummary>(`${EVENTS_PATH}/${id}/public_password`, { passwords });
      return data;
    },
    onSuccess: () => invalidateEventLists(queryClient),
  });
}

// ---- the backup a race day ends with ----------------------------------------

/** What an import did — mirrors `steel_event::Imported`. */
export interface Imported {
  id: string;
  slug: string;
  name: string;
  documents: number;
  readouts: number;
  /** Documents the file holds that were already here and were left alone. */
  kept: number;
  /** Whether this went into an event that was already on this machine. */
  merged: boolean;
  /** Entries of the change log the file carried that were put back. */
  history?: number;
  plugins: EnsureReport;
}

/**
 * Takes the whole event as one file and puts it in the browser's downloads.
 *
 * A mutation rather than a query: it is something a person does, once, on purpose — not
 * state a page reads and caches. The file is fetched as text and handed to the browser
 * from memory, because the request needs the caller's bearer token and a plain `<a href>`
 * carries no headers.
 */
export function useExportEvent(backend: Backend = "online") {
  return useMutation({
    mutationFn: async (event: { id: string; slug: string; history?: boolean }) => {
      const response = await apis[backend].get(`${EVENTS_PATH}/${event.id}/export`, {
        // With the change log as well, when asked: `steel_event::export_http::history_of`.
        params: event.history ? { history: true } : undefined,
        // Kept as text: parsing a race's file into JS objects only to serialise it again
        // doubles the peak memory of the one operation whose whole point is a big file.
        responseType: "text",
        transformResponse: [(body: string) => body],
      });
      const stamp = new Date().toISOString().slice(0, 10);
      // The server names the file in its Content-Disposition, which is unreachable from
      // here on a cross-origin response. Same shape, so a file saved from the app and one
      // saved from the cloud are named alike.
      const filename = `${event.slug}-${stamp}${event.history ? "-history" : ""}.steel.json`;
      const url = URL.createObjectURL(
        new Blob([response.data as string], { type: "application/json" }),
      );
      try {
        const link = document.createElement("a");
        link.href = url;
        link.download = filename;
        link.click();
      } finally {
        // Freed on the next tick rather than immediately: revoking while the click is
        // still being handled cancels the save in Safari.
        setTimeout(() => URL.revokeObjectURL(url), 0);
      }
      return { filename, bytes: (response.data as string).length };
    },
  });
}

/**
 * Reads a backup back in, as a new event owned by whoever imported it.
 *
 * Never over an existing one: the server refuses with 409 when the event is already on
 * this machine, and that refusal is the point rather than an inconvenience — see
 * `steel_event::export_http`.
 */
export function useImportEvent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({
      file,
      mode = "new",
    }: {
      file: unknown;
      /** `merge` puts back what is missing from an event already here; see the server. */
      mode?: "new" | "merge" | "merge_overwriting";
    }) => {
      const { data } = await apis[backend].post<Imported>(`${EVENTS_PATH}/${IMPORT_SUFFIX}`, file, {
        params: { mode },
      });
      return data;
    },
    onSuccess: (imported) => {
      invalidateEventLists(queryClient);
      // A merge wrote documents into an event this page may be showing.
      if (imported.merged) invalidateEventData(queryClient, imported.id);
    },
  });
}

/** What a restore did — mirrors `steel_event::Restored`. */
export interface Restored {
  /** The operation it was recorded as: reverting it undoes the restore. */
  operation: string;
  written: number;
  deleted: number;
  unchanged: number;
  readouts_written: number;
  readouts_deleted: number;
  settings_changed: boolean;
  /** Collections the file lacks, left as they were. */
  untouched: string[];
  /** Entries of the change log the file carried that this event did not have. */
  history?: number;
}

/**
 * Puts an event back to a backup of itself, over what is there: afterwards it holds exactly
 * what the file holds. The server refuses a file of another event, or of an event since moved
 * to another format — see `steel_event::restore`.
 */
export function useRestoreEvent(backend: Backend = "online") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ eventId, file }: { eventId: string; file: unknown }) => {
      const { data } = await apis[backend].post<Restored>(`${EVENTS_PATH}/${eventId}/restore`, file, {
        headers: { "X-Steel-Command": "event.restore" },
      });
      return data;
    },
    onSuccess: (_restored, { eventId }) => {
      invalidateEventLists(queryClient);
      invalidateEventData(queryClient, eventId);
    },
  });
}

/** Mirrors `steel_event::IMPORT_SUFFIX`. */
const IMPORT_SUFFIX = "import";

/** What a backup file says it is, before anything is sent to the server. */
export interface BackupFile {
  format?: string;
  version?: number;
  event?: { id?: string; name?: string; slug?: string };
  plugins?: Record<string, Record<string, unknown[]>>;
  readouts?: unknown[];
  exported_at?: string;
  steel_version?: string;
}

/**
 * Reads a chosen file and checks it looks like one of ours.
 *
 * Done in the browser so the confirmation can name the race the person is about to bring
 * in — "import Kupa?" rather than "import the file?" — and so a mistaken pick fails
 * before a hundred megabytes are uploaded. The server checks all of this again; this is
 * for the sentence in the dialog, not for safety.
 */
export async function readBackupFile(file: File): Promise<BackupFile> {
  const text = await file.text();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error("notJson");
  }
  const backup = parsed as BackupFile;
  if (!backup || backup.format !== "steel.event") {
    throw new Error("notASteelFile");
  }
  return backup;
}

// ---- copies this machine keeps ----------------------------------------------

/** One backup on a venue machine's own disk — mirrors `steel_event::BackupFile`. */
export interface MachineBackup {
  name: string;
  /** Where it is on that machine, so somebody can be told where to look. */
  path: string;
  size_bytes: number;
  taken_at: string;
  /** Whether the machine took it on a timer, or somebody pressed the button. */
  automatic: boolean;
}

/**
 * The copies a venue machine holds of this event.
 *
 * Only a steel_app answers this — the cloud does not keep race files on its disk — so it
 * is asked of the `local` backend and an empty list is the honest answer everywhere else.
 */
export function useBackups(eventId: string, enabled: boolean, backend: Backend = "local") {
  return useQuery({
    queryKey: ["event-backups", backend, eventId],
    enabled,
    queryFn: async () => {
      const { data } = await apis[backend].get<MachineBackup[]>(
        `${EVENTS_PATH}/${eventId}/backups`,
      );
      return Array.isArray(data) ? data : [];
    },
  });
}

/** Takes one now, rather than waiting for the timer. */
export function useTakeBackup(backend: Backend = "local") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (eventId: string) => {
      const { data } = await apis[backend].post<MachineBackup>(`${EVENTS_PATH}/${eventId}/backups`);
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["event-backups", backend] }),
  });
}

/** Downloads one off that machine, through the browser. */
export function useDownloadBackup(backend: Backend = "local") {
  return useMutation({
    mutationFn: async ({ eventId, name }: { eventId: string; name: string }) => {
      const response = await apis[backend].get(`${EVENTS_PATH}/${eventId}/backups/${name}`, {
        responseType: "text",
        transformResponse: [(body: string) => body],
      });
      const url = URL.createObjectURL(
        new Blob([response.data as string], { type: "application/json" }),
      );
      try {
        const link = document.createElement("a");
        link.href = url;
        link.download = name;
        link.click();
      } finally {
        setTimeout(() => URL.revokeObjectURL(url), 0);
      }
      return name;
    },
  });
}

/** What a venue machine says about its own storage — mirrors `steel_event::StorageHealth`. */
export interface StorageHealth {
  writable: boolean;
  error?: string | null;
  free_bytes?: number | null;
  low_space: boolean;
  backup_dirs: string[];
  last_backup_at?: string | null;
  backups: number;
}

/**
 * Whether the machine serving this page can still write to its disk.
 *
 * Asked of the machine itself, and only when a machine served the page: the question is
 * about a laptop's disk, and the cloud's answer would be about a container nobody at the
 * venue can do anything about. Polled slowly — a filling disk fills over hours — and the
 * answer is a *probe*, so it costs one small write each time.
 */
export function useStorageHealth(enabled: boolean, backend: Backend = "local") {
  return useQuery({
    queryKey: ["storage-health", backend],
    enabled,
    refetchInterval: 5 * 60 * 1000,
    queryFn: async () => {
      const { data } = await apis[backend].get<StorageHealth>("/api/storage");
      return data;
    },
  });
}
