import { useBlocker } from "@tanstack/react-router";
import { useIntl } from "react-intl";

import { useConfirm } from "@/components/Confirm";

/**
 * Asks before leaving a page with unsaved changes.
 *
 * Within the app — a link, the rail, back — with the app's own confirmation. Reloading,
 * closing the tab or typing another address can only be asked by the browser's own prompt,
 * whose words a page is not allowed to choose.
 */
export function useLeaveGuard(dirty: boolean, stayOn?: (pathname: string) => boolean) {
  const intl = useIntl();
  const confirm = useConfirm();
  useBlocker({
    shouldBlockFn: async ({ current, next }) => {
      if (!dirty) return false;
      // The same page with other search parameters is not leaving it.
      if (current.pathname === next.pathname) return false;
      // Nor is moving between addresses the page itself draws, keeping its draft (`stayOn`).
      if (stayOn?.(current.pathname) && stayOn(next.pathname)) return false;
      const leave = await confirm({
        title: intl.formatMessage({
          defaultMessage: "Leave without saving?",
          description: "Title of the confirmation when leaving a page with unsaved changes",
        }),
        description: intl.formatMessage({
          defaultMessage: "The changes on this page have not been saved. Leaving drops them.",
          description: "Confirmation when leaving a page with unsaved changes",
        }),
        confirmLabel: intl.formatMessage({
          defaultMessage: "Leave without saving",
          description: "Confirms leaving a page and dropping its unsaved changes",
        }),
        destructive: true,
      });
      return !leave;
    },
    enableBeforeUnload: () => dirty,
  });
}
