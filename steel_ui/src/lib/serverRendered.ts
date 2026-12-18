/**
 * The pages the **cloud** build renders to real HTML at build time.
 *
 * # Why only some pages, and only in one build
 *
 * Everything here used to be client-rendered everywhere, and the served HTML was a header
 * and an empty `<main>` — 34 characters of text. That is fine for a page somebody signs in
 * to and wrong for a page somebody has to *read* without one. Google's OAuth review refused
 * this application's sign-in branding twice over it: "your home page does not explain the
 * purpose of your app", and then "the app name does not match" — both true of the document
 * actually served, and both invisible to anybody testing in a browser, where JavaScript
 * fills the page in.
 *
 * So these are prerendered with their content in them. They are the ones that qualify:
 * **public, static, and read by things that do not run JavaScript** — a crawler, a reviewer,
 * a link preview, a reader with scripts off.
 *
 * # Why not the rest
 *
 * Every other page is a race: it needs the caller's identity to decide what they may see, or
 * data that does not exist until a station reads a card. Prerendering those would put a
 * signed-out, empty version of a page into a file and serve it to everybody as the first
 * paint — and for anything behind a role it would be a page shaped like data the reader is
 * not entitled to. They stay as they are.
 *
 * # Why this is a list and not a flag on each route
 *
 * Two things have to agree about it: the prerenderer, which needs the paths *before* the
 * router exists (`vite.config.ts` cannot import route files), and the root component, which
 * decides whether to render the outlet on the first pass. A list in one module is what keeps
 * them from disagreeing — and a page prerendered but not rendered on the first pass is a
 * blank flash, while one rendered but not prerendered is a hydration mismatch.
 */

/** The paths rendered to HTML at build time, in the cloud build only. */
export const SERVER_RENDERED_PATHS = ["/", "/privacy", "/terms", "/delete-account", "/rules"] as const;

/**
 * Whether this path is one of them.
 *
 * Compares the path itself rather than a route id, because the prerenderer works in paths
 * and this has to be the same question it asked. A trailing slash is tolerated: the
 * prerenderer emits `/privacy/index.html`, and a browser may arrive at either spelling.
 */
export function isServerRenderedPath(pathname: string): boolean {
  const normalised =
    pathname.length > 1 && pathname.endsWith("/") ? pathname.slice(0, -1) : pathname;
  return (SERVER_RENDERED_PATHS as readonly string[]).includes(normalised);
}
