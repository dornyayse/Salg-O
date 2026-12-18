/**
 * A synchronously-readable hint that this page is an event's page.
 *
 * The SPA build prerenders **one** shell (`vite.config.ts`, `spa.maskPath: "/"`) and every
 * route boots from it. That shell necessarily contains one version of the application bar
 * — the general one, with the organisation and status links. But inside an event the bar
 * *is* that event's bar (see `EventBar`), so on `/events/{id}` the client rendered a
 * different `<header>` than the document it was hydrating.
 *
 * React's answer to a mismatch is to throw the server's tree away and rebuild the whole
 * document, and the collateral damage was visible: the `dark` class that
 * `THEME_INIT_SCRIPT` puts on `<html>` before paint is not in React's own markup, so the
 * rebuild dropped it and the page came back in light mode.
 *
 * The fix is for the first client render to match the shell — the general bar — and to
 * swap to the event's bar once mounted. That would paint the wrong bar for one frame, so
 * this hides it for exactly that frame: the same trick the auth hint uses, keyed on the
 * URL, which is the one thing about the route that *is* knowable before paint.
 */
export const EVENT_SHELL_ATTR = "data-shell";

/**
 * Runs in `<head>` before the browser paints.
 *
 * Deliberately only tests the shape of the path. It does not need to be right about
 * whether the event exists or whether the visitor may see it — being wrong costs a bar
 * hidden for one frame, and React decides what is really there a moment later.
 */
export const EVENT_SHELL_SCRIPT = `(function(){try{
if(/^\\/events\\/[^\\/]+/.test(location.pathname)){document.documentElement.setAttribute(${JSON.stringify(
  EVENT_SHELL_ATTR,
)},"event");}
}catch(e){}})();`;

/**
 * Hands the decision back to React, once React is the one making it.
 *
 * After mount the bar is chosen by the router rather than by a regular expression over
 * the URL, so the hint must stop applying — otherwise a client-side navigation *out* of
 * an event would leave the general bar hidden by a stale attribute.
 */
export function releaseEventShellHint() {
  if (typeof document === "undefined") return;
  document.documentElement.removeAttribute(EVENT_SHELL_ATTR);
}
