import type { UseQueryResult } from "@tanstack/react-query";
import { FormattedMessage, useIntl } from "react-intl";

import type { EventStats } from "@/api/stats";
import { DelayedFallback } from "@/components/DelayedFallback";
import { HistoryChart } from "@/components/stats/charts";
import { ChartCard, ReportView, SectionHeading, Tile } from "@/components/stats/ReportView";
import { cn } from "@/lib/utils";

/**
 * One event's statistics: what it holds, its history by day, and the window's usage.
 *
 * Drawn by the administrators' page for any event and by the event's own Statistics page for
 * its managers, so the two cannot show the same numbers two ways.
 */
export function EventStatsView({
  stats,
  collectionLabel,
}: {
  stats: UseQueryResult<EventStats>;
  /**
   * A collection's name in the reader's words, where the event's format has one — the stage
   * that shows it. Without one, or for a collection no stage shows, the raw name.
   */
  collectionLabel?: (collection: string) => string | undefined;
}) {
  const intl = useIntl();
  const n = (v: number) => intl.formatNumber(v);
  const sourceLabel = (source: string) =>
    source === "event"
      ? intl.formatMessage({ defaultMessage: "Event settings", description: "History source: the event document" })
      : source === "readouts"
        ? intl.formatMessage({ defaultMessage: "Card reads", description: "History source: SI card reads" })
        : source === "_other"
          ? intl.formatMessage({ defaultMessage: "Other", description: "History source: everything else" })
          : source;
  const snapshot = stats.data?.snapshot;

  return (
    <>
      {stats.isError ? (
        <p className="text-sm text-destructive">
          <FormattedMessage
            defaultMessage="The statistics could not be loaded."
            description="Error on the admin statistics page"
          />
        </p>
      ) : !stats.data || !snapshot ? (
        <DelayedFallback className="py-16" />
      ) : (
        <div className={cn("grid gap-4 transition-opacity", stats.isPlaceholderData && "opacity-60")}>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            {snapshot.collections
              .filter((c) => c.documents > 0)
              .map((c) => (
                <Tile
                  key={c.collection}
                  label={collectionLabel?.(c.collection) ?? <span className="font-mono">{c.collection}</span>}
                  value={n(c.documents)}
                />
              ))}
            <Tile
              label={<FormattedMessage defaultMessage="Card reads" description="Statistics tile: SI cards read" />}
              value={n(snapshot.card_reads)}
            />
            <Tile
              label={<FormattedMessage defaultMessage="Members" description="Statistics tile: people with a role" />}
              value={n(snapshot.members)}
              detail={
                snapshot.last_touched ? (
                  <FormattedMessage
                    defaultMessage="last worked on {when}"
                    description="Statistics tile detail: last write to the event"
                    values={{
                      when: intl.formatDate(snapshot.last_touched, { dateStyle: "medium", timeStyle: "short" }),
                    }}
                  />
                ) : undefined
              }
            />
          </div>

          <SectionHeading>
            <FormattedMessage defaultMessage="History" description="Statistics heading: changes per day" />
          </SectionHeading>
          {stats.data.history.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage defaultMessage="Nothing has changed yet." description="Empty event history" />
            </p>
          ) : (
            <ChartCard
              title={
                <FormattedMessage
                  defaultMessage="Changes per day, since the event was created"
                  description="Statistics chart: the event's change trail by day"
                />
              }
            >
              <HistoryChart history={stats.data.history} sourceLabel={sourceLabel} />
            </ChartCard>
          )}

          <SectionHeading>
            <FormattedMessage defaultMessage="Usage" description="Statistics heading: the window's usage" />
          </SectionHeading>
          <ReportView report={stats.data.report} />
        </div>
      )}
    </>
  );
}
