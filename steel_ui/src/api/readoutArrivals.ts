import { useLatest } from "@/lib/useLatest";
import * as React from "react";

/**
 * Card reads **this page** has just put into the event.
 *
 * The finish screen shows every read in the race, and most of them are somebody else's
 * doing: another laptop at the same desk, a phone, the machine in the tent. A prompt that
 * fired on all of them would interrupt four people over one card, three of whom are not
 * holding it — and the one who is would find their dialog already answered.
 *
 * So this is not "a read appeared". It is "I stored this read", announced by the code that
 * did it, and heard only in the tab that announced it. Nothing here crosses a network,
 * which is exactly the property being relied on.
 *
 * # What it does not cover
 *
 * A card held to a station plugged into the machine at the finish is recorded by that
 * machine. This page did not post it and does not claim it: the prompt belongs to whoever
 * *did* the thing, and inferring "it was probably us" from a station event would fire on
 * every browser pointed at that machine — which is the failure this exists to avoid.
 */

/** One read, as the page that stored it knows it. */
export interface ArrivedRead {
  eventId: string;
  /** The readout's own id, so the row can be found again among reads of the same card. */
  id: string;
  cardNumber: string | null;
  /**
   * Why this read is being announced.
   *
   * `stored` is a card arriving. `assigned` is a read that has just been given a runner — a
   * different moment, and for the printer the *first* moment it can do anything: an
   * unclaimed card has no name, no class and no result on it, so the slip that could not be
   * printed when the card landed is printable now. The dialog that asks whose card it was
   * ignores this one, having just been answered.
   */
  reason?: "stored" | "assigned";
}

type Listener = (read: ArrivedRead, seq: number) => void;

const listeners = new Set<Listener>();

/**
 * The reads announced lately, for a listener that was not there to hear them.
 *
 * **An announcement with nobody listening used to be lost for good**, and the gap is not
 * rare: the dialog that asks whose card it was is mounted around a *format's* screens, so a
 * card read while somebody is on the event overview, or on the events list, or in the second
 * after the app started, is announced to an empty room. The read is stored and unclaimed and
 * nothing ever asks about it again — which is exactly the report this exists to answer, on a
 * card read eight seconds after the application opened.
 *
 * So the last few minutes are kept and replayed to a listener that opts in. Opting in
 * matters: a prompt that appears a moment late is welcome, and a *slip* reprinted every time
 * somebody navigates is not, so the printer does not ask for this and the dialog does.
 */
const recent: { read: ArrivedRead; at: number; seq: number }[] = [];

/**
 * Announcements, counted.
 *
 * The dedupe below has to be per *announcement* and not per read, and getting that wrong is
 * what stopped a slip printing when an unclaimed card was finally given a runner: the
 * printer had already heard that read arrive, skipped it for having nobody, and then
 * refused the assignment as a repeat of a read it had seen. One card can be announced
 * several times — stored, assigned, assigned again when somebody corrects it — and each is
 * its own thing to react to.
 */
let sequence = 0;

/**
 * The announcements a replaying listener has already been given.
 *
 * Replay is for a read nobody was there to hear, not for asking again: the dialog asking
 * whose card it was is remounted on every page change, and a per-mount record of what it
 * had heard let each new page ask about the same unclaimed card — every navigation for five
 * minutes, until somebody answered just to make it stop. Module-wide, so a read once
 * delivered to a replaying listener is never replayed to one again.
 */
const replayed = new Set<number>();

/** How long a read is worth catching up on. Longer than a walk back to the laptop. */
const REPLAY_MS = 5 * 60_000;

/**
 * Says that this page has just stored a read.
 *
 * Called after the write has landed, not before: a prompt about a card that failed to
 * store is a prompt about nothing.
 */
export function announceRead(read: ArrivedRead) {
  const now = Date.now();
  const seq = ++sequence;
  recent.push({ read, at: now, seq });
  while (recent.length > 0 && now - recent[0].at > REPLAY_MS) {
    replayed.delete(recent[0].seq);
    recent.shift();
  }
  for (const listener of listeners) listener(read, seq);
}

/**
 * Hears the reads this page stores for one event.
 *
 * `onArrive` is held in a ref, so a listener written inline does not resubscribe on every
 * render — and so a read that lands mid-render is delivered to the current handler rather
 * than to a stale one.
 */
export function useArrivedReads(
  /**
   * Which event to hear about — **every handle it answers to**.
   *
   * An event is addressable by its id and by its slug and the server takes either
   * (`event_handle.rs`), so the two ends of this bus can pick different ones — and did. The
   * announcers use whatever is in the URL; the dialog asking whose card it was filtered on
   * the format host's `event.id`. On a page opened by slug those are never equal, so that
   * listener was subscribed, was counted, and was never called.
   *
   * A caller passes what it has, and any of them matching is a match.
   */
  eventId: string | (string | undefined)[],
  onArrive: (read: ArrivedRead) => void,
  options: {
    /**
     * Also hear the reads announced in the last few minutes.
     *
     * For a listener whose whole job is to ask a question about a card — the question is
     * still worth asking a moment later, and not asking it at all is how an unclaimed read
     * ends up on the finish list with nobody having been told. Off by default, because a
     * listener that *does* something (prints a slip) must not do it again on every mount.
     */
    replay?: boolean;
  } = {},
) {
  const handler = useLatest(onArrive);
  const { replay = false } = options;

  // A stable key, so passing an array literal does not resubscribe on every render.
  const handles = (Array.isArray(eventId) ? eventId : [eventId]).filter(Boolean).join("|");

  React.useEffect(() => {
    const mine = new Set(handles.split("|"));
    // Per mount, so one listener never gets the same read twice; across mounts, `replayed`
    // keeps a remount from replaying what an earlier mount already dealt with.
    const heard = new Set<number>();
    const deliver = (read: ArrivedRead, seq: number) => {
      if (!mine.has(read.eventId) || heard.has(seq)) return;
      heard.add(seq);
      if (replay) replayed.add(seq);
      handler.current(read);
    };
    listeners.add(deliver);
    if (replay)
      for (const { read, seq } of [...recent]) {
        if (!replayed.has(seq)) deliver(read, seq);
      }
    return () => {
      listeners.delete(deliver);
    };
  }, [handles, replay, handler]);
}
