import { CloudOff } from "lucide-react";
import { useEffect, useState } from "react";
import { FormattedMessage } from "react-intl";

import type { EventSummary } from "@/api/events";
import { useEventMaster } from "@/api/master";
import { onAMachine } from "@/lib/environment";

/** Silent this long and the machine running the race says so — `EventMaster`'s quiet line. */
const QUIET_AFTER_SECONDS = 60;

/**
 * On every page of a race this machine is running, while it has not reached the cloud for a
 * minute: the reading screen looked exactly as it always does through ten minutes with no
 * uplink, and the person at the finish is the one who can do something about the router.
 *
 * Worked out from when the cloud last answered rather than from a "seconds ago" fetched once:
 * the lease does not change while nothing answers, so nothing asks again, and the number would
 * stand still at whatever it was.
 */
export function CloudLinkBanner({ event }: { event: EventSummary }) {
  const state = useEventMaster(event.id);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, []);
  const master = state.data?.master;
  const running = onAMachine() && Boolean(state.data?.is_master) && Boolean(master);
  const heardAt = state.dataUpdatedAt - (master?.heard_seconds_ago ?? 0) * 1000;
  const silentSeconds = (now - heardAt) / 1000;
  const quiet = running && silentSeconds >= QUIET_AFTER_SECONDS;
  // While it says so, it asks every few seconds whether the cloud has answered again — the
  // page's own clock would leave it up for half a minute after the link came back.
  const { refetch } = state;
  useEffect(() => {
    if (!quiet) return;
    const timer = window.setInterval(() => void refetch(), 5000);
    return () => window.clearInterval(timer);
  }, [quiet, refetch]);
  if (!quiet) return null;
  return (
    <div
      role="status"
      className="flex items-start gap-3 border-b bg-amber-500/15 px-4 py-2 text-sm lg:px-6"
    >
      <CloudOff className="mt-0.5 size-4 shrink-0" aria-hidden />
      <span className="min-w-0 flex-1">
        <FormattedMessage
          defaultMessage="<b>No connection to the cloud for {minutes, plural, one {# minute} other {# minutes}}.</b> The race goes on here as normal; everything recorded meanwhile goes up as soon as the connection is back. Check this machine's internet if it lasts."
          description="Banner on the machine running the race while it cannot reach the cloud"
          values={{
            minutes: Math.max(1, Math.floor(silentSeconds / 60)),
            b: (chunks) => <strong className="font-medium">{chunks}</strong>,
          }}
        />
      </span>
    </div>
  );
}
