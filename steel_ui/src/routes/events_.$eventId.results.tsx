import { useNow } from "@/lib/now";
import { createFileRoute, Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";
import { InfoIcon, MonitorIcon } from "lucide-react";
import { type ReactNode } from "react";
import { EventPasswordGate } from "@/components/EventPasswordGate";

import { type EventSummary, canRecord } from "@/api/events";
import { useEventPlugins, type PluginSummary } from "@/api/plugins";
import { usePublicEvent, type PublicEvent } from "@/api/publicEvents";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { RelativeTime } from "@/components/RelativeTime";
import { FormatMount } from "@/formats/FormatMount";
import { isNativeFormat } from "@/formats";
import { validatePluginSearch, type PluginSearch } from "@/formats/api";
import { useRaceHead } from "@/lib/raceHead";
import { usePageTitle } from "@/lib/windowTitle";
import { nativeFormat } from "@/formats";

/**
 * A race's results, for anybody with the link.
 *
 * # Why this route escapes the event layout
 *
 * The `events_` prefix takes this out from under `events.$eventId.tsx`, which is the shell
 * an event is *operated* from: the section rail, the phone's tab bar, the outbox banner,
 * the write-route banner. None of that belongs on a page a spectator opens — half of it is
 * about which machine is running the race, which is not a spectator's problem, and the
 * other half links to screens they cannot open.
 *
 * # What is on it
 *
 * The event's name, and the format's own public screens. The stage lives in the URL beside
 * the class, so a link is to one table of one class and comes back to it — a phone at a
 * finish is opened, locked, and opened again, and it should not land on the front page
 * each time.
 */
export const Route = createFileRoute("/events_/$eventId/results")({
  // `stage` alongside the plugin's own parameters. It is the route's, not the plugin's:
  // the operating screens give each stage an address of its own, and this page — which is
  // one address — keeps it here instead.
  validateSearch: (
    search: Record<string, unknown>,
  ): PluginSearch & { stage?: string; competitor?: string; key?: string } => {
    const out: PluginSearch & { stage?: string; competitor?: string; key?: string } =
      validatePluginSearch(search);
    // A password-protected event's password, carried by the link an organiser sends.
    const key = search.key;
    if (typeof key === "string" && key.length > 0 && key.length <= 100) out.key = key;
    const stage = search.stage;
    if (typeof stage === "string" && stage.length > 0 && stage.length <= 64) out.stage = stage;
    // Where a QR code on a printed slip lands: one runner's own result.
    const competitor = search.competitor;
    if (typeof competitor === "string" && competitor.length > 0 && competitor.length <= 128) {
      out.competitor = competitor;
    }
    return out;
  },
  head: () => ({ meta: [{ title: "Results · steel" }] }),
  component: PublicResultsPage,
});

function PublicResultsPage() {
  return (
    <div className="mx-auto w-full max-w-5xl px-4 py-6 lg:px-6">
      <ResultsPasswordGate>
        <Boundary fallback={<DelayedFallback className="py-16" />} renderError={NotPublished}>
          <PublicResults />
        </Boundary>
      </ResultsPasswordGate>
    </div>
  );
}

/** The results' own words around the shared password question. */
function ResultsPasswordGate({ children }: { children: ReactNode }) {
  const { eventId } = useParams({ from: "/events_/$eventId/results" });
  const search = useSearch({ from: "/events_/$eventId/results" });
  return (
    <EventPasswordGate
      eventId={eventId}
      linkKey={search.key}
      title={<FormattedMessage defaultMessage="These results need a password" description="Heading of the password form on a protected results page" />}
      submit={<FormattedMessage defaultMessage="Show the results" description="Submits the password on a protected results page" />}
    >
      {children}
    </EventPasswordGate>
  );
}

/**
 * What an anonymous visitor sees when there is nothing here for them.
 *
 * One sentence for both "no such event" and "not published", because the server answers
 * both with a 404 on purpose — a 403 would confirm that a private race exists, and
 * somebody could learn what an organisation is running by trying ids. So the page cannot
 * tell them apart either, and pretending to would be a worse answer than this one.
 */
function NotPublished() {
  return (
    <div className="py-16 text-center">
      <h1 className="text-lg font-semibold">
        <FormattedMessage
          defaultMessage="These results are not published"
          description="Heading when a public results link does not resolve"
        />
      </h1>
      <p className="mx-auto mt-2 max-w-prose text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="There is no published event at this address. It may never have been published, it may have been made private again, or the link may be wrong. If you are helping to run this race, sign in and open it from your events."
          description="Body when a public results link does not resolve"
        />
      </p>
      <Link to="/events" className="mt-4 inline-block text-sm underline">
        <FormattedMessage
          defaultMessage="See the races that are published"
          description="Link from the empty results page to the public directory"
        />
      </Link>
    </div>
  );
}

function PublicResults() {
  const now = useNow();
  const { eventId } = useParams({ from: "/events_/$eventId/results" });
  const search = useSearch({ from: "/events_/$eventId/results" });
  const navigate = useNavigate();
  const intl = useIntl();

  const { data: event } = usePublicEvent(eventId);
  const { data: plugins } = useEventPlugins(eventId);
  const parsedDay = event.date ? new Date(`${event.date}T00:00:00`) : null;
  const raceDay = parsedDay && !Number.isNaN(parsedDay.getTime()) ? parsedDay : null;
  // On the format's start list the page is a start list, and says so (`publicLinks`).
  const startList =
    Boolean(search.stage) && search.stage === nativeFormat(event.schema?.plugin_id)?.publicLinks?.startListStage;
  usePageTitle([
    event.name,
    startList
      ? intl.formatMessage({
          defaultMessage: "Start list",
          description: "Browser tab title of a race's public start list, after the race's name",
        })
      : intl.formatMessage({
          defaultMessage: "Results",
          description: "Browser tab title of a race's public results page, after the race's name",
        }),
  ]);
  useRaceHead(event, "results");

  // Only the bundles with something to publish, and among them the event's own format
  // first: what a race hands out is its results, and an accompanying plugin's screens are
  // a footnote to them.
  const publishing = plugins
    .filter((p) => (p.manifest.stages ?? []).some((s) => s.public))
    .sort((a, b) =>
      a.id === event.schema?.plugin_id ? -1 : b.id === event.schema?.plugin_id ? 1 : 0,
    );

  return (
    <div className="grid gap-5">
      <header className="grid gap-1">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <h1 className="text-2xl font-semibold tracking-tight">{event.name}</h1>
          <div className="flex flex-wrap gap-2">
          <Link
            to="/events/$eventId/info"
            params={{ eventId }}
            className="inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-sm hover:bg-accent"
          >
            <InfoIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="About the competition" description="Link from the public results page to the competition's own page" />
          </Link>
          {/* The same results, laid out for a screen at the venue. */}
          <Link
            to="/events/$eventId/results/tv"
            params={{ eventId }}
            className="inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-sm hover:bg-accent"
          >
            <MonitorIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="TV view" description="Link from the public results page to its layout for a television" />
          </Link>
          </div>
        </div>
        <p className="text-sm text-muted-foreground">
          {/* The day the race is run. It said when the event was *made* — "the day before
              yesterday" over a race happening the day after tomorrow. */}
          {startList ? (
            <FormattedMessage defaultMessage="Start list" description="Subheading of the public results page on its start list" />
          ) : raceDay ? (
            <FormattedMessage
              defaultMessage="Results · {day}"
              description="Subheading of the public results page: the word Results and the day the race is run"
              values={{ day: <time dateTime={event.date ?? ""}>{intl.formatDate(raceDay, { dateStyle: "long" })}</time> }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="Results"
              description="Subheading of the public results page when the event has no date"
            />
          )}
        </p>
      </header>

      {event.venue_quiet_seconds ? (
        <p className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
          <FormattedMessage
            defaultMessage="The finish last sent anything {when} — the venue may be without internet. What is below is the race as it stood then."
            description="On the public results page, when the machine running the race has not reached the cloud for a while"
            values={{
              when: <RelativeTime at={new Date(now - event.venue_quiet_seconds * 1000).toISOString()} />,
            }}
          />
        </p>
      ) : null}

      {publishing.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="This race does not publish results."
            description="Shown when a public event runs a format with no public stages"
          />
        </p>
      ) : (
        publishing.map((plugin) => (
          <PublicFormat
            key={plugin.id}
            event={event}
            plugin={plugin}
            stage={search.stage ?? null}
            onOpenStage={(id) =>
              void navigate({
                to: "/events/$eventId/results",
                params: { eventId },
                // `replace`, so moving between the results and the start list four times
                // does not put four entries in the history to walk back out of.
                replace: true,
                search: (prev) => ({ ...prev, stage: id }),
              })
            }
          />
        ))
      )}

    </div>
  );
}

/**
 * One publishing plugin, mounted read-only.
 *
 * `FormatMount` wants the event shape the operating screens carry, and this page has the
 * smaller published one. The gap is filled here rather than by widening what the server
 * publishes: `viewer` is the role a page with no writes on it needs, and the fields that
 * would be missing — the membership roll, the org grants — are ones the plugin is not
 * given anyway.
 */
function PublicFormat({
  event,
  plugin,
  stage,
  onOpenStage,
}: {
  event: PublicEvent;
  plugin: PluginSummary;
  stage: string | null;
  onOpenStage: (id: string) => void;
}) {
  const asSummary: EventSummary = {
    id: event.id,
    name: event.name,
    slug: event.slug,
    role: "viewer",
    members: [],
    org_grants: [],
    visibility: "public",
    demo: false,
    local_only: false,
    active_stage: event.active_stage ?? undefined,
    accepting_readouts: event.accepting_readouts,
    created_at: event.created_at,
    touched_at: "",
    schema: event.schema ?? undefined,
  } as EventSummary;

  // A build that does not carry this format has nothing to draw. A spectator is reading the
  // cloud's copy, which by definition has every format it publishes — so this is the case of
  // an old venue machine serving a public page, and it says so rather than showing an empty
  // table.
  if (!isNativeFormat(plugin.id)) return null;

  return (
    <Boundary fallback={<DelayedFallback className="py-8" />}>
      <FormatMount
        event={asSummary}
        plugin={plugin}
        stage={stage}
        isPublic
        organises={Boolean(event.role) && canRecord(event.role!)}
        openStage={onOpenStage}
      />
    </Boundary>
  );
}
