import { createFileRoute, Link, Navigate, useParams } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { useEvent } from "@/api/events";
import { landingStage, useEventPlugins } from "@/api/plugins";
import { AppDownloadCard } from "@/components/AppDownloadCard";
import { Boundary } from "@/components/Boundary";
import { DataFlowCard } from "@/components/DataFlowCard";
import { DeviceCards } from "@/components/DeviceCards";
import { EventInfoCard } from "@/components/EventInfoCard";
import { EventMasterCard } from "@/components/EventMaster";
import { HandoverCard } from "@/components/HandoverCard";
import { ReadinessNotices } from "@/components/ReadinessNotices";
import { RefreshControls } from "@/components/RefreshControls";
import { buttonVariants } from "@/components/ui/button";
import { FormatMount } from "@/formats/FormatMount";
import { isNativeFormat, nativeFormat } from "@/formats";
import { validatePluginSearch } from "@/formats/api";

export const Route = createFileRoute("/events/$eventId/stage/$stageId")({
  // Declared so `?class=…` survives a navigation. TanStack drops search
  // parameters a route did not ask for, and a class in the address is what
  // somebody shares — it has to mean the same thing on every screen the plugin
  // is mounted on, not only the one it was first typed into.
  validateSearch: validatePluginSearch,
  head: () => ({ meta: [{ title: "Event · steel" }] }),
  component: EventStagePage,
});

/**
 * One stage of running the event — the classes, the entries, the start list, the results.
 *
 * A page with a URL of its own rather than a fragment on the event's main screen. The
 * fragment worked, but it lied about what these are: they are not anchors into one long
 * page, they are the screens the day is spent in. As routes they can be linked to, opened
 * in a second tab, sent to whoever is running the finish, and reloaded without landing
 * somewhere else first.
 *
 * The stages are the *format* plugin's, which is why this route names a stage and not a
 * plugin: `stage/results` is a fact about the event, and which plugin renders it is an
 * implementation detail the URL should not carry. A plugin that merely accompanies the
 * event keeps its own page under `plugins/{id}`.
 *
 * An unknown stage id is not an error page: the plugin opens its first section, the same
 * as a bare link would, because a mistyped stage is a dead link and not a broken event.
 */
function EventStagePage() {
  const { eventId, stageId } = useParams({ from: "/events/$eventId/stage/$stageId" });
  const { data: event } = useEvent(eventId);
  const { data: plugins } = useEventPlugins(eventId);

  const format = event.schema
    ? plugins.find((plugin) => plugin.id === event.schema?.plugin_id)
    : undefined;

  if (!format) {
    return (
      <div className="grid gap-3">
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="This event runs no format, so it has no stages to work through."
            description="Shown on a stage URL for an event with no format plugin"
          />
        </p>
        <div>
          <Link
            to="/events/$eventId"
            params={{ eventId }}
            className={buttonVariants({ variant: "outline", size: "sm" })}
          >
            <FormattedMessage
              defaultMessage="Back to the event"
              description="Link back to the event overview"
            />
          </Link>
        </div>
      </div>
    );
  }

  // A format this build does not carry cannot be opened, and there is nothing to fetch: the
  // formats are in the binary. Saying which version this machine is running is the useful
  // part, because updating it is the fix.
  if (!isNativeFormat(format.id)) {
    return (
      <p className="text-sm text-destructive">
        <FormattedMessage
          defaultMessage="This machine is running a version of <app>Salg-O</app> that does not have the format this event runs. Update it to open the race."
          description="Shown on a stage page when the build does not carry the event's format"
        />
      </p>
    );
  }

  // A stage the format put at a host address (`stageRoutes`): the old `stage/…` link lands there.
  const moved = nativeFormat(format.id)?.stageRoutes?.[stageId];
  if (moved) return <Navigate to={moved} params={{ eventId }} replace />;

  const home = stageId === "home" && stageId === landingStage(format);
  const screen = (
    <Boundary>
      <FormatMount
        event={event}
        plugin={format}
        stage={stageId}
        // The rail beside this lists the stages, so the screen must not draw a strip of its
        // own as well.
        stagesInRail={(format.manifest.stages ?? []).length > 0}
      />
    </Boundary>
  );
  // A format that says what is next says what is missing with it.
  const saysWhatIsNext = home && (format.manifest.functions ?? []).some((f) => f.name === "tasks");

  return (
    <div className="grid gap-4">
      {/* A welcome page is the host's alone, so its one countdown is too, at the top. A format
          landing on an operating screen draws its own above that screen. */}
      {home ? (
        <div className="flex justify-end">
          <RefreshControls />
        </div>
      ) : null}

      {/* On every stage: "no entries yet" is worth reading while standing on the entries
          screen. Its own boundary, so a check that fails to evaluate does not take the stage
          down. */}
      {saysWhatIsNext ? null : (
        <Boundary fallback={null}>
          <ReadinessNotices event={event} here={stageId} />
        </Boundary>
      )}

      {/* Which machine runs the race, on the page a competition opens on. With the work a
          machine was taken off before sending, above it: the most urgent thing there is. */}
      {stageId === landingStage(format) ? (
        <Boundary fallback={null}>
          <HandoverCard event={event} />
          {/* What the organiser does next comes before how the machines are. */}
          {home ? screen : null}
          {/* Two columns: the race on the left, and a narrow one beside it for the data flow
              and the download, which drops below the left one on a small screen. Each card
              keeps its own height. */}
          <div className="flex flex-col gap-4 lg:flex-row lg:items-start">
            <div className="flex min-w-0 flex-col gap-4 lg:flex-1">
              <EventInfoCard event={event} format={format} />
              <EventMasterCard event={event} />
              <DeviceCards event={event} />
            </div>
            <div className="flex flex-col gap-4 empty:hidden lg:w-96 lg:shrink-0">
              <DataFlowCard event={event} />
              <AppDownloadCard />
            </div>
          </div>
        </Boundary>
      ) : null}

      {home ? null : screen}
    </div>
  );
}
