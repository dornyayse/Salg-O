import { createFileRoute, useParams } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { OperationList } from "@/components/EventHistory";

export const Route = createFileRoute("/events/$eventId/changes/acts")({
  component: ActionsPage,
});

/** The history as acts: one entry per thing somebody did. */
function ActionsPage() {
  const { eventId } = useParams({ from: "/events/$eventId/changes/acts" });
  return (
    <div className="grid gap-4">
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="What has been done to this event, newest first. One entry is one thing somebody did, however many changes it took."
          description="Subheading of the grouped event history"
        />
      </p>
      <OperationList eventId={eventId} />
    </div>
  );
}
