import { createContext, use, useCallback, useEffect, useMemo, useState, type ReactNode } from "react";

import { useHydrated } from "@/lib/useHydrated";
import { can } from "@/lib/environment";

import { applyAnalyticsConsent, initialiseConsentMode } from "./analytics";
import { type ConsentChoice, type ConsentStatus, readConsent, writeConsent } from "./config";

interface ConsentValue extends ConsentChoice {
  status: ConsentStatus;
  /** Whether this page asks at all — the website does; the apps load nothing that needs it. */
  asks: boolean;
  acceptAll: () => void;
  rejectAll: () => void;
  save: (choice: ConsentChoice) => void;
  /** Allow one category from where it is wanted — the map's own "load the map". */
  allow: (category: keyof ConsentChoice) => void;
  openManager: () => void;
  closeManager: () => void;
  managerOpen: boolean;
}

const ConsentContext = createContext<ConsentValue | null>(null);

/**
 * The visitor's consent, for the website (`can.askForConsent()`). Elsewhere — the desktop app,
 * the APK, a venue browser — nothing optional loads, so nothing is asked and every optional
 * category reads as refused.
 */
export function ConsentProvider({ children }: { children: ReactNode }) {
  const asks = can.askForConsent();
  const [managerOpen, setManagerOpen] = useState(false);
  // What was decided before, read once the page is live (the prerendered document cannot
  // know it); a decision made here replaces it.
  const hydrated = useHydrated();
  const stored = useMemo(() => (asks && hydrated ? readConsent() : null), [asks, hydrated]);
  const [committed, setCommitted] = useState<ConsentChoice | null>(null);
  const choice = useMemo<ConsentChoice>(
    () => committed ?? (stored ? { analytics: stored.analytics, maps: stored.maps } : { analytics: false, maps: false }),
    [committed, stored],
  );
  const status: ConsentStatus = !hydrated ? "loading" : !asks || committed || stored ? "decided" : "undecided";

  useEffect(() => {
    if (!asks || !hydrated) return;
    // Denials are queued before any Google tag exists, so they apply from the first hit.
    initialiseConsentMode();
    if (stored) applyAnalyticsConsent(stored.analytics);
  }, [asks, hydrated, stored]);

  const commit = useCallback((next: ConsentChoice) => {
    writeConsent(next);
    setCommitted(next);
    setManagerOpen(false);
    applyAnalyticsConsent(next.analytics);
  }, []);

  const value = useMemo<ConsentValue>(
    () => ({
      ...choice,
      status,
      asks,
      acceptAll: () => commit({ analytics: true, maps: true }),
      rejectAll: () => commit({ analytics: false, maps: false }),
      save: commit,
      allow: (category) => commit({ ...choice, [category]: true }),
      openManager: () => setManagerOpen(true),
      closeManager: () => setManagerOpen(false),
      managerOpen,
    }),
    [choice, status, asks, managerOpen, commit],
  );

  return <ConsentContext value={value}>{children}</ConsentContext>;
}

export function useConsent(): ConsentValue {
  const value = use(ConsentContext);
  if (!value) throw new Error("useConsent must be used inside a ConsentProvider.");
  return value;
}
