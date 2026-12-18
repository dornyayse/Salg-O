import { useLatest } from "@/lib/useLatest";
import * as React from "react";

import { type SiReadout, useSyncReadouts } from "@/api/readouts";
import { hexId } from "@/lib/randomId";

/**
 * A card handed to the page as a station would hand it, for a replay of a race day
 * (`docs/REPLAYING_AN_EVENT.md`): `window.__steelReplay.startCard("8001234")` at the start,
 * `.readout({...})` at the finish. Only where the harness has set `steel.replay` in
 * `localStorage` before the page loaded.
 *
 * Nothing a person could not already do: a start card is the same tick the Start check screen
 * makes by hand, and a readout goes through the route a typed read does, with the same checks.
 */
export function useReplayHooks(eventId: string, startCard: (card: string) => void) {
  const sync = useSyncReadouts();
  const latest = useLatest(startCard);
  React.useEffect(() => {
    let on = false;
    try {
      on = localStorage.getItem("steel.replay") === "1";
    } catch {
      // No storage, no replay.
    }
    if (!on) return;
    const hooks = {
      startCard: (card: string) => latest.current(String(card)),
      readout: (readout: SiReadout) =>
        sync.mutateAsync({ eventId, readouts: [{ ...readout, id: readout.id ?? hexId() }] }),
    };
    (window as unknown as { __steelReplay?: typeof hooks }).__steelReplay = hooks;
    return () => {
      delete (window as unknown as { __steelReplay?: typeof hooks }).__steelReplay;
    };
    // `sync` is a stable mutation object.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [eventId]);
}
