import { createFileRoute } from "@tanstack/react-router";

/** The settings' first part, drawn by the layout (`events.$eventId.settings.tsx`). */
export const Route = createFileRoute("/events/$eventId/settings/")({
  component: () => null,
});
