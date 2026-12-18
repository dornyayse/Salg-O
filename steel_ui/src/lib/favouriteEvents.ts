/**
 * What is left of the browser-side favourites: a way to read the old bucket, once.
 *
 * ## Where they went
 *
 * Stars live on the account now — see `api/favourites.ts`, which explains why. The short
 * version is that the server pages the events list, and a star the server cannot see
 * cannot lift a race onto the first page, which is the whole of what a star does.
 *
 * ## Why this file did not simply go
 *
 * Because somebody's stars are in their browser right now. This is what carries them
 * across on the next sign-in, and then removes them. It is deliberately read-and-delete
 * with no writer: nothing should be able to put a star back in here after the move.
 *
 * ## Keyed by uid, which was not decoration
 *
 * The venue laptop is shared, and two people signing into the same browser must not
 * inherit each other's stars. The key carried the uid for that reason, and the migration
 * has to respect it or the move would hand one person's list to whoever signs in next.
 */

const PREFIX = "steel-favourite-events";

/** Where one account's stars were kept. Signed out had its own bucket rather than none. */
function keyFor(uid: string | null | undefined): string {
  return uid ? `${PREFIX}:${uid}` : `${PREFIX}:anonymous`;
}

/**
 * The starred ids still in this browser for an account, or nothing.
 *
 * Anything that is not a list of strings reads as nothing rather than throwing: a leftover
 * preference is not worth an error page, and it is about to be deleted anyway.
 */
export function readLocalFavourites(uid: string | null | undefined): Set<string> {
  if (typeof window === "undefined") return new Set();
  try {
    const raw = window.localStorage?.getItem(keyFor(uid));
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(parsed.filter((id): id is string => typeof id === "string"));
  } catch {
    return new Set();
  }
}

/** Drops the old bucket, so the migration cannot run twice. */
export function forgetLocalFavourites(uid: string | null | undefined): void {
  try {
    window.localStorage?.removeItem(keyFor(uid));
  } catch {
    // Blocked in a private window. The stars are already on the account; the only cost is
    // that this checks an empty bucket again next time, which is free.
  }
}
