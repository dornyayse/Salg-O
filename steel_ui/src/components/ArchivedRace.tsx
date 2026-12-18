import { Link } from "@tanstack/react-router";
import { FormattedDate, FormattedMessage } from "react-intl";

import type { EventSummary } from "@/api/events";
import { Button } from "@/components/ui/button";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * A race archived out of the live database (`docs/ARCHIVING.md`), in place of its screens, for
 * somebody it was not brought back for — no role on it. Its results and race page still open,
 * answered from the archive; an organiser opening the race brings it back.
 */
export function ArchivedRace({ event }: { event: EventSummary }) {
  const at = event.archived?.at;
  usePageTitle([event.name]);
  return (
    <div className="mx-auto grid max-w-xl gap-4 px-4 py-12">
      <h1 className="text-2xl font-semibold">{event.name}</h1>
      <div className="grid gap-3 rounded-lg border bg-muted/40 p-5">
        <h2 className="font-semibold">
          <FormattedMessage defaultMessage="This race is archived" description="Heading on an archived race" />
        </h2>
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Nobody organising it has opened it for a few days, so on {date} it moved out of the live database. Its results can still be read. It comes back by itself, in a second or two, when one of its organisers opens it."
            description="What being archived means for a race; date is when it was archived"
            values={{ date: at ? <FormattedDate value={at} dateStyle="long" /> : "—" }}
          />
        </p>
        <div className="flex flex-wrap gap-2">
          <Button asChild variant="outline">
            <Link to="/events/$eventId/results" params={{ eventId: event.id }}>
              <FormattedMessage defaultMessage="Results" description="Link from an archived race to its results" />
            </Link>
          </Button>
          <Button asChild variant="outline">
            <Link to="/events/$eventId/info" params={{ eventId: event.id }}>
              <FormattedMessage defaultMessage="Race page" description="Link from an archived race to its public page" />
            </Link>
          </Button>
        </div>
      </div>
    </div>
  );
}
