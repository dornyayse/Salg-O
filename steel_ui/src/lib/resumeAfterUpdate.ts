/**
 * Coming back to the page somebody was on when they installed an update.
 *
 * Installing restarts the app — the desktop's installer starts the new copy, Android
 * reopens the APK — and the new window opens on the start page, so whoever pressed "install"
 * in the middle of a race had to find their way back. So the page is written down just
 * before installing and opened again on the first start after it, if that start is soon
 * enough to be the same errand.
 *
 * In `localStorage`, which survives the restart because the window comes back on the same
 * origin it left from (`auth/appOrigin.ts`). Per-viewer convenience: a failure to read or
 * write it costs nothing but the old behaviour.
 */

const KEY = "steel.resume-after-update";
/** Long enough for a download and Android's install prompt; short enough not to surprise. */
const FRESH_MS = 30 * 60 * 1000;

/** Write down this page, just before an install restarts the app. */
export function rememberWhereIAm(): void {
  try {
    const { pathname, search, hash } = window.location;
    localStorage.setItem(KEY, JSON.stringify({ path: `${pathname}${search}${hash}`, at: Date.now() }));
  } catch {
    // Storage refused: the app opens on its start page, as it always did.
  }
}

/**
 * The page written down before the last install, once: removed as it is read, and only
 * when fresh. Wherever this start landed — the start page, or where it redirects to.
 */
export function takeResumePath(): string | null {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return null;
    localStorage.removeItem(KEY);
    const { path, at } = JSON.parse(raw) as { path?: unknown; at?: unknown };
    if (typeof path !== "string" || !path.startsWith("/") || path.startsWith("//")) return null;
    if (typeof at !== "number" || Date.now() - at > FRESH_MS) return null;
    return path === "/" ? null : path;
  } catch {
    return null;
  }
}
