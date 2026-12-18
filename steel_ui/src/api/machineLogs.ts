import { useQuery, useSuspenseQuery } from "@tanstack/react-query";

import { apis } from "@/api/client";

/** Mirrors `steel_event::machine_logs::MachineLogSummary`. */
export interface MachineLogSummary {
  instance_id: string;
  instance_name: string;
  version: string;
  platform: string;
  uid: string;
  last_upload: string;
  /** Day (`YYYY-MM-DD`, UTC) → bytes. */
  days: Record<string, number>;
}

const PATH = "/api/super-admin/machine-logs";

/** Every machine that has sent its log (administrators). */
export function useMachineLogs() {
  return useSuspenseQuery({
    queryKey: ["machine-logs"],
    queryFn: async () => (await apis.online.get<MachineLogSummary[]>(PATH)).data,
  });
}

/** One machine's log for one day, as text. */
export function useMachineLogDay(machine: string, day: string | null) {
  return useQuery({
    queryKey: ["machine-log", machine, day],
    enabled: Boolean(day),
    queryFn: async () =>
      (await apis.online.get<string>(`${PATH}/${encodeURIComponent(machine)}/${day}`, { responseType: "text", transformResponse: (r) => r }))
        .data,
  });
}
