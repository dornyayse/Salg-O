import { useIsFetching } from "@tanstack/react-query";
import { Loader2Icon } from "lucide-react";
import { useEffect, useState } from "react";
import { FormattedMessage } from "react-intl";

import { endSwitching, useSwitching } from "@/api/acting";

/** Shown at least this long, so a fast switch is a moment rather than a flicker. */
const AT_LEAST_MS = 600;
/** And at most this long: a page that never stops asking is not a reason to stay covered. */
const AT_MOST_MS = 10_000;

/**
 * Covers the page while the organisation acted as changes (`docs/ACTING_AS.md`): everything is
 * being asked again as the new one, and a page half-emptied by the reset is not something to
 * read or press. Gone once nothing is loading any more. Mounted once, at the root.
 */
export function ActingSwitchOverlay() {
  const switching = useSwitching();
  const fetching = useIsFetching();
  const [ticks, tick] = useState(0);

  useEffect(() => {
    if (!switching) return;
    const elapsed = Date.now() - switching.since;
    if (elapsed >= AT_MOST_MS || (elapsed >= AT_LEAST_MS && fetching === 0)) {
      endSwitching();
      return;
    }
    // Looked at again when the shortest showing is over, or the longest.
    const wait = elapsed < AT_LEAST_MS ? AT_LEAST_MS - elapsed : AT_MOST_MS - elapsed;
    const timer = setTimeout(() => tick((n) => n + 1), wait);
    return () => clearTimeout(timer);
  }, [switching, fetching, ticks]);

  if (!switching) return null;
  return (
    <div className="fixed inset-0 z-[60] grid place-items-center bg-background/70 backdrop-blur-sm">
      <div role="status" aria-live="polite" className="flex items-center gap-3 rounded-xl border bg-card px-6 py-5 shadow-lg">
        <Loader2Icon className="size-5 animate-spin text-primary" aria-hidden />
        <span className="text-sm font-medium">
          {switching.to ? (
            <FormattedMessage
              defaultMessage="Switching to {name}…"
              description="Overlay while the organisation the person acts as changes"
              values={{ name: switching.to }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="Switching organisation…"
              description="Overlay while the organisation changes, chosen in another tab"
            />
          )}
        </span>
      </div>
    </div>
  );
}
