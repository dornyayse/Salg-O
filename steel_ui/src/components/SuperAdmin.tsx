import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";
import { CrownIcon } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

/**
 * **What only a deployment administrator can do**, outside the administration pages: an
 * organisation or a race they are not a member of, a person added without an invitation.
 * Marked in red — the way a demo is marked in purple — so acting with that power is never
 * mistaken for acting as one of the people there.
 */
export function SuperAdminBadge({ show = true, className }: { show?: boolean; className?: string }) {
  if (!show) return null;
  return (
    <Badge variant="superadmin" className={className}>
      <CrownIcon aria-hidden />
      <FormattedMessage defaultMessage="Super admin" description="Badge marking what the user can do only as a deployment administrator" />
    </Badge>
  );
}

/** A red frame round controls that only an administrator has, with the badge on its edge. */
export function SuperAdminZone({ children, active = true, className }: { children: ReactNode; active?: boolean; className?: string }) {
  if (!active) return <>{children}</>;
  return (
    <div className={cn("relative rounded-lg border-2 border-dashed border-superadmin p-3 pt-5", className)}>
      <SuperAdminBadge className="absolute -top-3 left-3" />
      {children}
    </div>
  );
}
