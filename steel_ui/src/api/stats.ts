/**
 * Usage and load, for the administrators' statistics pages. Mirrors `steel_event::api`'s
 * `GlobalStats` / `EventStats`; what is counted and how is in `docs/STATISTICS.md`.
 */
import { keepPreviousData, useQuery } from "@tanstack/react-query";

import { apis } from "./client";
import type { Visibility } from "./orgs";

export const SUPER_ADMIN_STATS_PATH = "/api/super-admin/stats";
/** An event's statistics for its own managers and owners — `EVENT_STATS_PATH`. */
export const eventStatsPath = (id: string) => `/api/events/${encodeURIComponent(id)}/stats`;
export const superAdminEventStatsPath = (id: string) =>
  `/api/super-admin/events/${encodeURIComponent(id)}/stats`;

/** How far back a page can look; the server keeps thirty days. */
export const STATS_WINDOWS = [1, 7, 30] as const;
export type StatsWindow = (typeof STATS_WINDOWS)[number];

export interface StatsHour {
  /** `2026-10-14T13`, UTC. */
  hour: string;
  requests: number;
  writes: number;
  card_reads: number;
  client_errors: number;
  server_errors: number;
  users: number;
  latency_ms_avg: number | null;
  latency_ms_p95: number | null;
}

export interface StatsTotals {
  requests: number;
  writes: number;
  card_reads: number;
  client_errors: number;
  server_errors: number;
  users: number;
  latency_ms_avg: number | null;
  latency_ms_p50: number | null;
  latency_ms_p95: number | null;
  latency_ms_p99: number | null;
}

export interface StatsTally {
  name: string;
  count: number;
  errors: number;
  ms_avg: number;
  ms_max: number;
  ms_sum: number;
  documents_avg: number;
  /** Per request, on average: storage calls and the time in them, body sizes. Missing before 0.8.86. */
  storage_calls_avg?: number;
  storage_ms_avg?: number;
  bytes_in_avg?: number;
  bytes_out_avg?: number;
  /** Time long polls spent waiting on purpose — not in `ms_sum`. */
  waited_ms_sum?: number;
  /** A route's calls by what was asked for (`collection=competitors`); absent when none. */
  variants?: StatsTally[];
}

/** One timing the browsers measured (`lib/perf.ts`); quantiles are upper bounds. */
export interface StatsClientMetric {
  name: string;
  count: number;
  ms_avg: number;
  ms_p75: number | null;
  ms_p95: number | null;
  ms_max: number;
}

export interface StatsUser {
  uid: string;
  name: string | null;
  email: string | null;
  hours: number;
}

export interface StatsReport {
  since: string;
  hours: StatsHour[];
  totals: StatsTotals;
  routes: StatsTally[];
  formats: StatsTally[];
  /** Missing from a server older than 0.6.5. */
  client?: StatsClientMetric[];
  /** How long the race took between the cloud and its machine. Missing before 0.8.85. */
  sync?: StatsClientMetric[];
  /** Quantities that are not times — `stats::measure`. Missing before 0.8.86. */
  measures?: StatsMeasure[];
  /** Work no request waited for. Missing before 0.8.86. */
  background?: StatsTally[];
  /** What the machines running races counted and sent up; absent when none has. */
  machine?: StatsReport;
  /** Writes by command, and station cards by outcome. Missing before 0.6.22. */
  commands?: StatsUsage[];
  /** Controls pressed, `"{screen} · {dialog} › {name}"`. Missing before 0.6.22. */
  presses?: StatsUsage[];
  /** Screens opened. Missing before 0.6.22. */
  screens?: StatsUsage[];
  users: StatsUser[];
}

/** How often one thing was done, how often it failed, and by how many people. */
export interface StatsUsage {
  name: string;
  count: number;
  failed: number;
  users: number;
}

export interface StatsEventRow {
  id: string;
  name: string;
  requests: number;
  writes: number;
  card_reads: number;
  users: number;
  server_errors: number;
  ms_sum: number;
}

export interface DeploymentSnapshot {
  events: number;
  public_events: number;
  demo_events: number;
  organisations: number;
  users_known: number;
  active_day: number;
  active_week: number;
  active_month: number;
  by_format: Record<string, number>;
}

export interface GlobalStats {
  snapshot: DeploymentSnapshot;
  report: StatsReport;
  events: StatsEventRow[];
}

export interface DailyChanges {
  /** `2026-10-14`, UTC. */
  day: string;
  /** `event`, `readouts`, or a collection's name. */
  source: string;
  changes: number;
}

export interface EventSnapshot {
  id: string;
  name: string;
  slug: string;
  format: string | null;
  schema: string | null;
  demo: boolean;
  visibility: Visibility;
  members: number;
  collections: { collection: string; documents: number }[];
  card_reads: number;
  last_touched: string | null;
}

export interface EventStats {
  snapshot: EventSnapshot;
  report: StatsReport;
  history: DailyChanges[];
}

/**
 * Not suspending: switching the window keeps the old charts up, dimmed, until the new ones
 * arrive. A minute between refreshes because the server writes its counts every thirty
 * seconds and an hour is the smallest thing drawn.
 */
export function useGlobalStats(days: StatsWindow) {
  return useQuery({
    queryKey: ["admin-stats", "global", days],
    queryFn: async () =>
      (await apis.online.get<GlobalStats>(SUPER_ADMIN_STATS_PATH, { params: { days } })).data,
    placeholderData: keepPreviousData,
    refetchInterval: 60_000,
  });
}

/**
 * One event's statistics: through the administrators' route, or — `own` — the event's own,
 * which its managers and owners may read.
 */
export function useEventStats(eventId: string, days: StatsWindow, own = false) {
  return useQuery({
    queryKey: ["admin-stats", own ? "own" : "event", eventId, days],
    enabled: Boolean(eventId),
    queryFn: async () =>
      (
        await apis.online.get<EventStats>(
          own ? eventStatsPath(eventId) : superAdminEventStatsPath(eventId),
          { params: { days } },
        )
      ).data,
    placeholderData: keepPreviousData,
    refetchInterval: 60_000,
  });
}

/** `?days=` as a window the server offers, or the default week. */
export function statsWindowFrom(search: Record<string, unknown>): { days?: StatsWindow } {
  const days = Number(search.days);
  return (STATS_WINDOWS as readonly number[]).includes(days) && days !== 7
    ? { days: days as StatsWindow }
    : {};
}

/** A quantity over the window — `steel_event::api::StatsMeasure`. */
export interface StatsMeasure {
  name: string;
  count: number;
  sum: number;
  avg: number;
  max: number;
}
