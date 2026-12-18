/**
 * How this person wants dates and times written.
 *
 * # Why it is a setting at all
 *
 * The language already decides a default, and for most people that is right: Hungarian
 * writes 2026. 08. 11. and a 24-hour clock, English writes 11 Aug 2026 and half of the
 * world's English writes 2:52 pm. It stops being right the moment those two come apart —
 * a Hungarian club running an event in English, an organiser who wants ISO dates in
 * everything because that is what sorts, somebody reading a start list on a phone set to
 * a language nobody at the venue speaks. Tying the clock to the interface language means
 * the only way to fix a 12-hour start list is to change the whole application's language,
 * which is not a trade anybody should have to make at eight in the morning.
 *
 * # Where it is kept
 *
 * `localStorage`, per device, exactly like the language, the theme and the refresh
 * interval. Two reasons beyond consistency. It is a property of the *screen* — the laptop
 * at the finish is read by whoever is standing at it, and it should say the same thing to
 * all of them. And the public results page has no account at all: a spectator has to be
 * able to choose a 24-hour clock, and a preference stored against a user could never
 * reach them.
 *
 * # What it does not touch
 *
 * Elapsed times. A race time of 40:10 is forty minutes and ten seconds in every locale on
 * earth, and a split is a duration, not a clock. Only *times of day* and *dates* are
 * formatted here, which is why `clock` takes seconds-past-midnight and durations are
 * formatted by whoever owns them.
 */

/** Which clock: the language's own, or forced. */
export type ClockFormat = "auto" | "12" | "24";

/** How a date is written. */
export type DateFormat = "auto" | "iso" | "day-first" | "month-first";

/** Whether a past moment is written as an interval or as the time it happened. */
export type TimestampStyle = "relative" | "absolute";

export interface TimePreferences {
  clock: ClockFormat;
  date: DateFormat;
  timestamps: TimestampStyle;
}

/** Following the language, and "3 days ago" — what the application did before this. */
export const DEFAULT_PREFERENCES: TimePreferences = {
  clock: "auto",
  date: "auto",
  timestamps: "relative",
};

export const STORAGE_KEY = "steel.timeformat";

const CLOCKS: ClockFormat[] = ["auto", "12", "24"];
const DATES: DateFormat[] = ["auto", "iso", "day-first", "month-first"];
const TIMESTAMPS: TimestampStyle[] = ["relative", "absolute"];

export function readStoredPreferences(): TimePreferences {
  if (typeof window === "undefined") return DEFAULT_PREFERENCES;
  let raw: string | null = null;
  try {
    raw = window.localStorage?.getItem(STORAGE_KEY) ?? null;
  } catch {
    // Private browsing, or storage turned off. The defaults apply.
    return DEFAULT_PREFERENCES;
  }
  if (!raw) return DEFAULT_PREFERENCES;
  try {
    const parsed = JSON.parse(raw) as Partial<TimePreferences>;
    // Each field checked on its own, so a stored value from an older version — or a
    // hand-edited one — costs that one field rather than the whole preference.
    return {
      clock: CLOCKS.includes(parsed.clock as ClockFormat)
        ? (parsed.clock as ClockFormat)
        : DEFAULT_PREFERENCES.clock,
      date: DATES.includes(parsed.date as DateFormat)
        ? (parsed.date as DateFormat)
        : DEFAULT_PREFERENCES.date,
      timestamps: TIMESTAMPS.includes(parsed.timestamps as TimestampStyle)
        ? (parsed.timestamps as TimestampStyle)
        : DEFAULT_PREFERENCES.timestamps,
    };
  } catch {
    return DEFAULT_PREFERENCES;
  }
}

/** What every formatter here needs: the choices, and the language they fall back to. */
export interface TimeFormatter extends TimePreferences {
  /** A time of day, from a `Date`. */
  time: (at: Date) => string;
  /** A date, without the time. */
  date_: (at: Date) => string;
  /** A date and a time of day, in that order. */
  dateTime: (at: Date) => string;
  /**
   * A time of day from **seconds past midnight**, which is how a punch is recorded and
   * how a start time leaves a plugin. Wraps past a day, so a race that crossed midnight
   * still reads as a clock rather than as 25:10.
   */
  clockSeconds: (seconds: number | null | undefined) => string;
  /** As `clockSeconds`, from minutes past midnight — how a drawn start is stored. */
  clockMinutes: (minutes: number | null | undefined) => string;
  setPreferences: (next: Partial<TimePreferences>) => void;
}

/**
 * Builds the formatters for one language and one set of choices.
 *
 * Exported and pure so the same rules can be handed to a plugin, which has no React
 * context of its own, and tested without a DOM.
 */
export function makeTimeFormatter(locale: string, prefs: TimePreferences) {
  // `undefined` rather than a boolean is what tells Intl to use the locale's own
  // convention. Passing `hour12: false` where the locale already means it is not the same
  // thing — it forces 24-hour with an 0-23 range, and some locales write 24:00.
  const hour12 = prefs.clock === "auto" ? undefined : prefs.clock === "12";

  const timeFormat = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    hour12,
  });
  const timeWithSeconds = new Intl.DateTimeFormat(locale, {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12,
  });
  const localeDate = new Intl.DateTimeFormat(locale, { dateStyle: "medium" });

  const pad = (n: number) => String(n).padStart(2, "0");

  /**
   * The date, written the chosen way.
   *
   * The three explicit orders are built by hand rather than asked of Intl, because Intl
   * has no way to say "day first, whatever the locale" — the closest is picking another
   * locale's conventions, which drags its month names and separators along with it. Slash
   * separators for the two ordered forms and hyphens for ISO, which is what makes ISO
   * recognisable as ISO.
   */
  const date_ = (at: Date) => {
    const y = at.getFullYear();
    const m = pad(at.getMonth() + 1);
    const d = pad(at.getDate());
    switch (prefs.date) {
      case "iso":
        return `${y}-${m}-${d}`;
      case "day-first":
        return `${d}/${m}/${y}`;
      case "month-first":
        return `${m}/${d}/${y}`;
      default:
        return localeDate.format(at);
    }
  };

  const time = (at: Date) => timeFormat.format(at);
  const dateTime = (at: Date) => `${date_(at)} ${time(at)}`;

  /**
   * Seconds past midnight as a clock time.
   *
   * Formatted through Intl against a real date rather than assembled from `h:mm`, so a
   * 12-hour choice gets the language's own am/pm words — Intl knows that Hungarian
   * writes *de.* and *du.*, and a hand-built string would say AM.
   */
  const clockSeconds = (seconds: number | null | undefined) => {
    if (seconds == null || !Number.isFinite(seconds)) return "—";
    const day = 86_400;
    const within = ((Math.round(seconds) % day) + day) % day;
    // Any date will do: only the time is read out of it, and the epoch has no daylight
    // saving anywhere to shift the hour by one.
    const at = new Date(2000, 0, 1, 0, 0, within);
    return timeWithSeconds.format(at);
  };

  const clockMinutes = (minutes: number | null | undefined) =>
    minutes == null || !Number.isFinite(minutes)
      ? "—"
      : timeFormat.format(new Date(2000, 0, 1, 0, Math.round(minutes)));

  return { time, date_, dateTime, clockSeconds, clockMinutes };
}
