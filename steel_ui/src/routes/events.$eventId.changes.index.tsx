import { createFileRoute, useParams } from "@tanstack/react-router";

import { EventHistoryGraph } from "@/components/EventHistoryGraph";

export const Route = createFileRoute("/events/$eventId/changes/")({
  component: ChangesPage,
});

/**
 * The history's first view: the acts drawn as the front page draws them, a page at a time —
 * the same graph the synchronization dialog shows. The acts with their undo are at `changes/acts`.
 */
function ChangesPage() {
  const { eventId } = useParams({ from: "/events/$eventId/changes/" });
  return (
    <div className="grid gap-4">
      <EventHistoryGraph eventId={eventId} />
    </div>
  );
}
