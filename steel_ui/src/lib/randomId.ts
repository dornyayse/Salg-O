/**
 * Random ids that work on every page steel is served on.
 *
 * `crypto.randomUUID` exists only in a **secure context** — HTTPS or `localhost` — and the venue
 * page is neither: a phone at the start opens the laptop as `http://192.168.1.9:1421`. Called
 * there it throws, and from code that runs on every request it takes the whole page down
 * ("crypto.randomUUID is not a function"). So nothing calls it directly: `changeId` falls back to
 * `crypto.getRandomValues`, which every context has.
 */

/**
 * An id for one change, in any browser.
 *
 * `crypto.randomUUID` exists only in a **secure context**, and `http://192.168.1.9:1421` — how a
 * phone at the start reaches the machine running the event — is not one.
 *
 * The fallback is random enough for what the id is *for*: telling one submission from another so
 * a retry is not entered twice. Not a security token, and nothing trusts it as one.
 */
export function changeId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    const bytes = crypto.getRandomValues(new Uint8Array(16));
    return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
  }
  // No crypto at all: still unique enough to keep two submissions apart, which is the
  // whole job.
  return `${Date.now().toString(16)}-${Math.random().toString(16).slice(2)}`;
}

/** The same, as 32 hex characters — the shape a readout id and a client id take. */
export function hexId(): string {
  return changeId().replaceAll("-", "");
}
