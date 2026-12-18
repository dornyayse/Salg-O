import { useQueryClient } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

/**
 * "Look again", on a page with no clock of its own — the events list, the clubs.
 *
 * Refetches every query the page is showing rather than a hand-picked few, so a list and
 * the names beside it cannot come back out of step. For whoever has neither a browser's reload
 * nor the APK's pull-down (`PullToRefresh`) — the desktop window above all: a race shared a
 * minute ago was otherwise only found by leaving the page and coming back. A race screen has
 * `RefreshControls` instead.
 */
export function RefreshButton({ className }: { className?: string }) {
  const intl = useIntl();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const label = intl.formatMessage({
    defaultMessage: "Refresh",
    description: "Button that loads the page's lists again",
  });
  return (
    <Button
      type="button"
      variant="outline"
      size="icon"
      className={className}
      title={label}
      aria-label={label}
      disabled={busy}
      onClick={() => {
        setBusy(true);
        void queryClient.refetchQueries({ type: "active" }).finally(() => setBusy(false));
      }}
    >
      <RefreshCw className={cn("size-4", busy && "animate-spin")} aria-hidden />
    </Button>
  );
}
