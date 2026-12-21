import { useLatest } from "@/lib/useLatest";
import { useCallback, useEffect, useMemo, type ComponentType } from "react";
import { useIntl } from "react-intl";

import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";

import { canAdminister, canManage, canRecord, type EventSummary } from "@/api/events";
import { isChangingHands, type MasterRoute, useEventMaster, writesAreBlocked } from "@/api/master";
import type { PluginSummary } from "@/api/plugins";
import { Card } from "@/components/ui/card";
import { CategoryImport } from "@/formats/CategoryImport";
import { canInventData, InventData } from "@/formats/InventData";
import { createPluginDataApi, type PluginHostFeatures } from "@/formats/api";

import { useFormatTranslator } from "./catalog";
import { FormatProvider, type FormatHost } from "./context";
import { nativeFormat } from "./index";
import { eventParams } from "@/lib/eventLinks";
import { invalidateEventData } from "@/api/eventData";

/**
 * Renders one screen of a format this build carries.
 *
 * The replacement for the plugin mount, and most of it is what that no longer has to do.
 * There is no module to fetch, no catalogue to fetch beside it, no factory to call, no
 * error boundary around third-party code, and no wrapped copy of `DataGrid` handed across
 * a boundary — a screen is an ordinary component in this app and imports what it needs.
 * What is left is the part that was never about plugins: which event this is, who is
 * reading it, where a write should be routed, and what to drop from the cache afterwards.
 */
export function FormatMount({
  event,
  plugin,
  stage: stageId = null,
  stagesInRail = false,
  isPublic = false,
  organises,
  openStage,
}: {
  event: EventSummary;
  /**
   * What the format declares — collections, columns, stages, the facilities it asked for.
   *
   * Served by the same route it always was, and read here for the same two things
   * the plugin mount read it for: which host features to hand over, and whether there is
   * anything to invent.
   */
  plugin: PluginSummary;
  /** Which stage this page is, from the route that mounted it. */
  stage?: string | null;
  /** Whether the host already lists this format's stages in its own navigation. */
  stagesInRail?: boolean;
  /** Whether this is the event's public page rather than the screens it is run from. */
  isPublic?: boolean;
  /** See `FormatHost.organises`; where not said, by the role the event carries. */
  organises?: boolean;
  /**
   * How to move between stages, when the page mounting this has its own way.
   *
   * The public results page is one URL with a parameter rather than a route per stage, so
   * it supplies this. Absent, stages are ordinary navigations to their own addresses,
   * which is what lights up the rail.
   */
  openStage?: (id: string) => void;
}) {
  const intl = useIntl();
  const navigate = useNavigate();
  const formatId = plugin.id;
  const definition = nativeFormat(formatId);
  const t = useFormatTranslator(formatId);

  // Who is running the event, if anyone. Held in a ref and read at write time rather than
  // closed over: a machine can claim the event while someone is half-way through typing an
  // entry, and reading it per write means that entry goes to the new master without
  // throwing away what they had typed.
  const masterState = useEventMaster(event.id, "online", !isPublic);
  const master =
    masterState.data?.master && !masterState.data.is_master ? masterState.data.master : null;
  // Every write of a borrowed race goes through its queue, this machine's own screens
  // included when this machine is the borrower (`here`).
  const route: MasterRoute | null = masterState.data?.master
    ? { ...masterState.data.master, here: Boolean(masterState.data.is_master) }
    : null;
  const masterRef = useLatest(route);

  // A race its master has closed to the internet, reached from a machine with no way on to
  // the venue's network, cannot be written to at all. The screens say so by going
  // read-only: every write would be refused, and a form that submits into a refusal is a
  // worse way to learn that than a page that never offered one.
  // And while the race changes hands nobody writes, the machine running it included —
  // for the few seconds it takes, the banner above says so.
  const readOnly = writesAreBlocked(master) || isChangingHands(masterState.data?.master);

  // What the host itself has cached about this format's documents, dropped whenever a
  // screen writes. The screen refreshes its own view; this is for the readers it knows
  // nothing about — the stage counts in the rail, and the readiness warnings above it,
  // which are evaluated from these same documents and so went stale the moment one
  // changed.
  //
  // Coalesced on a short timer rather than run per write, because these writes come in
  // bursts: re-drawing a start list is seventy deletes and seventy creates through the
  // ordinary API, and invalidating on each one asked the server for the readiness and the
  // counts a hundred and forty times for one button press.
  const queryClient = useQueryClient();
  const batcher = useMemo(() => invalidationBatcher(queryClient, event.id), [queryClient, event.id]);
  const invalidate = batcher.invalidate;
  useEffect(() => () => batcher.cancel(), [batcher]);

  const api = useMemo(
    () => createPluginDataApi(event.id, formatId, "online", masterRef, invalidate),
    [event.id, formatId, masterRef, invalidate],
  );

  // The facilities the host provides that this format asked for. These panels write
  // documents themselves rather than through `api`, so the invalidation that does is not
  // on their path: they do it here.
  const wantsCategoryImport = (plugin.manifest.host_features ?? []).some(
    (f) => f.kind === "category_import",
  );
  const offersInvented = canInventData(plugin) && Boolean(event.demo);
  const features = useMemo<PluginHostFeatures>(() => {
    const out: PluginHostFeatures = {};
    if (wantsCategoryImport) {
      out.categoryImport = ({ onImported, targets, stages, stage }) => (
        <CategoryImport
          eventId={event.id}
          pluginId={formatId}
          demo={Boolean(event.demo)}
          targets={targets}
          stages={stages}
          stage={stage}
          onImported={() => {
            invalidate();
            onImported?.();
          }}
        />
      );
    }
    // Invented data is offered on a **demo event to anybody with a role on it**. That is
    // the point of the demo flag: the people who need to practise — a club secretary
    // learning the software, an organiser trying a format before the day — are exactly the
    // people who are not administrators. It is not a way round anything: every document
    // this writes goes through the ordinary data routes, so the server still checks the
    // caller may write to that collection.
    if (offersInvented) {
      // `show` is part of the declared feature and `InventData` does not implement it yet:
      // it draws whatever the format declared. Not forwarded rather than forwarded into
      // nothing, so the day it is implemented there is one place to change.
      out.inventData = ({ onInvented }) => (
        <InventData
          eventId={event.id}
          pluginId={formatId}
          plugin={plugin}
          demo={Boolean(event.demo)}
          onInvented={() => {
            invalidate();
            onInvented?.();
          }}
        />
      );
    }
    return out;
  }, [wantsCategoryImport, offersInvented, event.id, event.demo, formatId, plugin, invalidate]);

  const openStageHere = useCallback(
    (id: string) => {
      if (openStage) {
        openStage(id);
        return;
      }
      // An ordinary navigation to the stage's own URL, which is what lights up the rail and
      // what the back button then steps through. An event runs one format, so its stages are
      // the event's own workflow and live directly under it.
      void navigate({
        to: "/events/$eventId/stage/$stageId",
        params: { ...eventParams(event), stageId: id },
      });
    },
    [openStage, navigate, event],
  );

  const host = useMemo<FormatHost>(
    () => ({
      formatId,
      event: {
        id: event.id,
        name: event.name,
        slug: event.slug,
        role: event.role,
        demo: Boolean(event.demo),
      },
      api,
      can: {
        // Read-only collapses all three: a screen asks `can.manage` to decide whether to
        // draw a form, so the one flag it already respects is how a closed-off race is
        // shown without every screen learning a new concept.
        manage: !readOnly && canManage(event.role),
        // Anyone who can manage can also record; the ladder is cumulative.
        record: !readOnly && canRecord(event.role),
        administer: !readOnly && canAdminister(event.role),
      },
      t,
      stage: stageId,
      openStage: openStageHere,
      stagesInRail,
      isPublic,
      organises: organises ?? canRecord(event.role),
      features,
    }),
    [
      formatId,
      event.id,
      event.name,
      event.slug,
      event.role,
      event.demo,
      api,
      organises,
      readOnly,
      t,
      stageId,
      openStageHere,
      stagesInRail,
      isPublic,
      features,
    ],
  );

  /**
   * The format's screen component, held still.
   *
   * **A hook, and it has to be**: a format builds this component *for* a stage
   * (`definition.screen(stageId)`), so calling it during render hands React a new function
   * identity every time — and React compares element types by identity. Every render of this
   * component therefore unmounted the format's whole subtree and mounted a fresh one, which
   * threw away all of its state on the way past.
   *
   * That is invisible in most of what a format draws, because a grid refetches and looks the
   * same. It is not invisible in the one thing that has to survive a render: the dialog
   * asking whose card was just read. A card arriving pushes a station event into the query
   * cache, the cache re-renders this, the subtree remounts, and the dialog that had just
   * opened is destroyed in the same breath — so an unknown card silently never asked. The
   * same trap is written up on `InventData`, where the cost was a lost caret rather than a
   * lost question.
   *
   * Declared above the early return below, because a hook cannot be conditional; a format
   * this build does not carry simply has nothing to build.
   */
  const Screen = useMemo(
    () => (definition ? (isPublic ? definition.publicScreen : definition.screen(stageId)) : null),
    [definition, isPublic, stageId],
  );

  if (!definition) {
    // Reachable only by calling this for a format the build does not carry, which the
    // routes check before they get here — but a wrong turn should say so rather than
    // render nothing.
    return (
      <Card className="border-destructive p-4">
        <p className="text-sm text-destructive">
          {intl.formatMessage(
            {
              defaultMessage: "This build does not carry the {format} format.",
              description: "Shown when a format's screens are asked for and are not in this build",
            },
            { format: formatId },
          )}
        </p>
      </Card>
    );
  }

  return (
    <FormatProvider value={host}>
      {Screen ? <ScreenHost screen={Screen} /> : null}
    </FormatProvider>
  );
}

/**
 * Invalidations of an event's data, gathered for a quarter second and sent as one — see where
 * `FormatMount` makes one. A plain closure rather than state: nothing renders from it.
 */
function invalidationBatcher(queryClient: QueryClient, eventId: string) {
  let timer: number | null = null;
  const collections = new Set<string>();
  let all = false;
  return {
    invalidate(collection?: string) {
      if (collection) collections.add(collection);
      // A format function may write anywhere, so it invalidates the lot.
      else all = true;
      if (timer !== null) return;
      timer = window.setTimeout(() => {
        const names = [...collections];
        const everything = all;
        timer = null;
        collections.clear();
        all = false;
        if (everything || names.length === 0) invalidateEventData(queryClient, eventId);
        else for (const name of names) invalidateEventData(queryClient, eventId, name);
      }, 250);
    },
    cancel() {
      if (timer !== null) window.clearTimeout(timer);
    },
  };
}

/**
 * Draws the format's screen for this stage. The screen is one of the format's own components,
 * chosen by the stage; handed in as a prop rather than called from a variable the mount picked
 * during render, which React cannot tell from a component made afresh each time.
 */
function ScreenHost({ screen: Screen }: { screen: ComponentType }) {
  return <Screen />;
}
