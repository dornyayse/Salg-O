/**
 * Where to go once somebody has signed in, and never anywhere else.
 *
 * Pages that need an account send people to `/login` with where they were going attached
 * (`?next=…`), so that a person who arrives holding a pairing code does not have to find the
 * page again afterwards and read the code off the other screen a second time — by which
 * point it may have run out.
 *
 * A destination taken off the address and believed is an **open redirect**. A link to
 * `…/login?next=https://not-us.example/` sends somebody who has just typed their password
 * to a page of somebody else's choosing, arrived at from our domain and therefore trusted —
 * which is the whole mechanism of a credible phishing page. The sign-in page is the worst
 * possible place to have one.
 *
 * So only a path inside this application is allowed. Anything else silently becomes the
 * default: there is nothing useful to tell somebody about a destination they did not choose
 * and probably cannot see.
 */

/**
 * Where people go when they signed in without being sent from somewhere.
 *
 * Their events. It used to be a diagnostics page — versions, peers, a greeting box — which
 * was the first thing anybody saw after typing a password and answered a question nobody
 * signs in to ask.
 */
export const AFTER_SIGN_IN = "/events";

export function somewhereHere(next: string | undefined | null): string {
  if (!next) return AFTER_SIGN_IN;

  // One leading slash, and not two. `//host/path` is a URL with the scheme left off and
  // browsers resolve it as one, so it is an absolute destination wearing a relative shape —
  // the case a `startsWith("/")` check on its own lets straight through.
  if (!next.startsWith("/") || next.startsWith("//")) return AFTER_SIGN_IN;

  // A backslash where a slash is expected is the same trick again: some browsers normalise
  // `/\evil.example` to `//evil.example` before resolving it.
  if (next.startsWith("/\\")) return AFTER_SIGN_IN;

  // A scheme anywhere in what claims to be a path means it is not one.
  if (/^\/[a-z][a-z0-9+.-]*:/i.test(next)) return AFTER_SIGN_IN;

  // Control characters and whitespace, which browsers strip or normalise before parsing,
  // so a tab inside the string can turn what passed the checks above into an absolute URL.
  //
  // The linter objects to control characters in a pattern, and here they are the subject:
  // this is a check *for* them, not an accident of pasting one into a string.
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u0020\u007f]/.test(next)) return AFTER_SIGN_IN;

  return next;
}
