import * as React from "react";

/**
 * Holding card reads back until somebody says which round they belong to.
 *
 * A format that runs several rounds stamps every card with the one the desk has chosen —
 * "we are on the final now", said once, and applied to everything read afterwards. When
 * nothing has been chosen the server has nothing to stamp with, so the read is stored with
 * **no round at all**: not refused, not flagged, just filed nowhere. It surfaces hours
 * later as a competitor missing from one result list and appearing in none of the others,
 * by which time they have gone home and the card has been cleared.
 *
 * The old shape of this was a picker in the bar that an organiser had to think to use.
 * This is the same choice, asked at the only moment it is certainly on somebody's mind:
 * when a card has just been read.
 *
 * # Why the client holds them rather than the server refusing them
 *
 * The server *could* reject a read with no round, and that would be a card lost at a
 * finish tent — the runner has walked off with it and the punches are gone. Holding the
 * read in the page keeps it in hand: the moment a round is chosen it goes through, with
 * nothing to repeat and nobody to fetch back.
 *
 * It is deliberately not a guarantee. A read arriving anywhere else — the machine's own
 * station recording locally, another laptop, a queued change from the cloud — is not
 * passing through this page and is not held by it. This closes the case it can see, which
 * is the case where the person who can answer the question is looking at the screen.
 */

/**
 * Events that need a round chosen before a read may be sent.
 *
 * Kept here rather than checked at each posting site, so that a new path that sends a read
 * is covered by asking [`whenCardReadsAllowed`] and nothing else — it does not also have to
 * know what a round is, which format declares them, or when the question applies.
 */
const requiring = new Set<string>();
/** Events whose card reads are waiting for a round to be chosen. */
const held = new Set<string>();
/** Who is waiting, per event. Resolved together when the round is chosen. */
const waiting = new Map<string, (() => void)[]>();
/** Components showing whether reads are held. */
const listeners = new Set<() => void>();

function announce() {
  for (const listener of listeners) listener();
}

/**
 * Starts holding this event's card reads.
 *
 * Idempotent: a second card arriving while the question is still on screen joins the
 * first rather than asking twice.
 */
export function holdCardReads(eventId: string) {
  if (held.has(eventId)) return;
  held.add(eventId);
  announce();
}

/** Lets held reads through — the round has been chosen. */
export function releaseCardReads(eventId: string) {
  if (!held.delete(eventId)) return;
  const queued = waiting.get(eventId) ?? [];
  waiting.delete(eventId);
  announce();
  for (const resume of queued) resume();
}

/**
 * Says whether this event still needs a round before its reads mean anything.
 *
 * Set by the component that can answer the question; read by every path that sends a read.
 */
export function setRoundRequired(eventId: string, required: boolean) {
  if (required === requiring.has(eventId)) return;
  if (required) requiring.add(eventId);
  else requiring.delete(eventId);
}

/**
 * Resolves when this event's card reads may be sent.
 *
 * Awaited by every path in this page that posts a read, so holding is one decision rather
 * than a check each of them has to remember. Resolves immediately when nothing is held,
 * which is almost always.
 *
 * **Asking is what raises the question.** A read about to be sent into an event with no
 * round chosen starts the hold itself, rather than waiting to be told by something watching
 * a station — because the reads that most need holding come from places that emit no
 * station events at all: the invented station of a rehearsal, and a batch synced up from a
 * machine at the finish.
 */
export function whenCardReadsAllowed(eventId: string): Promise<void> {
  if (requiring.has(eventId)) holdCardReads(eventId);
  if (!held.has(eventId)) return Promise.resolve();
  return new Promise((resolve) => {
    const queued = waiting.get(eventId) ?? [];
    queued.push(resolve);
    waiting.set(eventId, queued);
  });
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether this event's reads are held, for a component that draws the fact. */
export function useCardReadsHeld(eventId: string): boolean {
  return React.useSyncExternalStore(
    subscribe,
    () => held.has(eventId),
    // Nothing is held before the page is interactive, and the server has no idea what
    // this browser is holding — so the server's answer is always "no".
    () => false,
  );
}
