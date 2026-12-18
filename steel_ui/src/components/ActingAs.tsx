import { useQuery } from "@tanstack/react-query";
import { FormattedMessage } from "react-intl";

import { ORGS_PATH, onCloud, type OrgRole, type OrgSummary, type PublicOrgSummary, PUBLIC_ORGS_PATH } from "@/api/orgs";
import { OrgRoleName } from "@/components/orgs";
import { ADMINISTRATOR } from "@/lib/actingOrg";

/**
 * "· Dornyay SE (staff)" — the organisation somebody acted as, and their role in it, beside
 * their name in a race's history (`docs/ACTING_AS.md`). Named from the reader's own and the
 * public organisations; a private club the reader is not in is shown by its role alone.
 */
export function ActingAs({ orgId, role }: { orgId?: string | null; role?: OrgRole | null }) {
  const mine = useQuery({
    queryKey: ["orgs"] as const,
    queryFn: async () => (await (await onCloud()).get<OrgSummary[]>(ORGS_PATH)).data,
    enabled: Boolean(orgId),
  });
  const known = useQuery({
    queryKey: ["public-orgs"] as const,
    queryFn: async () => (await (await onCloud()).get<PublicOrgSummary[]>(PUBLIC_ORGS_PATH)).data,
    enabled: Boolean(orgId),
  });
  if (!orgId) return null;
  if (orgId === ADMINISTRATOR) {
    return (
      <span className="text-sm text-muted-foreground">
        {"· "}
        <FormattedMessage
          defaultMessage="Administrator"
          description="Account button: the person acts as the deployment's administrator"
        />
      </span>
    );
  }
  const org = mine.data?.find((o) => o.id === orgId) ?? known.data?.find((o) => o.id === orgId);
  const name = org ? org.short_name || org.name : null;
  return (
    <span className="text-sm text-muted-foreground" title={org?.name}>
      {"· "}
      {name ?? null}
      {role ? (
        <>
          {name ? " (" : "("}
          <OrgRoleName role={role} />
          {")"}
        </>
      ) : null}
    </span>
  );
}
