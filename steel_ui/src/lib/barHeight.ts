import { useCallback, useRef } from "react";

/**
 * The bar's real height as `--bar-offset` on the document, for whatever keeps clear of it: a
 * sticky toolbar, the snackbars, the "still saving" notice. Measured rather than assumed, because
 * the event bar is two rows below `lg` and one above, and the phone's status bar adds its own
 * inset on top (`.safe-top`). Inside a race's content column the variable is overridden to
 * nothing (`index.css`), since that column scrolls under no bar at all.
 *
 * A callback ref, put on the bar's `<header>`: the general bar and an event's bar take turns,
 * and whichever is mounted is the one measured.
 */
export function useBarHeightRef() {
  const observer = useRef<ResizeObserver | null>(null);
  return useCallback((bar: HTMLElement | null) => {
    observer.current?.disconnect();
    observer.current = null;
    if (!bar) return;
    const publish = () => document.documentElement.style.setProperty("--bar-offset", `${bar.offsetHeight}px`);
    publish();
    observer.current = new ResizeObserver(publish);
    observer.current.observe(bar);
  }, []);
}
