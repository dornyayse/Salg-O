import { createFileRoute, useNavigate, useParams } from "@tanstack/react-router";
import { useRecordName } from "@/components/historyVocabulary";
import { FormattedMessage } from "react-intl";

import { canManage, useEvent } from "@/api/events";
import { useEventPlugins } from "@/api/plugins";
import { statsWindowFrom, useEventStats } from "@/api/stats";
import { useFormatTranslators } from "@/formats/catalog";
import { EventStatsView } from "@/components/stats/EventStatsView";
import { WindowPicker } from "@/components/stats/ReportView";
import { can } from "@/lib/environment";

export const Route = createFileRoute("/events/$eventId/stats")({
  head: () => ({ meta: [{ title: "Statistics · steel" }] }),
  validateSearch: statsWindowFrom,
  component: EventStatsPage,
});

/**
 * How this event has been used: the administrators' page for one event, for its own managers
 * and owners. What the numbers are and where they come from is `docs/STATISTICS.md`.
 */
function EventStatsPage() {
  const { eventId } = useParams({ from: "/events/$eventId/stats" });
  const { data: event } = useEvent(eventId);
  const days = Route.useSearch().days ?? 7;
  const navigate = useNavigate({ from: Route.fullPath });
  const allowed = canManage(event.role) && can.readUsageStatistics();
  const stats = useEventStats(allowed ? event.id : "", days, true);
  const { data: plugins } = useEventPlugins(eventId);
  const t = useFormatTranslators();
  // Named as the stage that shows it — "Entries", not `competitors`.
  const format = plugins.find((plugin) => plugin.id === event.schema?.plugin_id);
  // A collection no stage shows (`start_strangers`) is named as the history names its records.
  const recordName = useRecordName();
  const collectionLabel = (collection: string) => {
    const stage = format?.manifest.stages?.find((one) => one.collection === collection);
    if (stage && format) return t(format.id, stage.label);
    const named = recordName(collection);
    return named !== collection ? named : undefined;
  };

  // The server refuses everybody below manager; this says so rather than showing an error.
  if (!allowed) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Only managers and owners can see an event's statistics, and only online."
          description="Shown on the event statistics page to somebody who may not read it"
        />
      </p>
    );
  }

  return (
    <section className="grid gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Statistics" description="Heading of an event's statistics page" />
        </h2>
        <WindowPicker
          value={days}
          onChange={(next) => navigate({ search: next === 7 ? {} : { days: next } })}
        />
      </div>
      <EventStatsView stats={stats} collectionLabel={collectionLabel} />
    </section>
  );
}
