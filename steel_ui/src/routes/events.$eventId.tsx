import { onAMachine } from "@/lib/environment";
import { EventSync } from "@/components/EventSync";
import { MigrationBlockedDialog } from "@/components/EventVersion";
import { useEffect, useRef } from "react";
import { createFileRoute, Outlet, useParams } from "@tanstack/react-router";

import { useBringBack, useEvent, type EventSummary } from "@/api/events";
import { useRecordStationReads, useRecordBrowserStationReads } from "@/api/stationReads";
import { setStationMode, useStationMode } from "@/api/stationMode";
import { useHasStartDesk } from "@/api/plugins";
import { useStartTicksWithNotice } from "@/api/startTicks";
import { EarlyArrivalDialog } from "@/components/EarlyArrivalDialog";
import { CardAtStartDialog } from "@/components/CardAtStartDialog";
import { HiredCardDialog } from "@/components/HiredCardDialog";
import { useStationStream } from "@/api/stationStream";
import { useEventSectionLabel } from "@/components/eventSection";
import { useReplayHooks } from "@/lib/replayHooks";
import { usePageTitle } from "@/lib/windowTitle";
import { FormattedMessage } from "react-intl";

import { useActingOrg, useActingOrgId } from "@/api/acting";
import { Boundary } from "@/components/Boundary";
import { EventNav } from "@/components/EventNav";
import { DelayedFallback } from "@/components/DelayedFallback";
import { ArchivedRace } from "@/components/ArchivedRace";
import { CloudLinkBanner } from "@/components/CloudLinkBanner";
import { Banner, StackedBanners } from "@/components/BannerStack";
import { FooterSlot } from "@/components/FooterSlot";
import { OutboxBanner } from "@/components/OutboxBanner";
import { RaceElsewhere } from "@/components/RaceElsewhere";
import { StorageWarning } from "@/components/StorageWarning";
import { WriteRouteBanner } from "@/components/WriteRouteBanner";

/**
 * The shell every page of one event sits inside: who this event is, and the nav.
 *
 * The header and nav are here rather than repeated per page so they cannot drift, and
 * so switching section does not re-render the identity of the thing being edited — the
 * name stays put and only the panel changes, which is what makes this read as one
 * screen rather than five pages that happen to be about the same event.
 *
 * # Why this one is full width
 *
 * The rest of the site is a centred column, which is right for reading. An event is not
 * read, it is *operated*: the screens under here are a start list of two hundred rows and
 * a results table of the same, and a centred column throws away half a laptop screen and
 * wraps the columns that matter. So this route breaks out of the column and runs edge to
 * edge, with the sections in a rail down the side.
 */
export const Route = createFileRoute("/events/$eventId")({
  component: EventLayout,
});

function EventLayout() {
  const { eventId } = useParams({ from: "/events/$eventId" });
  // Another organisation is another answer: a refusal as the old one is not kept (`api/acting`).
  const acting = useActingOrgId();
  return (
    <Boundary
      key={acting ?? ""}
      fallback={<DelayedFallback className="px-6 py-16" />}
      // A machine following this race and unable to load it — no internet — can say where the
      // race is running instead.
      // Anywhere else, the likeliest reason is the organisation this person acts as.
      afterError={onAMachine() ? <RaceElsewhere eventId={eventId} /> : <ActingHint />}
    >
      <EventShell />
    </Boundary>
  );
}

/**
 * An archived race has no live screens — its data is in the archive. Opening this, the organiser
 * view, asks for it back once (`archive/return`): somebody who holds a role on it waits a second or
 * two and carries on; anybody else is refused and sees `ArchivedRace`. Its page and results, outside
 * this view, never bring it back.
 */
function EventShell() {
  const { eventId } = useParams({ from: "/events/$eventId" });
  const { data: event } = useEvent(eventId);
  if (event?.archived) return <ArchivedOrBack event={event} />;
  return <LiveEventShell />;
}

function ArchivedOrBack({ event }: { event: EventSummary }) {
  const bringBack = useBringBack(event.id);
  const asked = useRef(false);
  useEffect(() => {
    if (asked.current) return;
    asked.current = true;
    bringBack.mutate();
  }, [bringBack]);
  if (bringBack.isError) return <ArchivedRace event={event} />;
  return (
    <div className="grid place-items-center gap-2 px-4 py-16 text-sm text-muted-foreground">
      <DelayedFallback />
      <FormattedMessage
        defaultMessage="Bringing the race back from the archive…"
        description="While an archived race is brought back for its organiser"
      />
    </div>
  );
}

function LiveEventShell() {
  const { eventId } = useParams({ from: "/events/$eventId" });
  const { data: event } = useEvent(eventId);

  // Cards read on this machine's station go onto this event, from whichever screen of it
  // is open — the finish, the start list, the results. Here rather than on the station
  // card, because somebody at the download tent watches a results table while cards
  // arrive, and a read is not allowed to depend on which page they happened to leave up.
  // Only on a page an app served: a browser somewhere else has no station behind it.
  // At the start the same reader ticks runners off instead (`api/stationMode`).
  // An event with no start desk reads cards out, whatever this device was last set to: a
  // reader left on the start from yesterday's race would tick nobody off here and read no
  // card either. Put back for good on opening it, and read as readout until then.
  const startDesk = useHasStartDesk(eventId);
  const chosenMode = useStationMode();
  useEffect(() => {
    if (startDesk === false && chosenMode === "start") setStationMode("readout");
  }, [startDesk, chosenMode]);
  const mode = startDesk === false ? "readout" : chosenMode;
  const tick = useStartTicksWithNotice(eventId);
  useRecordStationReads(eventId, onAMachine(), "online", mode === "start" ? (card) => void tick(card) : undefined);
  // And a station plugged into the computer or phone this page is open on, read by the page.
  useRecordBrowserStationReads(eventId, !onAMachine(), mode === "start" ? (card) => void tick(card) : undefined);
  // A replay's station (`lib/replayHooks`), off unless the harness switched it on.
  useReplayHooks(eventId, (card) => void tick(card));

  // And they arrive by stream rather than on the next poll — one connection per page, opened
  // here beside the thing that consumes it. A card read has to reach the screen while the
  // runner is still holding the stick; see `api/stationStream`, which also says why this is
  // not an `EventSource` and why the poll is still there behind it.
  useStationStream(onAMachine());

  // Which race, and which page of it. This is what a second window is identified by (see
  // `lib/windowTitle.ts`), and it is set here rather than in each route's own `head`
  // because this is the only place that knows the event's name.
  const section = useEventSectionLabel(event);
  usePageTitle([event?.name, section]);

  return (
    <div className="flex min-h-full flex-col lg:min-h-0 lg:flex-1">
      {/* A runner at the start before their call: the reader does not wait for the Start
          check page to be open, so the question is asked on every page of the event. */}
      {/* One request keeps this event's data current for every screen of it — docs/SYNC.md. */}
      <EventSync eventId={event.id} slug={event.slug} />
      <EarlyArrivalDialog eventId={eventId} />
      {/* And a card at the start that no entry holds: whose it is, or a new entry. */}
      <CardAtStartDialog eventId={eventId} />
      <HiredCardDialog eventId={eventId} />
      {/* An update this version could not run by itself on the event's data. */}
      <MigrationBlockedDialog event={event} />
      {/* No title bar here: the application's own bar becomes this event's bar while
          one is open — its name, its badges, the way out — so the screen is not spending
          two rows telling somebody what they already know they are looking at. */}
      {/* Under the header and above everything else: a change that has been accepted
          but not applied looks exactly like one that has been applied, and the operator
          has to be told which they are looking at. */}
      {/* Above the outbox: a machine that cannot write is a bigger problem than a
          change that has not been collected, and the two look alike from a distance. */}
      {/* All four join the stack under the header, one shown at a time (`BannerStack`), in
          this order of importance. */}
      <StackedBanners>
        <Banner>
          <StorageWarning />
        </Banner>
        {/* The uplink gone, on the machine running the race: it carries on, and somebody here
            can see to the router. */}
        <Banner>
          <CloudLinkBanner event={event} />
        </Banner>
        <Banner>
          <OutboxBanner event={event} />
        </Banner>
        {/* And where what is typed next will go, which is a different question from what
            is already waiting. */}
        <Banner>
          <WriteRouteBanner event={event} />
        </Banner>
      </StackedBanners>

      {/* **Two columns under the bar, each scrolling by itself**, from `lg` up: the rail and
          the page, with the site's footer at the page's end. Nothing here is sticky, so nothing
          slides under the bar or under a drawer; below `lg` there is no rail and the window
          scrolls as everywhere else. */}
      <div className="flex min-w-0 flex-1 flex-col lg:min-h-0 lg:flex-row">
        <EventNav event={event} />
        {/* **Isolated**, as the rail beside it is: whatever a page layers inside itself stays
            under the bar (z-30) and under a dialog (z-50) — the tabs of the history page were
            seen drawn over both. */}
        <div
          id="event-content"
          data-scroll-restoration-id="event-content"
          className="flex min-w-0 flex-1 flex-col lg:min-h-0 lg:overflow-y-auto"
        >
          <div className="isolate flex-1 px-4 py-4 lg:px-6 lg:py-5">
            <Outlet />
          </div>
          <FooterSlot />
        </div>
      </div>

    </div>
  );
}

/** Under a race that would not open: which organisation this person acts as, and where to change it. */
function ActingHint() {
  const { org, administrator, orgs, canAdminister } = useActingOrg(true);
  if (orgs.length + (canAdminister ? 1 : 0) < 2) return null;
  return (
    <p className="max-w-prose text-sm text-muted-foreground">
      <FormattedMessage
        defaultMessage="You are acting as {who}. If the race belongs to another of your organisations, choose it in the account menu at the top right."
        description="Under a race that would not open: the organisation the person acts as may be the reason"
        values={{
          who: (
            <strong>
              {administrator ? (
                <FormattedMessage defaultMessage="Administrator" description="Account button: the person acts as the deployment's administrator" />
              ) : (
                (org?.name ?? "—")
              )}
            </strong>
          ),
        }}
      />
    </p>
  );
}

