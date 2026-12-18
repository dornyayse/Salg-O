/** The two concrete themes. "System" is not stored — it is simply the absence of a
 *  stored preference, which makes the OS setting the default and keeps it live. */
export type Theme = "light" | "dark";

/** localStorage key holding an explicit user choice, if any. */
export const THEME_STORAGE_KEY = "steel-theme";

/**
 * Runs in `<head>` before the browser paints anything.
 *
 * The server cannot know the visitor's theme — it is in localStorage, or in an OS
 * setting — so SSR always emits the same markup and this script corrects the class on
 * `<html>` before first paint. Without it the page would render light and then snap to
 * dark once React hydrated.
 *
 * Kept as a string (not an imported module) because it has to execute synchronously,
 * ahead of the deferred bundle. It is wrapped in try/catch since localStorage throws in
 * private-mode Safari and when cookies are blocked entirely.
 */
export const THEME_INIT_SCRIPT = `(function(){try{
var stored=localStorage.getItem(${JSON.stringify(THEME_STORAGE_KEY)});
var dark=stored?stored==="dark":window.matchMedia("(prefers-color-scheme: dark)").matches;
document.documentElement.classList.toggle("dark",dark);
}catch(e){}})();`;

/**
 * Works out the theme and puts it back on the document, without recording a choice.
 *
 * The same decision the init script makes, deliberately duplicated: that one has to be a
 * string so it can run before first paint, and this one has to be callable later. They
 * must agree, which is why the rule — a stored choice, otherwise the OS setting — is
 * written the same way in both.
 *
 * # Why it needs calling at all
 *
 * The theme lives only as a class on `<html>`, put there before paint by a script. React
 * does not know about it: its own markup for that element says `lang` and nothing else. So
 * anything that makes React render `<html>` from scratch — which is exactly what it does
 * when it hits a hydration mismatch it cannot reconcile — drops the class, and the page
 * snaps to light in the middle of a refresh. Re-applying after mount makes the theme
 * survive that, whatever caused it: an effect runs again after React rebuilds, because
 * rebuilding is a remount.
 *
 * Does **not** write to storage. "System" is the absence of a stored preference, and
 * recording what the OS currently says would freeze today's setting forever.
 */
export function restoreTheme() {
  if (typeof document === "undefined") return;
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(THEME_STORAGE_KEY);
  } catch {
    // Private-mode Safari, or cookies blocked entirely. Fall through to the OS setting.
  }
  const dark = stored
    ? stored === "dark"
    : window.matchMedia("(prefers-color-scheme: dark)").matches;
  document.documentElement.classList.toggle("dark", dark);
}

/** The theme currently applied to the document. Reads the DOM rather than storage, so
 *  it agrees with whatever the init script decided. */
export function currentTheme(): Theme {
  if (typeof document === "undefined") {
    return "light";
  }
  return document.documentElement.classList.contains("dark") ? "dark" : "light";
}

/** Apply a theme and remember it as an explicit choice. */
export function applyTheme(theme: Theme) {
  document.documentElement.classList.toggle("dark", theme === "dark");
  try {
    localStorage.setItem(THEME_STORAGE_KEY, theme);
  } catch {
    // Storage unavailable — the choice still applies for this page view.
  }
}
