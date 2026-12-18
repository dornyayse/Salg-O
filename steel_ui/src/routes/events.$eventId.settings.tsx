import { createFileRoute, Navigate, Outlet, useMatchRoute, useParams } from "@tanstack/react-router";

import { useEvent } from "@/api/events";
import { useEventPlugins } from "@/api/plugins";
import { Boundary } from "@/components/Boundary";
import { ReadinessNotices } from "@/components/ReadinessNotices";
import { FormatMount } from "@/formats/FormatMount";

export const Route = createFileRoute("/events/$eventId/settings")({
  component: EventSettingsLayout,
});

/**
 * **A race's settings**: the format's own screen (`formats/EventSettings.tsx`) at `/settings`, drawn
 * here, and the host's pages under it — who may act (`access`), and the race's data (`data`) —
 * drawn by their routes. A format with no settings screen opens on the data page.
 */
function EventSettingsLayout() {
  const { eventId } = useParams({ from: "/events/$eventId/settings" });
  const matchRoute = useMatchRoute();
  return matchRoute({ to: "/events/$eventId/settings", params: { eventId } }) ? <FormatSettings eventId={eventId} /> : <Outlet />;
}

function FormatSettings({ eventId }: { eventId: string }) {
  const { data: event } = useEvent(eventId);
  const { data: plugins } = useEventPlugins(eventId);
  const format = event.schema ? plugins.find((plugin) => plugin.id === event.schema?.plugin_id) : undefined;
  const hasScreen = (format?.manifest.stages ?? []).some((stage) => stage.id === "settings");
  if (!format || !hasScreen) return <Navigate to="/events/$eventId/settings/data" params={{ eventId }} replace />;
  return (
    <div className="grid gap-4">
      <Boundary fallback={null}>
        <ReadinessNotices event={event} here="settings" />
      </Boundary>
      <Boundary>
        <FormatMount
          event={event}
          plugin={format}
          stage="settings"
          stagesInRail={(format.manifest.stages ?? []).length > 0}
        />
      </Boundary>
    </div>
  );
}
