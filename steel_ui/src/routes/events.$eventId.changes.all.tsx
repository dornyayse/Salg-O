import { createFileRoute, useParams } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { ChangeList } from "@/components/EventHistory";

export const Route = createFileRoute("/events/$eventId/changes/all")({
  component: EveryChangePage,
});

/** The history with nothing grouped: every recorded write. */
function EveryChangePage() {
  const { eventId } = useParams({ from: "/events/$eventId/changes/all" });
  return (
    <div className="grid gap-4">
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Every recorded change to this event, newest first — what changed, and who changed it."
          description="Subheading of the event history page"
        />
      </p>
      <ChangeList eventId={eventId} />
    </div>
  );
}
