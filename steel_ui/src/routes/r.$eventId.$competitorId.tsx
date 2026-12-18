import { createFileRoute, redirect } from "@tanstack/react-router";

/**
 * The short address a printed QR code carries, redirected to the page it means.
 *
 * # Why it exists
 *
 * Length. A QR code's grid grows with its payload, and the slip prints one at 24mm on a
 * 58mm roll — so `…/r/oszi-kupa/c1` scans from across a car park where
 * `…/events/oszi-kupa/results?competitor=c1` wants a second look. Both ids are path
 * segments rather than a query, because `?competitor=` is twelve characters spent saying
 * what position already says. See `lib/qr.ts`, which builds it.
 *
 * # Why a redirect rather than a second results page
 *
 * There is one results page and this is an alias for it. Rendering the results here as
 * well would be two screens to keep in step, and the first time they drifted the one
 * nobody opens in development — this one — would be the one every runner is holding.
 *
 * The redirect is `replace`, so the back button from the results page goes wherever the
 * phone came from rather than to a URL that immediately bounces forward again.
 *
 * The long address is untouched and still works: slips from last season are in pockets,
 * and links get pasted into club newsletters that outlive the race.
 */
export const Route = createFileRoute("/r/$eventId/$competitorId")({
  // A password-protected event's slip carries its password, and it goes on with the redirect.
  validateSearch: (search: Record<string, unknown>): { key?: string } =>
    typeof search.key === "string" && search.key.length > 0 && search.key.length <= 100
      ? { key: search.key }
      : {},
  beforeLoad: ({ params, search }) => {
    // `href` rather than a typed `to`: this is a one-line hop to an address that already
    // exists, and spelling it out is clearer here than routing through the generated type
    // for a page that has its own search-parameter validation waiting on the other side.
    throw redirect({
      href:
        `/events/${encodeURIComponent(params.eventId)}/results` +
        `?competitor=${encodeURIComponent(params.competitorId)}` +
        (search.key ? `&key=${encodeURIComponent(search.key)}` : ""),
      replace: true,
    });
  },
});
