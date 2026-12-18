import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { useAdminOverview } from "@/api/superAdmin";
import { Boundary } from "@/components/Boundary";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";

export const Route = createFileRoute("/super-admin/")({
  head: () => ({ meta: [{ title: "Super admin · steel" }] }),
  component: OverviewPage,
});

/**
 * What the deployment holds, in numbers.
 *
 * The lists themselves are their own pages now — this was the top of a single page that
 * also carried every organisation and every event, so opening it to read four counts
 * fetched all of both. What is left is the thing worth seeing first, and each tile is a
 * link to the list behind it: a number an administrator reads is a number they are about
 * to want the detail of.
 */
function OverviewPage() {
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage
            defaultMessage="Overview"
            description="Heading of the admin summary page"
          />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="What this deployment holds right now."
            description="Subheading of the admin summary page"
          />
        </p>
      </div>
      <Boundary>
        <Overview />
      </Boundary>
    </section>
  );
}

function Overview() {
  const overview = useAdminOverview();

  const stats = [
    {
      to: "/super-admin/organisations" as const,
      label: (
        <FormattedMessage defaultMessage="Organisations" description="Admin stat: org count" />
      ),
      value: overview.data.organisations,
      detail: (
        <FormattedMessage
          defaultMessage="{n} public"
          description="Admin stat detail: public subset"
          values={{ n: overview.data.public_organisations }}
        />
      ),
    },
    {
      to: "/super-admin/events" as const,
      label: <FormattedMessage defaultMessage="Events" description="Admin stat: event count" />,
      value: overview.data.events,
      detail: (
        <FormattedMessage
          defaultMessage="{n} public"
          description="Admin stat detail: public subset"
          values={{ n: overview.data.public_events }}
        />
      ),
    },
    {
      // Both of these are an organisation's business, so the list of organisations is
      // where somebody goes to act on one.
      to: "/super-admin/organisations" as const,
      label: (
        <FormattedMessage
          defaultMessage="Pending invitations"
          description="Admin stat: invitations"
        />
      ),
      value: overview.data.pending_invitations,
      detail: null,
    },
    {
      to: "/super-admin/organisations" as const,
      label: (
        <FormattedMessage
          defaultMessage="Pending join requests"
          description="Admin stat: join requests"
        />
      ),
      value: overview.data.pending_join_requests,
      detail: null,
    },
  ];

  return (
    <div className="grid grid-cols-2 gap-3 sm:gap-4 xl:grid-cols-4">
      {stats.map((stat, index) => (
        <Link key={index} to={stat.to} className="rounded-xl outline-none focus-visible:ring-2">
          <Card className="h-full transition-colors hover:border-foreground/20 hover:bg-muted/40">
            <CardHeader className="pb-2">
              <CardDescription>{stat.label}</CardDescription>
              <CardTitle className="text-3xl tabular-nums">{stat.value}</CardTitle>
            </CardHeader>
            {stat.detail ? (
              <CardContent className="text-xs text-muted-foreground">{stat.detail}</CardContent>
            ) : null}
          </Card>
        </Link>
      ))}
    </div>
  );
}
