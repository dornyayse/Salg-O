import { useNow } from "@/lib/now";
import { createFileRoute, Link, useLocation, useParams } from "@tanstack/react-router";
import { CalendarDaysIcon, ExternalLinkIcon, GlobeIcon, LogInIcon, SettingsIcon, UsersIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { useOrgPublicPage } from "@/api/orgs";
import type { PublicEvent } from "@/api/publicEvents";
import { useAuthUser } from "@/auth/useAuth";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { DemoBadge, VisibilityBadge } from "@/components/EventRoles";
import { OrgRoleBadge } from "@/components/orgs";
import { SharePanel } from "@/components/ShareRace";
import { Button } from "@/components/ui/button";
import { useOrgHead } from "@/lib/raceHead";
import { usePageTitle } from "@/lib/windowTitle";
import { OrgLogo } from "@/components/OrgLogo";

/**
 * An organisation's public page, for anybody: who it is, where to find it, and the competitions
 * anybody may read — coming ones first, then past ones — each opening its own page. A member
 * sees their role and the way into managing it.
 *
 * Outside the organisation's own layout (`organisations_`), which is where it is *managed*. A
 * private organisation answers its members only; to anybody else it is "not found", as the
 * server says, so its existence is not disclosed.
 */
export const Route = createFileRoute("/organisations_/$org/info")({
  head: () => ({ meta: [{ title: "Organisation · steel" }] }),
  component: OrgInfoPage,
});

function OrgInfoPage() {
  const { org } = useParams({ from: "/organisations_/$org/info" });
  const auth = useAuthUser();
  return (
    <div className="mx-auto w-full max-w-3xl px-4 py-6 lg:px-6">
      {auth.loading ? (
        <DelayedFallback className="py-16" />
      ) : (
        <Boundary fallback={<DelayedFallback className="py-16" />} renderError={() => <NotFound signedIn={Boolean(auth.user)} />}>
          <OrgInfo handle={org} uid={auth.user?.uid ?? ""} />
        </Boundary>
      )}
    </div>
  );
}

function NotFound({ signedIn }: { signedIn: boolean }) {
  const location = useLocation();
  return (
    <div className="grid justify-items-center gap-3 py-16 text-center">
      <h1 className="text-lg font-semibold">
        <FormattedMessage defaultMessage="Organisation not found" description="Heading when an organisation's public page does not resolve" />
      </h1>
      <p className="max-w-prose text-sm text-muted-foreground">
        {signedIn ? (
          <FormattedMessage
            defaultMessage="There is no organisation at this address that this account may see."
            description="Body when an organisation's public page does not resolve for a signed-in visitor"
          />
        ) : (
          <FormattedMessage
            defaultMessage="There is no public organisation at this address. If you are a member of a private one, sign in to see it."
            description="Body when an organisation's public page does not resolve for somebody not signed in"
          />
        )}
      </p>
      {signedIn ? null : (
        <Button asChild>
          <Link to="/login" search={{ next: location.href }}>
            <LogInIcon aria-hidden />
            <FormattedMessage defaultMessage="Sign in" description="Button on a competition page that does not resolve, for somebody not signed in" />
          </Link>
        </Button>
      )}
    </div>
  );
}

function OrgInfo({ handle, uid }: { handle: string; uid: string }) {
  const now = useNow();
  const intl = useIntl();
  const { data: org } = useOrgPublicPage(handle, uid);
  usePageTitle([org.name]);
  useOrgHead(org.visibility === "public" ? org : null);

  const today = new Date(now).toISOString().slice(0, 10);
  const lastDay = (e: PublicEvent) => e.days?.last ?? e.date ?? null;
  // Coming (today included) soonest first; past most recent first; undated with the coming.
  const coming = org.competitions
    .filter((e) => {
      const last = lastDay(e);
      return !last || last >= today;
    })
    .reverse();
  const past = org.competitions.filter((e) => {
    const last = lastDay(e);
    return last && last < today;
  });
  const website = org.website && /^https?:\/\//.test(org.website) ? org.website : null;

  return (
    <div className="grid gap-6">
      <header className="grid gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <VisibilityBadge visibility={org.visibility} />
          {org.role ? <OrgRoleBadge role={org.role} /> : null}
        </div>
        <h1 className="flex items-center gap-3 text-2xl font-semibold tracking-tight sm:text-3xl">
          <OrgLogo orgId={org.id} className="size-12" />
          {org.name}
          {org.short_name ? <span className="font-mono text-base font-normal text-muted-foreground">{org.short_name}</span> : null}
        </h1>
        <p className="flex items-center gap-2 text-sm text-muted-foreground">
          <UsersIcon className="size-4" aria-hidden />
          <FormattedMessage
            id="orgInfo.memberCount"
            defaultMessage="{count, plural, one {# member} other {# members}}"
            description="Organisation's public page: how many members it has"
            values={{ count: org.member_count }}
          />
        </p>
      </header>

      {org.description || website ? (
        <div className="grid gap-3">
          {org.description ? <p className="whitespace-pre-line">{org.description}</p> : null}
          {website ? (
            <a
              href={website}
              target="_blank"
              rel="noreferrer noopener"
              className="inline-flex w-fit items-center gap-1.5 text-sm underline underline-offset-4"
            >
              <GlobeIcon className="size-4" aria-hidden />
              {website.replace(/^https?:\/\//, "").replace(/\/$/, "")}
              <ExternalLinkIcon className="size-3.5" aria-hidden />
            </a>
          ) : null}
        </div>
      ) : null}

      {org.role ? (
        <div>
          <Button asChild>
            <Link to="/organisations/$org" params={{ org: org.slug }}>
              <SettingsIcon aria-hidden />
              <FormattedMessage defaultMessage="Manage the organisation" description="Button on an organisation's public page into its own pages, for a member" />
            </Link>
          </Button>
        </div>
      ) : null}

      <Competitions
        title={<FormattedMessage defaultMessage="Coming competitions" description="Organisation's public page: heading over its coming races" />}
        empty={<FormattedMessage defaultMessage="No competition announced yet." description="Organisation's public page: no coming race" />}
        events={coming}
        intl={intl}
      />
      {past.length ? (
        <Competitions
          title={<FormattedMessage defaultMessage="Past competitions" description="Organisation's public page: heading over its past races" />}
          events={past}
          intl={intl}
        />
      ) : null}

      {org.visibility === "public" ? (
        <SharePanel name={org.name} base={`/organisations/${org.slug}`} text={org.name} />
      ) : null}
    </div>
  );
}

function Competitions({
  title,
  empty,
  events,
  intl,
}: {
  title: React.ReactNode;
  empty?: React.ReactNode;
  events: PublicEvent[];
  intl: ReturnType<typeof useIntl>;
}) {
  const day = (iso: string) => intl.formatDate(new Date(`${iso}T00:00:00`), { dateStyle: "long" });
  return (
    <section className="grid gap-2">
      <h2 className="text-sm font-semibold">{title}</h2>
      {events.length === 0 ? (
        <p className="text-sm text-muted-foreground">{empty}</p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {events.map((event) => {
            const first = event.days?.first ?? event.date ?? null;
            const last = event.days?.last ?? first;
            const when = first ? (last && last !== first ? `${day(first)} – ${day(last)}` : day(first)) : null;
            return (
              <li key={event.id}>
                <Link
                  to="/events/$eventId/info"
                  params={{ eventId: event.slug }}
                  className="flex flex-wrap items-center justify-between gap-2 px-4 py-3 hover:bg-accent"
                >
                  <span className="flex min-w-0 items-center gap-2 font-medium">
                    <span className="truncate">{event.name}</span>
                    <DemoBadge demo={Boolean(event.demo)} />
                  </span>
                  {when ? (
                    <span className="flex items-center gap-1.5 text-sm text-muted-foreground">
                      <CalendarDaysIcon className="size-4" aria-hidden />
                      {when}
                    </span>
                  ) : null}
                </Link>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
