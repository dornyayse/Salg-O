import { useQuery } from "@tanstack/react-query";

import { apis } from "./client";

/** `steel_event::monitoring`'s path. */
const MONITORING_PATH = "/api/super-admin/monitoring";

export type MonitoringRange = "hour" | "day" | "week" | "month";

/** One metric's points, for one copy of the app when `copy` is set. */
export interface MetricSeries {
  metric: string;
  unit: string;
  copy: string | null;
  points: [string, number | null][];
}

export interface RunningCopy {
  name: string;
  revision: string;
  created: string;
  state: string;
  restarts: number;
  ready: boolean;
  /** Its latest minute: CPU and memory as percentages of its limit, and in cores and bytes. */
  now: Partial<Record<"CpuPercentage" | "MemoryPercentage" | "UsageNanoCores" | "WorkingSetBytes", number | null>> | null;
}

/** What `GET /api/super-admin/monitoring` answers. */
export interface Monitoring {
  configured: boolean;
  /** Set when this server asked another deployment — the test system asking production. */
  relayed_from?: string;
  /** That deployment would not say: the caller is not its administrator, or it is older than this. */
  refused?: boolean;
  range?: MonitoringRange;
  generated_at?: string;
  problems?: string[];
  redis?: { name: string; sku: string; high_availability: string; series: MetricSeries[] } | null;
  app?: {
    name: string;
    cpu: number;
    memory: string;
    min_replicas: number;
    max_replicas: number;
    revision: string;
    copies: RunningCopy[];
    series: MetricSeries[];
    by_copy: MetricSeries[];
  } | null;
}

/** The deployment's Redis and container app, asked again every minute while the page is open. */
export function useMonitoring(range: MonitoringRange) {
  return useQuery({
    queryKey: ["super-admin", "monitoring", range],
    queryFn: async () => (await apis.online.get<Monitoring>(MONITORING_PATH, { params: { range } })).data,
    refetchInterval: 60_000,
  });
}
