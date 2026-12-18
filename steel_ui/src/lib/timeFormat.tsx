import { useHydrated } from "@/lib/useHydrated";
import * as React from "react";

import { useIntl } from "react-intl";

import {
  DEFAULT_PREFERENCES,
  makeTimeFormatter,
  readStoredPreferences,
  STORAGE_KEY,
  type TimeFormatter,
  type TimePreferences,
} from "@/lib/dateFormats";

export * from "@/lib/dateFormats";

/**
 * The React half of the date and time preference: the provider that holds it and the
 * hook that reads it. The rules themselves live in `dateFormats.ts`, which is plain
 * TypeScript with no JSX — so `npm run check:timeformat` can load it directly and pin
 * what each setting produces without a browser.
 */

const TimeFormatContext = React.createContext<TimeFormatter | null>(null);

export function TimeFormatProvider({ children }: { children: React.ReactNode }) {
  const intl = useIntl();
  // The defaults until the page is live, then the stored choice, for the reason `useLocale`
  // gives: reading storage during the first client render produces markup the prerendered
  // document never emitted, and React answers a mismatch by rebuilding the whole page. A
  // choice made here wins from then on.
  const hydrated = useHydrated();
  const stored = React.useMemo(() => (hydrated ? readStoredPreferences() : DEFAULT_PREFERENCES), [hydrated]);
  const [chosen, setChosen] = React.useState<TimePreferences | null>(null);
  const prefs = chosen ?? stored;

  const setPreferences = React.useCallback((next: Partial<TimePreferences>) => {
    setChosen((current) => {
      const merged = { ...(current ?? readStoredPreferences()), ...next };
      try {
        window.localStorage?.setItem(STORAGE_KEY, JSON.stringify(merged));
      } catch {
        // The choice still applies to this session; only remembering it failed, which is
        // not worth an error to somebody who is trying to read a results table.
      }
      return merged;
    });
  }, []);

  const value = React.useMemo<TimeFormatter>(
    () => ({ ...prefs, ...makeTimeFormatter(intl.locale, prefs), setPreferences }),
    [intl.locale, prefs, setPreferences],
  );

  return <TimeFormatContext.Provider value={value}>{children}</TimeFormatContext.Provider>;
}

/**
 * How to write a date or a time here.
 *
 * Falls back to the defaults outside a provider rather than throwing, so a component
 * rendered in a test or a harness formats something sensible instead of failing.
 */
export function useTimeFormat(): TimeFormatter {
  const intl = useIntl();
  const context = React.useContext(TimeFormatContext);
  const fallback = React.useMemo<TimeFormatter>(
    () => ({
      ...DEFAULT_PREFERENCES,
      ...makeTimeFormatter(intl.locale, DEFAULT_PREFERENCES),
      setPreferences: () => {},
    }),
    [intl.locale],
  );
  return context ?? fallback;
}
