import { useHydrated } from "@/lib/useHydrated";
import { useQueryClient } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import * as React from "react";
import { useIntl } from "react-intl";

import { useRefreshClock } from "@/lib/autoRefresh";
import { can } from "@/lib/environment";

/** How far the finger has to bring the page down, after damping, for a release to refresh. */
const THRESHOLD = 72;
/** The furthest the page comes down, however far the finger goes. */
const MAX_PULL = 120;
/** Where the page rests while it refreshes: room for the spinner, no more. */
const HOLD = 56;
/** The page follows the finger at this fraction of its travel, so a pull feels like a pull. */
const DAMPING = 0.5;
/** The spinner stays at least this long, so a refresh answered from a warm cache is still seen. */
const MIN_SPIN_MS = 600;
/** And at most this long: a request that hangs is the page's to report, not the gesture's. */
const MAX_SPIN_MS = 10_000;

/**
 * Pull the page down from its top to load it again — on the APK only
 * (`can.pullToRefresh()`). The bar above stays where it is; what comes down is the content,
 * with a spinner in the gap.
 *
 * A refresh is the refresh clock's own (`useRefreshClock().refreshNow`), the same as the
 * race screen's button: an open event's data is its sync's to bring up to date, and
 * everything else on the page is loaded again. The spinner stays until what it set loading has.
 *
 * The gesture is left alone when it is not the page's: a dialog is open (its own content
 * scrolls), the finger started in something scrolled away from its top, or the first move is
 * sideways — a wide table being panned.
 */
export function PullToRefresh({ children, className }: { children: React.ReactNode; className?: string }) {
  // Asked after mount: the prerendered shell has no bridge to ask, and the same tree on every
  // surface means the page under it is never remounted when the answer arrives.
  const enabled = useHydrated() && can.pullToRefresh();
  const intl = useIntl();
  const queryClient = useQueryClient();
  const { refreshNow } = useRefreshClock();
  const content = React.useRef<HTMLDivElement>(null);
  const spinner = React.useRef<HTMLDivElement>(null);
  const [refreshing, setRefreshing] = React.useState(false);
  const busy = React.useRef(false);

  // Drawn straight onto the elements while the finger moves, not through state: a render per
  // touchmove is a render per frame on the phone least able to afford one.
  const draw = React.useCallback((pull: number, animate: boolean) => {
    const transition = animate ? "transform 200ms ease-out, opacity 200ms ease-out" : "none";
    if (content.current) {
      content.current.style.transition = transition;
      // No transform at rest: a transformed ancestor would become the containing block of
      // every `position: fixed` element on the page.
      content.current.style.transform = pull > 0 ? `translateY(${pull}px)` : "";
    }
    if (spinner.current) {
      spinner.current.style.transition = transition;
      spinner.current.style.opacity = String(Math.min(pull / THRESHOLD, 1));
      spinner.current.style.transform = `translateY(${pull - 40}px) rotate(${pull * 3}deg)`;
    }
  }, []);

  const refresh = React.useCallback(async () => {
    busy.current = true;
    setRefreshing(true);
    draw(HOLD, true);
    const started = Date.now();
    refreshNow();
    // Let the invalidation reach the queries, then wait for the ones it set fetching — not for
    // the cache to fall quiet, which a page's own polling or a failing request's retries need
    // not ever let it.
    await new Promise((resolve) => setTimeout(resolve, 50));
    const loading = queryClient.getQueryCache().findAll({ fetchStatus: "fetching" });
    while (loading.some((query) => query.state.fetchStatus === "fetching") && Date.now() - started < MAX_SPIN_MS) {
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    const left = MIN_SPIN_MS - (Date.now() - started);
    if (left > 0) await new Promise((resolve) => setTimeout(resolve, left));
    busy.current = false;
    setRefreshing(false);
    draw(0, true);
  }, [draw, queryClient, refreshNow]);

  React.useEffect(() => {
    if (!enabled) return;
    let start: { x: number; y: number } | null = null;
    // Decided on the first move that says which way the finger is going.
    let pulling = false;
    let pull = 0;

    const onStart = (event: TouchEvent) => {
      start = null;
      pulling = false;
      pull = 0;
      if (busy.current || event.touches.length !== 1 || window.scrollY > 0) return;
      // A modal dialog locks the page behind it.
      if (document.body.hasAttribute("data-scroll-locked")) return;
      if (scrolledAway(event.target)) return;
      start = { x: event.touches[0].clientX, y: event.touches[0].clientY };
    };

    const onMove = (event: TouchEvent) => {
      if (!start) return;
      const dx = event.touches[0].clientX - start.x;
      const dy = event.touches[0].clientY - start.y;
      if (!pulling) {
        if (Math.abs(dx) < 6 && Math.abs(dy) < 6) return;
        // Sideways, or upwards: a pan or a scroll, not a pull.
        if (dy <= 0 || Math.abs(dx) > Math.abs(dy) || window.scrollY > 0) {
          start = null;
          return;
        }
        pulling = true;
      }
      // Ours from here: the webview would otherwise scroll, or glow at the edge.
      if (event.cancelable) event.preventDefault();
      pull = Math.min(Math.max(dy, 0) * DAMPING, MAX_PULL);
      draw(pull, false);
    };

    const onEnd = () => {
      if (!start || !pulling) {
        start = null;
        return;
      }
      start = null;
      pulling = false;
      if (pull >= THRESHOLD) void refresh();
      else draw(0, true);
      pull = 0;
    };

    // Not passive: a pull has to be able to stop the page scrolling under the finger.
    document.addEventListener("touchstart", onStart, { passive: true });
    document.addEventListener("touchmove", onMove, { passive: false });
    document.addEventListener("touchend", onEnd);
    document.addEventListener("touchcancel", onEnd);
    return () => {
      document.removeEventListener("touchstart", onStart);
      document.removeEventListener("touchmove", onMove);
      document.removeEventListener("touchend", onEnd);
      document.removeEventListener("touchcancel", onEnd);
    };
  }, [enabled, draw, refresh]);

  return (
    <div className={className ? `relative ${className}` : "relative"}>
      <div ref={content} className={className}>
        {children}
      </div>
      {/* After the content, so the content keeps its place in the tree either way. */}
      {enabled ? (
        <>
          <div
            ref={spinner}
            aria-hidden
            className="pointer-events-none absolute inset-x-0 top-0 z-20 flex justify-center opacity-0"
            style={{ transform: "translateY(-40px)" }}
          >
            <span className="flex size-9 items-center justify-center rounded-full border bg-card shadow-md">
              <RefreshCw className={refreshing ? "size-4 animate-spin" : "size-4"} />
            </span>
          </div>
          <span role="status" className="sr-only">
            {refreshing
              ? intl.formatMessage({
                  defaultMessage: "Refreshing…",
                  description: "Read out while a pull-down on the Android app loads the page again",
                })
              : null}
          </span>
        </>
      ) : null}
    </div>
  );
}

/** Whether the touch began inside something that scrolls and is not at its own top. */
function scrolledAway(target: EventTarget | null): boolean {
  for (let node = target instanceof Element ? target : null; node; node = node.parentElement) {
    if (node.scrollTop > 0) return true;
  }
  return false;
}
