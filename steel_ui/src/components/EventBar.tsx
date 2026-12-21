import { SuperAdminBadge } from "@/components/SuperAdmin";
import { Link, useNavigate } from "@tanstack/react-router";
import { ArrowLeftIcon, GlobeIcon, MenuIcon } from "lucide-react";
import { useState } from "react";
import { useBarHeightRef } from "@/lib/barHeight";
import { FormattedMessage, useIntl } from "react-intl";

import { useEvent } from "@/api/events";
import { useConfirm } from "@/components/Confirm";
import type { User } from "firebase/auth";

import { AccountMenu } from "@/components/AccountMenu";
import {
  DemoBadge,
  LocalOnlyBadge,
  RoleBadge,
  VisibilityIcon,
} from "@/components/EventRoles";
import { EventNav } from "@/components/EventNav";
import { EventWindowButton } from "@/components/EventWindows";
import { JobQueueButton } from "@/components/JobQueueButton";
import { ChooseRoundOnCardRead } from "@/components/ChooseRoundOnCardRead";
import { PrinterPill } from "@/components/PrinterPill";
import { ReportDialog, ReportProblemButton, ReportProblemRow } from "@/components/ReportProblemButton";
import { StationPill } from "@/components/StationPill";
import { SyncPill } from "@/components/SyncPill";
import { Button } from "@/components/ui/button";
import {
  Drawer,
  DrawerContent,
  DrawerDescription,
  DrawerHeader,
  DrawerTitle,
  DrawerTrigger,
} from "@/components/ui/drawer";

/**
 * The application's bar while an event is open — which is to say, the event's own bar.
 *
 * Everything general goes: organisations, the status page, the admin surface. Not to save
 * room but because they are a different job. Somebody with an event open is running a
 * race, and a bar offering to take them to the organisation directory is a bar offering
 * to lose their place. What is left is the event, the state of the thing plugged into
 * this machine, and one way out.
 *
 * # Leaving asks
 *
 * The way out is a real decision, so it is confirmed. Not because leaving destroys
 * anything — nothing here is unsaved — but because an event is a context, and dropping
 * out of it by brushing a back arrow at the finish tent means finding your way back
 * through a list while cards are waiting.
 */
export function EventBar({
  eventId,
  account,
  children,
}: {
  eventId: string;
  /** Who is signed in, for the avatar at the end of the bar. Absent for a venue helper. */
  account?: { user: User; onSignOut: () => void } | null;
  children?: React.ReactNode;
}) {
  const intl = useIntl();
  const confirm = useConfirm();
  const [menuOpen, setMenuOpen] = useState(false);
  const [reporting, setReporting] = useState(false);
  const navigate = useNavigate();
  const { data: event } = useEvent(eventId);
  const barRef = useBarHeightRef();

  const leave = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Leave “{name}”?",
          description: "Title of the leave-event confirmation",
        },
        { name: event.name },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "You go back to the list of events. Nothing is lost — everything typed here is already saved — but you will have to pick this event again.",
        description: "Body of the leave-event confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Leave",
        description: "Button leaving the current event",
      }),
    });
    if (ok) navigate({ to: "/events" });
  };

  // `top-0`, not an offset by the status-bar inset. The bar pads its *contents* down with
  // `safe-top` and lets its own background sit behind the clock, which is what an
  // edge-to-edge Android app should look like — and it is what the general bar does, so
  // the two agree.
  //
  // Sticking at the inset *as well* was the bug: the box started one status bar down,
  // leaving a strip of page scrolling past above it, and then padded its contents another
  // status bar below that. Opening an event on a phone gained a band of empty space the
  // width of the screen that no other page had.
  return (
    <header ref={barRef} className="safe-top sticky top-0 z-30 border-b bg-card">
      {/* **Two rows below `lg`**: the way out, the name and the account on the first, the
          state of the race (jobs, sync, the station and its round, the printer) on a second of
          its own, where each has room to say what it is. One row from `lg` up. The bar
          publishes its height for whatever keeps clear of it (`lib/barHeight.ts`). */}
      <div className="flex flex-wrap items-center gap-x-2 px-3 lg:h-14 lg:flex-nowrap lg:px-4">
        {/* From `lg` up, where the bar has room and there is no menu to put it in.
            Below that it is the last item of the menu instead: a phone's bar is thumbed
            at while walking, and the control that drops you out of the event should not
            be the one nearest the edge — see the menu's footer below. */}
        <Button
          variant="ghost"
          size="sm"
          onClick={event.archived ? () => navigate({ to: "/events" }) : leave}
          className={event.archived ? "inline-flex" : "hidden lg:inline-flex"}
          aria-label={intl.formatMessage({
            defaultMessage: "Leave this event",
            description: "Label of the button that leaves the current event",
          })}
        >
          <ArrowLeftIcon className="size-4" aria-hidden />
          <span className="hidden sm:inline">
            <FormattedMessage
              defaultMessage="Events"
              description="Events page heading"
            />
          </span>
        </Button>

        {/* Everywhere in this event, on a phone — and **first in the row**, where a
            right-handed thumb reaches without crossing the screen.

            **A drawer, and the only navigation a phone has.** There was a tab bar along
            the bottom as well, carrying the overview and the first few of the format's
            stages with the rest behind "All sections". Two navigations for one set of
            destinations is two places to look and two things to keep in step, and the one
            along the bottom could never hold more than a handful — so the sections a race
            actually needs late in the day (settings, access, the history, the exchange)
            were always the ones behind the overflow. This is every section, in the groups
            the rail uses, from the corner the panel comes out of. */}
        <Drawer open={menuOpen} onOpenChange={setMenuOpen}>
          <DrawerTrigger asChild>
            <Button
              variant="ghost"
              size="sm"
              className="shrink-0 lg:hidden"
              aria-label={intl.formatMessage({
                defaultMessage: "Sections of this event",
                description:
                  "Label of the button opening the event menu on a phone",
              })}
            >
              <MenuIcon className="size-5" />
            </Button>
          </DrawerTrigger>
          <DrawerContent side="left">
            <DrawerHeader>
              <DrawerTitle>{event.name}</DrawerTitle>
              <DrawerDescription>
                <FormattedMessage
                  defaultMessage="Every section of this event"
                  description="Subheading of the event drawer on a phone"
                />
              </DrawerDescription>
            </DrawerHeader>
            {/* Closing on choice: this is navigation, and a panel still covering the page
                it just took you to is one more tap for nothing.

                `flex-1` and its own scroll, so a long event scrolls the sections and not
                the header and the way out with them — those stay where a thumb left them. */}
            <div className="-mx-2 min-h-0 flex-1 overflow-y-auto px-2" onClick={() => setMenuOpen(false)}>
              <EventNav event={event} layout="list" />
            </div>
            {/* `empty:hidden`: what goes here is the bar's own controls, and on a phone
                most of them draw nothing — a station that is not connected, a printer that
                is not chosen. An empty bordered row is a rule across the panel with nothing
                under it. */}
            <div className="flex shrink-0 items-center gap-2 border-t pt-3 empty:hidden empty:border-0 empty:pt-0">
              {children}
            </div>
            {/* The way out, last and on its own.

                It used to be a back arrow in the top-left corner of the bar, which is
                where a phone puts "up" and where a thumb goes by habit — so the one
                control that abandons the event was the easiest one on the screen to hit
                by accident. Down here it is deliberate: past every section, under a rule,
                and it still asks before it goes. */}
            <div className="shrink-0 border-t pt-3">
              <ReportProblemRow
                onPress={() => {
                  setMenuOpen(false);
                  setReporting(true);
                }}
              />
              <Button
                variant="ghost"
                className="w-full justify-start text-muted-foreground"
                onClick={() => {
                  setMenuOpen(false);
                  void leave();
                }}
              >
                <ArrowLeftIcon className="size-4" aria-hidden />
                <FormattedMessage
                  defaultMessage="Leave this event"
                  description="Menu item that leaves the current event, at the foot of the phone menu"
                />
              </Button>
            </div>
          </DrawerContent>
        </Drawer>

        {/* The name is a link to the event's own landing page: the one navigation everybody
            tries first, and the thing this bar is about. What kind of event it is sits
            right after it — a practice one, a private one — because those describe the
            name, and the name gives way first when the bar runs out of room. */}
        <div className="flex h-14 min-w-0 flex-1 items-center gap-2">
          <Link
            to="/events/$eventId"
            params={{ eventId }}
            activeOptions={{ exact: true }}
            className="min-w-0 truncate text-base font-semibold tracking-tight hover:underline"
          >
            {event.name}
          </Link>
          {/* Not on a phone, where the name needs every pixel the bar has left. */}
          <span className="hidden sm:contents">
            <DemoBadge demo={event.demo} />
            {/* Here only because they administer the deployment — see `SuperAdmin.tsx`. */}
            <SuperAdminBadge show={Boolean(event.as_super_admin)} />
            <VisibilityIcon visibility={event.visibility} />
            {/* The competition as everybody else sees it. */}
            <Link
              to="/events/$eventId/info"
              params={{ eventId }}
              className="inline-flex items-center rounded-md p-1 text-muted-foreground hover:bg-accent hover:text-foreground"
              title={intl.formatMessage({ defaultMessage: "The competition's public page", description: "Event bar: link to the competition's own page" })}
              aria-label={intl.formatMessage({ defaultMessage: "The competition's public page", description: "Event bar: link to the competition's own page" })}
            >
              <GlobeIcon className="size-4" aria-hidden />
            </Link>
          </span>
          <span className="hidden md:contents">
            <LocalOnlyBadge localOnly={event.local_only} />
          </span>
        </div>

        {/* The station is here rather than on a page, because "is the reader listening"
            is a question asked from whichever screen somebody is on. */}
        {/* The state of the finish, in two parts: whether the reader is listening, and
            which round what it hears is filed under. */}
        {/* Beside the station, because both answer "is something happening that I am not
            watching" — one about the reader on the desk, one about the server. */}
        {/* An archived race has no finish, no sync and no jobs — its data is in the archive
            (`ArchivedRace`), and asking for any of it is a refusal. */}
        {!event.archived && (
          <div className="order-last flex w-full flex-wrap items-center justify-center gap-2 pb-2 lg:order-none lg:w-auto lg:flex-nowrap lg:justify-end lg:pb-0">
        <JobQueueButton eventId={eventId} />
        {/* Where the race is kept in step, first of the three: it is what decides where the
            station's reads and the printer's slips are written. */}
        <SyncPill eventId={eventId} />
        {/* The reader and the round its reads are filed under, as one pill and one dialog. */}
        <StationPill eventId={eventId} demo={Boolean(event.demo)} />
        {/* And the other half of the finish: whether the slip is going to come out. Beside
            the station because they are one question asked twice — is the chain from a card
            to a piece of paper working — and both are asked from whatever screen somebody
            is on. */}
        <PrinterPill eventId={eventId} />
        {/* Renders nothing until a card is read with no round chosen, and then it is the
            only thing on the screen — see `ChooseRoundOnCardRead`. Mounted in the bar
            because the bar is on every screen of the event, and the card can be held to
            the station while somebody is looking at any of them. */}
        <ChooseRoundOnCardRead eventId={eventId} />
        <EventWindowButton eventId={eventId} />
          </div>
        )}

        {/* Along the top with room for them; inside the menu when there is not. The
            bar on a phone is already carrying the event's name, its station and a way
            out, and a language picker and a light switch are not what anybody is
            reaching for while standing at a finish. */}
        {/* In the bar with room for it, in the menu on a phone (above the way out). */}
        <ReportProblemButton className="hidden sm:inline-flex" />
        <ReportDialog open={reporting} onOpenChange={setReporting} />
        <span className="hidden shrink-0 items-center gap-2 lg:flex">
          {children}
        </span>

        {/* Who is signed in, at the end of the bar as on every other page, and what they
            are on this event inside it. A venue helper has no account to show — the
            passphrase made them a member of this race and nothing else — so their role
            stays in the bar. */}
        {account ? (
          <AccountMenu user={account.user} onSignOut={account.onSignOut}>
            <RoleBadge role={event.role} />
          </AccountMenu>
        ) : (
          <span className="hidden md:contents">
            <RoleBadge role={event.role} />
          </span>
        )}
      </div>
    </header>
  );
}
