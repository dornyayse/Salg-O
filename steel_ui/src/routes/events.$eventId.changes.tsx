import { Outlet, createFileRoute, useParams } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { canManage, useEvent } from "@/api/events";
import { Boundary } from "@/components/Boundary";

export const Route = createFileRoute("/events/$eventId/changes")({
  head: () => ({ meta: [{ title: "History · steel" }] }),
  component: EventChangesPage,
});

/**
 * Every recorded change to this event, read one of four ways — each its own address, so a
 * link, a reload and the back button keep the one somebody was reading. The views themselves
 * are `components/EventHistory.tsx`.
 *
 * The event's identity and the sign-in check belong to the layout above, so this page is
 * only the trail itself.
 */
function EventChangesPage() {
  const { eventId } = useParams({ from: "/events/$eventId/changes" });
  const { data: event } = useEvent(eventId);

  // The role check is the server's; this only avoids asking for what would be refused,
  // and says so plainly instead of showing an error.
  if (!canManage(event.role)) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Only managers and owners can see an event's history."
          description="Shown to a viewer or timekeeper on the event history page"
        />
      </p>
    );
  }

  // **One view on show**: the graph. The other three — the acts with their undo, every change,
  // what changed — keep their addresses (`changes/acts`, `/all`, `/diff`), which the links
  // that send somebody to undo a restore or read a migration open directly; the tabs between
  // them are gone, because the graph is the history people read.
  return (
    <div className="grid gap-4">
      <Boundary>
        <Outlet />
      </Boundary>
    </div>
  );
}
