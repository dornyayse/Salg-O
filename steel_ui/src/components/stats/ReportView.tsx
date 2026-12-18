/**
 * One window of usage and load — tiles, charts and what the time went on — drawn the same
 * for the deployment and for one event.
 */
import * as React from "react";
import type { ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { STATS_WINDOWS, type StatsMeasure, type StatsReport, type StatsTally, type StatsWindow } from "@/api/stats";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "@/components/DataTable";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";

import { BrowserTimings, SyncTimings } from "./BrowserTimings";
import { UsageTables } from "./UsageTables";
import { CHART_COLORS, HourlyChart } from "./charts";

export function WindowPicker({
  value,
  onChange,
}: {
  value: StatsWindow;
  onChange: (days: StatsWindow) => void;
}) {
  return (
    <div className="flex gap-1" role="group">
      {STATS_WINDOWS.map((days) => (
        <Button
          key={days}
          size="sm"
          variant={days === value ? "default" : "outline"}
          aria-pressed={days === value}
          onClick={() => onChange(days)}
        >
          {days === 1 ? (
            <FormattedMessage defaultMessage="24 hours" description="Statistics window: the last day" />
          ) : (
            <FormattedMessage
              defaultMessage="{days} days"
              description="Statistics window: the last N days"
              values={{ days }}
            />
          )}
        </Button>
      ))}
    </div>
  );
}

export function Tile({
  label,
  value,
  detail,
  tone,
}: {
  label: ReactNode;
  value: ReactNode;
  detail?: ReactNode;
  tone?: "bad";
}) {
  return (
    <Card className="gap-1 py-4">
      <CardContent className="px-4">
        <p className="text-xs text-muted-foreground">{label}</p>
        <p className={cn("text-2xl font-semibold tabular-nums", tone === "bad" && "text-destructive")}>
          {value}
        </p>
        {detail && <p className="text-xs text-muted-foreground">{detail}</p>}
      </CardContent>
    </Card>
  );
}

export function ChartCard({ title, children }: { title: ReactNode; children: ReactNode }) {
  return (
    <Card className="gap-2 py-4">
      <CardHeader className="px-4">
        <CardTitle className="text-sm font-medium">{title}</CardTitle>
      </CardHeader>
      <CardContent className="px-2">{children}</CardContent>
    </Card>
  );
}

export function SectionHeading({ children }: { children: ReactNode }) {
  return <h3 className="mt-2 text-base font-semibold">{children}</h3>;
}

export function ReportView({ report }: { report: StatsReport }) {
  const intl = useIntl();
  const n = (v: number) => intl.formatNumber(v);
  const ms = (v: number | null) =>
    v === null ? "–" : `${intl.formatNumber(v, { maximumFractionDigits: v < 10 ? 1 : 0 })} ms`;
  const t = report.totals;

  return (
    <div className="grid gap-4">
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-6">
        <Tile
          label={<FormattedMessage defaultMessage="Requests" description="Statistics tile: API requests" />}
          value={n(t.requests)}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Writes" description="Statistics tile: documents written" />}
          value={n(t.writes)}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Card reads" description="Statistics tile: SI cards read" />}
          value={n(t.card_reads)}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Users" description="Statistics tile: distinct people" />}
          value={n(t.users)}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Server errors" description="Statistics tile: 5xx responses" />}
          value={n(t.server_errors)}
          tone={t.server_errors > 0 ? "bad" : undefined}
          detail={
            <FormattedMessage
              defaultMessage="{n} refused"
              description="Statistics tile detail: 4xx responses"
              values={{ n: n(t.client_errors) }}
            />
          }
        />
        <Tile
          label={<FormattedMessage defaultMessage="Response time" description="Statistics tile: median latency" />}
          value={ms(t.latency_ms_p50)}
          detail={
            <FormattedMessage
              defaultMessage="p95 {p95} · p99 {p99}"
              description="Statistics tile detail: latency percentiles"
              values={{ p95: ms(t.latency_ms_p95), p99: ms(t.latency_ms_p99) }}
            />
          }
        />
      </div>

      <div className="grid gap-4 lg:grid-cols-2">
        <ChartCard title={<FormattedMessage defaultMessage="Traffic" description="Statistics chart: requests and writes" />}>
          <HourlyChart
            hours={report.hours}
            kind="area"
            series={[
              {
                key: "requests",
                label: intl.formatMessage({ defaultMessage: "Requests", description: "Statistics series: API requests" }),
                color: CHART_COLORS[1],
              },
              {
                key: "writes",
                label: intl.formatMessage({ defaultMessage: "Writes", description: "Statistics series: documents written" }),
                color: CHART_COLORS[0],
              },
            ]}
          />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="People and cards" description="Statistics chart: users and card reads" />}>
          <HourlyChart
            hours={report.hours}
            kind="bar"
            series={[
              {
                key: "users",
                label: intl.formatMessage({ defaultMessage: "Users", description: "Statistics series: distinct people" }),
                color: CHART_COLORS[3],
              },
              {
                key: "card_reads",
                label: intl.formatMessage({ defaultMessage: "Card reads", description: "Statistics series: SI cards read" }),
                color: CHART_COLORS[0],
              },
            ]}
          />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Response time" description="Statistics chart: latency" />}>
          <HourlyChart
            hours={report.hours}
            kind="line"
            unit="ms"
            series={[
              {
                key: "latency_ms_avg",
                label: intl.formatMessage({ defaultMessage: "Average", description: "Statistics series: mean latency" }),
                color: CHART_COLORS[1],
              },
              {
                key: "latency_ms_p95",
                label: intl.formatMessage({ defaultMessage: "95th percentile", description: "Statistics series: p95 latency" }),
                color: CHART_COLORS[5],
              },
            ]}
          />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Errors" description="Statistics chart: failed requests" />}>
          <HourlyChart
            hours={report.hours}
            kind="bar"
            stacked
            series={[
              {
                key: "server_errors",
                label: intl.formatMessage({ defaultMessage: "Server errors", description: "Statistics series: 5xx responses" }),
                color: CHART_COLORS[5],
              },
              {
                key: "client_errors",
                label: intl.formatMessage({ defaultMessage: "Refused", description: "Statistics series: 4xx responses" }),
                color: CHART_COLORS[6],
              },
            ]}
          />
        </ChartCard>
      </div>

      <SectionHeading>
        <FormattedMessage defaultMessage="Where the time went" description="Statistics heading: slowest routes" />
      </SectionHeading>
      <TallyTable rows={report.routes} cost />

      {report.formats.length > 0 && (
        <>
          <SectionHeading>
            <FormattedMessage defaultMessage="Format functions" description="Statistics heading: format calls" />
          </SectionHeading>
          <TallyTable rows={report.formats} documents />
        </>
      )}

      <UsageTables commands={report.commands ?? []} presses={report.presses ?? []} screens={report.screens ?? []} />

      <SyncTimings metrics={report.sync ?? []} />

      <Measures rows={report.measures ?? []} />

      {(report.background ?? []).length > 0 && (
        <>
          <SectionHeading>
            <FormattedMessage defaultMessage="Background work" description="Statistics heading: work no request waited for — server jobs, housekeeping" />
          </SectionHeading>
          <TallyTable rows={report.background ?? []} />
        </>
      )}

      <BrowserTimings metrics={report.client ?? []} />

      {report.machine ? (
        <section className="grid gap-4 rounded-lg border p-4">
          <SectionHeading>
            <FormattedMessage
              defaultMessage="On the machines running the races"
              description="Statistics heading: what the machines that ran races counted themselves and sent up"
            />
          </SectionHeading>
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Counted by the machines themselves — their own screens, the station, the venue network — and sent up while they ran a race. Not part of the numbers above."
              description="Statistics: under the machines' heading"
            />
          </p>
          <ReportView report={report.machine} />
        </section>
      ) : null}

      {report.users.length > 0 && (
        <>
          <SectionHeading>
            <FormattedMessage defaultMessage="Who used it" description="Statistics heading: active users" />
          </SectionHeading>
          <DataTable>
            <DataTableHead>
              <DataTableHeader>
                <FormattedMessage defaultMessage="Person" description="Statistics column: user" />
              </DataTableHeader>
              <DataTableHeader className="w-28" align="end">
                <FormattedMessage defaultMessage="Active hours" description="Statistics column: hours with requests" />
              </DataTableHeader>
            </DataTableHead>
            <DataTableBody>
              {report.users.map((user) => (
                <DataTableRow key={user.uid}>
                  <DataTableCell>
                    <p className="truncate">{user.name ?? user.email ?? user.uid}</p>
                    {user.name && user.email && (
                      <p className="truncate text-xs text-muted-foreground">{user.email}</p>
                    )}
                  </DataTableCell>
                  <DataTableCell align="end" className="tabular-nums">
                    {n(user.hours)}
                  </DataTableCell>
                </DataTableRow>
              ))}
            </DataTableBody>
          </DataTable>
        </>
      )}
    </div>
  );
}

/** Calls to routes or functions, most total time first; the twenty-five that matter most. */
function TallyTable({ rows, documents = false, cost = false }: { rows: StatsTally[]; documents?: boolean; cost?: boolean }) {

  if (rows.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Nothing recorded in this window."
          description="Statistics empty state"
        />
      </p>
    );
  }

  return (
    <DataTable>
      <DataTableHead>
        <DataTableHeader>
          <FormattedMessage defaultMessage="Name" description="Statistics column: route or function" />
        </DataTableHeader>
        <DataTableHeader className="w-20" align="end">
          <FormattedMessage defaultMessage="Calls" description="Statistics column: call count" />
        </DataTableHeader>
        <DataTableHeader className="hidden w-20 sm:table-cell" align="end">
          <FormattedMessage defaultMessage="Errors" description="Statistics column: failed calls" />
        </DataTableHeader>
        <DataTableHeader className="w-24" align="end">
          <FormattedMessage defaultMessage="Avg ms" description="Statistics column: mean duration" />
        </DataTableHeader>
        <DataTableHeader className="hidden w-24 md:table-cell" align="end">
          <FormattedMessage defaultMessage="Max ms" description="Statistics column: longest duration" />
        </DataTableHeader>
        <DataTableHeader className="hidden w-24 md:table-cell" align="end">
          <FormattedMessage defaultMessage="Total s" description="Statistics column: summed duration" />
        </DataTableHeader>
        {documents && (
          <DataTableHeader className="hidden w-24 lg:table-cell" align="end">
            <FormattedMessage defaultMessage="Avg docs" description="Statistics column: documents handed to a function" />
          </DataTableHeader>
        )}
        {cost && (
          <>
            <DataTableHeader className="hidden w-24 xl:table-cell" align="end">
              <FormattedMessage defaultMessage="Store calls" description="Statistics column: storage calls per request, on average" />
            </DataTableHeader>
            <DataTableHeader className="hidden w-24 xl:table-cell" align="end">
              <FormattedMessage defaultMessage="Store ms" description="Statistics column: time in storage per request, on average" />
            </DataTableHeader>
            <DataTableHeader className="hidden w-28 xl:table-cell" align="end">
              <FormattedMessage defaultMessage="In / out KB" description="Statistics column: request and answer sizes per request, on average" />
            </DataTableHeader>
            <DataTableHeader className="hidden w-24 xl:table-cell" align="end">
              <FormattedMessage defaultMessage="Waited s" description="Statistics column: time long polls spent waiting on purpose, summed" />
            </DataTableHeader>
          </>
        )}
      </DataTableHead>
      <DataTableBody>
        {rows.slice(0, 25).map((row) => (
          <TallyRows key={row.name} row={row} documents={documents} cost={cost} />
        ))}
      </DataTableBody>
    </DataTable>
  );
}

/**
 * One route or function, and — for a route asked about different things, a collection or a
 * function — a row per thing beneath it, behind a toggle.
 */
function TallyRows({ row, documents, cost }: { row: StatsTally; documents: boolean; cost: boolean }) {
  const intl = useIntl();
  const [open, setOpen] = React.useState(false);
  const variants = row.variants ?? [];
  return (
    <>
      <TallyRow row={row} documents={documents} cost={cost} open={variants.length > 0 ? open : undefined} onToggle={() => setOpen(!open)} />
      {open && variants.map((variant) => (
        <TallyRow
          key={variant.name}
          row={variant}
          documents={documents}
          cost={cost}
          label={variant.name === "_other" ? intl.formatMessage({ defaultMessage: "everything else", description: "Statistics: the variants of a route past the ones listed" }) : variant.name}
          nested
        />
      ))}
    </>
  );
}

function TallyRow({
  row,
  documents,
  cost = false,
  label,
  nested = false,
  open,
  onToggle,
}: {
  row: StatsTally;
  documents: boolean;
  cost?: boolean;
  label?: string;
  nested?: boolean;
  /** Undefined when there is nothing beneath it to show. */
  open?: boolean;
  onToggle?: () => void;
}) {
  const intl = useIntl();
  const n = (v: number) => intl.formatNumber(v, { maximumFractionDigits: 0 });
  const ms = (v: number) => intl.formatNumber(v, { maximumFractionDigits: v < 10 ? 1 : 0 });
  return (
    <DataTableRow className={cn(nested && "bg-muted/40")}>
      <DataTableCell>
        {open === undefined ? (
          <span className={cn("block truncate font-mono text-xs", nested && "pl-6 text-muted-foreground")} title={row.name}>
            {label ?? row.name}
          </span>
        ) : (
          <button
            type="button"
            onClick={onToggle}
            aria-expanded={open}
            className="flex w-full min-w-0 items-center gap-1 text-left font-mono text-xs"
            title={row.name}
          >
            <ChevronRight className={cn("size-3.5 shrink-0 transition-transform", open && "rotate-90")} aria-hidden />
            <span className="truncate">{row.name}</span>
            <span className="ml-auto shrink-0 rounded bg-muted px-1 text-[10px] text-muted-foreground">
              {n(row.variants?.length ?? 0)}
            </span>
          </button>
        )}
      </DataTableCell>
      <DataTableCell align="end" className="tabular-nums">
        {n(row.count)}
      </DataTableCell>
      <DataTableCell
        align="end"
        className={cn("hidden tabular-nums sm:table-cell", row.errors > 0 && "text-destructive")}
      >
        {n(row.errors)}
      </DataTableCell>
      <DataTableCell align="end" className="tabular-nums">
        {ms(row.ms_avg)}
      </DataTableCell>
      <DataTableCell align="end" className="hidden tabular-nums md:table-cell">
        {ms(row.ms_max)}
      </DataTableCell>
      <DataTableCell align="end" className="hidden tabular-nums md:table-cell">
        {intl.formatNumber(row.ms_sum / 1000, { maximumFractionDigits: 1 })}
      </DataTableCell>
      {documents && (
        <DataTableCell align="end" className="hidden tabular-nums lg:table-cell">
          {n(row.documents_avg)}
        </DataTableCell>
      )}
      {cost && (
        <>
          <DataTableCell align="end" className="hidden tabular-nums xl:table-cell">
            {intl.formatNumber(row.storage_calls_avg ?? 0, { maximumFractionDigits: 1 })}
          </DataTableCell>
          <DataTableCell align="end" className="hidden tabular-nums xl:table-cell">
            {ms(row.storage_ms_avg ?? 0)}
          </DataTableCell>
          <DataTableCell align="end" className="hidden tabular-nums xl:table-cell">
            {`${intl.formatNumber((row.bytes_in_avg ?? 0) / 1024, { maximumFractionDigits: 1 })} / ${intl.formatNumber((row.bytes_out_avg ?? 0) / 1024, { maximumFractionDigits: 1 })}`}
          </DataTableCell>
          <DataTableCell align="end" className="hidden tabular-nums xl:table-cell">
            {row.waited_ms_sum ? intl.formatNumber(row.waited_ms_sum / 1000, { maximumFractionDigits: 0 }) : "–"}
          </DataTableCell>
        </>
      )}
    </DataTableRow>
  );
}

/**
 * Quantities that are not times (`stats::measure`): a queue's depth when collected, what a
 * push carried, a loan's length, outcomes counted — with a reader's name for each the code
 * knows, the code's own name otherwise.
 */
function Measures({ rows }: { rows: StatsMeasure[] }) {
  const intl = useIntl();
  if (rows.length === 0) return null;
  const known: Record<string, string> = {
    "queue.batch": intl.formatMessage({ defaultMessage: "Changes waiting at each collection", description: "Statistics measure: how many changes asked for online the machine took at once" }),
    "queue.applied": intl.formatMessage({ defaultMessage: "Changes asked for online, carried out", description: "Statistics measure: queued changes applied" }),
    "queue.merged": intl.formatMessage({ defaultMessage: "Changes asked for online, merged with another", description: "Statistics measure: queued changes merged" }),
    "queue.rejected": intl.formatMessage({ defaultMessage: "Changes asked for online, refused", description: "Statistics measure: queued changes refused" }),
    "queue.conflicted": intl.formatMessage({ defaultMessage: "Changes asked for online, left for a person to decide", description: "Statistics measure: queued changes in conflict" }),
    "push.documents": intl.formatMessage({ defaultMessage: "Records in one push", description: "Statistics measure: documents a machine sent up at once" }),
    "push.readouts": intl.formatMessage({ defaultMessage: "Card reads in one push", description: "Statistics measure: card reads a machine sent up at once" }),
    "master.lapsed": intl.formatMessage({ defaultMessage: "Machines whose hold on the race ran out", description: "Statistics measure: leases that lapsed without being given back" }),
    "loan.minutes": intl.formatMessage({ defaultMessage: "Minutes a machine held the race", description: "Statistics measure: length of a machine's spell running the race" }),
  };
  const num = (v: number) => intl.formatNumber(v, { maximumFractionDigits: v < 10 ? 1 : 0 });
  return (
    <>
      <SectionHeading>
        <FormattedMessage defaultMessage="Measured" description="Statistics heading: quantities that are not times" />
      </SectionHeading>
      <DataTable>
        <DataTableHead>
          <DataTableHeader>
            <FormattedMessage defaultMessage="What" description="Browser timings column: metric" />
          </DataTableHeader>
          <DataTableHeader className="w-20" align="end">
            <FormattedMessage defaultMessage="Times" description="Browser timings column: samples" />
          </DataTableHeader>
          <DataTableHeader className="w-24" align="end">
            <FormattedMessage defaultMessage="Average" description="Browser timings column: mean" />
          </DataTableHeader>
          <DataTableHeader className="hidden w-24 sm:table-cell" align="end">
            <FormattedMessage defaultMessage="Largest" description="Statistics column: the largest value a measure took" />
          </DataTableHeader>
          <DataTableHeader className="hidden w-24 sm:table-cell" align="end">
            <FormattedMessage defaultMessage="Total" description="Statistics column: a measure's values summed" />
          </DataTableHeader>
        </DataTableHead>
        <DataTableBody>
          {rows.map((m) => (
            <DataTableRow key={m.name}>
              <DataTableCell>
                <span className="block truncate" title={m.name}>
                  {known[m.name] ?? m.name}
                </span>
              </DataTableCell>
              <DataTableCell align="end" className="tabular-nums">
                {intl.formatNumber(m.count)}
              </DataTableCell>
              <DataTableCell align="end" className="tabular-nums">
                {num(m.avg)}
              </DataTableCell>
              <DataTableCell align="end" className="hidden tabular-nums sm:table-cell">
                {num(m.max)}
              </DataTableCell>
              <DataTableCell align="end" className="hidden tabular-nums sm:table-cell">
                {num(m.sum)}
              </DataTableCell>
            </DataTableRow>
          ))}
        </DataTableBody>
      </DataTable>
    </>
  );
}
