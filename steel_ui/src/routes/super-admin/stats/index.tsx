import { createFileRoute, useNavigate } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import { statsWindowFrom, useGlobalStats } from "@/api/stats";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
  DataTableRowLink,
} from "@/components/DataTable";
import { DelayedFallback } from "@/components/DelayedFallback";
import { ReportView, SectionHeading, Tile, WindowPicker } from "@/components/stats/ReportView";
import { cn } from "@/lib/utils";

export const Route = createFileRoute("/super-admin/stats/")({
  head: () => ({ meta: [{ title: "Statistics · steel" }] }),
  validateSearch: statsWindowFrom,
  component: StatsPage,
});

/**
 * How the deployment is used and how it is holding up. What is counted, and since when, is
 * in `docs/STATISTICS.md`; each event's own page is one click from the busiest list.
 */
function StatsPage() {
  const intl = useIntl();
  const days = Route.useSearch().days ?? 7;
  const navigate = useNavigate({ from: Route.fullPath });
  const stats = useGlobalStats(days);
  const n = (v: number) => intl.formatNumber(v);

  return (
    <section className="grid gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-xl font-semibold">
            <FormattedMessage defaultMessage="Statistics" description="Heading of the admin statistics page" />
          </h2>
          <p className="mt-1 text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Usage and load across the deployment, by the hour. Kept for 30 days."
              description="Subheading of the admin statistics page"
            />
          </p>
        </div>
        <WindowPicker
          value={days}
          onChange={(next) => navigate({ search: next === 7 ? {} : { days: next } })}
        />
      </div>

      {stats.isError ? (
        <p className="text-sm text-destructive">
          <FormattedMessage
            defaultMessage="The statistics could not be loaded."
            description="Error on the admin statistics page"
          />
        </p>
      ) : !stats.data ? (
        <DelayedFallback className="py-16" />
      ) : (
        <div className={cn("grid gap-4 transition-opacity", stats.isPlaceholderData && "opacity-60")}>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <Tile
              label={<FormattedMessage defaultMessage="Events" description="Statistics tile: event count" />}
              value={n(stats.data.snapshot.events)}
              detail={
                <FormattedMessage
                  defaultMessage="{public} public · {demo} demo"
                  description="Statistics tile detail: public and demo events"
                  values={{
                    public: n(stats.data.snapshot.public_events),
                    demo: n(stats.data.snapshot.demo_events),
                  }}
                />
              }
            />
            <Tile
              label={<FormattedMessage defaultMessage="Worked on" description="Statistics tile: events written to recently" />}
              value={n(stats.data.snapshot.active_week)}
              detail={
                <FormattedMessage
                  defaultMessage="this week · {day} today · {month} this month"
                  description="Statistics tile detail: active events by period"
                  values={{
                    day: n(stats.data.snapshot.active_day),
                    month: n(stats.data.snapshot.active_month),
                  }}
                />
              }
            />
            <Tile
              label={<FormattedMessage defaultMessage="Accounts" description="Statistics tile: users who signed in" />}
              value={n(stats.data.snapshot.users_known)}
              detail={
                <FormattedMessage
                  defaultMessage="{orgs} organisations"
                  description="Statistics tile detail: organisation count"
                  values={{ orgs: n(stats.data.snapshot.organisations) }}
                />
              }
            />
            <Tile
              label={<FormattedMessage defaultMessage="By format" description="Statistics tile: events per format" />}
              value={n(Object.keys(stats.data.snapshot.by_format).length)}
              detail={Object.entries(stats.data.snapshot.by_format)
                .sort((a, b) => b[1] - a[1])
                .map(([format, count]) => `${format} ${n(count)}`)
                .join(" · ")}
            />
          </div>

          <ReportView report={stats.data.report} />

          <SectionHeading>
            <FormattedMessage defaultMessage="Busiest events" description="Statistics heading: events by requests" />
          </SectionHeading>
          {stats.data.events.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Nothing recorded in this window."
                description="Statistics empty state"
              />
            </p>
          ) : (
            <DataTable>
              <DataTableHead>
                <DataTableHeader>
                  <FormattedMessage defaultMessage="Event" description="Statistics column: event name" />
                </DataTableHeader>
                <DataTableHeader className="w-24" align="end">
                  <FormattedMessage defaultMessage="Requests" description="Statistics column: API requests" />
                </DataTableHeader>
                <DataTableHeader className="hidden w-20 sm:table-cell" align="end">
                  <FormattedMessage defaultMessage="Writes" description="Statistics column: documents written" />
                </DataTableHeader>
                <DataTableHeader className="hidden w-24 md:table-cell" align="end">
                  <FormattedMessage defaultMessage="Card reads" description="Statistics column: SI cards read" />
                </DataTableHeader>
                <DataTableHeader className="hidden w-20 md:table-cell" align="end">
                  <FormattedMessage defaultMessage="Users" description="Statistics column: distinct people" />
                </DataTableHeader>
                <DataTableHeader className="hidden w-20 lg:table-cell" align="end">
                  <FormattedMessage defaultMessage="Errors" description="Statistics column: failed calls" />
                </DataTableHeader>
              </DataTableHead>
              <DataTableBody>
                {stats.data.events.map((event) => (
                  <DataTableRow key={event.id}>
                    <DataTableCell>
                      <DataTableRowLink
                        to="/super-admin/stats/$id"
                        params={{ id: event.id }}
                        search={days === 7 ? {} : { days }}
                      >
                        {event.name || event.id}
                      </DataTableRowLink>
                    </DataTableCell>
                    <DataTableCell align="end" className="tabular-nums">
                      {n(event.requests)}
                    </DataTableCell>
                    <DataTableCell align="end" className="hidden tabular-nums sm:table-cell">
                      {n(event.writes)}
                    </DataTableCell>
                    <DataTableCell align="end" className="hidden tabular-nums md:table-cell">
                      {n(event.card_reads)}
                    </DataTableCell>
                    <DataTableCell align="end" className="hidden tabular-nums md:table-cell">
                      {n(event.users)}
                    </DataTableCell>
                    <DataTableCell
                      align="end"
                      className={cn("hidden tabular-nums lg:table-cell", event.server_errors > 0 && "text-destructive")}
                    >
                      {n(event.server_errors)}
                    </DataTableCell>
                  </DataTableRow>
                ))}
              </DataTableBody>
            </DataTable>
          )}
        </div>
      )}
    </section>
  );
}
