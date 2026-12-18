import { createFileRoute, Link } from "@tanstack/react-router";
import { ExternalLinkIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { useOrgProfile } from "@/api/orgs";
import { VisibilityBadge } from "@/components/EventRoles";
import { VisitorView } from "@/components/org/orgParts";
import { RefreshButton } from "@/components/RefreshButton";
import { Card, CardContent } from "@/components/ui/card";
import { useOrgHead } from "@/lib/raceHead";

export const Route = createFileRoute("/organisations/$org/")({
  component: OrgOverview,
});

/** An organisation's profile: what it is, and — for a visitor — how to join it. */
function OrgOverview() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  useOrgHead(profile);
  return (
    <section className="grid gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="truncate text-2xl font-bold tracking-tight">{profile.name}</h2>
          <p className="mt-1 text-sm text-muted-foreground">
            <span className="font-mono text-xs">{profile.slug}</span>
            {" · "}
            <FormattedMessage
              id="org.member.count"
              defaultMessage="{count, plural, one {# member} other {# members}}"
              description="Member count in the public directory"
              values={{ count: profile.member_count }}
            />
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {/* A profile only reaches somebody outside a private org when they were invited,
              so a visitor's page is a public org's unless it says otherwise. */}
          <VisibilityBadge visibility={profile.role || profile.invited ? "private" : "public"} />
          <RefreshButton />
        </div>
      </div>

      {profile.description || profile.website ? (
        <Card>
          <CardContent className="grid gap-3 py-4">
            {profile.description ? <p className="whitespace-pre-line">{profile.description}</p> : null}
            {profile.website ? (
              <a
                href={profile.website}
                target="_blank"
                rel="noreferrer noopener"
                className="inline-flex items-center gap-1.5 text-sm text-primary underline-offset-4 hover:underline"
              >
                <ExternalLinkIcon className="size-4" aria-hidden />
                {profile.website.replace(/^https?:\/\//, "")}
              </a>
            ) : null}
          </CardContent>
        </Card>
      ) : profile.role ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="No description yet. Add one, and the club's website, under {settings}."
            description="An organisation's overview with no description, seen by a member"
            values={{
              settings: (
                <Link to="/organisations/$org/settings" params={{ org: handle }} className="underline underline-offset-4">
                  <FormattedMessage defaultMessage="Settings" description="Organisation nav: rename, visibility, leave, delete" />
                </Link>
              ),
            }}
          />
        </p>
      ) : null}

      {profile.role ? null : <VisitorView profile={profile} />}
    </section>
  );
}
