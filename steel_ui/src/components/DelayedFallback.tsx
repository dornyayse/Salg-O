import { useEffect, useState } from "react";
import { FormattedMessage } from "react-intl";

import { onAMachine } from "@/lib/environment";

/**
 * How long a load may take before it is worth telling the user about.
 *
 * Below this, showing a spinner makes things feel *slower*, not faster: a placeholder
 * that appears and vanishes within a frame or two reads as a flicker, and the eye
 * notices the flicker more than the wait. Most of this app's loads are a single cached
 * query and finish well inside the threshold.
 */
const SPINNER_DELAY_MS = 250;

/** A spinner that respects a reduced-motion preference by falling back to text. */
function Spinner({ label }: { label?: string }) {
  return (
    <span
      role="status"
      aria-live="polite"
      className="inline-flex items-center gap-2 text-sm text-muted-foreground"
    >
      <span
        aria-hidden="true"
        className="size-4 animate-spin rounded-full border-2 border-muted-foreground/30 border-t-muted-foreground motion-reduce:animate-none"
      />
      {/* A caller that knows what is being waited for says so: at a venue "getting the
          format this race runs" is the difference between a wait that makes sense and a
          spinner somebody reloads the page over. */}
      {label ?? (
        <FormattedMessage defaultMessage="Loading…" description="Generic loading state" />
      )}
    </span>
  );
}

/**
 * Renders nothing until `delayMs` has passed, then a spinner.
 *
 * Used as a Suspense fallback so a fast resolve produces no visible transition at all.
 */
/** How long a machine's page waits before it says so and offers the way out. */
const LONG_WAIT_MS = 10_000;

export function DelayedFallback({
  delayMs = SPINNER_DELAY_MS,
  className,
  label,
}: {
  delayMs?: number;
  className?: string;
  /** What is being waited for, when the caller knows something worth saying. */
  label?: string;
}) {
  const [show, setShow] = useState(false);
  // **On a machine, a wait this long is said, with a way out.** The app keeps its races on its
  // own disk and has to open with no internet; a spinner that outlasts this is something
  // waiting on a network that neither answers nor fails, and the person in front of it needs
  // the list of what is here and the switch that stops the app asking.
  const [long, setLong] = useState(false);

  useEffect(() => {
    const timer = setTimeout(() => setShow(true), delayMs);
    const slow = onAMachine() ? setTimeout(() => setLong(true), LONG_WAIT_MS) : undefined;
    return () => {
      clearTimeout(timer);
      clearTimeout(slow);
    };
  }, [delayMs]);

  if (!show) return null;
  return (
    <div className={className ?? "px-6 py-16"}>
      <Spinner label={label} />
      {long ? (
        <div className="mx-auto mt-4 grid max-w-md gap-2 text-center text-sm text-muted-foreground">
          <p>
            <FormattedMessage
              defaultMessage="This is taking long — the internet here may not be answering. The races on this machine work without it."
              description="Shown in the app under a spinner that has turned for a long time"
            />
          </p>
          <p className="flex flex-wrap justify-center gap-x-4 gap-y-1">
            <a href="/events" className="font-medium text-foreground underline underline-offset-4">
              <FormattedMessage defaultMessage="Races on this machine" description="Link under a long wait in the app: back to the list of races" />
            </a>
            <a href="/settings" className="font-medium text-foreground underline underline-offset-4">
              <FormattedMessage defaultMessage="Work offline" description="Button taking the machine off the network" />
            </a>
          </p>
        </div>
      ) : null}
    </div>
  );
}
