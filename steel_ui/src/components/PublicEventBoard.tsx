import { Link } from "@tanstack/react-router";
import * as React from "react";
import { FormattedMessage } from "react-intl";

import { type PublicEvent, usePublicEvents } from "@/api/publicEvents";
import { useTimeFormat } from "@/lib/timeFormat";
import { cn } from "@/lib/utils";
import { eventParams } from "@/lib/eventLinks";
import { DemoBadge } from "@/components/EventRoles";

/**
 * Every published race, as three columns: today, still to come, and over.
 *
 * The front page of a timing service is a question — *is there anything on today* — and
 * for most of the people who ask it the answer is the only thing on the page they want.
 * A spectator at a venue types the address into a phone with cold hands; a parent at home
 * wants the race their child is at. Both are looking for one link, and neither knows the
 * name of the event well enough to search for it.
 *
 * So today comes first and reads as the live column. Past and future sit beside it because
 * they answer the two next questions — *did it already happen* and *when is the next one* —
 * and because a directory of one day looks broken on every other day of the year.
 *
 * # Where the day comes from
 *
 * The event's own date, which its format records and the server lifts out
 * (`PublicEvent::date`). An event whose format keeps no date, or whose organiser left it
 * blank, falls back to the day it was created — the only other fact there is, and usually
 * close, since a race is set up around the time it is run. It is a fallback and not an
 * answer: it decides which column, and the column is all it is used for.
 *
 * Dates are compared as text. `new Date("2026-08-15")` is midnight **UTC**, and comparing
 * that to a local clock puts every morning race in yesterday for anybody west of Greenwich.
 * `YYYY-MM-DD` sorts correctly as a string, so the comparison never leaves the calendar.
 */

/** Today where the reader is, as `YYYY-MM-DD`. */
function today(): string {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** The day an event belongs to, falling back to the day it was created. */
function dayOf(event: PublicEvent): string {
  if (event.date) return event.date;
  // `created_at` is RFC3339; its first ten characters are the date, in UTC. Good enough
  // for choosing a column, which is all this decides.
  return (event.created_at ?? "").slice(0, 10);
}

interface Columns {
  today: PublicEvent[];
  upcoming: PublicEvent[];
  past: PublicEvent[];
}

/** Splits and orders the races. Exported for its own sake — it is the whole of the logic. */
export function splitByDay(events: PublicEvent[], now: string): Columns {
  const columns: Columns = { today: [], upcoming: [], past: [] };
  // Belt as well as braces. `for…of` over a *string* yields one character per turn, so a
  // reply that was not the list it claimed to be produced nine thousand empty races rather
  // than an error — see `refuseTheShell` in `api/client.ts`, which is where that is now
  // caught. This is here because a list quietly becoming something else should not be able
  // to render at all.
  if (!Array.isArray(events)) return columns;
  for (const event of events) {
    const day = dayOf(event);
    if (!day) columns.past.push(event);
    else if (day === now) columns.today.push(event);
    else if (day > now) columns.upcoming.push(event);
    else columns.past.push(event);
  }
  // Soonest first among what is coming, most recent first among what is over: both are
  // "nearest to now", which is what somebody scanning either column is looking for.
  columns.upcoming.sort((a, b) => dayOf(a).localeCompare(dayOf(b)));
  columns.past.sort((a, b) => dayOf(b).localeCompare(dayOf(a)));
  columns.today.sort((a, b) => a.name.localeCompare(b.name));
  return columns;
}

function EventRow({ event, highlight }: { event: PublicEvent; highlight?: boolean }) {
  const { date_ } = useTimeFormat();
  const day = dayOf(event);
  // Parsed back only to *write* it. Split by hand rather than through `new Date`, which
  // would read the string as UTC and print the day before it in half the world.
  const [y, m, d] = day.split("-").map(Number);
  const shown = y && m && d ? date_(new Date(y, m - 1, d)) : null;

  return (
    <li>
      {/* Its page, on its own. */}
      <Link
        to="/events/$eventId/info"
        params={eventParams(event)}
        className={cn(
          "flex items-baseline justify-between gap-3 rounded-md border px-3 py-2.5 text-sm transition-colors hover:border-primary/40 hover:bg-accent",
          highlight ? "border-primary/30 bg-primary/5" : "bg-card",
        )}
      >
        <span className="min-w-0 truncate font-medium">
          {event.name}
          {event.demo ? (
            <span className="ml-1.5 inline-block align-middle">
              <DemoBadge demo />
            </span>
          ) : null}
        </span>
        {shown ? (
          <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{shown}</span>
        ) : null}
      </Link>
    </li>
  );
}

function Column({
  heading,
  empty,
  events,
  highlight,
}: {
  heading: React.ReactNode;
  empty: React.ReactNode;
  events: PublicEvent[];
  highlight?: boolean;
}) {
  return (
    <section className="grid content-start gap-2">
      <h2 className="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
        {heading}
      </h2>
      {events.length === 0 ? (
        <p className="rounded-md border border-dashed px-3 py-6 text-center text-xs text-muted-foreground">
          {empty}
        </p>
      ) : (
        <ul className="grid gap-2">
          {events.map((event) => (
            <EventRow key={event.id} event={event} highlight={highlight} />
          ))}
        </ul>
      )}
    </section>
  );
}

export function PublicEventBoard() {
  const { data: events } = usePublicEvents();
  // Computed once per render from a value that only changes at midnight. Kept out of state
  // deliberately: a page left open overnight showing yesterday's races under "today" is a
  // smaller wrong than a timer that re-renders every list on the page to prevent it.
  // Real races only: a demo is a rehearsal or somebody trying the software out, and the start
  // page is where people look for a race to go to. The results directory still lists demos,
  // under their badge.
  const columns = React.useMemo(() => splitByDay(events.filter((event) => !event.demo), today()), [events]);

  return (
    <div className="grid gap-6 lg:grid-cols-3">
      {/* First, and first on a phone, because it is the question the page is asked. */}
      <Column
        highlight
        heading={
          <FormattedMessage
            defaultMessage="Today"
            description="Heading of the front page column listing races happening today"
          />
        }
        empty={
          <FormattedMessage
            defaultMessage="Nothing on today."
            description="Empty state of the front page's today column"
          />
        }
        events={columns.today}
      />
      <Column
        heading={
          <FormattedMessage
            defaultMessage="Coming up"
            description="Heading of the front page column listing future races"
          />
        }
        empty={
          <FormattedMessage
            defaultMessage="Nothing announced yet."
            description="Empty state of the front page's upcoming column"
          />
        }
        events={columns.upcoming}
      />
      <Column
        heading={
          <FormattedMessage
            defaultMessage="Finished"
            description="Heading of the front page column listing past races"
          />
        }
        empty={
          <FormattedMessage
            defaultMessage="No results published yet."
            description="Empty state of the front page's past column"
          />
        }
        events={columns.past}
      />
    </div>
  );
}
