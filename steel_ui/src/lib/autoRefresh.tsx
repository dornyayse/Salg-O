import { useNow } from "@/lib/now";
import { useStateFrom } from "@/lib/useStateFrom";
import { useHydrated } from "@/lib/useHydrated";
import { useLatest } from "@/lib/useLatest";
import * as React from "react";

import { useRaceChanges } from "@/api/raceLive";

import { useQueryClient } from "@tanstack/react-query";

import { EVENT_DATA } from "@/api/eventData";
import { isSynced, onEventDataChanged, syncedQuery } from "@/api/eventSync";

/**
 * One clock, for every screen that shows something that is still happening.
 *
 * # Why one and not one each
 *
 * Nearly every screen in an event is a view of a race in progress: a start list being
 * drawn, a finish taking cards, a results table filling in. Opened, they stop being true
 * within a minute, and the person watching has no way to tell — a results table that has
 * not moved for ten minutes looks exactly like a results table nobody has finished in.
 *
 * The obvious fix is a `refetchInterval` per query, and it is the wrong shape. A page
 * shows the results, the counts in the rail beside them and the readiness warnings above
 * them, each from its own query; give them their own timers and they refresh at different
 * moments, so the page disagrees with itself and the count says nineteen while the table
 * below it lists twenty. Worse, there is no honest countdown to draw, because there is no
 * single next refresh to count down *to*.
 *
 * So: one interval, one moment, one countdown, and everything on the page moves together.
 * The plugins are on it too — they are handed `subscribe` through the host object, which
 * is what makes a plugin's own tables refresh on the same beat as the host's rail without
 * the bundle knowing anything about how the beat is produced.
 *
 * # Why a subscription and an invalidation
 *
 * Two kinds of reader. The host's own screens are TanStack queries and are refreshed by
 * invalidating them; a plugin keeps its documents in its own state and has to be *told*.
 * Both happen on the same tick, in that order, so they cannot drift apart.
 */

/** The intervals on offer, in seconds. `0` is off. */
export const REFRESH_INTERVALS = [0, 10, 30, 60] as const;

export type RefreshInterval = (typeof REFRESH_INTERVALS)[number];

const DEFAULT_INTERVAL: RefreshInterval = 30;

const STORAGE_KEY = "steel.refresh.interval";

/**
 * Queries the clock leaves alone.
 *
 * A deny-list rather than a list of things to refresh, so a query added for some new part
 * of a race is followed by default — the failure of forgetting is then a slightly chatty
 * page, not a table that silently never updates.
 *
 * What is on it is everything that is not the race: who is signed in, what versions exist,
 * which bundles are installed, the serial devices this machine can see. `me` especially —
 * the server records the caller's profile on every call to it (`http.rs`), so putting it
 * on a thirty-second timer would be a write per user per thirty seconds for a name that
 * changes once a year.
 */
const NEVER_REFRESHED = [
  "me",
  "users",
  "version",
  "app-downloads",
  "plugin-catalog",
  "plugins",
  "event-schemas",
  "station-devices",
  "peers",
  // A slip's layout keeps its own five-minute check and a button (`api/printTemplates`).
  "print-template",
  "print-templates",
  // **Who is looking, not what is happening**: the person's own details, picture, settings and
  // printing, and their organisation's. Each changes when they change it, which invalidates
  // it then; on the clock they were twelve of the twenty-one requests an idle race page made
  // a minute.
  "my-details",
  "my-avatar",
  "preferences",
  "printing",
  "org-profile",
];

interface RefreshClock {
  /** The chosen interval in seconds; `0` when refreshing is off. */
  intervalSeconds: RefreshInterval;
  /** Changes it, and remembers the choice on this device. */
  setIntervalSeconds: (seconds: RefreshInterval) => void;
  /** When the next refresh is due, epoch ms — `null` when off or paused. */
  nextAt: number | null;
  /** Refreshes immediately and restarts the countdown. */
  refreshNow: () => void;
  /** Called on every refresh. Returns the unsubscribe. */
  subscribe: (onRefresh: () => void) => () => void;
  /** Whether the countdown is held because nobody is looking at the page. */
  paused: boolean;
}

const RefreshContext = React.createContext<RefreshClock | null>(null);

function storedInterval(): RefreshInterval {
  if (typeof window === "undefined") return DEFAULT_INTERVAL;
  const raw = window.localStorage.getItem(STORAGE_KEY);
  // The null check is not defensive padding. `Number(null)` is **0**, and 0 is a
  // perfectly valid interval here — it is "off" — so parsing first turned "nobody has
  // chosen yet" into "this person turned refreshing off", and every screen came up
  // static with the picker saying Off. Nothing else would have gone wrong; it would just
  // never have refreshed.
  if (raw === null) return DEFAULT_INTERVAL;
  const parsed = Number(raw);
  return (REFRESH_INTERVALS as readonly number[]).includes(parsed)
    ? (parsed as RefreshInterval)
    : DEFAULT_INTERVAL;
}

export function RefreshProvider({ children }: { children: React.ReactNode }) {
  const queryClient = useQueryClient();
  // Not read from storage during the first render: the prerendered document is one file
  // shared by every route and cannot depend on this device's choice (`useHydrated`). A choice
  // made here wins from then on.
  const hydrated = useHydrated();
  const stored = React.useMemo(() => (hydrated ? storedInterval() : DEFAULT_INTERVAL), [hydrated]);
  const [chosen, setChosen] = React.useState<RefreshInterval | null>(null);
  const intervalSeconds = chosen ?? stored;
  // Nobody is looking, so nothing is refreshed: a phone in a pocket at a venue is on the
  // organiser's wifi and the machine it would be polling is the one running the race.
  const paused = React.useSyncExternalStore(subscribeVisibility, () => document.hidden, () => false);
  // The next refresh: a full interval from when the interval was set or the page came back,
  // then moved on by the timer below each time it fires.
  const now = useNow(1000);
  const [nextAt, setNextAt] = useStateFrom<number | null>(
    intervalSeconds === 0 || paused ? null : now + intervalSeconds * 1000,
    `${intervalSeconds}|${paused}`,
  );
  const listeners = React.useRef(new Set<() => void>());

  const setIntervalSeconds = React.useCallback((seconds: RefreshInterval) => {
    setChosen(seconds);
    if (typeof window !== "undefined") window.localStorage.setItem(STORAGE_KEY, String(seconds));
  }, []);

  const refresh = React.useCallback(() => {
    void queryClient.invalidateQueries({
      predicate: (query) => {
        const head = query.queryKey[0];
        // An open event's own data is its sync's to refresh — one request on the listener
        // below, rather than every query of it at once (`api/eventSync`).
        if (syncedQuery(query.queryKey, EVENT_DATA)) return false;
        // The list of the person's organisations, as the bar names them: the same kind of
        // thing. An organisation's own page (`["orgs", id]`) still follows the clock.
        if (head === "orgs" && query.queryKey.length === 1) return false;
        return typeof head === "string" ? !NEVER_REFRESHED.includes(head) : true;
      },
    });
    // After the invalidation, so a plugin reloading its own documents and the host
    // reloading the counts beside them are one moment rather than two.
    for (const listener of listeners.current) listener();
  }, [queryClient]);

  // The timer itself. Re-armed whenever the interval changes or the page comes back, so
  // returning to a tab refreshes at once and then counts a full interval down from there
  // — not from whatever was left when it was hidden, which would fire immediately twice.
  React.useEffect(() => {
    if (intervalSeconds === 0 || paused) return;
    const period = intervalSeconds * 1000;
    const timer = window.setInterval(() => {
      refresh();
      setNextAt(Date.now() + period);
    }, period);
    return () => window.clearInterval(timer);
  }, [intervalSeconds, paused, refresh, setNextAt]);

  // Coming back to a tab that was hidden: what is on screen is as old as the time away,
  // so it is refreshed once on return rather than after another full interval.
  const wasPaused = React.useRef(paused);
  React.useEffect(() => {
    if (wasPaused.current && !paused) refresh();
    wasPaused.current = paused;
  }, [paused, refresh]);

  const refreshNow = React.useCallback(() => {
    refresh();
    setNextAt(intervalSeconds === 0 ? null : Date.now() + intervalSeconds * 1000);
  }, [refresh, intervalSeconds, setNextAt]);

  const subscribe = React.useCallback((onRefresh: () => void) => {
    listeners.current.add(onRefresh);
    return () => {
      listeners.current.delete(onRefresh);
    };
  }, []);

  const clock = React.useMemo<RefreshClock>(
    () => ({ intervalSeconds, setIntervalSeconds, nextAt, refreshNow, subscribe, paused }),
    [intervalSeconds, setIntervalSeconds, nextAt, refreshNow, subscribe, paused],
  );

  return <RefreshContext.Provider value={clock}>{children}</RefreshContext.Provider>;
}

/**
 * The shared clock.
 *
 * Returns a clock that does nothing outside a provider rather than throwing: this is
 * reached through the plugin host object, and a bundle that asks for it on a page that
 * has no provider should render without its countdown, not fail to render.
 */
export function useRefreshClock(): RefreshClock {
  const clock = React.useContext(RefreshContext);
  return clock ?? IDLE;
}

const IDLE: RefreshClock = {
  intervalSeconds: 0,
  setIntervalSeconds: () => {},
  nextAt: null,
  refreshNow: () => {},
  subscribe: () => () => {},
  paused: false,
};

/**
 * Runs `reload` on every refresh.
 *
 * For anything holding its own state instead of a query — which is every plugin, and the
 * host's own panels that call a plugin function rather than fetching a document.
 */
export function useOnRefresh(
  reload: () => void,
  /**
   * The event this reads from. While its sync runs (`api/eventSync`) the reload follows the
   * data instead of the clock: on a tick when nothing moved, nothing is asked.
   */
  eventHandle?: string,
  /**
   * Whether `reload` reads the event's copy (a format function, worked out in the page) rather
   * than the server: then it follows a change only this page has made too, at once.
   */
  fromCopy = false,
) {
  const { subscribe } = useRefreshClock();
  const latest = useLatest(reload);
  React.useEffect(
    () =>
      subscribe(() => {
        if (!eventHandle || !isSynced(eventHandle)) latest.current();
      }),
    [subscribe, eventHandle, latest],
  );
  // **Told, rather than asking** (`api/raceLive`): where the page keeps no copy of the event —
  // the public results page — a change pushed on the race's stream reloads at once. Where it
  // does, the copy's own sync follows the stream (`EventSync`) and the change arrives below.
  // Only where somebody chose it: a results page follows the clock unless an organiser
  // switched live on for it (`LiveKind`), so a crowd of spectators holds no connections.
  useRaceChanges(
    eventHandle ?? "",
    () => {
      if (eventHandle && !isSynced(eventHandle)) latest.current();
    },
    1000,
    "results",
  );
  React.useEffect(
    () =>
      eventHandle
        ? onEventDataChanged(eventHandle, (_moved, local) => {
            if (!local || fromCopy) latest.current();
          })
        : undefined,
    [eventHandle, fromCopy, latest],
  );
}

/**
 * Seconds until the next refresh, counted down once a second.
 *
 * Its own ticker rather than state on the clock, so a page with no countdown on it is not
 * re-rendering every second to keep a number nobody is showing.
 */
export function useCountdown(nextAt: number | null): number | null {
  const now = useNow(nextAt === null ? null : 1000);
  return nextAt === null ? null : Math.max(0, Math.ceil((nextAt - now) / 1000));
}

function subscribeVisibility(onChange: () => void): () => void {
  document.addEventListener("visibilitychange", onChange);
  return () => document.removeEventListener("visibilitychange", onChange);
}
