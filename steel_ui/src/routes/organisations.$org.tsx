import { createFileRoute, Outlet, useNavigate } from "@tanstack/react-router";
import { CalendarDaysIcon, HistoryIcon, FileDownIcon, InfoIcon, PrinterIcon, SettingsIcon, UsersIcon } from "lucide-react";
import { useEffect, useMemo } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { canManageMembers, useOrgProfile } from "@/api/orgs";
import { useAuthUser } from "@/auth/useAuth";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { OrgRoleBadge } from "@/components/orgs";
import { SectionShell } from "@/components/SectionShell";
import type { SectionGroup } from "@/lib/sectionNav";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * One organisation, as a section of its own (`SectionShell`), addressed by its slug (an id
 * works too) — its profile, its members, its competitions, its printers and slips, and its
 * settings. A visitor sees the profile, where they answer an invitation or ask to join; the
 * rest is for members, and what each page offers follows from their role. The server decides
 * each of those; the pages only decline to offer what would be refused.
 */
export const Route = createFileRoute("/organisations/$org")({
  head: () => ({ meta: [{ title: "Organisation · steel" }] }),
  component: OrganisationLayout,
});

function OrganisationLayout() {
  const navigate = useNavigate();
  const { user, loading } = useAuthUser();
  useEffect(() => {
    if (!loading && !user) void navigate({ to: "/login" });
  }, [user, loading, navigate]);
  if (loading || !user) return <DelayedFallback className="page-width py-16" />;
  return (
    <Boundary>
      <OrgShell />
    </Boundary>
  );
}

function OrgShell() {
  const intl = useIntl();
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle);
  usePageTitle([profile.data.name]);
  const member = Boolean(profile.data.role);
  const admin = profile.data.role ? canManageMembers(profile.data.role) : false;
  const base = `/organisations/${handle}`;
  const groups = useMemo<SectionGroup[]>(
    () => [
      {
        key: "organisation",
        items: [
          {
            to: base,
            end: true,
            icon: InfoIcon,
            label: <FormattedMessage defaultMessage="Overview" description="Organisation nav: its profile page" />,
          },
          // Everybody: a public file is for anybody, and the page says what there is.
          {
            to: `${base}/files`,
            icon: FileDownIcon,
            label: <FormattedMessage defaultMessage="Files" description="Organisation nav: the files it hosts" />,
          },
          ...(member
            ? [
                {
                  to: `${base}/members`,
                  icon: UsersIcon,
                  label: <FormattedMessage defaultMessage="Members" description="Organisation nav: the member list" />,
                },
                {
                  to: `${base}/competitions`,
                  icon: CalendarDaysIcon,
                  label: <FormattedMessage defaultMessage="Competitions" description="Organisation nav: its competitions" />,
                },
                {
                  to: `${base}/printing`,
                  icon: PrinterIcon,
                  label: <FormattedMessage defaultMessage="Printers & slips" description="Organisation nav: its printers and slip templates" />,
                },
                // Its admins: what was done in its name (`steel_event::org_activity`).
                ...(admin
                  ? [
                      {
                        to: `${base}/activity`,
                        icon: HistoryIcon,
                        label: <FormattedMessage defaultMessage="Activity" description="Organisation nav: what was done in its name" />,
                      },
                    ]
                  : []),
                {
                  to: `${base}/settings`,
                  icon: SettingsIcon,
                  label: <FormattedMessage defaultMessage="Settings" description="Organisation nav: rename, visibility, leave, delete" />,
                },
              ]
            : []),
        ],
      },
    ],
    [base, member, admin],
  );
  return (
    <SectionShell
      title={profile.data.name}
      badge={profile.data.role ? <OrgRoleBadge role={profile.data.role} /> : undefined}
      back={{
        to: "/organisations",
        label: <FormattedMessage defaultMessage="All organisations" description="Link from an organisation's page back to the directory" />,
      }}
      groups={groups}
      navLabel={intl.formatMessage({ defaultMessage: "Organisation", description: "Accessible name of an organisation's navigation" })}
    >
      <Boundary>
        <Outlet />
      </Boundary>
    </SectionShell>
  );
}
