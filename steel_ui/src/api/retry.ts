/**
 * When a failed request is worth sending again.
 *
 * TanStack Query's default is three retries on everything, and "everything" is the
 * problem: a 403 is not going to become a 200 by asking four times. What that default
 * actually bought was a delay — a screen that could have said "you do not have a role on
 * this race" immediately instead sat spinning through three backoffs first, and every one
 * of those requests re-ran the server's authorization for an answer already known. It also
 * meant a signed-out session hammered `/api/me` four times before the page could send
 * anybody to sign in.
 *
 * So the rule is the one a person would use: ask again only when asking again could
 * plausibly work.
 *
 * # What is worth another try
 *
 * * **No response at all** — the venue's wifi dropped, the phone walked out of range, the
 *   machine at the finish is still starting up. This is the case retrying exists for, and
 *   at a race it is the common one.
 * * **A timeout**, which is the same thing with a slower failure.
 * * **429 and 5xx** — the server said "not now" rather than "no". A restart mid-deploy
 *   lands here.
 *
 * # What is not
 *
 * Every other 4xx. The request is wrong, or the caller is not allowed, or the thing is not
 * there; the server will say so just as firmly the fourth time. Retrying them turns an
 * instant, accurate message into a slow one — and on 401 it delays the only useful
 * response, which is to sign in again.
 *
 * 409 is here for a reason of its own: several routes use it to *tell the client
 * something* — an import that can be merged, an operation revert refused because somebody
 * has moved on. Those are answers to act on, not failures to paper over.
 */

/** Requests that failed without an answer are retried this many times. */
const NETWORK_ATTEMPTS = 3;

/** Statuses where asking again is worth doing. */
function worthRetrying(status: number): boolean {
  // 408 Request Timeout and 425 Too Early are the two 4xx that describe a moment rather
  // than a request, so they behave like the 5xx below.
  return status === 408 || status === 425 || status === 429 || status >= 500;
}

/** The HTTP status of a failed request, or `undefined` when it never got one. */
export function statusOf(error: unknown): number | undefined {
  if (typeof error !== "object" || error === null || !("response" in error))
    return undefined;
  const response = (error as { response?: { status?: number } }).response;
  return typeof response?.status === "number" ? response.status : undefined;
}

/**
 * Whether this failure should be tried again, and how many times.
 *
 * Shared by queries and mutations so that "worth retrying" cannot mean two things. A
 * mutation gets one attempt rather than three: a write that vanished without an answer may
 * or may not have landed, and the routes where sending it twice would be wrong carry their
 * own idempotency key (see `api/master.ts`) rather than relying on this.
 */
export function retryQuery(failureCount: number, error: unknown): boolean {
  const status = statusOf(error);
  if (status === undefined) return failureCount < NETWORK_ATTEMPTS;
  return worthRetrying(status) && failureCount < NETWORK_ATTEMPTS;
}

export function retryMutation(failureCount: number, error: unknown): boolean {
  const status = statusOf(error);
  if (status === undefined) return failureCount < 1;
  return worthRetrying(status) && failureCount < 1;
}

/**
 * How long to wait before the next attempt.
 *
 * Capped at four seconds. The uncapped exponential default reaches half a minute, and a
 * person standing at a finish tent with a card in their hand has given up long before
 * that — a reload is faster than the retry they are waiting for, which makes the wait
 * worse than useless.
 */
export function retryDelay(attempt: number): number {
  return Math.min(1000 * 2 ** attempt, 4000);
}
