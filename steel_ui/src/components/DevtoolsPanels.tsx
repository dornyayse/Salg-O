import { ReactQueryDevtoolsPanel } from "@tanstack/react-query-devtools/production";
import { useRouter } from "@tanstack/react-router";
import { TanStackRouterDevtoolsPanelInProd } from "@tanstack/react-router-devtools";
import { XIcon } from "lucide-react";
import { useIntl } from "react-intl";

import { cn } from "@/lib/utils";

/** Which devtools the drawer shows. */
export type DevtoolsTab = "router" | "query";

/**
 * TanStack's Query and Router devtools as one drawer along the foot of the page, a tab each.
 * Its own chunk, loaded by `DevtoolsButton` the first time it is opened. The production
 * builds of both panels, because an administrator on the deployment is looking at a production
 * bundle; the default exports render nothing there.
 */
export default function DevtoolsPanels({
  tab,
  onTab,
  onClose,
}: {
  tab: DevtoolsTab;
  onTab: (tab: DevtoolsTab) => void;
  onClose: () => void;
}) {
  const intl = useIntl();
  const router = useRouter();
  return (
    <div className="fixed inset-x-0 bottom-0 z-[60] flex h-[45vh] flex-col border-t bg-background shadow-2xl">
      <div className="flex items-center gap-1 border-b px-2 py-1">
        {(["router", "query"] as const).map((t) => (
          <button
            key={t}
            type="button"
            className={cn(
              "cursor-pointer rounded-md px-2.5 py-1 text-xs font-medium",
              tab === t ? "bg-muted text-foreground" : "text-muted-foreground hover:bg-muted/60",
            )}
            onClick={() => onTab(t)}
          >
            {/* TanStack's product names, in every language. */}
            {t === "query" ? "Query" : "Router"}
          </button>
        ))}
        <button
          type="button"
          className="ml-auto cursor-pointer rounded-md p-1 text-muted-foreground hover:bg-muted"
          aria-label={intl.formatMessage({ defaultMessage: "Close the developer tools", description: "Button closing the devtools drawer" })}
          onClick={onClose}
        >
          <XIcon className="size-4" aria-hidden />
        </button>
      </div>
      <div className="min-h-0 flex-1">
        {tab === "query" ? (
          <ReactQueryDevtoolsPanel style={{ height: "100%" }} />
        ) : (
          <TanStackRouterDevtoolsPanelInProd router={router} style={{ height: "100%" }} />
        )}
      </div>
    </div>
  );
}
