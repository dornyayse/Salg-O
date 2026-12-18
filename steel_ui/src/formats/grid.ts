import { useCallback } from "react";

import { useFormatHost } from "./context";
import { useFormatTranslator } from "./catalog";

/**
 * The props every grid in a format's screens shares.
 *
 * A screen names a collection and gets a grid: where the documents live, what this reader
 * may do to them, and the catalogue its column labels are written in. Those three are the
 * same on every grid of every screen, and a screen that had to spell them out would be a
 * screen that could get one of them wrong.
 *
 * `"readouts"` is the host's own collection rather than the format's: every event has card
 * reads, whatever format it runs, and a round's page is mostly a list of what has just been
 * read.
 */
export function useFormatGrid() {
  const { formatId, event, can } = useFormatHost();
  const translate = useFormatTranslator(formatId);

  return useCallback(
    (collection: string) => ({
      source:
        collection === "readouts"
          ? ({ kind: "readouts", eventId: event.id } as const)
          : ({
              kind: "collection",
              eventId: event.id,
              pluginId: formatId,
              collection,
            } as const),
      can,
      translate,
    }),
    [formatId, event.id, can, translate],
  );
}
