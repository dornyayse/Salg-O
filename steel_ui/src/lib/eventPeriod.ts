/**
 * Which stretch of the calendar the events list is showing.
 *
 * With nothing chosen it shows **this month and next**, as whole months: what is coming up,
 * without the half-months a window around today gave, which read as a filter nobody had set
 * (it was the federation's fortnight either side of today until 2026-12). A chosen range — a
 * from day, a to day, or both — shows exactly that, and is what the page's two date fields,
 * its month shortcuts and its load-a-month buttons write; a chosen month or year (older
 * links) shows that month or year.
 */

export interface Period {
  /** Inclusive `YYYY-MM-DD` bounds, what the server narrows by; empty is open on that end. */
  from: string;
  to: string;
  /** Which kind of stretch this is, for saying it. */
  kind: "window" | "month" | "year" | "range";
  year: number;
  /** 1–12; meaningful for `month`. */
  month: number;
}

const iso = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

const addDays = (d: Date, days: number) =>
  new Date(d.getFullYear(), d.getMonth(), d.getDate() + days);

/** A `YYYY-MM-DD` that is a real day, or `undefined`. */
export function isoDay(value: unknown): string | undefined {
  if (typeof value !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return undefined;
  const d = new Date(`${value}T00:00:00`);
  return Number.isNaN(d.getTime()) || iso(d) !== value ? undefined : value;
}

/** The first and last day of a month, as a range. */
export function monthRange(year: number, month: number): { from: string; to: string } {
  const last = new Date(year, month, 0).getDate();
  const mm = String(month).padStart(2, "0");
  return { from: `${year}-${mm}-01`, to: `${year}-${mm}-${last}` };
}

/**
 * The stretch of calendar off the address: a range when one is given (either end may be
 * open), else a year and month (older links), else the window around today.
 */
export function periodOf(
  year: number | undefined,
  month: number | undefined,
  today: Date,
  range?: { from?: string; to?: string },
): Period {
  if (range?.from || range?.to) {
    // The month the arrows step from: the range's start, else its end.
    const anchor = new Date(`${range.from ?? range.to}T00:00:00`);
    return {
      from: range.from ?? "",
      to: range.to ?? "",
      kind: "range",
      year: anchor.getFullYear(),
      month: anchor.getMonth() + 1,
    };
  }
  if (year && month) {
    const last = new Date(year, month, 0).getDate();
    const mm = String(month).padStart(2, "0");
    return { from: `${year}-${mm}-01`, to: `${year}-${mm}-${last}`, kind: "month", year, month };
  }
  if (year) {
    return { from: `${year}-01-01`, to: `${year}-12-31`, kind: "year", year, month: 0 };
  }
  const next = new Date(today.getFullYear(), today.getMonth() + 1, 1);
  return {
    from: monthRange(today.getFullYear(), today.getMonth() + 1).from,
    to: monthRange(next.getFullYear(), next.getMonth() + 1).to,
    kind: "window",
    year: today.getFullYear(),
    month: today.getMonth() + 1,
  };
}

/** The month before or after a period's month, as the address writes it. */
export function stepMonth(period: Period, by: -1 | 1): { year: number; month: number } {
  const d = new Date(period.year, period.month - 1 + by, 1);
  return { year: d.getFullYear(), month: d.getMonth() + 1 };
}

/**
 * The months (`YYYY-MM`) from one day to another, both ends included — `null` with an end open
 * or a stretch longer than `cap` months, where walking month by month is not the shape.
 */
export function monthsBetween(from: string, to: string, cap = 36): string[] | null {
  if (!from || !to) return null;
  const out: string[] = [];
  const end = to.slice(0, 7);
  for (let d = new Date(`${from.slice(0, 7)}-01T00:00:00`); out.length <= cap; d = new Date(d.getFullYear(), d.getMonth() + 1, 1)) {
    const month = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
    out.push(month);
    if (month >= end) return out;
  }
  return null;
}

/** Monday-based week, as a comparable number — for drawing a line where a week starts. */
export function weekOf(day: string): number {
  const d = new Date(`${day}T00:00:00`);
  const monday = addDays(d, -((d.getDay() + 6) % 7));
  return Math.round(monday.getTime() / 86_400_000);
}
