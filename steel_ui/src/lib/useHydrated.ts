import { useSyncExternalStore } from "react";

/**
 * False for the first render, true from the moment this is running on a live page.
 *
 * # Why anything needs this
 *
 * The SPA build prerenders **one** document (`vite.config.ts`, `spa.maskPath: "/"`) and
 * every route boots from it. That document holds the general application bar and an empty
 * `<main>` — it cannot hold anything route-specific, because it is the same file for every
 * route. So the first client render has to produce *that*, whatever route is actually
 * being opened; anything else is a tree React did not expect, and React's answer to a tree
 * it did not expect is to throw the server's document away and rebuild the whole thing.
 *
 * The rebuild is not free and it is not invisible. `THEME_INIT_SCRIPT` puts the `dark`
 * class on `<html>` before the browser paints, and that class is not in React's own markup
 * — so a rebuild drops it, and a hard reload of an event page came back in **light mode**.
 * That symptom is what led here.
 *
 * # What to do with it
 *
 * Gate anything that would render differently from the prerendered document on its first
 * pass. Today that is two places, both on an event's pages: the application bar, which
 * becomes the event's own bar, and the event layout itself, which fills a `<main>` the
 * shell left empty. Verified by loading an event route against the built bundle and
 * watching the console: with either gate missing, React logs #418.
 *
 * This is not a general-purpose "am I on the client" hook to reach for by habit. Every use
 * costs a second render, and most components have nothing route-specific about them.
 */
export function useHydrated(): boolean {
  // The prerendered document's answer while hydrating, the live page's afterwards — React
  // renders the server snapshot first and re-renders once it differs, which is the second
  // render this has always cost. A component mounted later, on a live page, gets `true` at once.
  return useSyncExternalStore(subscribeNever, () => true, () => false);
}

function subscribeNever(): () => void {
  return () => {};
}
