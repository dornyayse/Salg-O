import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";

import { EVENT_DATA } from "@/api/eventData";
import { onEventDataChanged, startEventSync, syncEvent } from "@/api/eventSync";
import { useRaceChanges } from "@/api/raceLive";
import { useRefreshClock } from "@/lib/autoRefresh";

/**
 * Keeps the open event current with one request per refresh tick (`api/eventSync`), and
 * refetches what is worked out from its data — grids, the format's functions, the finish's
 * list — only when the data moved. Renders nothing.
 */
export function EventSync({ eventId, slug }: { eventId: string; slug: string }) {
  const queryClient = useQueryClient();
  const clock = useRefreshClock();

  useEffect(() => startEventSync(queryClient, eventId, slug), [queryClient, eventId, slug]);
  useEffect(() => clock.subscribe(() => void syncEvent(eventId)), [clock, eventId]);
  // And at once when the race's stream says it changed (`api/raceLive`) — a card read at the
  // finish is on this screen in about a second instead of at the next tick.
  useRaceChanges(eventId, () => void syncEvent(eventId));
  useEffect(
    () =>
      onEventDataChanged(eventId, (_moved, local, first) => {
        // The server has not got it yet: asking it now would fetch the old answer twice.
        if (local) return;
        // The copy arriving is not the race moving: the list on screen asked the server for
        // its rows as the page opened, and asking again now was the same rows twice.
        if (first) return;
        void queryClient.invalidateQueries({
          predicate: ({ queryKey }) => {
            const head = queryKey[0];
            if (typeof head !== "string" || !EVENT_DATA.has(head)) return false;
            // The lists of documents themselves are already in place, the card reads too.
            // Readiness came with the sync.
            if (head === "plugin-data" || head === "event-readiness") return false;
            if (head === "readouts" && (queryKey[3] === "all" || queryKey[3] === "count" || queryKey.length === 3)) return false;
            return queryKey.some((part) => part === eventId || part === slug);
          },
        });
      }),
    [queryClient, eventId, slug],
  );
  return null;
}
