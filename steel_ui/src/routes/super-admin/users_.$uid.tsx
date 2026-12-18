import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { useSuspenseQuery } from "@tanstack/react-query";
import { ArrowLeftIcon, EyeIcon, KeyRoundIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { apis } from "@/api/client";
import type { Role } from "@/api/events";
import type { OrgRole } from "@/api/orgs";
import { SUPER_ADMIN_USERS_PATH } from "@/api/superAdmin";
import { Boundary } from "@/components/Boundary";
import { DemoBadge, RoleBadge, RoleName, VisibilityBadge } from "@/components/EventRoles";
import { OrgRoleBadge, OrgRoleName } from "@/components/orgs";
import { Badge } from "@/components/ui/badge";
import { usePageTitle } from "@/lib/windowTitle";

/** Mirrors `steel_event::super_admin_http::view_as`. */
interface UserView {
  user: { uid: string; email: string | null; name: string | null };
  organisations: { id: string; name: string; slug: string; role: OrgRole }[];
  events: {
    id: string;
    name: string;
    slug: string;
    role: Role | null;
    locked: boolean;
    visibility: "public" | "private";
    demo: boolean;
    date?: string | null;
    via: (
      | { kind: "member"; role: Role }
      | { kind: "organisation"; organisation: string; org_role: OrgRole; role: Role }
      | { kind: "public"; role: Role }
    )[];
  }[];
}

export const Route = createFileRoute("/super-admin/users_/$uid")({
  component: UserViewPage,
});

/**
 * **What one person sees**: their organisations, and every race they can open with their role
 * on it and why — worked out by the server's own access rules, asked as them. Read-only:
 * nothing here acts as them.
 */
function UserViewPage() {
  return (
    <div className="grid gap-4">
      <Link to="/super-admin/users" className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground">
        <ArrowLeftIcon className="size-4" />
        <FormattedMessage defaultMessage="All users" description="Back link from a user's view to the user list" />
      </Link>
      <Boundary>
        <UserViewBody />
      </Boundary>
    </div>
  );
}

function UserViewBody() {
  const { uid } = useParams({ from: "/super-admin/users_/$uid" });
  const intl = useIntl();
  const view = useSuspenseQuery({
    queryKey: ["admin-user-view", uid],
    queryFn: async () => (await apis.online.get<UserView>(`${SUPER_ADMIN_USERS_PATH}/${encodeURIComponent(uid)}/view`)).data,
  }).data;
  const who = view.user.name || view.user.email || view.user.uid;
  usePageTitle([who]);
  const why = (via: UserView["events"][number]["via"][number]) => {
    switch (via.kind) {
      case "member":
        return intl.formatMessage({ defaultMessage: "member", description: "View-as: role held directly on the race" });
      case "organisation":
        return intl.formatMessage(
          { defaultMessage: "through {organisation}", description: "View-as: role from an organisation's grant" },
          { organisation: via.organisation },
        );
      case "public":
        return intl.formatMessage({ defaultMessage: "public", description: "View-as: readable because the race is public" });
    }
  };
  return (
    <div className="grid gap-6">
      <div>
        <h2 className="flex items-center gap-2 text-xl font-semibold">
          <EyeIcon className="size-5 text-muted-foreground" aria-hidden />
          <FormattedMessage defaultMessage="As {who} sees it" description="Heading of the view-as page" values={{ who }} />
        </h2>
        <p className="text-sm text-muted-foreground">
          {view.user.email ? `${view.user.email} · ` : ""}
          <span className="font-mono text-xs">{view.user.uid}</span>
        </p>
        <p className="mt-1 text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Worked out by the same rules as their own requests. Read-only: nothing here acts as them."
            description="Under the view-as heading"
          />
        </p>
      </div>

      <section className="grid gap-2">
        <h3 className="text-sm font-medium">
          <FormattedMessage defaultMessage="Organisations ({count})" description="View-as: organisations heading" values={{ count: view.organisations.length }} />
        </h3>
        {view.organisations.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage defaultMessage="In no organisation." description="View-as: no organisations" />
          </p>
        ) : (
          <div className="divide-y rounded-lg border bg-card">
            {view.organisations.map((org) => (
              <div key={org.id} className="flex items-center justify-between gap-3 px-3 py-2">
                <Link to="/organisations/$org" params={{ org: org.slug || org.id }} className="truncate font-medium hover:underline">
                  {org.name}
                </Link>
                <OrgRoleBadge role={org.role} />
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="grid gap-2">
        <h3 className="text-sm font-medium">
          <FormattedMessage defaultMessage="Races they can open ({count})" description="View-as: races heading" values={{ count: view.events.length }} />
        </h3>
        {view.events.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage defaultMessage="None." description="View-as: no races" />
          </p>
        ) : (
          <div className="divide-y rounded-lg border bg-card">
            {view.events.map((event) => (
              <div key={event.id} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2">
                <div className="min-w-0 flex-1">
                  <Link to="/events/$eventId" params={{ eventId: event.slug || event.id }} className="truncate font-medium hover:underline">
                    {event.name}
                  </Link>
                  <p className="text-xs text-muted-foreground">
                    {event.date ?? ""}
                    {event.via.map((v, i) => (
                      <span key={i}>
                        {i > 0 || event.date ? " · " : ""}
                        {why(v)} (<RoleName role={v.role} />
                        {v.kind === "organisation" ? (
                          <>
                            {", "}
                            <OrgRoleName role={v.org_role} />+
                          </>
                        ) : null}
                        )
                      </span>
                    ))}
                  </p>
                </div>
                <DemoBadge demo={event.demo} />
                <VisibilityBadge visibility={event.visibility} />
                {event.locked ? (
                  <Badge variant="outline" className="gap-1">
                    <KeyRoundIcon aria-hidden />
                    <FormattedMessage defaultMessage="Only with the password" description="View-as: a password-protected race they are not on" />
                  </Badge>
                ) : event.role ? (
                  <RoleBadge role={event.role} />
                ) : null}
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
