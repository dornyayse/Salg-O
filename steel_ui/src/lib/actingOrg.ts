/**
 * The organisation this browser acts as (`docs/ACTING_AS.md`), as every request says it —
 * `X-Steel-Acting-Org`, added by `identityHeaders` in `api/client`.
 *
 * Kept here, per browser, for the request path to read synchronously; the account remembers
 * the choice as well (`api/acting`), so another device starts as the same club. Changing it is
 * `setActingOrg`, which the account menu calls and which tells whoever subscribed.
 */
const KEY = "steel.actingOrg";

/** Not an organisation: the deployment's administrator (`steel_event::acting::ADMINISTRATOR`). */
export const ADMINISTRATOR = "administrator";

let current: string | null = (() => {
  try {
    return typeof localStorage === "undefined" ? null : localStorage.getItem(KEY);
  } catch {
    return null;
  }
})();

const listeners = new Set<(org: string | null) => void>();

export function actingOrg(): string | null {
  return current;
}

export function setActingOrg(org: string | null) {
  if (org === current) return;
  current = org;
  try {
    if (org) localStorage.setItem(KEY, org);
    else localStorage.removeItem(KEY);
  } catch {
    // The choice still holds for this tab.
  }
  for (const listen of listeners) listen(org);
}

// Chosen in another tab: this one acts as it from its next request, as a reload would.
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key !== KEY || e.newValue === current) return;
    current = e.newValue;
    for (const listen of listeners) listen(current);
  });
}

export function onActingOrgChange(listen: (org: string | null) => void): () => void {
  listeners.add(listen);
  return () => listeners.delete(listen);
}
