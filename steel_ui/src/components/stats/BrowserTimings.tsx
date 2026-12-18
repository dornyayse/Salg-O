/**
 * What the browsers measured (`lib/perf.ts`): the first load, screens becoming ready, how
 * responsive the page was, and the API as people waited for it. `docs/STATISTICS.md`.
 */
import type { ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import type { StatsClientMetric } from "@/api/stats";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTableRow,
} from "@/components/DataTable";

import { SectionHeading } from "./ReportView";

/** API rows shown: the ones people waited on longest in total. */
const API_ROWS = 25;

export function BrowserTimings({ metrics }: { metrics: StatsClientMetric[] }) {
  const intl = useIntl();
  const known: Record<string, string> = {
    "load.ttfb": intl.formatMessage({ defaultMessage: "First byte of the page", description: "Browser timing: time to first byte" }),
    "load.dom_ready": intl.formatMessage({ defaultMessage: "Page parsed", description: "Browser timing: DOMContentLoaded" }),
    "load.complete": intl.formatMessage({ defaultMessage: "Page loaded", description: "Browser timing: load event" }),
    "load.fcp": intl.formatMessage({ defaultMessage: "First paint", description: "Browser timing: first contentful paint" }),
    "load.lcp": intl.formatMessage({ defaultMessage: "Largest paint", description: "Browser timing: largest contentful paint" }),
    "thread.interaction": intl.formatMessage({
      defaultMessage: "Tap or key until drawn",
      description: "Browser timing: interaction to next paint",
    }),
    "thread.long_task": intl.formatMessage({
      defaultMessage: "Main thread blocked (over 50 ms)",
      description: "Browser timing: a long task",
    }),
  };
  const of = (prefix: string) => metrics.filter((m) => m.name.startsWith(prefix));
  // In the order they happen, rather than by name.
  const order = Object.keys(known);
  const page = [...of("load."), ...of("thread.")].sort((a, b) => order.indexOf(a.name) - order.indexOf(b.name));
  const firstScreens = of("screen.load:");
  const screens = of("screen.nav:");
  const api = of("api.")
    .sort((a, b) => b.ms_avg * b.count - a.ms_avg * a.count)
    .slice(0, API_ROWS);

  if (metrics.length === 0) {
    return (
      <>
        <Heading />
        <p className="text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="No browser has reported yet." description="Browser timings empty state" />
        </p>
      </>
    );
  }

  return (
    <>
      <Heading />
      {page.length > 0 && (
        <TimingTable
          title={<FormattedMessage defaultMessage="Page" description="Browser timings group: page load and responsiveness" />}
          rows={page}
          label={(m) => known[m.name] ?? m.name}
        />
      )}
      {firstScreens.length > 0 && (
        <TimingTable
          title={
            <FormattedMessage
              defaultMessage="Opening the application on a screen, until its data is shown"
              description="Browser timings group: first screen of a page load"
            />
          }
          rows={firstScreens}
          label={(m) => m.name.slice("screen.load:".length)}
          mono
        />
      )}
      {screens.length > 0 && (
        <TimingTable
          title={
            <FormattedMessage
              defaultMessage="Moving to a screen, until its data is shown"
              description="Browser timings group: in-app navigation"
            />
          }
          rows={screens}
          label={(m) => m.name.slice("screen.nav:".length)}
          mono
        />
      )}
      {api.length > 0 && (
        <TimingTable
          title={
            <FormattedMessage
              defaultMessage="Requests, as the browser waited for them"
              description="Browser timings group: API calls timed in the browser"
            />
          }
          rows={api}
          label={(m) => m.name.slice("api.".length)}
          mono
        />
      )}
    </>
  );
}

function Heading() {
  return (
    <SectionHeading>
      <FormattedMessage defaultMessage="In the browser" description="Statistics heading: timings measured by browsers" />
    </SectionHeading>
  );
}

function TimingTable({
  title,
  rows,
  label,
  mono = false,
}: {
  title: ReactNode;
  rows: StatsClientMetric[];
  label: (m: StatsClientMetric) => string;
  mono?: boolean;
}) {
  const intl = useIntl();
  const time = (ms: number | null) =>
    ms === null
      ? "–"
      : ms >= 120_000
        ? `${intl.formatNumber(ms / 60_000, { maximumFractionDigits: 1 })} min`
        : ms >= 1000
        ? `${intl.formatNumber(ms / 1000, { maximumFractionDigits: 1 })} s`
        : `${intl.formatNumber(ms, { maximumFractionDigits: 0 })} ms`;
  // A quantile is the slot's upper edge, so it reads as "within".
  const within = (ms: number | null) => (ms === null ? "–" : `≤ ${time(ms)}`);

  return (
    <div className="grid gap-2">
      <p className="text-sm font-medium">{title}</p>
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
            <FormattedMessage defaultMessage="3 in 4" description="Browser timings column: 75th percentile" />
          </DataTableHeader>
          <DataTableHeader className="hidden w-24 md:table-cell" align="end">
            <FormattedMessage defaultMessage="19 in 20" description="Browser timings column: 95th percentile" />
          </DataTableHeader>
          <DataTableHeader className="hidden w-24 md:table-cell" align="end">
            <FormattedMessage defaultMessage="Slowest" description="Browser timings column: maximum" />
          </DataTableHeader>
        </DataTableHead>
        <DataTableBody>
          {rows.map((m) => (
            <DataTableRow key={m.name}>
              <DataTableCell>
                <span className={mono ? "block truncate font-mono text-xs" : "block truncate"} title={m.name}>
                  {label(m)}
                </span>
              </DataTableCell>
              <DataTableCell align="end" className="tabular-nums">
                {intl.formatNumber(m.count)}
              </DataTableCell>
              <DataTableCell align="end" className="tabular-nums">
                {time(m.ms_avg)}
              </DataTableCell>
              <DataTableCell align="end" className="hidden tabular-nums sm:table-cell">
                {within(m.ms_p75)}
              </DataTableCell>
              <DataTableCell align="end" className="hidden tabular-nums md:table-cell">
                {within(m.ms_p95)}
              </DataTableCell>
              <DataTableCell align="end" className="hidden tabular-nums md:table-cell">
                {time(m.ms_max)}
              </DataTableCell>
            </DataTableRow>
          ))}
        </DataTableBody>
      </DataTable>
    </div>
  );
}

/**
 * **The race travelling between the cloud and the machine running it**, as the cloud saw each
 * push land (`stats::SYNC_METRICS`): a change asked for online until the machine collected it
 * and until it came back done, and one made at the machine until it reached the cloud.
 */
export function SyncTimings({ metrics }: { metrics: StatsClientMetric[] }) {
  const intl = useIntl();
  if (metrics.length === 0) return null;
  const known: Record<string, string> = {
    "queued.collected": intl.formatMessage({
      defaultMessage: "Asked for online, until the machine collected it",
      description: "Sync timing: from a change queued online to the machine running the race taking it",
    }),
    "queued.confirmed": intl.formatMessage({
      defaultMessage: "Asked for online, until it came back done",
      description: "Sync timing: from a change queued online to the cloud learning it was carried out",
    }),
    "pushed.delay": intl.formatMessage({
      defaultMessage: "Made at the machine, until it reached the cloud",
      description: "Sync timing: from a change made at the machine running the race to it arriving online",
    }),
  };
  const order = Object.keys(known);
  const rows = [...metrics].sort((a, b) => order.indexOf(a.name) - order.indexOf(b.name));
  return (
    <>
      <SectionHeading>
        <FormattedMessage defaultMessage="Synchronization" description="Statistics heading: how long the race took to travel between the cloud and the machine running it" />
      </SectionHeading>
      <TimingTable
        title={
          <FormattedMessage
            defaultMessage="How long a change took between online and the machine running the race"
            description="Statistics: the sync timings table's title"
          />
        }
        rows={rows}
        label={(m) => known[m.name] ?? m.name}
      />
    </>
  );
}
