import { useQuery } from "@tanstack/react-query";

import { ORGS_PATH, onCloud, type OrgRole } from "@/api/orgs";

/** Mirrors `steel_event::org_activity::ActivityLine`. */
export interface ActivityLine {
  at: string;
  uid: string;
  role?: OrgRole | null;
  /** `race` or `organisation`. */
  kind: string;
  action: string;
  event_id?: string | null;
  event_name?: string | null;
  detail?: unknown;
}

/** What was done in an organisation's name, newest first (its admins). */
export function useOrgActivity(orgId: string) {
  return useQuery({
    queryKey: ["org-activity", orgId],
    queryFn: async () =>
      (await (await onCloud()).get<ActivityLine[]>(`${ORGS_PATH}/${encodeURIComponent(orgId)}/activity`, { limit: 200 })).data,
  });
}
