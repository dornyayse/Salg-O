/**
 * Moving the desktop window onto the server the desktop app is already running.
 *
 * # Why the app does not simply load its own files
 *
 * It does, and that is the problem. With no `url` in tauri.conf.json the window loads the
 * bundled frontend over Tauri's own protocol, so the origin on Windows is
 * `http://tauri.localhost`. Nothing can be signed in from there: it is not a domain
 * anybody can add under Firebase Auth → Authorized domains, and Google will not redirect
 * back to it. It is also an origin no *other* window can share, which is what a sign-in
 * popup needs — a popup that cannot hand its session back is not a popup, it is a second
 * browser.
 *
 * The app is already serving this identical frontend on `http://localhost:1421`, an origin
 * Firebase authorises without anybody configuring anything. Moving there once, at startup,
 * costs one navigation and makes the window an ordinary page of the app's own server:
 * the same origin as every browser on the venue's network, with the app's page marker in
 * it, and able to open windows that share its session.
 *
 * # Why it waits
 *
 * The window is created from the Tauri config and the server starts in `setup`, so at
 * first paint the port may not be listening yet. Navigating to a closed port would leave
 * a blank window and no way back — worse than the problem being fixed. So it asks first,
 * and only moves once something answers; if nothing ever does, the window stays on the
 * bundled copy, which works for everything except signing in with Google.
 */

import { insideTauri } from "@/lib/environment";

/**
 * Where *this* steel_app serves its own frontend.
 *
 * The port is injected by the window that opened this page (`open_main_window`), because a
 * constant is wrong the moment a machine runs more than one copy: with `--port` the second
 * copy would move onto the **first** copy's server — same origin, same page marker, a window
 * quietly operating a database belonging to somebody else's race.
 *
 * Falls back to 1421 (`HTTP_PORT` in steel_app/src/lib.rs) for a page opened by an older
 * build, or in a browser, where there is nothing to move and the value is never used.
 */
function localOrigin(): string {
  const port = (globalThis as { __STEEL_PORT__?: unknown }).__STEEL_PORT__;
  return `http://localhost:${typeof port === "number" && port > 0 ? port : 1421}`;
}

/** How long to keep asking before giving up and staying put. */
const WAIT_MS = 10_000;
const POLL_MS = 250;

/**
 * Whether this page is already being served over HTTP by something.
 *
 * `tauri.localhost` ends in `.localhost` and would otherwise pass a naive hostname check,
 * which is exactly the case this has to catch.
 */
export function onServedOrigin(): boolean {
  if (typeof window === "undefined") return false;
  const { protocol, hostname } = window.location;
  if (protocol !== "http:" && protocol !== "https:") return false;
  return !hostname.endsWith("tauri.localhost");
}

/**
 * If this is an app window loaded from the bundle, move it to the app's own server.
 *
 * Returns without doing anything in a browser, and when the page is already served.
 * Resolves `true` when it has sent the window elsewhere, so nothing more is done on this page.
 *
 * # Android does this too, for a smaller reason than it used to have
 *
 * It used to be skipped there, on the grounds that the phone had none of the reasons: no
 * popup window to share an origin with, and a sign-in that goes through the system browser
 * anyway. Both are still true and the move still happens, because a page on the machine's
 * own origin talks to `/api` without leaving it — same origin, no preflight, and the
 * marker's `lan` address for the "open on another device" card.
 *
 * What it is **no longer** responsible for is deciding that the phone is a machine.
 * `lib/environment.ts` used to read the marker for that, so an APK that had not moved was
 * ONLINE — and a release APK could not move at all: `usesCleartextTraffic` is false in a
 * release build, so every poll below was refused inside the webview before it reached the
 * loopback server. The environment now says APP_MOBILE from the first paint and this is an
 * improvement to the page rather than the thing that constitutes it; failing to move costs
 * a cross-origin API base (`API_BASE_URLS.local`, which falls back to
 * `http://127.0.0.1:${__STEEL_PORT__}`) and nothing else.
 *
 * The wait below still matters most here: a phone is slower to get a database open than a
 * laptop.
 */
export async function ensureServedOrigin(): Promise<boolean> {
  if (!insideTauri() || onServedOrigin()) return false;

  const deadline = Date.now() + WAIT_MS;
  while (Date.now() < deadline) {
    try {
      // `no-store` because the answer that matters is "is it listening *now*", and a
      // cached one from a previous run would be a yes to the wrong question.
      const origin = localOrigin();
      const res = await fetch(`${origin}/api/version`, { cache: "no-store" });
      if (res.ok) {
        const here = new URL(window.location.href);
        // `replace`, not `assign`: there is nothing worth going back to, and a back
        // button that returns to an origin the app cannot sign in from is a trap.
        window.location.replace(`${origin}${here.pathname}${here.search}${here.hash}`);
        return true;
      }
    } catch {
      // Not up yet. The loop is the retry.
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
  return false;
}
