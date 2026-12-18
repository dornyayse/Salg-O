/**
 * How an event is named in a URL.
 *
 * The slug — `nyilvanos-tajfuto-verseny-9c01a78e` — rather than the id, because these
 * addresses are read by people: an organiser sends one to a club, prints it beside a results
 * board, or reads it down a phone to somebody at a finish tent. Thirty-two hex characters
 * did none of that well.
 *
 * ## What makes this safe
 *
 * A slug is unique by construction (it ends in the first eight characters of the id) and it
 * is **never rebuilt** — renaming an event writes `$.name` and leaves the slug alone. So a
 * link sent last week still opens the same race, even under a name it no longer has. The
 * server accepts either form on every event route (`steel_event::event_handle`), which is
 * what makes the change safe to land in one go: every id-shaped link anybody has already
 * saved, and every id this application still passes internally, keeps working.
 *
 * ## Why the route parameter is still called `eventId`
 *
 * Because it is the same segment either way, and renaming it would touch every event route
 * file, every `useParams` and the generated route tree for no behavioural gain. What the
 * segment holds is "the handle of an event", and this is the only place that decides which
 * form goes into one — so there is one function to read, not a convention to remember.
 */

/** The least an event has to be for a link to point at it. */
interface Addressable {
  id: string;
  slug?: string | null;
}

/** The segment naming this event in a URL: its slug, or its id if it somehow has none. */
export function eventHandle(event: Addressable): string {
  // Falling back to the id rather than failing: a summary shape that predates the slug, or
  // one trimmed by a route that does not send it, should still produce a working link.
  return event.slug && event.slug.length > 0 ? event.slug : event.id;
}

/** Router params for the event routes: `params={eventParams(event)}`. */
export function eventParams(event: Addressable): { eventId: string } {
  return { eventId: eventHandle(event) };
}
