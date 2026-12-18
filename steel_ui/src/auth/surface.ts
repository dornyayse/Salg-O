/**
 * Which of the four places this page is running in, and what signing in means in each.
 *
 * The same bundle is served four ways, and what differs decides whether a sign-in can work at
 * all: whether a popup window can exist, and whether Firebase will accept the origin. Every
 * earlier version asked one question — "are we inside a webview?" — and answered for four
 * situations with two branches, which is how a flow fixed for one broke another.
 *
 * - **cloud** — an ordinary browser on the deployment's domain, which is in Firebase's authorised
 *   list, with an ordinary popup. The flow every other one is measured against.
 *
 * - **venue** — a browser pointed at a steel_app across the network, `http://192.168.1.9:1421`. A
 *   popup works mechanically and Google still refuses it: that address is a different one at
 *   every venue and is not a domain anybody controls, so it cannot usefully be authorised. This
 *   surface signs in with the event's passphrase, which is what it was built for. `localhost` is
 *   the exception — authorised by Firebase out of the box, so the browser on the machine itself
 *   gets the ordinary flow.
 *
 * - **desktop** — the app's own window. Google signs in in the default browser, on the
 *   deployment's `/desktop-sign-in`, and comes back over loopback (`googleDesktop.ts`), with no window of the app's own:
 *   one used to open when the browser could not be reached, and was what people did not want.
 *   The page has been moved onto `http://localhost:1421` at start-up (`appOrigin.ts`), where the
 *   browser comes back to. Before that move it is on `tauri.localhost`, where a sign-in cannot succeed —
 *   a fifth state in practice, reported as "starting" rather than as a failure, because it lasts
 *   under a second and is nobody's mistake.
 *
 * - **android** — the app's webview on a phone. No second window, and Google refuses an Android
 *   webview whatever the origin, so Google goes through the platform's account picker
 *   (`googleNative.ts`), with a loopback browser flow behind it for a phone without Play
 *   Services (`googleLoopback.ts`). Email and passwordless links work normally, needing neither
 *   a second window nor an origin check.
 */

// Relative, not `@/lib/environment`: `scripts/check-auth-surface.mjs` imports this module
// directly under node, which strips the types but does not know Vite's alias. The rest of
// the application uses the alias; this one file pays for being checkable without a build.
import { insideTauri } from "../lib/environment.ts";

export type SurfaceKind = "cloud" | "venue" | "desktop" | "android";

/** How Google sign-in has to be done here, or why it cannot be. */
export type GoogleFlow =
  | { kind: "popup" }
  /**
   * The system browser, coming back to the app's own server. What the desktop uses, and the
   * only flow Google permits a native application at all.
   */
  | { kind: "system-browser" }
  /**
   * The desktop app: the default browser at the deployment's `/desktop-sign-in`, back to this
   * machine (`googleDesktop.ts`). Its own route, so the cloud's and Android's are untouched.
   */
  | { kind: "desktop-page" }
  /**
   * The platform's own account picker, with the browser behind it. Android only, where
   * Credential Manager exists and needs a registered signing key and Play Services — neither
   * of which a person signing in should have to know about.
   */
  | { kind: "native-then-browser" }
  | { kind: "unavailable"; because: "origin" | "webview" | "starting" };

/**
 * Whether this page is one of the two app webviews, rather than a browser tab.
 *
 * Re-exported rather than re-implemented: the check lives in `lib/environment`, which is
 * where the rest of the application asks it. Kept under this name because the sign-in
 * flows below read better for it.
 */
export function insideTheApp(): boolean {
  return insideTauri();
}

function onAndroid(): boolean {
  if (typeof navigator === "undefined") return false;
  return /android/i.test(navigator.userAgent);
}

/**
 * Whether a steel_app served this page, from the marker it puts in it.
 *
 * Read here rather than imported from `api/client.ts`, which defines the marker and is the
 * place to look for what it means: everything in this module has to be answerable from the
 * page alone, with no HTTP client, no Firebase and no build-time environment, so that the
 * four surfaces can be checked directly (`scripts/check-auth-surface.mjs`). A sign-in flow
 * chosen by code nothing can run outside a browser is a sign-in flow nothing checks.
 */
function servedByAnApp(): boolean {
  if (typeof window === "undefined") return false;
  const marker = (window as unknown as { __STEEL_APP__?: { origin?: unknown } }).__STEEL_APP__;
  return typeof marker?.origin === "string";
}

/**
 * Where this page is.
 *
 * The webview is asked about first and the origin second, because the app's window is on
 * an ordinary HTTP origin once it has moved and is otherwise indistinguishable from a
 * browser on the same address — the marker in the page says "a steel_app served this",
 * which is true of both the app's window and the helper's phone.
 */
export function surfaceKind(): SurfaceKind {
  if (insideTheApp()) return onAndroid() ? "android" : "desktop";
  return servedByAnApp() ? "venue" : "cloud";
}

/**
 * Whether Firebase will accept a sign-in started from this page's address.
 *
 * It cannot be asked — the authorised list lives in the Firebase console and no client API
 * exposes it — so this reproduces the part of it that is knowable. Loopback is authorised
 * by default in every Firebase project. A bare IP address is a venue's LAN address and is
 * not authorised, and that is the case worth catching, because it is the one that happens
 * every race day. Anything with a real name is the deployment's own domain: assumed
 * authorised, and if somebody has not added it Firebase says so plainly enough
 * (`auth/unauthorized-domain`) that guessing here would only get in the way.
 */
function firebaseAcceptsThisOrigin(): boolean {
  if (typeof window === "undefined") return false;
  const host = window.location.hostname;
  if (host === "localhost" || host === "127.0.0.1" || host === "::1" || host === "[::1]") {
    return true;
  }
  return !looksLikeAnAddress(host);
}

/** An IPv4 address, or an IPv6 one in brackets. Not a name somebody could authorise. */
function looksLikeAnAddress(host: string): boolean {
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(host)) return true;
  return host.startsWith("[") || host.includes(":");
}

/** `tauri.localhost` and friends: the app's window before it has moved to its server. */
function onTheBundledOrigin(): boolean {
  if (typeof window === "undefined") return true;
  const { protocol, hostname } = window.location;
  if (protocol !== "http:" && protocol !== "https:") return true;
  return hostname.endsWith("tauri.localhost");
}

/** What pressing "Continue with Google" should do here. */
export function googleFlow(): GoogleFlow {
  switch (surfaceKind()) {
    // The phone gets the platform's own account picker — Credential Manager, a bottom sheet,
    // one tap — and falls back to the browser when that is not available on the device. Both
    // end in the same `signInWithCredential`; see `auth/googleNative.ts`.
    case "android":
      return { kind: "native-then-browser" };
    case "desktop":
      // The move onto the app's own server has not finished. The redirect has to come back to
      // that server, so there is nothing to come back to yet — and saying "not available"
      // about a state that ends by itself would be a lie that outlives it.
      if (onTheBundledOrigin()) return { kind: "unavailable", because: "starting" };
      return { kind: "desktop-page" };
    case "venue":
      return firebaseAcceptsThisOrigin()
        ? { kind: "popup" }
        : { kind: "unavailable", because: "origin" };
    // **Not guarded, and the guard above is why.** `firebaseAcceptsThisOrigin` guesses the
    // authorised list from the *shape* of the hostname — a bare IP is assumed unauthorisable.
    // That holds for a venue, whose address is different every weekend, and it is simply not
    // true in general: a deployment may authorise one fixed address and this one does. Asking
    // it here would refuse a popup that works.
    //
    // The list is knowable rather than guessable — `identitytoolkit.googleapis.com/v1/projects`
    // returns `authorizedDomains` to any caller with the web API key. Reading it is the fix
    // this comment exists to point at, and it is a network call, which everything in this
    // module deliberately is not (see `servedByAnApp`).
    case "cloud":
      return { kind: "popup" };
  }
}

/**
 * Whether this surface can sign somebody in with the event's passphrase instead.
 *
 * Only where there is a machine to ask, which is every surface except the cloud: the venue
 * browser is talking to one, and both apps are one.
 */
export function hasVenueSignIn(): boolean {
  return surfaceKind() !== "cloud";
}
