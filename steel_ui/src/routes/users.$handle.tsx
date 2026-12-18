import { useNow } from "@/lib/now";
import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { CalendarDaysIcon, EyeOffIcon, UsersIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useCloudBase } from "@/api/acting";
import { useProfilePage } from "@/api/publicProfile";
import type { PublicEvent } from "@/api/publicEvents";
import { useAuthUser } from "@/auth/useAuth";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { SharePanel } from "@/components/ShareRace";
import { Button } from "@/components/ui/button";
import { usePersonHead } from "@/lib/raceHead";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * A person's public profile (`steel_event::public_profile`): opt-in, so to anybody but its
 * owner a switched-off profile is "not found", as the server says. Its owner sees it either
 * way, with a note while it is off and the way to change it.
 */
export const Route = createFileRoute("/users/$handle")({
  head: () => ({ meta: [{ title: "Profile · steel" }] }),
  component: ProfileRoute,
});

function ProfileRoute() {
  const { handle } = useParams({ from: "/users/$handle" });
  const auth = useAuthUser();
  return (
    <div className="mx-auto w-full max-w-3xl px-4 py-6 lg:px-6">
      {auth.loading ? (
        <DelayedFallback className="py-16" />
      ) : (
        <Boundary fallback={<DelayedFallback className="py-16" />} renderError={() => <NotFound />}>
          <Profile handle={handle} uid={auth.user?.uid ?? ""} />
        </Boundary>
      )}
    </div>
  );
}

function NotFound() {
  return (
    <div className="grid justify-items-center gap-3 py-16 text-center">
      <h1 className="text-lg font-semibold">
        <FormattedMessage defaultMessage="Profile not found" description="Heading when a public profile does not resolve" />
      </h1>
      <p className="max-w-prose text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="There is no public profile at this address. Its owner may have switched it off."
          description="Body when a public profile does not resolve"
        />
      </p>
    </div>
  );
}

function Profile({ handle, uid }: { handle: string; uid: string }) {
  const now = useNow();
  const intl = useIntl();
  const { data: person } = useProfilePage(handle, uid);
  usePageTitle([person.name]);
  usePersonHead(person);
  // Their own picture or Gravatar comes as an address on the deployment; inside the app that
  // needs the deployment's origin in front (`api/acting`).
  const base = useCloudBase();
  const picture = person.picture?.startsWith("/") ? `${base}${person.picture}` : person.picture;
  const [pictureFailed, setPictureFailed] = useState(false);
  const initials = person.name
    .split(/\s+/)
    .map((w) => w[0])
    .filter(Boolean)
    .slice(0, 2)
    .join("")
    .toUpperCase();
  const today = new Date(now).toISOString().slice(0, 10);
  const lastDay = (e: PublicEvent) => e.days?.last ?? e.date ?? null;
  const coming = person.competitions.filter((e) => !lastDay(e) || lastDay(e)! >= today).reverse();
  const past = person.competitions.filter((e) => lastDay(e) && lastDay(e)! < today);

  return (
    <div className="grid gap-6">
      {person.is_self && !person.enabled ? (
        <p className="flex flex-wrap items-center gap-2 rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
          <EyeOffIcon className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Only you can see this page: your public profile is switched off."
            description="Note on one's own public profile while it is off"
          />
          <Link to="/profile" className="underline underline-offset-4">
            <FormattedMessage defaultMessage="Change it" description="Link from one's own profile to its settings" />
          </Link>
        </p>
      ) : null}

      <header className="flex items-center gap-4">
        {picture && !pictureFailed ? (
          <img
            src={picture}
            alt=""
            referrerPolicy="no-referrer"
            className="size-20 rounded-full border object-cover"
            onError={() => setPictureFailed(true)}
          />
        ) : (
          <span className="grid size-20 place-items-center rounded-full bg-primary/15 text-2xl font-semibold text-primary" aria-hidden>
            {initials}
          </span>
        )}
        <div className="grid gap-1">
          <h1 className="text-2xl font-semibold tracking-tight sm:text-3xl">{person.name}</h1>
          {person.is_self ? (
            <Button asChild size="sm" variant="outline" className="w-fit">
              <Link to="/profile">
                <FormattedMessage defaultMessage="Edit my profile" description="Button on one's own public profile to its settings" />
              </Link>
            </Button>
          ) : null}
        </div>
      </header>

      {person.bio ? <p className="whitespace-pre-line">{person.bio}</p> : null}

      {person.organisations.length ? (
        <section className="grid gap-2">
          <h2 className="flex items-center gap-2 text-sm font-semibold">
            <UsersIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Organisations" description="Public profile: heading over the person's organisations" />
          </h2>
          <ul className="flex flex-wrap gap-2">
            {person.organisations.map((org) => (
              <li key={org.slug}>
                <Link
                  to="/organisations/$org/info"
                  params={{ org: org.slug }}
                  className="inline-flex rounded-full border px-3 py-1 text-sm hover:bg-accent"
                >
                  {org.name}
                </Link>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {coming.length ? (
        <EventList
          title={<FormattedMessage defaultMessage="Organising" description="Public profile: heading over coming races the person organises" />}
          events={coming}
          intl={intl}
        />
      ) : null}
      {past.length ? (
        <EventList
          title={<FormattedMessage defaultMessage="Organised" description="Public profile: heading over past races the person organised" />}
          events={past}
          intl={intl}
        />
      ) : null}

      {person.enabled ? <SharePanel name={person.name} base={`/users/${person.handle}`} page={`/users/${person.handle}`} text={person.name} /> : null}
    </div>
  );
}

function EventList({ title, events, intl }: { title: React.ReactNode; events: PublicEvent[]; intl: ReturnType<typeof useIntl> }) {
  const day = (iso: string) => intl.formatDate(new Date(`${iso}T00:00:00`), { dateStyle: "long" });
  return (
    <section className="grid gap-2">
      <h2 className="text-sm font-semibold">{title}</h2>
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
                <span className="truncate font-medium">{event.name}</span>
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
    </section>
  );
}
