import { useNow } from "@/lib/now";
import { FormattedRelativeTime } from "react-intl";

import { useTimeFormat } from "@/lib/timeFormat";

/** The units to try, largest first, with how many seconds each is worth. */
const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["year", 31_536_000],
  ["month", 2_592_000],
  ["week", 604_800],
  ["day", 86_400],
  ["hour", 3600],
  ["minute", 60],
];

/**
 * When something happened — as an interval, or as the moment itself.
 *
 * "3 days ago" rather than a date is the default, because the question this answers on an
 * event list is "was I in the middle of this one", and a date makes the reader do the
 * subtraction. Rendered through `FormattedRelativeTime`, so Hungarian says *3 napja*
 * rather than an English string with a Hungarian number in it.
 *
 * It is a preference because the other reading is just as common and the two cannot both
 * be the default: mid-race, "2 minutes ago" is exactly wrong for a card read — the
 * organiser is reconciling against a clock on a wall and wants 14:52. So whoever is
 * looking at the screen chooses, and every one of these on the page changes together.
 */
export function RelativeTime({ at }: { at?: string | null }) {
  const { timestamps, dateTime } = useTimeFormat();
  const now = useNow();
  if (!at) return null;
  const then = Date.parse(at);
  if (Number.isNaN(then)) return null;

  if (timestamps === "absolute") {
    // The full moment, with a title carrying the same thing: a hover still answers
    // "which day was that" on a row that has been scrolled far from its heading.
    // The title the comment above promised and the element never carried, which matters
    // now that this sits in a fixed-width column and can be cut short.
    const when = new Date(then);
    return (
      <time dateTime={when.toISOString()} title={dateTime(when)}>
        {dateTime(when)}
      </time>
    );
  }

  const seconds = (then - now) / 1000;
  const magnitude = Math.abs(seconds);
  // Under a minute is "just now" territory; anything else picks the largest unit that
  // gives a whole number of at least one.
  const [unit, size] = UNITS.find(([, size]) => magnitude >= size) ?? ["second", 1];

  return (
    <time dateTime={new Date(then).toISOString()} title={dateTime(new Date(then))}>
      <FormattedRelativeTime
        value={Math.round(seconds / size)}
        unit={unit}
        numeric="auto"
        style="long"
      />
    </time>
  );
}
