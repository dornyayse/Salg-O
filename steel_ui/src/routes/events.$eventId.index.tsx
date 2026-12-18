import { createFileRoute, Navigate, useParams } from "@tanstack/react-router";

import { useEvent } from "@/api/events";
import { landingStage, useEventPlugins } from "@/api/plugins";
import { eventParams } from "@/lib/eventLinks";

export const Route = createFileRoute("/events/$eventId/")({
  component: EventLanding,
});

/**
 * Where opening a competition lands: its format's welcome page (`landingStage`). A redirect
 * rather than a page, so the address says which it is.
 */
function EventLanding() {
  const { eventId } = useParams({ from: "/events/$eventId/" });
  const { data: event } = useEvent(eventId);
  const { data: plugins } = useEventPlugins(eventId);
  const format = event.schema ? plugins.find((p) => p.id === event.schema?.plugin_id) : undefined;
  return (
    <Navigate
      to="/events/$eventId/stage/$stageId"
      params={{ ...eventParams(event), stageId: landingStage(format) }}
      replace
    />
  );
}
