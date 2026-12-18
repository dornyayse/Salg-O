import { useIsMutating } from "@tanstack/react-query";
import { Loader2Icon } from "lucide-react";
import { useEffect, useState } from "react";
import { FormattedMessage } from "react-intl";

import { usePendingWork } from "@/lib/pendingWork";

/** Quick enough that nothing appears for an ordinary save; slow enough to mean something. */
const SLOW_MS = 2000;
/** Long enough that the connection, not the work, is the likely reason. */
const VERY_SLOW_MS = 8000;

/**
 * "Still working…", once a change has taken longer than usual — wherever it was made, a cell,
 * a dialog, a format screen. Not blocking: the page stays usable, and it goes the moment the
 * last write settles. Counts react-query mutations and the format screens' writes
 * (`lib/pendingWork`); the background refreshes are reads and never show here.
 */
export function SlowWorkNotice() {
  const writes = useIsMutating() + usePendingWork();
  const busy = writes > 0;
  // How long the work has been going, measured by the timer from when it began; nothing while
  // there is none.
  const [measured, setWaited] = useState(0);
  useEffect(() => {
    if (!busy) return;
    const since = Date.now();
    const timer = window.setInterval(() => setWaited(Date.now() - since), 500);
    return () => {
      window.clearInterval(timer);
      setWaited(0);
    };
  }, [busy]);

  const waited = busy ? measured : 0;
  if (waited < SLOW_MS) return null;
  return (
    <div
      role="status"
      aria-live="polite"
      className="pointer-events-none fixed top-[calc(var(--bar-offset)+0.5rem)] left-1/2 z-50 -translate-x-1/2 rounded-full border bg-background/95 px-3 py-1.5 text-sm shadow-md backdrop-blur"
    >
      <span className="flex items-center gap-2">
        <Loader2Icon className="size-4 animate-spin text-muted-foreground motion-reduce:animate-none" aria-hidden />
        {waited < VERY_SLOW_MS ? (
          <FormattedMessage defaultMessage="Still saving…" description="Shown when a change takes longer than usual" />
        ) : (
          <FormattedMessage
            defaultMessage="Still saving — this is taking longer than usual. The connection may be slow."
            description="Shown when a change takes much longer than usual"
          />
        )}
      </span>
    </div>
  );
}
