import * as React from "react";

/**
 * Whether the station's changes are arriving by stream right now.
 *
 * Its own module, and that is not fussiness: `api/station` has to know so its poll can step
 * down to a heartbeat, and `api/stationStream` is what knows — importing each from the other
 * is a cycle. This is the one fact they share.
 *
 * **Why a store rather than a parameter.** Four different components call
 * `useStationStatus`, all on one query key, and React Query refetches on the *shortest*
 * interval any observer asks for. Threading a flag through one call site would leave the
 * other three asking every two seconds, and the poll would never actually slow down — the
 * change would look like it worked and do nothing.
 */

let live = false;
const listeners = new Set<() => void>();

/** Said by the stream, as it opens and as it drops. */
export function setStationLive(next: boolean) {
  if (next === live) return;
  live = next;
  for (const listener of listeners) listener();
}

export function useStationLive(): boolean {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => listeners.delete(onChange);
    },
    () => live,
    // Nothing streams during server rendering, and the poll's ordinary rate is the right
    // answer for a page that has not opened one yet.
    () => false,
  );
}
