import { useNow } from "@/lib/now";
import { useSuspenseQuery } from "@tanstack/react-query";
import { Link, useLocation } from "@tanstack/react-router";
import { CalendarDaysIcon, ExternalLinkIcon, InfoIcon, ListOrderedIcon, LogInIcon, MapPinIcon, SettingsIcon, TrophyIcon, UsersIcon } from "lucide-react";
import { type ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useCloudBase } from "@/api/acting";
import { apis } from "@/api/client";
import { eventLogoUrl } from "@/api/eventInfo";
import { EVENT_LINK_KINDS, type EventLinkKind } from "@/api/events";
import { type PublicEvent } from "@/api/publicEvents";
import { useAuthUser } from "@/auth/useAuth";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { EVENT_LINK_NAMES } from "@/components/EventLinks";
import { EventPasswordGate } from "@/components/EventPasswordGate";
import { DemoBadge, RoleBadge, VisibilityBadge } from "@/components/EventRoles";
import {
  DocumentsSection,
  EntryPeriodsSection,
  LinksSection,
  RoundsSection,
  Section,
  VenuesSection,
} from "@/components/RacePageSections";
import { RelativeTime } from "@/components/RelativeTime";
import { Button } from "@/components/ui/button";
import { eventParams } from "@/lib/eventLinks";
import { useRaceHead } from "@/lib/raceHead";
import { nativeFormat } from "@/formats";
import { cn } from "@/lib/utils";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * The competition as `uid` may see it — keyed by who asks, since the answer's `role` is theirs.
 * Exported so a caller can load it ahead (the events list's dialog opens once it is here).
 */
export function competitionQuery(eventId: string, uid: string) {
  return {
    queryKey: ["public-event", "online", eventId, uid],
    queryFn: async () => (await apis.online.get<PublicEvent>(`/api/events/${eventId}/public`)).data,
  };
}

/**
 * The competition's page without its frame — the page itself, and the events list's dialog
 * (`routes/events.index.tsx`), which shows it over the list at this page's own address.
 */
export function EventInfoView({ eventId, linkKey }: { eventId: string; linkKey?: string }) {
  const auth = useAuthUser();
  if (auth.loading) return <DelayedFallback className="py-16" />;
  return (
    <EventPasswordGate
      eventId={eventId}
      linkKey={linkKey}
      title={
        <FormattedMessage
          defaultMessage="This competition needs a password"
          description="Heading of the password form on a protected competition page"
        />
      }
      submit={<FormattedMessage defaultMessage="Open the competition" description="Submits the password on a protected competition page" />}
    >
      <Boundary fallback={<DelayedFallback className="py-16" />} renderError={() => <NotFound signedIn={Boolean(auth.user)} />}>
        <EventInfo eventId={eventId} uid={auth.user?.uid ?? ""} />
      </Boundary>
    </EventPasswordGate>
  );
}

/**
 * One answer for "no such competition" and "not yours to see", as the server gives one: a
 * 403 would confirm that a private race exists.
 */
function NotFound({ signedIn }: { signedIn: boolean }) {
  const location = useLocation();
  return (
    <div className="grid justify-items-center gap-3 py-16 text-center">
      <h1 className="text-lg font-semibold">
        <FormattedMessage defaultMessage="Competition not found" description="Heading when a competition page does not resolve" />
      </h1>
      <p className="max-w-prose text-sm text-muted-foreground">
        {signedIn ? (
          <FormattedMessage
            defaultMessage="There is no competition at this address that this account may see. If it is private, ask its organisers to give you a role on it."
            description="Body when a competition page does not resolve for a signed-in visitor"
          />
        ) : (
          <FormattedMessage
            defaultMessage="There is no public competition at this address. If it is a private one you help to run, sign in to see it."
            description="Body when a competition page does not resolve for somebody not signed in"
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

function EventInfo({ eventId, uid }: { eventId: string; uid: string }) {
  const now = useNow();
  const intl = useIntl();
  // Keyed by who is asking: the answer's `role` is theirs.
  const { data: event } = useSuspenseQuery(competitionQuery(eventId, uid));
  const base = useCloudBase();
  usePageTitle([event.name]);
  useRaceHead(event, "info");

  const day = (iso: string) => intl.formatDate(new Date(`${iso}T00:00:00`), { dateStyle: "long" });
  // A race whose days are only on its rounds is dated by them.
  const roundDays = (event.rounds ?? []).map((r) => r.date).filter((d): d is string => Boolean(d)).sort();
  const first = event.days?.first ?? event.date ?? roundDays[0] ?? null;
  const last = event.days?.last ?? (roundDays.length ? roundDays[roundDays.length - 1] : null) ?? first;
  const when = first ? (last && last !== first ? `${day(first)} – ${day(last)}` : day(first)) : null;
  const links = EVENT_LINK_KINDS.filter((kind: EventLinkKind) => event.links?.[kind]);
  const params = eventParams(event);
  const publicLinks = nativeFormat(event.schema?.plugin_id)?.publicLinks;
  const logo = eventLogoUrl(base, event.id, event.logo);
  const rounds = event.rounds ?? [];
  const venues = event.info?.venues ?? [];
  // The race's own places, for its details; each round's are with the venues.
  const placeNames = venues.filter((v) => !v.round).map((v) => v.name).join(", ");
  // How many sections the page has, for how many columns it may use: the details always, each
  // other one only with something in it (the rounds from two).
  const sections =
    1 +
    Number(rounds.length >= 2) +
    Number((event.info?.entry_periods?.length ?? 0) > 0) +
    Number(venues.length > 0) +
    Number((event.documents?.length ?? 0) > 0) +
    Number((event.info?.links?.length ?? 0) > 0);

  return (
    <div className="grid gap-6">
      <header className="flex items-center gap-4 sm:gap-5">
        {/* Its logo, as its organisers put it up: kept to its shape on a white tile, so a
            transparent one reads on the dark theme too. */}
        {logo ? (
          <img
            src={logo}
            alt=""
            className="size-16 shrink-0 rounded-xl border bg-white object-contain p-1.5 shadow-sm sm:size-24"
          />
        ) : null}
        <div className="grid min-w-0 gap-2">
          <div className="flex flex-wrap items-center gap-2">
            <DemoBadge demo={Boolean(event.demo)} />
            {event.visibility ? <VisibilityBadge visibility={event.visibility} /> : null}
            {event.role ? <RoleBadge role={event.role} /> : null}
          </div>
          <h1 className="text-2xl font-semibold tracking-tight sm:text-3xl">{event.name}</h1>
          {when ? (
            <p className="flex items-center gap-2 text-muted-foreground">
              <CalendarDaysIcon className="size-4" aria-hidden />
              <time dateTime={first ?? undefined}>{when}</time>
            </p>
          ) : null}
        </div>
      </header>

      <div className="flex flex-wrap gap-2">
        <Button asChild variant={event.role ? "outline" : "default"}>
          <Link to="/events/$eventId/results" params={params} search={(publicLinks?.results() ?? {}) as never}>
            <TrophyIcon aria-hidden />
            {publicLinks ? (
              <FormattedMessage defaultMessage="Results" description="Button on a competition page to its public results, beside the start lists" />
            ) : (
              <FormattedMessage defaultMessage="Results and start lists" description="Button on a competition page to its public results" />
            )}
          </Link>
        </Button>
        {/* The start lists on a page of their own, where the format says where they are. */}
        {publicLinks ? (
          <Button asChild variant="outline">
            <Link to="/events/$eventId/results" params={params} search={publicLinks.startList() as never}>
              <ListOrderedIcon aria-hidden />
              <FormattedMessage defaultMessage="Start lists" description="Button on a competition page to its public start lists" />
            </Link>
          </Button>
        ) : null}
        {event.role ? (
          <Button asChild>
            <Link to="/events/$eventId" params={params}>
              <SettingsIcon aria-hidden />
              <FormattedMessage defaultMessage="Organiser view" description="Button on a competition page into the screens it is run from" />
            </Link>
          </Button>
        ) : null}
      </div>

      {event.venue_quiet_seconds ? (
        <p className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
          <FormattedMessage
            defaultMessage="The finish last sent anything {when} — the venue may be without internet."
            description="On a competition page, when the machine running the race has not reached the cloud for a while"
            values={{ when: <RelativeTime at={new Date(now - event.venue_quiet_seconds * 1000).toISOString()} /> }}
          />
        </p>
      ) : null}

      {/* A grid of two columns from `lg` and three from `xl`, never more than there are
          sections. The rounds take two of three, the venues two of either — the map beside
          its list — and `dense` lets a later section fill the hole one leaves
          (`docs/RACE_PAGE.md`). */}
      <div
        className={cn(
          "grid grid-flow-row-dense gap-4",
          sections >= 2 && "lg:grid-cols-2",
          sections >= 3 && "xl:grid-cols-3",
        )}
      >
          <Section
            icon={<InfoIcon className="size-4 text-primary" aria-hidden />}
            title={<FormattedMessage defaultMessage="Details" description="Race page: heading over its basic details" />}
          >
            <dl className="grid gap-3 sm:grid-cols-[max-content_1fr] sm:gap-x-6">
              <Fact
                icon={<UsersIcon className="size-4" aria-hidden />}
                label={<FormattedMessage defaultMessage="Organised by" description="Competition page: the organisations running it" />}
              >
                {event.organisers?.length ? (
                  <ul className="grid gap-1">
                    {event.organisers.map((org) => (
                      <li key={org.id}>
                        <Link to="/organisations/$org" params={{ org: org.slug }} className="underline underline-offset-4">
                          {org.name}
                        </Link>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <span className="text-muted-foreground">
                    <FormattedMessage defaultMessage="Not given" description="Competition page: no public organisation runs it" />
                  </span>
                )}
              </Fact>
              <Fact
                icon={<CalendarDaysIcon className="size-4" aria-hidden />}
                label={<FormattedMessage defaultMessage="Date" description="Competition page: when it is run" />}
              >
                {when ?? (
                  <span className="text-muted-foreground">
                    <FormattedMessage defaultMessage="Not set yet" description="Competition page: no date given" />
                  </span>
                )}
              </Fact>
              {placeNames ? (
                <Fact
                  icon={<MapPinIcon className="size-4" aria-hidden />}
                  label={<FormattedMessage defaultMessage="Venue" description="Race page: where the race is held, in its details" />}
                >
                  {placeNames}
                </Fact>
              ) : null}
              {links.length ? (
                <Fact
                  icon={<ExternalLinkIcon className="size-4" aria-hidden />}
                  label={<FormattedMessage defaultMessage="Elsewhere" description="Competition page: where else the race is listed" />}
                >
                  <ul className="flex flex-wrap gap-2">
                    {links.map((kind) => (
                      <li key={kind}>
                        <a
                          href={event.links![kind]}
                          target="_blank"
                          rel="noreferrer noopener"
                          className="inline-flex items-center gap-1 rounded-full border px-3 py-1 text-sm hover:bg-accent"
                        >
                          {EVENT_LINK_NAMES[kind]}
                          <ExternalLinkIcon className="size-3.5" aria-hidden />
                        </a>
                      </li>
                    ))}
                  </ul>
                </Fact>
              ) : null}
            </dl>
          </Section>
          <RoundsSection event={event} className={cn(sections >= 3 && "xl:col-span-2")} />
          <EntryPeriodsSection periods={event.info?.entry_periods ?? []} />
          {/* Two rows tall where the column beside it has two sections to stack — the venues
              list is the page's longest, and a single row stretched one short section to it. */}
          <VenuesSection
            venues={venues}
            rounds={rounds}
            className={cn(sections >= 2 && "lg:col-span-2", sections >= 5 && "xl:row-span-2")}
          />
          <DocumentsSection event={event} />
          {/* With every section there, the links are left alone on the last row at either
              width: the whole row, then, its groups side by side. */}
          <LinksSection
            links={event.info?.links ?? []}
            rounds={rounds}
            className={cn(sections >= 6 && "lg:col-span-2 xl:col-span-3")}
          />
      </div>
    </div>
  );
}

function Fact({ icon, label, children }: { icon: ReactNode; label: ReactNode; children: ReactNode }) {
  return (
    <>
      <dt className="flex items-center gap-2 text-sm font-medium text-muted-foreground">
        {icon}
        {label}
      </dt>
      <dd className="text-sm">{children}</dd>
    </>
  );
}
