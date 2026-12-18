import { createFileRoute, Navigate, useParams } from "@tanstack/react-router";

/** Who can see the race was a page of its own; it is a sentence of the settings now. */
export const Route = createFileRoute("/events/$eventId/settings/public")({
  component: PublicityMoved,
});

function PublicityMoved() {
  const { eventId } = useParams({ from: "/events/$eventId/settings/public" });
  return <Navigate to="/events/$eventId/settings" params={{ eventId }} replace />;
}
