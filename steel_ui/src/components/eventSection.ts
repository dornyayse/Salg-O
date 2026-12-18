import { useMatches } from "@tanstack/react-router";
import { useIntl } from "react-intl";

import type { EventSummary } from "@/api/events";
import { useEventPlugins } from "@/api/plugins";
import { useFormatTranslators } from "@/formats/catalog";

/**
 * What the page inside an event is called, in the words the rail already uses.
 *
 * For the window title, which has to say more than the race's name: two windows on one
 * race — the start list and the finish, which is what a second window is *for* — are as
 * indistinguishable as two windows on two races if both are called "Mikro".
 *
 * The strings are `EventNav`'s, character for character including their descriptions, so
 * `formatjs` gives them the same ids and there is one translation of each rather than two
 * that can drift into different words for the same screen. A stage is named by the format
 * that declared it, translated against the format's own catalogue, exactly as the rail
 * names it.
 */
export function useEventSectionLabel(event: EventSummary | undefined): string | undefined {
  const intl = useIntl();
  const matches = useMatches();
  const { data: enabled } = useEventPlugins(event?.id ?? "");
  const t = useFormatTranslators();

  const deepest = matches[matches.length - 1]?.routeId ?? "";

  // A row's own settings page counts as the stage it belongs to: "Rounds", in the title.
  if (deepest === "/events/$eventId/stage/$stageId" || deepest === "/events/$eventId/stage/$stageId_/$itemId/settings") {
    const stageId = (matches[matches.length - 1]?.params as { stageId?: string })?.stageId;
    const format = event?.schema
      ? enabled.find((plugin) => plugin.id === event.schema?.plugin_id)
      : undefined;
    const stage = format?.manifest.stages?.find((one) => one.id === stageId);
    // The stage's own label, or nothing: an id like `qualification_final` in a window
    // title is worse than the race's name on its own.
    return stage && format ? t(format.id, stage.label) : undefined;
  }

  switch (deepest) {
    case "/events/$eventId/print-template":
      return intl.formatMessage({
        defaultMessage: "Print template",
        description: "Heading of a preset's slip section",
      });
    case "/events/$eventId/sportident":
      return intl.formatMessage({
        defaultMessage: "SPORTident",
        description: "Event section: station memory, sent punches, Reader BT",
      });
    case "/events/$eventId/settings/access":
      return intl.formatMessage({
        defaultMessage: "Access",
        description: "Event section: members, organisations and visibility",
      });
    // The history's four views are four addresses under one section.
    case "/events/$eventId/changes":
    case "/events/$eventId/changes/":
    case "/events/$eventId/changes/acts":
    case "/events/$eventId/changes/all":
    case "/events/$eventId/changes/diff":
      return intl.formatMessage({
        defaultMessage: "History",
        description: "Link into an event's audit trail",
      });
    case "/events/$eventId/stats":
      return intl.formatMessage({
        defaultMessage: "Statistics",
        description: "Event section: how the event has been used",
      });
    case "/events/$eventId/settings":
    case "/events/$eventId/settings/":
    case "/events/$eventId/settings/public":
      return intl.formatMessage({
        defaultMessage: "Settings",
        description: "Event section: the race's settings",
      });
    case "/events/$eventId/settings/data":
      return intl.formatMessage({
        defaultMessage: "Data management",
        description: "Event section: versions, copies, restoring and deleting",
      });
    default:
      return undefined;
  }
}
