/**
 * The statistics pages' charts. Recharts lives only here, so only those pages load it.
 *
 * Colours are the theme's `--chart-*` tokens, so a chart follows light and dark mode with
 * the rest of the page.
 */
import { useMemo } from "react";
import { useIntl } from "react-intl";
import {
  Area,
  AreaChart,
  Bar,
  BarChart,
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";

import type { DailyChanges, StatsHour } from "@/api/stats";

export const CHART_COLORS = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--destructive)",
  "var(--muted-foreground)",
];

const AXIS = { fontSize: 11, fill: "var(--muted-foreground)" };
const TOOLTIP = {
  cursor: { fill: "var(--muted)", fillOpacity: 0.5 },
  contentStyle: {
    background: "var(--popover)",
    border: "1px solid var(--border)",
    borderRadius: 6,
    color: "var(--popover-foreground)",
    fontSize: 12,
  },
  labelStyle: { color: "var(--popover-foreground)", fontWeight: 600 },
};

/** `2026-10-14T13` (UTC) as a moment. */
const hourDate = (hour: string) => new Date(`${hour}:00:00Z`);

export interface Series {
  key: keyof StatsHour;
  label: string;
  color: string;
}

/**
 * Hours along the bottom, one or more series up the side. A day's window reads by the
 * clock; a longer one by the date, with the clock in the tooltip.
 */
export function HourlyChart({
  hours,
  series,
  kind,
  unit,
  stacked = false,
}: {
  hours: StatsHour[];
  series: Series[];
  kind: "area" | "bar" | "line";
  /** Appended to values in the tooltip — `ms`. */
  unit?: string;
  stacked?: boolean;
}) {
  const intl = useIntl();
  const short = hours.length <= 48;
  const tick = (hour: string) =>
    short
      ? intl.formatTime(hourDate(hour), { hour: "2-digit", minute: "2-digit" })
      : intl.formatDate(hourDate(hour), { month: "short", day: "numeric" });
  const label = (hour: unknown) =>
    intl.formatDate(hourDate(String(hour)), {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  const value = (v: unknown) =>
    typeof v === "number" ? `${intl.formatNumber(v, { maximumFractionDigits: 1 })}${unit ? ` ${unit}` : ""}` : "–";

  const common = (
    <>
      <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" vertical={false} />
      <XAxis dataKey="hour" tickFormatter={tick} tick={AXIS} minTickGap={24} stroke="var(--border)" />
      <YAxis tick={AXIS} width={44} allowDecimals={false} stroke="var(--border)" />
      <Tooltip {...TOOLTIP} labelFormatter={label} formatter={value} />
      {series.length > 1 && <Legend wrapperStyle={{ fontSize: 12 }} />}
    </>
  );

  return (
    <div className="h-56 w-full overflow-hidden">
      <ResponsiveContainer width="100%" height="100%">
        {kind === "bar" ? (
          <BarChart data={hours}>
            {common}
            {series.map((s) => (
              <Bar
                key={s.key}
                dataKey={s.key}
                name={s.label}
                fill={s.color}
                stackId={stacked ? "one" : undefined}
                isAnimationActive={false}
              />
            ))}
          </BarChart>
        ) : kind === "line" ? (
          <LineChart data={hours}>
            {common}
            {series.map((s) => (
              <Line
                key={s.key}
                dataKey={s.key}
                name={s.label}
                stroke={s.color}
                // A dot per hour that has one: an hour alone between empty ones is no line at all.
                dot={{ r: 2, fill: s.color }}
                strokeWidth={2}
                connectNulls
                isAnimationActive={false}
              />
            ))}
          </LineChart>
        ) : (
          <AreaChart data={hours}>
            {common}
            {series.map((s) => (
              <Area
                key={s.key}
                dataKey={s.key}
                name={s.label}
                stroke={s.color}
                fill={s.color}
                fillOpacity={0.2}
                strokeWidth={2}
                stackId={stacked ? "one" : undefined}
                isAnimationActive={false}
              />
            ))}
          </AreaChart>
        )}
      </ResponsiveContainer>
    </div>
  );
}

/**
 * An event's whole change trail, a bar per day stacked by what changed. Days nothing
 * happened are left out: a race is a few busy days months apart, and a calendar axis would
 * draw them as slivers at the two ends of an empty chart.
 */
export function HistoryChart({
  history,
  sourceLabel,
}: {
  history: DailyChanges[];
  sourceLabel: (source: string) => string;
}) {
  const intl = useIntl();
  const { rows, sources } = useMemo(() => {
    const totals = new Map<string, number>();
    const byDay = new Map<string, Record<string, number | string>>();
    for (const { day, source, changes } of history) {
      totals.set(source, (totals.get(source) ?? 0) + changes);
      const row = byDay.get(day) ?? { day };
      row[source] = changes;
      byDay.set(day, row);
    }
    // Biggest first, and everything past the palette folded into one.
    const ranked = [...totals.entries()].sort((a, b) => b[1] - a[1]).map(([s]) => s);
    const shown = ranked.slice(0, CHART_COLORS.length - 1);
    const rest = ranked.slice(CHART_COLORS.length - 1);
    const rows = [...byDay.values()]
      .map((row): Record<string, number | string> => {
        if (rest.length === 0) return row;
        let other = 0;
        for (const s of rest) other += Number(row[s] ?? 0);
        return { ...row, _other: other };
      })
      .sort((a, b) => String(a.day).localeCompare(String(b.day)));
    return { rows, sources: rest.length ? [...shown, "_other"] : shown };
  }, [history]);

  const day = (d: unknown) =>
    intl.formatDate(new Date(`${String(d)}T00:00:00Z`), {
      year: "numeric",
      month: "short",
      day: "numeric",
      timeZone: "UTC",
    });

  return (
    <div className="h-64 w-full overflow-hidden">
      <ResponsiveContainer width="100%" height="100%">
        <BarChart data={rows}>
          <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" vertical={false} />
          <XAxis dataKey="day" tickFormatter={day} tick={AXIS} minTickGap={24} stroke="var(--border)" />
          <YAxis tick={AXIS} width={44} allowDecimals={false} stroke="var(--border)" />
          <Tooltip {...TOOLTIP} labelFormatter={day} />
          <Legend wrapperStyle={{ fontSize: 12 }} />
          {sources.map((source, i) => (
            <Bar
              key={source}
              dataKey={source}
              name={sourceLabel(source)}
              stackId="day"
              maxBarSize={48}
              fill={CHART_COLORS[i % CHART_COLORS.length]}
              isAnimationActive={false}
            />
          ))}
        </BarChart>
      </ResponsiveContainer>
    </div>
  );
}

/** One line of a monitoring chart: `[time, value]` points, a gap where the value is missing. */
export interface MetricLine {
  name: string;
  points: [string, number | null][];
}

/**
 * Azure Monitor series over time (`super-admin/monitoring`): one line per copy or one in all,
 * an hour or a day read by the clock, longer by the date. `format` writes a value — a
 * percentage, megabytes — on the axis and in the tooltip; `max` fixes the top, as 100 for a
 * percentage, so a quiet hour does not look like a full one.
 */
export function MetricChart({
  lines,
  format,
  byClock,
  max,
  whole,
}: {
  lines: MetricLine[];
  format: (value: number) => string;
  byClock: boolean;
  max?: number;
  /** Counted things — copies, requests — get whole-number ticks. */
  whole?: boolean;
}) {
  const intl = useIntl();
  const rows = useMemo(() => {
    const byTime = new Map<string, Record<string, number | string | null>>();
    lines.forEach((line, i) => {
      for (const [time, value] of line.points) {
        const row = byTime.get(time) ?? { time };
        row[`l${i}`] = value;
        byTime.set(time, row);
      }
    });
    return [...byTime.values()].sort((a, b) => String(a.time).localeCompare(String(b.time)));
  }, [lines]);
  const when = (t: unknown) =>
    intl.formatDate(new Date(String(t)), byClock ? { hour: "2-digit", minute: "2-digit" } : { month: "short", day: "numeric" });
  const whenFull = (t: unknown) =>
    intl.formatDate(new Date(String(t)), { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
  return (
    <div className="h-48 w-full overflow-hidden">
      <ResponsiveContainer width="100%" height="100%">
        <LineChart data={rows}>
          <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" vertical={false} />
          <XAxis dataKey="time" tickFormatter={when} tick={AXIS} minTickGap={32} stroke="var(--border)" />
          <YAxis
            tick={AXIS}
            width={56}
            stroke="var(--border)"
            domain={[0, max ?? "auto"]}
            allowDecimals={!whole}
            tickFormatter={(v: number) => format(v)}
          />
          <Tooltip {...TOOLTIP} labelFormatter={whenFull} formatter={(v) => (typeof v === "number" ? format(v) : "—")} />
          {lines.length > 1 ? <Legend wrapperStyle={{ fontSize: 11 }} /> : null}
          {lines.map((line, i) => (
            <Line
              key={line.name}
              dataKey={`l${i}`}
              name={line.name}
              stroke={CHART_COLORS[i % CHART_COLORS.length]}
              dot={false}
              strokeWidth={1.5}
              connectNulls={false}
              isAnimationActive={false}
            />
          ))}
        </LineChart>
      </ResponsiveContainer>
    </div>
  );
}
