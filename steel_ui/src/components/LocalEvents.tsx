import { Link } from "@tanstack/react-router";
import { ChevronRightIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { type EventSummary, useEvents } from "@/api/events";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { SchemaLabel } from "@/components/EventFormat";
import { DemoBadge, LocalOnlyBadge, RoleBadge, VisibilityBadge } from "@/components/EventRoles";
import { RelativeTime } from "@/components/RelativeTime";
import { buttonVariants } from "@/components/ui/button";
import { eventParams } from "@/lib/eventLinks";

/**
 * What this machine is holding, on the front page of the app that is holding it.
 *
 * The landing page is written for somebody deciding whether to use steel, and inside the
 * desktop app that is the wrong question — they have already decided, they have installed
 * it, and what they want to know on opening it is which races are on this machine. Before
 * this, the app opened on a sales pitch and the events were two clicks away behind a
 * general navigation link.
 *
 * **Read from the local database, not the cloud.** That is the whole point: the app holds
 * its own copy so a venue with no signal still has the race, and a front page that could
 * only answer when the internet did would be answering a different question. An event
 * that has been joined but not opened since is here; one that exists only in the cloud is
 * not, which is honest — this is a list of what is *on this machine*.
 */
export function LocalEvents() {
  return (
    <Boundary fallback={<DelayedFallback className="py-8" />}>
      <LocalEventList />
    </Boundary>
  );
}

function LocalEventList() {
  // Not paged: this is the races joined onto *this machine*, which is a handful, and a
  // venue laptop's list is one somebody scans rather than pages. The ceiling is the
  // server's own (`ListEventsParams::MAX_LIMIT`), so asking for more would not get more.
  const events = useEvents("local", { perPage: 200 });

  if (events.data.items.length === 0) {
    return (
      <div className="rounded-lg border border-dashed p-8 text-center">
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="No events on this machine yet. Join one from the cloud, or create one here."
            description="Empty state of the desktop app's list of local events"
          />
        </p>
        <div className="mt-4 flex flex-wrap justify-center gap-2">
          <Link to="/events" className={buttonVariants({ size: "sm" })}>
            <FormattedMessage
              defaultMessage="Events in the cloud"
              description="Link from the app's empty local list to the cloud's events"
            />
          </Link>
        </div>
      </div>
    );
  }

  return (
    <ul className="grid gap-2">
      {events.data.items.map((event) => (
        <li key={event.id}>
          <LocalEventRow event={event} />
        </li>
      ))}
    </ul>
  );
}

function LocalEventRow({ event }: { event: EventSummary }) {
  return (
    <Link
      to="/events/$eventId"
      params={eventParams(event)}
      className="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg border bg-card p-4 transition-colors hover:border-ring hover:bg-accent/40"
    >
      <div className="min-w-0 flex-1 basis-48">
        {/* The same row as the cloud's list, and for the same reasons — see
            `routes/events.index.tsx`: the format is what tells two races apart at a
            glance, and the handle is a hover away for when it is genuinely wanted. */}
        <p className="truncate font-medium" title={`${event.slug}\n${event.id}`}>
          {event.name}
        </p>
        <p className="truncate text-xs text-muted-foreground">
          {event.schema ? <SchemaLabel schema={event.schema} backend="local" /> : null}
        </p>
      </div>
      {/* The list arrives from the server most recently worked on first, so this only has
          to say when — the order is already the answer. */}
      <span className="text-sm text-muted-foreground">
        <RelativeTime at={event.touched_at || event.created_at} />
      </span>
      <DemoBadge demo={event.demo} />
      <LocalOnlyBadge localOnly={event.local_only} />
      <VisibilityBadge visibility={event.visibility} />
      <RoleBadge role={event.role} />
      <ChevronRightIcon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
    </Link>
  );
}
