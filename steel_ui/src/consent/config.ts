/**
 * What a visitor agreed to, kept in this browser (`steel.consent`).
 *
 * Two optional categories beside the necessary storage: **analytics** (Google Analytics 4 and
 * Microsoft Clarity, `analytics.ts`) and **maps** (a race's venues on a map — Google's, which
 * may set its cookies, or OpenStreetMap's tiles, which see the visitor's address). Ported from
 * mikrosprint.hu's consent.
 */
export const CONSENT_STORAGE_KEY = "steel.consent";

/**
 * Bump when the categories change. A stored record from an older version is ignored, so
 * visitors are asked again rather than being silently opted into something new.
 */
export const CONSENT_VERSION = 1;

export interface ConsentChoice {
  analytics: boolean;
  maps: boolean;
}

export interface ConsentRecord extends ConsentChoice {
  version: number;
  decidedAt: string;
}

/**
 * "loading" covers the first render, before storage has been read — the banner must not
 * flash for somebody who already answered. It is also what the build-time render sees, which
 * keeps the banner out of the prerendered HTML.
 */
export type ConsentStatus = "loading" | "undecided" | "decided";

export function readConsent(): ConsentRecord | null {
  try {
    const raw = localStorage.getItem(CONSENT_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<ConsentRecord>;
    if (
      parsed.version !== CONSENT_VERSION ||
      typeof parsed.analytics !== "boolean" ||
      typeof parsed.maps !== "boolean"
    ) {
      return null;
    }
    return {
      version: parsed.version,
      analytics: parsed.analytics,
      maps: parsed.maps,
      decidedAt: parsed.decidedAt ?? new Date().toISOString(),
    };
  } catch {
    // Corrupt JSON or blocked storage: no decision, ask again.
    return null;
  }
}

export function writeConsent(choice: ConsentChoice): ConsentRecord {
  const record: ConsentRecord = { version: CONSENT_VERSION, ...choice, decidedAt: new Date().toISOString() };
  try {
    localStorage.setItem(CONSENT_STORAGE_KEY, JSON.stringify(record));
  } catch {
    // The decision still applies to this visit; it just will not be remembered.
  }
  return record;
}
