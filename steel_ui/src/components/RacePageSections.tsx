import { useNow } from "@/lib/now";
import { Link } from "@tanstack/react-router";
import {
  CalendarClockIcon,
  ExternalLinkIcon,
  FileTextIcon,
  FlagIcon,
  ImageIcon,
  LinkIcon,
  ListOrderedIcon,
  MapIcon,
  MapPinIcon,
  NavigationIcon,
  TrophyIcon,
} from "lucide-react";
import type * as React from "react";
import { lazy, type ReactNode, Suspense } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useCloudBase } from "@/api/acting";
import { apis } from "@/api/client";
import type { EntryPeriod, EventDocument, NamedLink, RoundInfo, Venue } from "@/api/eventInfo";
import { type PublicEvent } from "@/api/publicEvents";
import { Button } from "@/components/ui/button";
import { useConsent } from "@/consent/ConsentProvider";
import { nativeFormat } from "@/formats";
import { eventParams } from "@/lib/eventLinks";
import { eventPassword } from "@/lib/eventPassword";
import { cn } from "@/lib/utils";

/**
 * The sections of a race's page beyond its name and days (`docs/RACE_PAGE.md`): its rounds with
 * their results, entry periods, venues with a map, documents and links. Each draws nothing when
 * the race has none of it.
 */
export function Section({
  icon,
  title,
  children,
  className,
}: {
  icon: ReactNode;
  title: ReactNode;
  children: ReactNode;
  /** Its place in the page's grid — how many columns it spans. */
  className?: string;
}) {
  return (
    <section className={cn("overflow-hidden rounded-xl border border-border/70 bg-card shadow-sm", className)}>
      <h2 className="flex items-center gap-2 border-b bg-muted/30 px-4 py-2.5 text-sm font-semibold">
        {icon}
        {title}
      </h2>
      {/* A container, so what is inside follows the section's width rather than the screen's. */}
      <div className="@container px-4 py-3">{children}</div>
    </section>
  );
}

/** Things that belong to the race or to one of its rounds, grouped: the race's first, then each round's in its order. */
function byRound<T extends { round?: string | null }>(items: T[], rounds: RoundInfo[]): { round: RoundInfo | null; items: T[] }[] {
  const known = new Set(rounds.map((r) => r.id));
  const whole = items.filter((i) => !i.round || !known.has(i.round));
  const groups: { round: RoundInfo | null; items: T[] }[] = whole.length ? [{ round: null, items: whole }] : [];
  for (const round of rounds) {
    const own = items.filter((i) => i.round === round.id);
    if (own.length) groups.push({ round, items: own });
  }
  return groups;
}

/** The heading over a round's group — none over the race's own, when it is the only group. */
function GroupHeading({ round, alone }: { round: RoundInfo | null; alone: boolean }) {
  if (alone && !round) return null;
  return (
    <h3 className="mb-1 text-xs font-semibold tracking-wider text-primary uppercase">
      {round ? round.name : <FormattedMessage defaultMessage="The whole race" description="Race page: things that belong to the race rather than one round" />}
    </h3>
  );
}

function useDay() {
  const intl = useIntl();
  return (iso: string) => intl.formatDate(new Date(`${iso}T00:00:00`), { month: "short", day: "numeric", weekday: "short" });
}

/** The rounds, each with the way to its results and start list. */
export function RoundsSection({ event, className }: { event: PublicEvent; className?: string }) {
  const day = useDay();
  const rounds = event.rounds ?? [];
  // Where one round's results and start list are is the format's to say
  // (`FormatDefinition.publicLinks`).
  const links = nativeFormat(event.schema?.plugin_id)?.publicLinks;
  if (rounds.length < 2) return null;
  return (
    <Section className={className} icon={<FlagIcon className="size-4 text-primary" aria-hidden />} title={<FormattedMessage defaultMessage="Rounds" description="Race page: heading over its rounds" />}>
      <ul className="-mx-4 -my-3 divide-y">
        {rounds.map((round, i) => (
          <li key={round.id} className={cn("flex items-center gap-3 px-4 py-2", i % 2 === 1 && "bg-foreground/[0.03]")}>
            {/* The name over its day and hour: the column is half a page wide, and a name cut
                to "Éjsza…" beside them says less than both on two lines. */}
            <span className="grid min-w-0 flex-1">
              <span className="truncate font-medium">{round.name}</span>
              <span className="text-sm tabular-nums text-muted-foreground">
                {round.date ? day(round.date) : null}
                {round.time ? <span className="ml-1.5">{round.time}</span> : null}
              </span>
            </span>
            {links ? (
              <Button asChild size="sm" variant="ghost" className="shrink-0">
                <Link to="/events/$eventId/results" params={eventParams(event)} search={links.startList(round) as never}>
                  <ListOrderedIcon aria-hidden />
                  <FormattedMessage defaultMessage="Start list" description="Race page: a round's start list" />
                </Link>
              </Button>
            ) : null}
            <Button asChild size="sm" variant="ghost" className="shrink-0">
              <Link to="/events/$eventId/results" params={eventParams(event)} search={(links?.results(round) ?? {}) as never}>
                <TrophyIcon aria-hidden />
                <FormattedMessage defaultMessage="Results" description="Race page: a round's results and start list" />
              </Link>
            </Button>
          </li>
        ))}
      </ul>
    </Section>
  );
}

function Moment({ value }: { value: string }) {
  const intl = useIntl();
  if (!value) return <span className="text-muted-foreground">—</span>;
  const withTime = value.includes("T");
  const at = new Date(withTime ? value : `${value}T00:00:00`);
  return (
    <time dateTime={value} className="tabular-nums">
      {intl.formatDate(at, withTime ? { dateStyle: "medium", timeStyle: "short" } : { dateStyle: "medium" })}
    </time>
  );
}

/** When entries open and close, with the one under way marked. */
export function EntryPeriodsSection({ periods, className }: { periods: EntryPeriod[]; className?: string }) {
  const now = new Date(useNow());
  if (!periods.length) return null;
  const within = (p: EntryPeriod) => {
    const from = p.from ? new Date(p.from.includes("T") ? p.from : `${p.from}T00:00:00`) : null;
    const to = p.to ? new Date(p.to.includes("T") ? p.to : `${p.to}T23:59:59`) : null;
    return (!from || from <= now) && (!to || now <= to);
  };
  return (
    <Section
      className={className}
      icon={<CalendarClockIcon className="size-4 text-primary" aria-hidden />}
      title={<FormattedMessage defaultMessage="Entry periods" description="Race page: heading over its entry periods" />}
    >
      <ul className="-mx-4 -my-3 divide-y">
        {periods.map((p, i) => (
          <li key={i} className={cn("grid gap-0.5 px-4 py-2", within(p) && "bg-primary/10")}>
            <span className="font-medium">
              {p.name}
              {within(p) ? (
                <span className="ml-2 rounded-full bg-primary px-2 py-0.5 text-xs font-semibold text-primary-foreground">
                  <FormattedMessage defaultMessage="now" description="Race page: the entry period under way" />
                </span>
              ) : null}
            </span>
            <span className="text-sm text-muted-foreground">
              <Moment value={p.from} /> – <Moment value={p.to} />
            </span>
          </li>
        ))}
      </ul>
    </Section>
  );
}

function mapsQuery(v: Venue) {
  return v.lat && v.lon ? `${v.lat},${v.lon}` : v.address?.trim() || v.name;
}

/** A Maps Embed API key, from the build (`VITE_GOOGLE_MAPS_EMBED_KEY`). Free, without limit; a
 *  browser key, so it is in the page by design and its restrictions — that API, our domains —
 *  are what protect it. */
const EMBED_KEY = import.meta.env.VITE_GOOGLE_MAPS_EMBED_KEY;

/** The map's address: the Embed API with the key, else the keyless form Google does not document. */
function mapEmbedUrl(v: Venue) {
  const q = encodeURIComponent(mapsQuery(v));
  return EMBED_KEY
    ? `https://www.google.com/maps/embed/v1/place?key=${encodeURIComponent(EMBED_KEY)}&q=${q}&zoom=14`
    : `https://maps.google.com/maps?q=${q}&z=14&output=embed`;
}

/**
 * A map behind the consent's "Térképek" (`consent/`): a placeholder saying whose it is, with
 * the way to load it, until then. The apps ask no consent and load nothing that needs it.
 */
function BehindConsent({ osm, children }: { osm?: boolean; children: React.ReactNode }) {
  const consent = useConsent();
  if (!consent.asks) return null;
  if (!consent.maps) {
    return (
      <div className="grid justify-items-center gap-2 rounded-lg border border-dashed bg-muted/30 px-4 py-6 text-center text-sm text-muted-foreground">
        <MapIcon className="size-5" aria-hidden />
        {osm ? (
          <FormattedMessage
            defaultMessage="The map loads from OpenStreetMap, which then sees your IP address."
            description="Race page: placeholder where the map of all venues would be, before maps are allowed"
          />
        ) : (
          <FormattedMessage
            defaultMessage="The map is Google's, which may set cookies."
            description="Race page: placeholder where the venue's map would be, before maps are allowed"
          />
        )}
        <Button type="button" size="sm" variant="outline" onClick={() => consent.allow("maps")}>
          <FormattedMessage defaultMessage="Show the map" description="Race page: loads the venue's map, allowing maps" />
        </Button>
      </div>
    );
  }
  return children;
}

/** Every venue on one map (`VenuesMap`), loaded only when shown: Leaflet is not small. */
const VenuesMap = lazy(() => import("./VenuesMap"));

/** A venue's coordinates as numbers, where it has a pair that is a place on Earth. */
function placed(v: Venue): { lat: number; lon: number } | null {
  const lat = Number(String(v.lat ?? "").replace(",", "."));
  const lon = Number(String(v.lon ?? "").replace(",", "."));
  if (!v.lat || !v.lon || !Number.isFinite(lat) || !Number.isFinite(lon)) return null;
  return Math.abs(lat) <= 90 && Math.abs(lon) <= 180 ? { lat, lon } : null;
}

/** One venue's map: Google's free Embed API, which shows one place. */
function VenueMap({ venue }: { venue: Venue }) {
  return (
    <BehindConsent>
      <GoogleMap venue={venue} />
    </BehindConsent>
  );
}

function GoogleMap({ venue }: { venue: Venue }) {
  return (
    <iframe
      title={venue.name}
      src={mapEmbedUrl(venue)}
      className="aspect-[4/3] w-full rounded-lg border sm:aspect-video"
      loading="lazy"
      referrerPolicy="no-referrer-when-downgrade"
    />
  );
}

/**
 * Where it is held — the race's place, and each round's own — with a map: every venue on one
 * OpenStreetMap where two or more have coordinates (Google's free map shows one place), else
 * Google's map of the first that can be found.
 */
export function VenuesSection({ venues, rounds, className }: { venues: Venue[]; rounds: RoundInfo[]; className?: string }) {
  const intl = useIntl();
  if (!venues.length) return null;
  const groups = byRound(venues, rounds);
  const mapped = venues.find((v) => (v.lat && v.lon) || v.address);
  const roundName = new Map(rounds.map((r) => [r.id, r.name]));
  const onTheMap = venues.flatMap((v) => {
    const at = placed(v);
    const detail = (v.round && roundName.get(v.round)) || v.address || undefined;
    return at ? [{ name: v.name, detail, ...at }] : [];
  });
  return (
    <Section className={className} icon={<MapPinIcon className="size-4 text-primary" aria-hidden />} title={<FormattedMessage defaultMessage="Venues" description="Race page: heading over its venues" />}>
      {/* The map beside the list when the section is wide enough for both. */}
      <div className="grid gap-3 @2xl:grid-cols-2 @2xl:items-start">
        {onTheMap.length >= 2 ? (
          <BehindConsent osm>
            <Suspense fallback={<div className="aspect-[4/3] w-full rounded-lg border bg-muted/30 sm:aspect-video" />}>
              <VenuesMap
                venues={onTheMap}
                title={intl.formatMessage({ defaultMessage: "Map of the venues", description: "Race page: accessible name of the map showing every venue" })}
              />
            </Suspense>
          </BehindConsent>
        ) : mapped ? (
          <VenueMap venue={mapped} />
        ) : null}
        <div>
          {groups.map((g) => (
            <div key={g.round?.id ?? "race"} className="mt-4 first:mt-0">
              <GroupHeading round={g.round} alone={groups.length === 1} />
              <ul className="grid gap-2">
                {g.items.map((v) => (
                  <li key={v.id ?? v.name} className="flex items-start justify-between gap-3">
                    <span className="grid min-w-0">
                      <span className="font-medium">{v.name}</span>
                      {v.address ? <span className="text-sm text-muted-foreground">{v.address}</span> : null}
                      {v.lat && v.lon ? (
                        <span className="font-mono text-xs text-muted-foreground">
                          {v.lat}, {v.lon}
                        </span>
                      ) : null}
                    </span>
                    {/* Plain links: no key, no cookies until the visitor follows one. */}
                    <a
                      href={`https://www.google.com/maps/dir/?api=1&destination=${encodeURIComponent(mapsQuery(v))}`}
                      target="_blank"
                      rel="noreferrer noopener"
                      className="inline-flex shrink-0 items-center gap-1 rounded-md border px-2 py-1 text-xs hover:bg-accent"
                    >
                      <NavigationIcon className="size-3.5" aria-hidden />
                      <FormattedMessage defaultMessage="Directions" description="Race page: route planning to a venue" />
                    </a>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </div>
      </div>
    </Section>
  );
}

function size(bytes: number) {
  return bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

/** The documents its organisers put up, opened in a tab of their own. */
export function DocumentsSection({ event, className }: { event: PublicEvent; className?: string }) {
  const base = useCloudBase();
  const documents = event.documents ?? [];
  if (!documents.length) return null;
  const groups = byRound(documents, event.rounds ?? []);
  // A protected race's password goes along, as a link cannot send the header (`?key=`).
  const key = eventPassword(event.slug) ?? eventPassword(event.id);
  const href = (d: EventDocument) =>
    `${base}/api/events/${encodeURIComponent(event.id)}/documents/${encodeURIComponent(d.id)}${key ? `?key=${encodeURIComponent(key)}` : ""}`;
  // A race only some may read: a plain link carries no sign-in, so the file is fetched as the
  // page's own requests are, then shown — in a tab opened at the press, which no blocker stops.
  const open = (d: EventDocument) => async (click: React.MouseEvent) => {
    if (event.visibility === "public") return;
    click.preventDefault();
    const tab = window.open("", "_blank");
    try {
      const { data } = await apis.online.get<Blob>(href(d), { responseType: "blob" });
      const url = URL.createObjectURL(data);
      if (tab) tab.location.href = url;
      else window.location.href = url;
    } catch {
      tab?.close();
    }
  };
  return (
    <Section className={className} icon={<FileTextIcon className="size-4 text-primary" aria-hidden />} title={<FormattedMessage defaultMessage="Documents" description="Race page: heading over its documents" />}>
      {groups.map((g) => (
        <div key={g.round?.id ?? "race"} className="mt-4 first:mt-0">
          <GroupHeading round={g.round} alone={groups.length === 1} />
          <ul className="grid gap-1.5">
            {g.items.map((d) => {
              const picture = !d.name.toLowerCase().endsWith(".pdf");
              const Icon = picture ? ImageIcon : FileTextIcon;
              return (
                <li key={d.id}>
                  <a href={href(d)} target="_blank" rel="noreferrer noopener" onClick={open(d)} className="group flex items-start gap-2">
                    <Icon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />
                    <span className="grid min-w-0">
                      <span className="font-medium underline-offset-4 group-hover:underline">{d.title}</span>
                      <span className="truncate text-xs text-muted-foreground">
                        {d.name} · {size(d.size)}
                      </span>
                    </span>
                  </a>
                </li>
              );
            })}
          </ul>
        </div>
      ))}
    </Section>
  );
}

/** Where else it is found: the named links, grouped by round. */
export function LinksSection({ links, rounds, className }: { links: NamedLink[]; rounds: RoundInfo[]; className?: string }) {
  if (!links.length) return null;
  const groups = byRound(links, rounds);
  return (
    <Section className={className} icon={<LinkIcon className="size-4 text-primary" aria-hidden />} title={<FormattedMessage defaultMessage="Links" description="Race page: heading over its links" />}>
      {/* The groups side by side when the section is wide enough. */}
      <div className="grid gap-4 @2xl:grid-cols-[repeat(auto-fit,minmax(12rem,1fr))]">
      {groups.map((g) => (
        <div key={g.round?.id ?? "race"}>
          <GroupHeading round={g.round} alone={groups.length === 1} />
          <ul className="grid gap-1.5">
            {g.items.map((l, i) => (
              <li key={i}>
                <a href={l.url} target="_blank" rel="noreferrer noopener" className="group inline-flex max-w-full items-center gap-1.5">
                  <ExternalLinkIcon className="size-3.5 shrink-0 text-muted-foreground" aria-hidden />
                  <span className="truncate font-medium underline-offset-4 group-hover:underline">{l.title}</span>
                </a>
              </li>
            ))}
          </ul>
        </div>
      ))}
      </div>
    </Section>
  );
}
