/**
 * A synchronously-readable hint about whether the visitor is signed in.
 *
 * Firebase only reports the real session after the SDK has initialised and read its
 * IndexedDB persistence, which happens well after first paint — and the server cannot
 * know it at all. Waiting for it is why the nav's auth links used to appear a beat
 * after the rest of the page.
 *
 * So the last known answer is recorded here and applied to `<html>` before paint, in
 * the same way the theme is. It is a *hint*, never authority: nothing is granted from
 * it, it only decides which set of links is painted first, and Firebase corrects it a
 * moment later if it is stale.
 */
export const SIGNED_IN_HINT_KEY = "steel-was-signed-in";

/**
 * Runs in `<head>` before the browser paints.
 *
 * Sets `data-auth` on the document element so CSS can show the right nav immediately.
 * Absent or unreadable storage means "signed out", which is the right guess for a
 * first-time visitor and the safe one either way.
 */
export const AUTH_HINT_SCRIPT = `(function(){try{
var hint=localStorage.getItem(${JSON.stringify(SIGNED_IN_HINT_KEY)});
document.documentElement.setAttribute("data-auth",hint==="1"?"in":"out");
}catch(e){document.documentElement.setAttribute("data-auth","out");}})();`;

/** Records the current answer for the next page load. */
export function rememberSignedIn(signedIn: boolean) {
  try {
    localStorage.setItem(SIGNED_IN_HINT_KEY, signedIn ? "1" : "0");
    document.documentElement.setAttribute("data-auth", signedIn ? "in" : "out");
  } catch {
    // Storage unavailable — the nav still corrects itself once Firebase reports.
  }
}
