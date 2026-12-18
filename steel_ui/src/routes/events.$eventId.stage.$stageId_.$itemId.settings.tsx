import { createFileRoute, useParams } from "@tanstack/react-router";

import { useEvent } from "@/api/events";
import { useEventPlugins } from "@/api/plugins";
import { Boundary } from "@/components/Boundary";
import { FormatMount } from "@/formats/FormatMount";
import { isNativeFormat } from "@/formats";
import { validatePluginSearch } from "@/formats/api";

export const Route = createFileRoute("/events/$eventId/stage/$stageId_/$itemId/settings")({
  validateSearch: validatePluginSearch,
  head: () => ({ meta: [{ title: "Event · steel" }] }),
  component: ItemSettingsPage,
});

/**
 * The settings of one row of a stage — one round of the Rounds stage, say — at an address of
 * its own, so it can be linked to and reloaded. The format draws it as its `{stage}/settings`
 * screen and reads which row from the address; the rail keeps the stage it belongs to lit.
 */
function ItemSettingsPage() {
  const { eventId, stageId } = useParams({ from: "/events/$eventId/stage/$stageId_/$itemId/settings" });
  const { data: event } = useEvent(eventId);
  const { data: plugins } = useEventPlugins(eventId);
  const format = event.schema ? plugins.find((plugin) => plugin.id === event.schema?.plugin_id) : undefined;
  if (!format || !isNativeFormat(format.id)) return null;
  return (
    <Boundary>
      <FormatMount
        event={event}
        plugin={format}
        stage={`${stageId}/settings`}
        stagesInRail={(format.manifest.stages ?? []).length > 0}
      />
    </Boundary>
  );
}
