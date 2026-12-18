import { createFileRoute } from "@tanstack/react-router";
import { useState, type ReactNode } from "react";
import { FormattedMessage, FormattedTime, useIntl } from "react-intl";

import { useMonitoring, type MetricSeries, type MonitoringRange, type RunningCopy } from "@/api/monitoring";
import { DelayedFallback } from "@/components/DelayedFallback";
import { RequestError } from "@/components/RequestError";
import { MetricChart, type MetricLine } from "@/components/stats/charts";
import { Button } from "@/components/ui/button";

/**
 * The deployment's Redis and container app as Azure Monitor sees them — memory, load, every copy
 * running (`steel_event::monitoring`, `docs/DEPLOY_AZURE.md`). The test system shows production's,
 * asked as whoever is looking.
 */
export const Route = createFileRoute("/super-admin/monitoring")({
  head: () => ({ meta: [{ title: "Monitoring · steel" }] }),
  component: MonitoringPage,
});

const RANGES: MonitoringRange[] = ["hour", "day", "week", "month"];

/** The last figure of a series. */
function latest(series: MetricSeries[] | undefined, metric: string): number | null {
  const s = series?.find((x) => x.metric === metric && !x.copy);
  const point = [...(s?.points ?? [])].reverse().find((p) => p[1] !== null);
  return point ? point[1] : null;
}

function lines(series: MetricSeries[] | undefined, metric: string, name: string): MetricLine[] {
  return (series ?? []).filter((s) => s.metric === metric).map((s) => ({ name: s.copy ? shortCopy(s.copy) : name, points: s.points }));
}

/** `steel-online--0000109-6f7d4f4859-kp259` → `0000109 · kp259`: the revision and the copy. */
function shortCopy(name: string) {
  const parts = name.split("-");
  const revision = name.match(/--(\d+)/)?.[1];
  return revision ? `${revision} · ${parts[parts.length - 1]}` : name;
}

function MonitoringPage() {
  const intl = useIntl();
  const [range, setRange] = useState<MonitoringRange>("hour");
  const report = useMonitoring(range);
  const rangeLabel: Record<MonitoringRange, string> = {
    hour: intl.formatMessage({ defaultMessage: "1 hour", description: "Monitoring range" }),
    day: intl.formatMessage({ defaultMessage: "1 day", description: "Monitoring range" }),
    week: intl.formatMessage({ defaultMessage: "7 days", description: "Monitoring range" }),
    month: intl.formatMessage({ defaultMessage: "30 days", description: "Monitoring range" }),
  };
  const data = report.data;
  return (
    <section className="grid gap-5">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 className="text-xl font-semibold">
            <FormattedMessage defaultMessage="Monitoring" description="Heading of the admin monitoring page" />
          </h2>
          <p className="mt-1 text-sm text-muted-foreground">
            {data?.relayed_from ? (
              <FormattedMessage
                defaultMessage="Production, as Azure Monitor sees it — asked through {host}."
                description="Where the monitoring figures come from, on the test system"
                values={{ host: new URL(data.relayed_from).host }}
              />
            ) : (
              <FormattedMessage
                defaultMessage="This deployment, as Azure Monitor sees it."
                description="Where the monitoring figures come from, in production"
              />
            )}{" "}
            {data?.generated_at ? (
              <FormattedMessage
                defaultMessage="As of {time}."
                description="When the monitoring figures were read"
                values={{ time: <FormattedTime value={data.generated_at} /> }}
              />
            ) : null}
          </p>
        </div>
        <div className="flex gap-1">
          {RANGES.map((r) => (
            <Button key={r} size="sm" variant={r === range ? "default" : "outline"} onClick={() => setRange(r)}>
              {rangeLabel[r]}
            </Button>
          ))}
        </div>
      </div>

      {report.isPending ? (
        <DelayedFallback className="py-16" />
      ) : report.isError ? (
        <RequestError error={report.error} />
      ) : !data?.configured ? (
        <Notice>
          <FormattedMessage
            defaultMessage="Monitoring is not set up on this server."
            description="The server has neither Azure resources nor a deployment to ask"
          />
        </Notice>
      ) : data.refused ? (
        <Notice>
          <FormattedMessage
            defaultMessage="{host} did not answer: you are not its administrator, or the version running there has no monitoring yet."
            description="Production refused the relayed monitoring question"
            values={{ host: data.relayed_from ? new URL(data.relayed_from).host : "" }}
          />
        </Notice>
      ) : (
        <>
          {data.problems && data.problems.length > 0 ? (
            <div className="rounded-lg border border-destructive/40 p-4 text-sm">
              <div className="font-medium text-destructive">
                <FormattedMessage defaultMessage="Some figures could not be read" description="Monitoring: Azure refused part of the question" />
              </div>
              <ul className="mt-1 list-disc pl-5 text-muted-foreground">
                {data.problems.map((p) => (
                  <li key={p}>{p}</li>
                ))}
              </ul>
            </div>
          ) : null}
          {data.app ? <AppSection app={data.app} byClock={range === "hour" || range === "day"} /> : null}
          {data.redis ? <RedisSection redis={data.redis} byClock={range === "hour" || range === "day"} /> : null}
        </>
      )}
    </section>
  );
}

function Notice({ children }: { children: ReactNode }) {
  return <p className="rounded-lg border border-dashed p-6 text-center text-sm text-muted-foreground">{children}</p>;
}

const percent = (v: number) => `${Math.round(v)}%`;
const megabytes = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;

function Tile({ label, value, hint }: { label: ReactNode; value: ReactNode; hint?: ReactNode }) {
  return (
    <div className="rounded-lg border bg-card p-3">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="mt-1 text-lg font-semibold tabular-nums">{value}</div>
      {hint ? <div className="text-xs text-muted-foreground">{hint}</div> : null}
    </div>
  );
}

function ChartCard({ title, children }: { title: ReactNode; children: ReactNode }) {
  return (
    <div className="rounded-lg border bg-card p-3">
      <div className="mb-2 text-sm font-medium">{title}</div>
      {children}
    </div>
  );
}

function AppSection({ app, byClock }: { app: NonNullable<import("@/api/monitoring").Monitoring["app"]>; byClock: boolean }) {
  const intl = useIntl();
  const running = app.copies.filter((c) => c.state === "Running").length;
  const cpuLines = app.by_copy.length ? lines(app.by_copy, "CpuPercentage", "CPU") : lines(app.series, "CpuPercentage", "CPU");
  const memoryLines = app.by_copy.length
    ? lines(app.by_copy, "MemoryPercentage", "Memory")
    : lines(app.series, "MemoryPercentage", "Memory");
  const total = intl.formatMessage({ defaultMessage: "All copies", description: "Monitoring chart line: the container app as a whole" });
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold">
        <FormattedMessage defaultMessage="Container app" description="Monitoring section: the application's containers" /> ·{" "}
        <span className="font-normal text-muted-foreground">{app.name}</span>
      </h3>
      <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <Tile
          label={<FormattedMessage defaultMessage="Copies running" description="Monitoring tile: replicas" />}
          value={running}
          hint={
            <FormattedMessage
              defaultMessage="at least {min}, at most {max}"
              description="Monitoring tile hint: the scale limits"
              values={{ min: app.min_replicas, max: app.max_replicas }}
            />
          }
        />
        <Tile
          label={<FormattedMessage defaultMessage="Each copy has" description="Monitoring tile: the size of one replica" />}
          value={`${app.cpu} vCPU · ${app.memory}`}
          hint={app.revision}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Requests" description="Monitoring tile: requests in the latest step" />}
          value={latest(app.series, "Requests") ?? "—"}
          hint={<FormattedMessage defaultMessage="in the latest step" description="Monitoring tile hint" />}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Response time" description="Monitoring tile: average response time" />}
          value={latest(app.series, "ResponseTime") !== null ? `${Math.round(latest(app.series, "ResponseTime")!)} ms` : "—"}
          hint={<FormattedMessage defaultMessage="average, latest step" description="Monitoring tile hint" />}
        />
      </div>
      <CopiesTable copies={app.copies} />
      <div className="grid gap-3 lg:grid-cols-2">
        <ChartCard title={<FormattedMessage defaultMessage="CPU, % of each copy's limit" description="Monitoring chart" />}>
          <MetricChart lines={cpuLines.map((l) => (app.by_copy.length ? l : { ...l, name: total }))} format={percent} byClock={byClock} max={100} />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Memory, % of each copy's limit" description="Monitoring chart" />}>
          <MetricChart lines={memoryLines.map((l) => (app.by_copy.length ? l : { ...l, name: total }))} format={percent} byClock={byClock} max={100} />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Copies running" description="Monitoring chart" />}>
          <MetricChart lines={lines(app.series, "Replicas", total)} format={(v) => String(Math.round(v))} byClock={byClock} whole />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Requests per step" description="Monitoring chart" />}>
          <MetricChart lines={lines(app.series, "Requests", total)} format={(v) => String(Math.round(v))} byClock={byClock} whole />
        </ChartCard>
      </div>
    </div>
  );
}

function CopiesTable({ copies }: { copies: RunningCopy[] }) {
  return (
    <div className="overflow-x-auto rounded-lg border bg-card">
      <table className="w-full text-sm">
        <thead className="text-xs text-muted-foreground">
          <tr className="border-b text-left">
            <th className="px-3 py-2 font-medium">
              <FormattedMessage defaultMessage="Copy" description="Monitoring table column: replica" />
            </th>
            <th className="px-3 py-2 font-medium">
              <FormattedMessage defaultMessage="Since" description="Monitoring table column: when the replica started" />
            </th>
            <th className="px-3 py-2 font-medium">
              <FormattedMessage defaultMessage="State" description="Monitoring table column: replica state" />
            </th>
            <th className="px-3 py-2 text-right font-medium">CPU</th>
            <th className="px-3 py-2 text-right font-medium">
              <FormattedMessage defaultMessage="Memory" description="Monitoring table column" />
            </th>
            <th className="px-3 py-2 text-right font-medium">
              <FormattedMessage defaultMessage="Restarts" description="Monitoring table column" />
            </th>
          </tr>
        </thead>
        <tbody>
          {copies.map((c) => (
            <tr key={c.name} className="border-b last:border-0">
              <td className="px-3 py-2 font-mono text-xs" title={c.name}>
                {shortCopy(c.name)}
              </td>
              <td className="px-3 py-2">
                <FormattedTime value={c.created} month="short" day="numeric" />
              </td>
              <td className="px-3 py-2">
                <CopyState state={c.state} />
                {c.ready ? null : (
                  <span className="text-destructive">
                    {" "}
                    <FormattedMessage defaultMessage="(not ready)" description="Monitoring: a replica that is not answering yet" />
                  </span>
                )}
              </td>
              <td className="px-3 py-2 text-right tabular-nums">
                {c.now?.CpuPercentage != null ? percent(c.now.CpuPercentage) : "—"}
              </td>
              <td className="px-3 py-2 text-right tabular-nums">
                {c.now?.WorkingSetBytes != null ? megabytes(c.now.WorkingSetBytes) : "—"}
                {c.now?.MemoryPercentage != null ? ` · ${percent(c.now.MemoryPercentage)}` : ""}
              </td>
              <td className={`px-3 py-2 text-right tabular-nums ${c.restarts > 0 ? "text-destructive" : ""}`}>{c.restarts}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Azure's word for a copy's state, in the page's language where it is one of the usual ones. */
function CopyState({ state }: { state: string }) {
  switch (state) {
    case "Running":
      return <FormattedMessage defaultMessage="Running" description="Monitoring: a replica's state" />;
    case "Starting":
      return <FormattedMessage defaultMessage="Starting" description="Monitoring: a replica's state" />;
    case "NotRunning":
      return <FormattedMessage defaultMessage="Stopped" description="Monitoring: a replica's state" />;
    default:
      return <>{state}</>;
  }
}

function RedisSection({ redis, byClock }: { redis: NonNullable<import("@/api/monitoring").Monitoring["redis"]>; byClock: boolean }) {
  const used = latest(redis.series, "usedmemory");
  const usedPercent = latest(redis.series, "usedmemorypercentage");
  const latency = latest(redis.series, "cacheLatency");
  const plain = (v: number) => String(Math.round(v));
  return (
    <div className="grid gap-3">
      <h3 className="font-semibold">
        Redis · <span className="font-normal text-muted-foreground">{redis.name} · {redis.sku.replace("_", " ")}</span>
      </h3>
      <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <Tile
          label={<FormattedMessage defaultMessage="Memory used" description="Monitoring tile: Redis memory" />}
          value={used !== null ? megabytes(used) : "—"}
          hint={
            usedPercent !== null ? (
              <FormattedMessage defaultMessage="{percent} of the plan" description="Monitoring tile hint: Redis memory share" values={{ percent: percent(usedPercent) }} />
            ) : null
          }
        />
        <Tile
          label={<FormattedMessage defaultMessage="Server load" description="Monitoring tile: Redis CPU" />}
          value={latest(redis.series, "serverLoad") !== null ? percent(latest(redis.series, "serverLoad")!) : "—"}
        />
        <Tile
          label={<FormattedMessage defaultMessage="Keys" description="Monitoring tile: Redis keys" />}
          value={latest(redis.series, "totalkeys")?.toLocaleString() ?? "—"}
          hint={
            <FormattedMessage
              defaultMessage="{clients} connections"
              description="Monitoring tile hint: Redis clients"
              values={{ clients: latest(redis.series, "connectedclients") ?? "—" }}
            />
          }
        />
        <Tile
          label={<FormattedMessage defaultMessage="Latency" description="Monitoring tile: Redis latency" />}
          value={latency !== null ? `${(latency / 1000).toFixed(2)} ms` : "—"}
          hint={
            <FormattedMessage
              defaultMessage="{ops} operations/s at peak"
              description="Monitoring tile hint: Redis operations"
              values={{ ops: latest(redis.series, "operationsPerSecond") ?? "—" }}
            />
          }
        />
      </div>
      <div className="grid gap-3 lg:grid-cols-2">
        <ChartCard title={<FormattedMessage defaultMessage="Memory, % of the plan" description="Monitoring chart" />}>
          <MetricChart lines={lines(redis.series, "usedmemorypercentage", "Redis")} format={percent} byClock={byClock} max={100} />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Server load" description="Monitoring chart" />}>
          <MetricChart lines={lines(redis.series, "serverLoad", "Redis")} format={percent} byClock={byClock} max={100} />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Operations per second, peak" description="Monitoring chart" />}>
          <MetricChart lines={lines(redis.series, "operationsPerSecond", "Redis")} format={plain} byClock={byClock} whole />
        </ChartCard>
        <ChartCard title={<FormattedMessage defaultMessage="Keys" description="Monitoring chart" />}>
          <MetricChart lines={lines(redis.series, "totalkeys", "Redis")} format={plain} byClock={byClock} whole />
        </ChartCard>
      </div>
    </div>
  );
}
