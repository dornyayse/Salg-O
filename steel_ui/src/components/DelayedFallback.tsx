import { useEffect, useState } from "react";
import { FormattedMessage } from "react-intl";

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

  useEffect(() => {
    const timer = setTimeout(() => setShow(true), delayMs);
    return () => clearTimeout(timer);
  }, [delayMs]);

  if (!show) return null;
  return (
    <div className={className ?? "px-6 py-16"}>
      <Spinner label={label} />
    </div>
  );
}
