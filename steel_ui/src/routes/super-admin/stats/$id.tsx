import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { statsWindowFrom, useEventStats } from "@/api/stats";
import { VisibilityBadge } from "@/components/EventRoles";
import { EventStatsView } from "@/components/stats/EventStatsView";
import { WindowPicker } from "@/components/stats/ReportView";
import { Badge } from "@/components/ui/badge";

export const Route = createFileRoute("/super-admin/stats/$id")({
  head: () => ({ meta: [{ title: "Event statistics · steel" }] }),
  validateSearch: statsWindowFrom,
  component: EventStatsPage,
});

/**
 * One event: what it holds, its whole history by day, and the same window of usage and load
 * the deployment's page shows. The history comes from the change trail, so it reaches back
 * before anything else here was recorded.
 */
function EventStatsPage() {
  // `$id`, not `$eventId`: the shell takes a route naming `eventId` to be inside that event.
  const { id: eventId } = Route.useParams();
  const days = Route.useSearch().days ?? 7;
  const navigate = useNavigate({ from: Route.fullPath });
  const stats = useEventStats(eventId, days);
  const snapshot = stats.data?.snapshot;

  return (
    <section className="grid gap-4">
      <Link
        to="/super-admin/stats"
        search={days === 7 ? {} : { days }}
        className="text-sm text-muted-foreground hover:text-foreground"
      >
        <FormattedMessage defaultMessage="← All statistics" description="Back link to the deployment statistics" />
      </Link>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="truncate text-xl font-semibold">
            {snapshot?.name ?? (
              <FormattedMessage defaultMessage="Event statistics" description="Heading of one event's statistics" />
            )}
          </h2>
          {snapshot && (
            <div className="mt-1 flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
              <Link to="/events/$eventId" params={{ eventId: snapshot.id }} className="underline-offset-2 hover:underline">
                <FormattedMessage defaultMessage="Open the event" description="Link from statistics to the event" />
              </Link>
              <VisibilityBadge visibility={snapshot.visibility} />
              {snapshot.demo && (
                <Badge variant="outline">
                  <FormattedMessage defaultMessage="Demo" description="Badge marking a demo event" />
                </Badge>
              )}
              {snapshot.schema && <span className="font-mono text-xs">{snapshot.schema}</span>}
            </div>
          )}
        </div>
        <WindowPicker
          value={days}
          onChange={(next) => navigate({ search: next === 7 ? {} : { days: next } })}
        />
      </div>

      <EventStatsView stats={stats} />
    </section>
  );
}
