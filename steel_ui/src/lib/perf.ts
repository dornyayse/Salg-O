/**
 * How fast the interface is where people use it: page loads, screens becoming ready, API calls
 * as the browser waited for them, and the main thread blocking. Collected in memory and sent
 * about once a minute — and when the tab is hidden — to `POST /api/perf` or
 * `/api/events/{id}/perf`, where it joins the usage statistics. What each metric means, and
 * what is not measured, is in `docs/STATISTICS.md`.
 *
 * Only where `can.reportPerformance()`: the counters are the cloud's.
 */
import { eventOf } from "@/lib/eventPath";
import type { QueryClient } from "@tanstack/react-query";

/** Samples one metric keeps between two reports; the rest of a busy minute is dropped. */
const SAMPLES_PER_METRIC = 50;
/** Metrics one report carries — the server's own cap is the same. */
const METRICS_PER_REPORT = 60;
const REPORT_EVERY_MS = 60_000;
/** A screen still loading after this is not "slow", it is somebody's network gone. */
const SCREEN_GIVE_UP_MS = 30_000;

/** Pending samples, per event (`""` for a page about none), per metric. */
const pending = new Map<string, Map<string, number[]>>();
let started = false;
/** The first load is somebody waiting only if they were looking the whole time. */
let hiddenSinceStart = typeof document !== "undefined" && document.visibilityState === "hidden";

/** One timing, about the event the page is showing unless `event` says otherwise. */
export function measure(name: string, ms: number, event?: string): void {
  if (!started || !Number.isFinite(ms) || ms < 0) return;
  const key = event ?? eventOf(location.pathname);
  let metrics = pending.get(key);
  if (!metrics) pending.set(key, (metrics = new Map()));
  let samples = metrics.get(name);
  if (!samples) {
    if (metrics.size >= METRICS_PER_REPORT) return;
    metrics.set(name, (samples = []));
  }
  if (samples.length < SAMPLES_PER_METRIC) samples.push(Math.round(ms * 10) / 10);
}

/**
 * A path as a name: the event and anything that looks like an id become placeholders, so one
 * screen or one route is one metric however many races and runners pass through it.
 */
export function pathName(path: string): string {
  const event = eventOf(path);
  return (
    path
      .split(/[?#]/)[0]
      .replace(/\/events\/[^/]+/, (named) => (event ? "/events/{id}" : named))
      .split("/")
      .map((segment) => (/\d/.test(segment) && segment.length >= 6 ? "{id}" : segment))
      .join("/")
      // Whatever the server would refuse in a name, it never sees.
      .replace(/[^A-Za-z0-9_.:/{}$-]/g, "_")
      .slice(0, 90)
  );
}

/** An API call, timed from the request leaving to its answer arriving. */
export function measureRequest(method: string | undefined, url: string | undefined, ms: number, view?: string): void {
  if (!url) return;
  const path = url.replace(/^https?:\/\/[^/]+/, "");
  // The screen that asked, when the page named it (`X-Steel-View`): one route read for two
  // screens is two timings. A colon, as the server takes no `=` in a metric's name.
  const screen = view && /^[a-z0-9-]{1,32}$/.test(view) ? ` view:${view}` : "";
  measure(`api.${(method ?? "get").toUpperCase()} ${pathName(path)}${screen}`, ms, eventOf(path));
}

type Send = (path: string, body: string, leaving: boolean) => void;

function flush(send: Send, leaving: boolean) {
  for (const [event, metrics] of pending) {
    if (metrics.size === 0) continue;
    const body = JSON.stringify({ metrics: Object.fromEntries(metrics) });
    send(event ? `/api/events/${encodeURIComponent(event)}/perf` : "/api/perf", body, leaving);
  }
  pending.clear();
}

/** Whatever the browser can say about one entry type, quietly nothing where it cannot. */
function observe(type: string, handle: (entries: PerformanceEntry[]) => void, extra: object = {}) {
  try {
    new PerformanceObserver((list) => handle(list.getEntries())).observe({ type, buffered: true, ...extra });
  } catch {
    // An entry type this browser does not know: Safari has no long tasks, Firefox no LCP.
  }
}

/** The first load: from the browser asking for the page to it being drawn. */
function measureTheLoad() {
  const [nav] = performance.getEntriesByType("navigation") as PerformanceNavigationTiming[];
  if (nav) {
    const after = () => {
      measure("load.ttfb", nav.responseStart);
      measure("load.dom_ready", nav.domContentLoadedEventEnd);
      if (nav.loadEventEnd > 0) measure("load.complete", nav.loadEventEnd);
    };
    if (document.readyState === "complete") setTimeout(after, 0);
    else addEventListener("load", () => setTimeout(after, 0), { once: true });
  }
  observe("paint", (entries) => {
    for (const entry of entries) if (entry.name === "first-contentful-paint") measure("load.fcp", entry.startTime);
  });
  // The largest paint keeps moving until somebody touches the page; the last one before then is it.
  let largest = 0;
  observe("largest-contentful-paint", (entries) => {
    largest = entries[entries.length - 1]?.startTime ?? largest;
  });
  let lcpDone = false;
  const lcpFinal = () => {
    if (lcpDone || largest === 0) return;
    lcpDone = true;
    measure("load.lcp", largest);
  };
  for (const type of ["keydown", "pointerdown"]) addEventListener(type, lcpFinal, { once: true, capture: true });
  document.addEventListener("visibilitychange", lcpFinal, { once: true });
  setTimeout(lcpFinal, 15_000);
}

/** The main thread busy for more than 50 ms, and how long a tap or key took to be answered. */
function measureTheThread() {
  observe("longtask", (entries) => {
    for (const entry of entries) measure("thread.long_task", entry.duration);
  });
  observe(
    "event",
    (entries) => {
      for (const entry of entries as (PerformanceEntry & { interactionId?: number })[]) {
        if (entry.interactionId) measure("thread.interaction", entry.duration);
      }
    },
    { durationThreshold: 40 },
  );
}

/** Requests in flight, and when the network last went quiet — what "the data is in" means. */
let inFlight = 0;
let lastAnswer = 0;
export function requestStarted(): void {
  inFlight += 1;
}
export function requestEnded(): void {
  inFlight = Math.max(0, inFlight - 1);
  lastAnswer = performance.now();
}

/** Quiet for this long, and the screen has everything it asked for. */
const QUIET_MS = 500;

interface Router {
  state: { status: string };
  subscribe(event: "onBeforeNavigate" | "onResolved", fn: (e: { toLocation: { pathname: string } }) => void): () => void;
}

/**
 * A screen is ready when its route has resolved, no query is still waiting for its first
 * answer, and no request has been in flight for [`QUIET_MS`] — timed to the last answer.
 * Network quiet rather than "nothing fetching", because screens poll: a refresh of data
 * already on screen is not waiting, and some screens load outside the query cache. The
 * first is `screen.load` (bundle, sign-in and data, from the browser's start), every later one
 * `screen.nav` (from the click). Hidden at any point, and it is not measured: a tab opened in
 * the background is not somebody waiting.
 */
function measureTheScreens(router: Router, queryClient: QueryClient) {
  let navStart: number | null = null;
  let cancel: (() => void) | null = null;

  const waiting = () =>
    queryClient
      .getQueryCache()
      .findAll()
      .some((q) => q.state.status === "pending" && q.state.fetchStatus === "fetching");

  function track(kind: "load" | "nav", pathname: string, from: number) {
    cancel?.();
    const name = `screen.${kind}:${pathName(pathname)}`;
    const event = eventOf(pathname);
    let spoilt = kind === "load" && hiddenSinceStart;
    const resolvedAt = performance.now();
    const onHide = () => {
      if (document.hidden) spoilt = true;
    };
    document.addEventListener("visibilitychange", onHide);
    const timer = setInterval(() => {
      const now = performance.now();
      if (now - resolvedAt > SCREEN_GIVE_UP_MS) return finish(false);
      if (router.state.status !== "idle" || document.readyState !== "complete") return;
      if (inFlight > 0 || waiting() || now - Math.max(lastAnswer, resolvedAt) < QUIET_MS) return;
      finish(true);
    }, 100);
    function finish(record: boolean) {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", onHide);
      cancel = null;
      if (record && !spoilt) measure(name, Math.max(lastAnswer, resolvedAt) - from, event);
    }
    // Another navigation first: this screen was never finished, and is not measured.
    cancel = () => finish(false);
  }

  // The page the browser opened. Hydration resolves no navigation, so it is tracked from here.
  track("load", location.pathname, 0);
  router.subscribe("onBeforeNavigate", () => {
    navStart = performance.now();
  });
  router.subscribe("onResolved", ({ toLocation }) => {
    if (navStart === null) return;
    track("nav", toLocation.pathname, navStart);
    navStart = null;
  });
}

/** Starts collecting, once per page. `send` delivers one report; `leaving` means the tab is going. */
export function startPerfReporting(router: Router, queryClient: QueryClient, send: Send): void {
  if (started || typeof window === "undefined" || typeof PerformanceObserver === "undefined") return;
  started = true;
  measureTheLoad();
  measureTheThread();
  measureTheScreens(router, queryClient);
  setInterval(() => flush(send, false), REPORT_EVERY_MS);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "hidden") return;
    hiddenSinceStart = true;
    flush(send, true);
  });
}
