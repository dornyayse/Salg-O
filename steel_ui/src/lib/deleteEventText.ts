import type { IntlShape } from "react-intl";

/**
 * What deleting a race does, for the confirmation and the settings page alike: a race goes to the
 * bin for ninety days (`steel_event::bin`), a demo is gone at once.
 */
export function deleteEventText(intl: IntlShape, demo: boolean): string {
  return demo
    ? intl.formatMessage({
        defaultMessage: "This is a demo, so it is deleted at once, for good.",
        description: "What deleting a demo race does",
      })
    : intl.formatMessage({
        defaultMessage:
          "It goes to the bin, where its owners can restore it — entries, results and all — for 90 days. After that it is deleted for good.",
        description: "What deleting a race does: the bin",
      });
}
