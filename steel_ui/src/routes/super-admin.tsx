import { createFileRoute, Outlet, useNavigate } from "@tanstack/react-router";
import {
  BookUserIcon,
  Building2Icon,
  CalendarDaysIcon,
  ActivityIcon,
  ChartColumnIcon,
  KeyRoundIcon,
  LayoutDashboardIcon,
  PrinterCheckIcon,
  PrinterIcon,
  ScrollTextIcon,
  SlidersHorizontalIcon,
  UsersIcon,
} from "lucide-react";
import { useEffect } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useMe } from "@/api/me";
import { useAuthUser } from "@/auth/useAuth";
import { DelayedFallback } from "@/components/DelayedFallback";
import { can } from "@/lib/environment";
import { SectionShell } from "@/components/SectionShell";
import { Badge } from "@/components/ui/badge";
import type { SectionGroup } from "@/lib/sectionNav";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * Layout for everything under `/super-admin`.
 *
 * It exists for two reasons, and the second is the one that matters.
 *
 * The first is the sign-in and administrator check, which each page below was repeating
 * verbatim — three copies of one rule, and a fourth page would have been a fourth. Doing
 * it here means a page added under `/super-admin` cannot be added without it. Note what
 * the check is *for*: the server answers 404 to everybody else on every one of these
 * routes and re-checks per handler, so this is tidiness, not the enforcement.
 *
 * The second is that the administrator surface had grown past what one page can hold.
 * Deployment counts, every organisation, every event and now every user were stacked down
 * a single scroll with two devtools linked from a row of buttons at the top — so finding
 * anything meant knowing roughly how far down it was, and each visit re-fetched all of it
 * whichever part was wanted. They are separate pages with a rail down the side now, which
 * is what a person expects of an administration area and, less obviously, means each page
 * fetches only its own list.
 *
 * It must render an `<Outlet />`: with file-based routing this file is the parent of
 * `super-admin/*`, and a parent that renders only itself swallows its children.
 */
export const Route = createFileRoute("/super-admin")({
  head: () => ({ meta: [{ title: "Super admin · steel" }] }),
  component: SuperAdminLayout,
});

/**
 * The section's pages, grouped as somebody works down them: what the deployment holds and how
 * it is used; the three things it holds them *of*; what is set up for every race; and the one
 * devtool that acts rather than reports.
 *
 * `end` marks the index route, which would otherwise be active on every child page — every
 * path here begins with it.
 */
const GROUPS: SectionGroup[] = [
  {
    key: "overview",
    label: <FormattedMessage defaultMessage="Status" description="Admin nav group: the summary and the statistics" />,
    items: [
      {
        to: "/super-admin",
        end: true,
        icon: LayoutDashboardIcon,
        label: <FormattedMessage defaultMessage="Overview" description="Admin nav: the summary page" />,
      },
      {
        to: "/super-admin/stats",
        icon: ChartColumnIcon,
        label: <FormattedMessage defaultMessage="Statistics" description="Admin nav: usage and load" />,
      },
      {
        to: "/super-admin/monitoring",
        icon: ActivityIcon,
        label: <FormattedMessage defaultMessage="Monitoring" description="Admin nav: Redis and the container app, from Azure" />,
      },
      {
        to: "/super-admin/machine-logs",
        icon: ScrollTextIcon,
        label: <FormattedMessage defaultMessage="Machine logs" description="Admin nav: the logs machines sent" />,
      },
    ],
  },
  {
    key: "data",
    label: <FormattedMessage defaultMessage="Data" description="Admin nav group: users, organisations and events" />,
    items: [
      {
        to: "/super-admin/users",
        icon: UsersIcon,
        label: <FormattedMessage defaultMessage="Users" description="Admin nav: the user list" />,
      },
      {
        to: "/super-admin/organisations",
        icon: Building2Icon,
        label: <FormattedMessage defaultMessage="Organisations" description="Admin nav: the organisation list" />,
      },
      {
        to: "/super-admin/events",
        icon: CalendarDaysIcon,
        label: <FormattedMessage defaultMessage="Events" description="Admin nav: the event list" />,
      },
    ],
  },
  {
    key: "settings",
    label: <FormattedMessage defaultMessage="Settings" description="Admin nav group: what is set up for every race" />,
    items: [
      {
        to: "/super-admin/print-templates",
        icon: PrinterIcon,
        label: <FormattedMessage defaultMessage="Print templates" description="Admin nav: the print template editor" />,
      },
      {
        to: "/super-admin/printers",
        icon: PrinterCheckIcon,
        label: <FormattedMessage defaultMessage="Printers" description="Admin nav: which encoding each printer model gets" />,
      },
      {
        to: "/super-admin/presets",
        icon: SlidersHorizontalIcon,
        label: <FormattedMessage defaultMessage="Presets" description="Admin nav: the event setting presets" />,
      },
      {
        to: "/super-admin/api-keys",
        icon: KeyRoundIcon,
        label: <FormattedMessage defaultMessage="API keys" description="Admin nav: the API key list" />,
      },
      {
        to: "/super-admin/registry",
        icon: BookUserIcon,
        label: (
          <FormattedMessage
            defaultMessage="Competitor register"
            description="Admin nav: the register of competitors from federation databases"
          />
        ),
      },
    ],
  },
];

function SuperAdminLayout() {
  const intl = useIntl();
  // Set here, for every page of the section: a layout's effect runs after its child's, so a
  // title the child set would be overwritten.
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Super admin",
      description: "Browser tab title of the deployment administration pages",
    }),
  ]);
  const navigate = useNavigate();
  const { user, loading } = useAuthUser();
  const me = useMe("online", Boolean(user));

  // Whether someone is an administrator is the server's answer, never the client's.
  //
  // *Where* this surface exists is decided here, though, and it is the deployment only —
  // see `can.administerTheDeployment`. On a machine the routes are not mounted at all, so
  // without this the section would be a page of failed requests reached from a link that
  // should not have been drawn.
  const wrongPlace = !can.administerTheDeployment();
  const denied = wrongPlace || (me.isSuccess && !me.data.super_admin);
  useEffect(() => {
    if (wrongPlace) navigate({ to: "/" });
    else if (!loading && !user) navigate({ to: "/login" });
    else if (denied) navigate({ to: "/" });
  }, [user, loading, denied, wrongPlace, navigate]);

  if (wrongPlace || loading || !user || me.isPending || denied) {
    return <DelayedFallback className="page-width py-16" />;
  }

  return (
    <SectionShell
      title={<FormattedMessage defaultMessage="Super admin" description="Admin page heading" />}
      badge={
        <Badge>
          <FormattedMessage defaultMessage="Global access" description="Badge marking global administrator authority" />
        </Badge>
      }
      description={
        <FormattedMessage
          defaultMessage="Everything in this deployment, including private organisations and events you are not a member of."
          description="Admin page subheading"
        />
      }
      groups={GROUPS}
      navLabel={intl.formatMessage({
        defaultMessage: "Super admin",
        description: "Accessible name of the deployment administration pages' navigation",
      })}
    >
      <Outlet />
    </SectionShell>
  );
}
