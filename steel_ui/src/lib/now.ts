import { useEffect, useState } from "react";

/**
 * **The time, for rendering.** `Date.now()` in a component body is a different answer on
 * every render, which React Compiler refuses (a render must be a function of its inputs) and
 * which never updates on its own anyway. This is the time as state: read once when the
 * component mounts, then again every `everyMs` — a minute by default, enough for "today",
 * "3 minutes ago" or a countdown in minutes. `null` never ticks: the time it mounted.
 */
export function useNow(everyMs: number | null = 60_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (everyMs === null) return;
    const timer = window.setInterval(() => setNow(Date.now()), everyMs);
    return () => window.clearInterval(timer);
  }, [everyMs]);
  return now;
}
