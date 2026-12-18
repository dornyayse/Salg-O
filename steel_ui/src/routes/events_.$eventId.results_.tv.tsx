import { useLatest } from "@/lib/useLatest";
import { useStateFrom } from "@/lib/useStateFrom";
import { useNow } from "@/lib/now";
import { createFileRoute, Link, useNavigate, useParams } from "@tanstack/react-router";
import {
  LockIcon,
  LockOpenIcon,
  LogOutIcon,
  MaximizeIcon,
  MinimizeIcon,
  MinusIcon,
  MoonIcon,
  PauseIcon,
  PlayIcon,
  PlusIcon,
  RotateCcwIcon,
  SettingsIcon,
  SunIcon,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useRaceChanges, useRaceLive } from "@/api/raceLive";
import { usePublicEvent } from "@/api/publicEvents";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { nativeFormat } from "@/formats";
import { createPluginDataApi } from "@/formats/api";
import { useFormatTranslators } from "@/formats/catalog";
import { asDuration } from "@/formats/duration";
import { behindOf, type PublicRowData, resultOf } from "@/formats/ResultsBoard";
import { statusWord } from "@/formats/statusWord";
import { type PublicTeam, teamsAsRows } from "@/formats/teamRows";
import { cn } from "@/lib/utils";
import { usePageTitle } from "@/lib/windowTitle";

/**
 * A race's results for **a television at the venue**: `/events/{event}/results/tv`.
 *
 * The public board is read on a phone, one class at a time. A screen on a wall is read from a
 * few metres by whoever walks past, and shows everything at once: the classes side by side in
 * vertical lanes — two unless the organisers say otherwise — with which class goes in which
 * lane theirs to choose. The choice is this screen's and nobody else's, so it is kept in the
 * browser driving the television (`localStorage`), per event.
 *
 * No site header or footer (`wantsTheShell` in `__root.tsx`): every pixel of a television is
 * results. The same data as the public board (`public_view`), asked again on a timer, since
 * nobody is going to press anything on it.
 */
export const Route = createFileRoute("/events_/$eventId/results_/tv")({
  head: () => ({ meta: [{ title: "Results · TV · steel" }] }),
  component: TvPage,
});

/** In place of the countdown while changes are pushed: there is nothing to wait for. */
function LiveMark() {
  const intl = useIntl();
  return (
    <span className="flex shrink-0 items-center gap-1.5 text-sm font-normal text-emerald-600">
      <span className="size-2 animate-pulse rounded-full bg-emerald-500" aria-hidden />
      {intl.formatMessage({ defaultMessage: "live", description: "Results TV: on each class's heading while results are pushed as they arrive" })}
    </span>
  );
}

/** How long a newly arrived result stays lit before it fades. */
const FLASH_MS = 8000;
/** How often the screen asks again: a finish reads a card every few seconds at its busiest. */
const REFRESH_MS = 20_000;
const MAX_LANES = 6;

interface TvSettings {
  lanes: number;
  /** Class id → lane index. A class not here goes where the default puts it. */
  laneOf: Record<string, number>;
  /** How fast the lanes scroll, in pixels a second. */
  speed: number;
  /** What each lane is called, shown over it in the bar; empty is no name. */
  laneNames: string[];
  /** A line under the race's name — the day, a sponsor; empty is none. */
  subtitle: string;
  /** How often the screen asks again, in seconds, whatever the live stream says. */
  refresh: number;
  /** The television's own light or dark, apart from the application's; absent follows it. */
  theme?: "light" | "dark";
  /**
   * Space kept clear at each edge, in pixels: a television crops its picture by a margin of
   * its own (overscan), and what falls there is simply not seen.
   */
  padding: { top: number; right: number; bottom: number; left: number };
  /** Whether the four move together. */
  paddingLinked: boolean;
}

/** The most a side may be kept clear by, in pixels. */
const MAX_PADDING = 160;
const NO_PADDING = { top: 0, right: 0, bottom: 0, left: 0 };

/** The intervals the refresh setting offers, in seconds. */
const REFRESH_CHOICES = [5, 10, 20, 30, 60, 120, 300];

/** The ten speeds the controls step through, in pixels a second, slowest first. */
const SPEEDS = [8, 12, 18, 25, 35, 45, 60, 80, 105, 140];
const DEFAULT_SPEED = SPEEDS[4];
/** How long a lane rests at its foot before starting again, and at its head before moving. */
const HOLD_AT_END_MS = 4000;
const HOLD_AT_TOP_MS = 3000;
/** How long the controls stay after the mouse last moved. */
const CONTROLS_LINGER_MS = 3000;

const settingsKey = (eventId: string) => `steel.resultsTv.${eventId}`;

function readSettings(eventId: string): TvSettings {
  try {
    const held = JSON.parse(localStorage.getItem(settingsKey(eventId)) ?? "null") as TvSettings | null;
    if (held && typeof held.lanes === "number") {
      return {
        lanes: Math.min(MAX_LANES, Math.max(1, held.lanes)),
        laneOf: held.laneOf ?? {},
        laneNames: Array.isArray(held.laneNames) ? held.laneNames.map(String) : [],
        subtitle: typeof held.subtitle === "string" ? held.subtitle : "",
        refresh: REFRESH_CHOICES.includes(held.refresh) ? held.refresh : REFRESH_MS / 1000,
        padding: (() => {
          const side = (v: unknown) => Math.min(MAX_PADDING, Math.max(0, Number(v) || 0));
          const p = held.padding ?? NO_PADDING;
          return { top: side(p.top), right: side(p.right), bottom: side(p.bottom), left: side(p.left) };
        })(),
        paddingLinked: held.paddingLinked !== false,
        theme: held.theme === "light" || held.theme === "dark" ? held.theme : undefined,
        speed: SPEEDS.includes(held.speed) ? held.speed : DEFAULT_SPEED,
      };
    }
  } catch {
    // A private window, or storage refused: the defaults, every time.
  }
  return {
    lanes: 2,
    laneOf: {},
    speed: DEFAULT_SPEED,
    laneNames: [],
    subtitle: "",
    refresh: REFRESH_MS / 1000,
    padding: NO_PADDING,
    paddingLinked: true,
  };
}

/**
 * **The lanes scroll themselves**: a lane longer than the screen moves up at the chosen speed,
 * rests at its foot, goes back to its head, rests, and goes again — each lane on its own, since
 * a lane of three short classes has nothing to scroll. A position is kept as a float of its own
 * because a browser rounds `scrollTop` and a slow speed would never leave the first pixel.
 */
function useAutoScroll(lanes: React.RefObject<(HTMLElement | null)[]>, speed: number, running: boolean, restart: number) {
  // Read live by the loop, so a new speed or a pause changes how the lanes move rather than
  // starting them again from the top. Only `restart` does that.
  const speedNow = useLatest(speed);
  const runningNow = useLatest(running);

  useEffect(() => {
    const state = new Map<HTMLElement, { at: number; holdUntil: number }>();
    const now0 = performance.now();
    for (const lane of lanes.current ?? []) {
      if (!lane) continue;
      scrollLane(lane, 0);
      state.set(lane, { at: 0, holdUntil: now0 + HOLD_AT_TOP_MS });
    }
    let last = now0;
    let frame = requestAnimationFrame(function step(now) {
      const dt = (now - last) / 1000;
      last = now;
      for (const lane of lanes.current ?? []) {
        if (!lane) continue;
        const held = state.get(lane) ?? { at: lane.scrollTop, holdUntil: 0 };
        state.set(lane, held);
        // Paused: everything stands where it is, a rest at the top or foot included.
        if (!runningNow.current) {
          held.holdUntil += dt * 1000;
          continue;
        }
        const room = lane.scrollHeight - lane.clientHeight;
        if (room <= 1 || now < held.holdUntil) continue;
        if (held.at >= room) {
          held.at = 0;
          scrollLane(lane, 0);
          held.holdUntil = now + HOLD_AT_TOP_MS;
          continue;
        }
        held.at = Math.min(room, held.at + speedNow.current * dt);
        scrollLane(lane, held.at);
        if (held.at >= room) held.holdUntil = now + HOLD_AT_END_MS;
      }
      frame = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(frame);
  }, [lanes, restart, runningNow, speedNow]);
}

/**
 * Seconds until the screen asks again, ticking — on every class's heading, so whoever is
 * waiting for their own result knows how long. Its own clock, so the second ticking over
 * redraws a number and not the whole screen.
 */
function RefreshIn({ at }: { at: number }) {
  const intl = useIntl();
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  const seconds = Math.max(0, Math.ceil((at - now) / 1000));
  return (
    <span className="shrink-0 text-sm font-normal tabular-nums text-muted-foreground">
      {intl.formatMessage(
        { defaultMessage: "refresh in {seconds} s", description: "Results TV: on each class's heading, seconds until the results are asked for again" },
        { seconds },
      )}
    </span>
  );
}

/** Whether the pointer moved lately: the controls show, and the cursor with them. */
function useRecentlyMoved(): boolean {
  const [moved, setMoved] = useState(true);
  useEffect(() => {
    let timer = window.setTimeout(() => setMoved(false), CONTROLS_LINGER_MS);
    const wake = () => {
      setMoved(true);
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setMoved(false), CONTROLS_LINGER_MS);
    };
    window.addEventListener("pointermove", wake);
    window.addEventListener("pointerdown", wake);
    window.addEventListener("keydown", wake);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("pointermove", wake);
      window.removeEventListener("pointerdown", wake);
      window.removeEventListener("keydown", wake);
    };
  }, []);
  return moved;
}

function writeSettings(eventId: string, settings: TvSettings) {
  try {
    localStorage.setItem(settingsKey(eventId), JSON.stringify(settings));
  } catch {
    // As above: the screen still works, it just forgets.
  }
}

interface PublicView {
  classes?: { id?: string; name?: string }[];
  rows?: PublicRowData[];
  teams?: PublicTeam[];
  team_form?: string;
  /** The round's day, which start times are seconds into. */
  stage_date?: string;
}

/** A difference from the leader, signed: `+3:12`, or `-0:40` for somebody still under it. */
function signed(seconds: number): string {
  return `${seconds < 0 ? "-" : "+"}${asDuration(Math.abs(seconds))}`;
}

function TvPage() {
  return (
    <div className="min-h-dvh bg-background text-foreground">
      <Boundary fallback={<DelayedFallback className="py-16" />}>
        <Tv />
      </Boundary>
    </div>
  );
}

function Tv() {
  const { eventId } = useParams({ from: "/events_/$eventId/results_/tv" });
  const navigate = useNavigate();
  const intl = useIntl();
  const { data: event } = usePublicEvent(eventId);
  const formatId = event.schema?.plugin_id ?? "";
  const stage = nativeFormat(formatId)?.tvResults;
  const t = useFormatTranslators();
  usePageTitle([event.name, "TV"]);

  const api = useMemo(
    () => (formatId ? createPluginDataApi(event.id, formatId, "online", undefined, () => {}) : null),
    [event.id, formatId],
  );
  const [view, setView] = useState<PublicView | null>(null);
  // The last answer stays up when one is lost (`null`): a blank television because one request
  // lost is worse than one twenty seconds old.
  const fetchView = useCallback(
    (): Promise<PublicView | null> =>
      api && stage ? api.call<PublicView>("public_view", { stage }).catch(() => null) : Promise.resolve(null),
    [api, stage],
  );
  const load = async () => {
    const answer = await fetchView();
    if (answer) setView(teamsAsRows(answer));
  };
  /**
   * **A result that has just arrived flashes green**, so the screen says "something changed"
   * to whoever glances at it: compared with the answer before, every runner newly finished is
   * marked with when, and their row is lit for a few seconds and fades. Not on the first load —
   * a screen switched on is not a screen where everything just happened.
   */
  const finishedBefore = useRef<Set<string> | null>(null);
  const [arrived, setArrived] = useState<Map<string, number>>(new Map());
  useEffect(() => {
    const done = new Set(
      (view?.rows ?? []).filter((r) => r.status !== "RUNNING" && r.competitor_id).map((r) => String(r.competitor_id)),
    );
    if (!view) return;
    const before = finishedBefore.current;
    finishedBefore.current = done;
    if (!before) return;
    const fresh = [...done].filter((id) => !before.has(id));
    if (fresh.length === 0) return;
    const at = Date.now();
    setArrived((held) => {
      const next = new Map([...held].filter(([, t]) => at - t < FLASH_MS * 2));
      for (const id of fresh) next.set(id, at);
      return next;
    });
  }, [view]);
  // The clock the running times are read off, ticking once a second.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);

  // By the event's id, not the address it was opened by: the slug and the short link are one race.
  const [settings, setSettingsState] = useState(() => readSettings(event.id));
  const setSettings = (next: TvSettings) => {
    setSettingsState(next);
    writeSettings(event.id, next);
  };
  // When the next ask is due, for the countdown on each class's heading.
  //
  // **Told, rather than asking**: while the race's live stream is connected
  // (`steel_event::live`), a change is pushed the moment it is written and the screen asks
  // straight away — bursts merged into one ask a second at most — with a slow timer behind it
  // for safety. Without the stream it asks on the old timer, and says when.
  useRaceChanges(event.id, load);
  const live = useRaceLive(event.id);
  // The organisers' interval, always: the stream makes a change arrive at once, and the timer
  // is what they chose to trust beside it.
  const every = settings.refresh * 1000;
  // The next ask: a full interval from when this interval or stage began, then moved on by the
  // timer each time it fires.
  const clock = useNow(1000);
  const [nextAt, setNextAt] = useStateFrom(clock + every, `${every}|${stage}`);
  useEffect(() => {
    let current = true;
    const ask = () => void fetchView().then((answer) => current && answer && setView(teamsAsRows(answer)));
    ask();
    const timer = window.setInterval(() => {
      ask();
      setNextAt(Date.now() + every);
    }, every);
    return () => {
      current = false;
      window.clearInterval(timer);
    };
  }, [fetchView, every, setNextAt]);
  const [configuring, setConfiguring] = useState(false);
  /**
   * **The television's own light or dark.** Applied to the page while it is open and put back
   * as it was on leaving, never written to the application's choice: a hall's screen wants
   * dark and the laptop it is driven from may not. Unset, it follows the application.
   */
  const [appDark] = useState(() => typeof document !== "undefined" && document.documentElement.classList.contains("dark"));
  const tvDark = settings.theme ? settings.theme === "dark" : appDark;
  useEffect(() => {
    document.documentElement.classList.toggle("dark", tvDark);
  }, [tvDark]);
  useEffect(
    () => () => {
      document.documentElement.classList.toggle("dark", appDark);
    },
    [appDark],
  );
  const laneRefs = useRef<(HTMLElement | null)[]>([]);
  const [running, setRunning] = useState(true);
  const [restart, setRestart] = useState(0);
  useAutoScroll(laneRefs, settings.speed, running, restart);
  const moved = useRecentlyMoved();
  const [fullscreen, setFullscreen] = useState(() => typeof document !== "undefined" && !!document.fullscreenElement);
  useEffect(() => {
    const changed = () => setFullscreen(!!document.fullscreenElement);
    document.addEventListener("fullscreenchange", changed);
    return () => document.removeEventListener("fullscreenchange", changed);
  }, []);
  const toggleFullscreen = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    else void document.documentElement.requestFullscreen?.().catch(() => {});
  };
  const speedIndex = Math.max(0, SPEEDS.indexOf(settings.speed));
  const setSpeed = (index: number) =>
    setSettings({ ...settings, speed: SPEEDS[Math.min(SPEEDS.length - 1, Math.max(0, index))] });

  const classes = (view?.classes ?? []).filter((c) => c.id);
  /**
   * Which lane each class is in: the organisers' choice, and for a class they have not placed,
   * the default — the classes in order, cut into as many runs as there are lanes, each about
   * as long as the others by the number of runners in it.
   */
  const lanes = useMemo(() => {
    const rows = view?.rows ?? [];
    const size = (id: string) => rows.filter((r) => `${r.class_id}` === id).length + 2;
    const total = classes.reduce((sum, c) => sum + size(String(c.id)), 0);
    const out: { id: string; name: string }[][] = Array.from({ length: settings.lanes }, () => []);
    let filled = 0;
    for (const c of classes) {
      const id = String(c.id);
      const chosen = settings.laneOf[id];
      const lane =
        typeof chosen === "number" && chosen < settings.lanes
          ? chosen
          : Math.min(settings.lanes - 1, Math.floor((filled / Math.max(1, total)) * settings.lanes));
      filled += size(id);
      out[lane].push({ id, name: c.name ?? id });
    }
    return out;
  }, [classes, view?.rows, settings]);

  if (!stage) {
    return (
      <p className="p-8 text-lg text-muted-foreground">
        <FormattedMessage
          defaultMessage="This race's format has no television view."
          description="On the results TV page, for a format that does not offer one"
        />
      </p>
    );
  }

  /**
   * A class's rows: everybody with a result in the board's order, then **everybody out on the
   * course** — started by their start time and not read yet — longest out first, with how long
   * they have been running. Nobody still to start, and no free starter not read yet: neither
   * has a running time to show.
   */
  const dayStart = (() => {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(view?.stage_date ?? "");
    return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime() : null;
  })();
  const nowInRound = dayStart === null ? null : Math.floor((now - dayStart) / 1000);
  const outFor = (row: PublicRowData) =>
    row.status === "RUNNING" && row.start_time != null && nowInRound !== null && nowInRound >= row.start_time
      ? nowInRound - row.start_time
      : null;
  const rowsOf = (classId: string) => {
    const mine = (view?.rows ?? []).filter((r) => `${r.class_id}` === classId);
    const done = mine.filter((r) => r.status !== "RUNNING");
    const out = mine
      .filter((r) => outFor(r) !== null)
      .sort((a, b) => (outFor(b) ?? 0) - (outFor(a) ?? 0));
    // Still to go: by their start time, and the free starters — who go when they are ready
    // and have no time to show — after them. Before a race the whole screen is this list.
    const waiting = mine
      .filter((r) => r.status === "RUNNING" && r.start_time != null && outFor(r) === null)
      .sort((a, b) => (a.start_time ?? 0) - (b.start_time ?? 0));
    const free = mine.filter((r) => r.status === "RUNNING" && r.start_time == null && r.free_start);
    const ok = done.filter((r) => r.status === "OK" && r.time_seconds != null).map((r) => r.time_seconds as number);
    return { rows: [...done, ...out, ...waiting, ...free], leader: ok.length ? Math.min(...ok) : null };
  };
  /** A start time, `10:42`, for somebody still to go. */
  const startClock = (seconds: number) =>
    `${String(Math.floor(seconds / 3600) % 24).padStart(2, "0")}:${String(Math.floor(seconds / 60) % 60).padStart(2, "0")}`;
  /** How long until a start, while it is within a day: `in 4:20`, `in 1:04:20`. */
  const startsIn = (row: PublicRowData): string => {
    if (row.start_time == null || nowInRound === null) return "";
    const left = row.start_time - nowInRound;
    if (left <= 0 || left >= 86_400) return "";
    const h = Math.floor(left / 3600);
    const m = Math.floor(left / 60) % 60;
    const sec = String(left % 60).padStart(2, "0");
    const time = h > 0 ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
    return t(formatId, "in {time}", { time });
  };

  return (
    <div
      className={cn("relative flex h-dvh flex-col", !moved && !configuring && "cursor-none")}
      style={{
        padding: `${settings.padding.top}px ${settings.padding.right}px ${settings.padding.bottom}px ${settings.padding.left}px`,
      }}
    >
      {/* One row: each lane's name at the head of its lane, on the same grid as the lanes so a
          name stands over what it names, and the race's name in the middle of the screen
          over them. A lane's name is centred over its lane, which leaves the middle of the screen —
          between two lanes — to the title. */}
      <header className="relative border-b px-4 py-3">
        <div className={cn("grid items-center gap-4", settings.subtitle.trim() ? "min-h-12" : "min-h-8")} style={{ gridTemplateColumns: `repeat(${settings.lanes}, minmax(0, 1fr))` }}>
          {Array.from({ length: settings.lanes }, (_, i) => {
            // The middle lane of an odd number sits under the title, so its name goes to its edge.
            const underTitle = settings.lanes % 2 === 1 && i === (settings.lanes - 1) / 2;
            return (
              <div
                key={i}
                className={cn(
                  "truncate text-xl font-medium text-muted-foreground",
                  underTitle ? "pl-3 text-left" : "text-center",
                )}
              >
                {settings.laneNames[i]?.trim() ?? ""}
              </div>
            );
          })}
        </div>
        {/* The name, and under it the organisers' line where there is one — the name a size
            smaller then, so the two fit the bar. Each one line, cut rather than wrapped. */}
        {/* Kept to the middle third, between the names centred over two lanes, and cut there. */}
        <div className="pointer-events-none absolute inset-x-0 top-1/2 grid -translate-y-1/2 px-[32%] text-center">
          <h1
            className={cn(
              "truncate font-semibold tracking-tight whitespace-nowrap",
              settings.subtitle.trim() ? "text-xl leading-tight" : "text-2xl",
            )}
          >
            {event.name}
          </h1>
          {settings.subtitle.trim() ? (
            <p className="truncate text-base leading-tight whitespace-nowrap text-muted-foreground">
              {settings.subtitle.trim()}
            </p>
          ) : null}
        </div>
      </header>

      <div
        className="grid min-h-0 flex-1 gap-4 p-4"
        style={{ gridTemplateColumns: `repeat(${settings.lanes}, minmax(0, 1fr))` }}
      >
        {lanes.map((lane, i) => (
          <section
            key={i}
            ref={(el) => {
              laneRefs.current[i] = el;
            }}
            className="flex min-h-0 flex-col gap-4 overflow-hidden"
          >
            {lane.map((c) => (
              <div key={c.id} className="rounded-lg border">
                <h2 className="flex items-baseline justify-between gap-2 border-b bg-muted/50 px-3 py-1.5 text-xl font-semibold">
                  <span className="truncate">{c.name}</span>
                  {live ? <LiveMark /> : <RefreshIn at={nextAt} />}
                </h2>
                <table className="w-full text-lg">
                  <tbody>
                    {(() => {
                      const { rows, leader } = rowsOf(c.id);
                      return rows.map((row, n) => {
                        const running = outFor(row);
                        const out = running !== null;
                        // Still to go: their start time where a result will be, lighter.
                        const toGo = !out && row.status === "RUNNING";
                        const lit = now - (arrived.get(String(row.competitor_id ?? "")) ?? 0) < FLASH_MS;
                        return (
                          <tr
                            key={row.competitor_id ?? n}
                            className={cn(
                              "border-b transition-colors duration-[2000ms] last:border-b-0",
                              out && "text-foreground/75",
                              toGo && "text-muted-foreground",
                              lit && "bg-emerald-500/30 duration-200",
                            )}
                          >
                            <td className="w-10 py-1 pr-2 text-right tabular-nums">
                              {out ? (
                                // Still out: a dot breathing where a place will be.
                                <span
                                  className="inline-block size-2.5 animate-pulse rounded-full bg-emerald-500"
                                  title={intl.formatMessage({ defaultMessage: "Still out on the course", description: "Results TV: the mark on somebody running now" })}
                                />
                              ) : (
                                (row.place ?? (row.status === "OOC" ? t(formatId, "OOC") : ""))
                              )}
                            </td>
                            <td className="py-1 pr-2">
                              <span className="font-medium">{row.name}</span>
                              {row.club ? <span className="ml-2 text-base text-muted-foreground">{row.club}</span> : null}
                            </td>
                            <td
                              className={cn("py-1 pr-2 text-right whitespace-nowrap tabular-nums", out && "italic", toGo && "font-light")}
                              title={toGo && row.start_time != null ? t(formatId, "Start time") : undefined}
                            >
                              {toGo
                                ? row.start_time != null
                                  ? startClock(row.start_time)
                                  : t(formatId, "Free start")
                                : out
                                ? asDuration(running)
                                : row.status && row.status !== "OK" && row.status !== "OOC"
                                  ? statusWord(row.status, (m) => t(formatId, m))
                                  : resultOf(row)}
                            </td>
                            <td
                              className={cn(
                                "w-24 py-1 pr-3 text-right text-base whitespace-nowrap tabular-nums text-muted-foreground",
                                out && "italic",
                              )}
                            >
                              {toGo ? (
                                <span className="text-emerald-600/70">{startsIn(row)}</span>
                              ) : out
                                ? leader !== null
                                  ? signed(running - leader)
                                  : ""
                                : row.status === "OK"
                                  ? behindOf(row)
                                  : ""}
                            </td>
                          </tr>
                        );
                      });
                    })()}
                  </tbody>
                </table>
              </div>
            ))}
          </section>
        ))}
      </div>

      {/* The controls, floating over the foot of the screen and gone a few seconds after the
          mouse stops: a television's audience is not going to use them, and they are not
          what it came to read. */}
      <div
        className={cn(
          "absolute left-1/2 flex -translate-x-1/2 items-center gap-1 rounded-full border bg-background/90 p-1 shadow-lg backdrop-blur transition-opacity duration-500",
          moved || configuring ? "opacity-100" : "pointer-events-none opacity-0",
        )}
        // Inside the edge the television keeps, or it floats where nobody can see it.
        style={{ bottom: 16 + settings.padding.bottom }}
      >
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          disabled={speedIndex === 0}
          aria-label={intl.formatMessage({ defaultMessage: "Slower", description: "Results TV: scroll the lanes slower" })}
          onClick={() => setSpeed(speedIndex - 1)}
        >
          <MinusIcon className="size-4" aria-hidden />
        </Button>
        {/* The speed as a bar, empty at the slowest and full at the fastest, in ten steps. */}
        <div
          role="meter"
          aria-valuemin={0}
          aria-valuemax={SPEEDS.length - 1}
          aria-valuenow={speedIndex}
          aria-label={intl.formatMessage({ defaultMessage: "Scrolling speed", description: "Results TV: the bar showing how fast the lanes scroll" })}
          title={`${speedIndex} / ${SPEEDS.length - 1}`}
          className="mx-1 flex h-2.5 w-28 gap-0.5"
        >
          {Array.from({ length: SPEEDS.length - 1 }, (_, i) => (
            <span
              key={i}
              className={cn("flex-1 rounded-sm transition-colors", i < speedIndex ? "bg-primary" : "bg-muted")}
            />
          ))}
        </div>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          disabled={speedIndex === SPEEDS.length - 1}
          aria-label={intl.formatMessage({ defaultMessage: "Faster", description: "Results TV: scroll the lanes faster" })}
          onClick={() => setSpeed(speedIndex + 1)}
        >
          <PlusIcon className="size-4" aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          aria-label={
            running
              ? intl.formatMessage({ defaultMessage: "Pause", description: "Results TV: stop the lanes scrolling" })
              : intl.formatMessage({ defaultMessage: "Play", description: "Results TV: start the lanes scrolling again" })
          }
          onClick={() => setRunning((on) => !on)}
        >
          {running ? <PauseIcon className="size-4" aria-hidden /> : <PlayIcon className="size-4" aria-hidden />}
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          aria-label={intl.formatMessage({ defaultMessage: "Back to the top", description: "Results TV: every lane back to its first class" })}
          onClick={() => {
            setRestart((n) => n + 1);
            setRunning(true);
          }}
        >
          <RotateCcwIcon className="size-4" aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          aria-label={intl.formatMessage({
            defaultMessage: "Television settings",
            description: "Button opening the lanes and classes settings of the results TV page",
          })}
          onClick={() => setConfiguring(true)}
        >
          <SettingsIcon className="size-4" aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          aria-label={
            fullscreen
              ? intl.formatMessage({ defaultMessage: "Leave full screen", description: "Results TV: leave full screen" })
              : intl.formatMessage({ defaultMessage: "Full screen", description: "Results TV: fill the whole screen" })
          }
          onClick={toggleFullscreen}
        >
          {fullscreen ? <MinimizeIcon className="size-4" aria-hidden /> : <MaximizeIcon className="size-4" aria-hidden />}
        </Button>
        {/* Light or dark: a dark hall and a sunny tent want opposite screens. */}
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          aria-label={intl.formatMessage({ defaultMessage: "Light or dark, on this television only", description: "Results TV: its own light/dark switch, which leaves the application's alone" })}
          title={intl.formatMessage({ defaultMessage: "Light or dark, on this television only", description: "Results TV: its own light/dark switch, which leaves the application's alone" })}
          onClick={() => setSettings({ ...settings, theme: tvDark ? "light" : "dark" })}
        >
          {tvDark ? <MoonIcon className="size-4" aria-hidden /> : <SunIcon className="size-4" aria-hidden />}
        </Button>
        {/* Out of the television: full screen first, then back to the ordinary results. */}
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="rounded-full"
          aria-label={intl.formatMessage({ defaultMessage: "Leave the TV view", description: "Results TV: back to the ordinary results page" })}
          title={intl.formatMessage({ defaultMessage: "Leave the TV view", description: "Results TV: back to the ordinary results page" })}
          onClick={() => {
            if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
            void navigate({ to: "/events/$eventId/results", params: { eventId } });
          }}
        >
          <LogOutIcon className="size-4" aria-hidden />
        </Button>
      </div>

      <Dialog open={configuring} onOpenChange={setConfiguring}>
        <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-md">
          <DialogHeader>
            <DialogTitle>
              <FormattedMessage defaultMessage="Television settings" description="Title of the results TV page's settings" />
            </DialogTitle>
          </DialogHeader>
          <label className="flex items-center justify-between gap-3 text-sm font-medium">
            <FormattedMessage defaultMessage="Lanes" description="How many vertical lanes the results TV page shows" />
            <Select
              value={String(settings.lanes)}
              onValueChange={(v) => setSettings({ ...settings, lanes: Number(v) })}
            >
              <SelectTrigger className="w-24">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {Array.from({ length: MAX_LANES }, (_, i) => i + 1).map((n) => (
                  <SelectItem key={n} value={String(n)}>
                    {n}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <PaddingSetting settings={settings} setSettings={setSettings} />
          <label className="flex items-center justify-between gap-3 text-sm font-medium">
            <FormattedMessage defaultMessage="Refresh every" description="Results TV setting: how often the screen asks for the results again" />
            <Select value={String(settings.refresh)} onValueChange={(v) => setSettings({ ...settings, refresh: Number(v) })}>
              <SelectTrigger className="w-28">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {REFRESH_CHOICES.map((n) => (
                  <SelectItem key={n} value={String(n)}>
                    {n < 60
                      ? intl.formatMessage({ defaultMessage: "{n} s", description: "Results TV refresh choice in seconds" }, { n })
                      : intl.formatMessage({ defaultMessage: "{n} min", description: "Results TV refresh choice in minutes" }, { n: n / 60 })}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <label className="grid gap-1.5">
            <span className="text-sm font-medium">
              <FormattedMessage defaultMessage="Line under the race's name" description="Field for the subtitle of the results TV page" />
            </span>
            <Input
              value={settings.subtitle}
              onChange={(e) => setSettings({ ...settings, subtitle: e.currentTarget.value })}
              className="h-8"
            />
          </label>
          <div className="grid gap-1.5">
            <span className="text-sm font-medium">
              <FormattedMessage defaultMessage="Lane names" description="Heading over the lane name fields on the results TV page" />
            </span>
            {Array.from({ length: settings.lanes }, (_, i) => (
              <Input
                key={i}
                value={settings.laneNames[i] ?? ""}
                placeholder={intl.formatMessage(
                  { defaultMessage: "Lane {n}", description: "One lane of the results TV page, in its settings" },
                  { n: i + 1 },
                )}
                onChange={(e) => {
                  const names = [...settings.laneNames];
                  names[i] = e.currentTarget.value;
                  setSettings({ ...settings, laneNames: names });
                }}
                className="h-8"
              />
            ))}
          </div>
          <div className="grid gap-1.5">
            <span className="text-sm font-medium">
              <FormattedMessage defaultMessage="Which lane each class is in" description="Heading over the class-to-lane choices on the results TV page" />
            </span>
            {lanes.flatMap((lane, laneIndex) =>
              lane.map((c) => (
                <label key={c.id} className="flex items-center justify-between gap-3 text-sm">
                  {c.name}
                  <Select
                    value={String(laneIndex)}
                    onValueChange={(v) =>
                      setSettings({ ...settings, laneOf: { ...settings.laneOf, [c.id]: Number(v) } })
                    }
                  >
                    <SelectTrigger className="h-8 w-24">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {Array.from({ length: settings.lanes }, (_, i) => (
                        <SelectItem key={i} value={String(i)}>
                          {settings.laneNames[i]?.trim() ||
                            intl.formatMessage(
                              { defaultMessage: "Lane {n}", description: "One lane of the results TV page, in its settings" },
                              { n: i + 1 },
                            )}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </label>
              )),
            )}
          </div>
          <div className="flex justify-between gap-2">
            <Button type="button" variant="ghost" onClick={() => setSettings({ ...settings, laneOf: {} })}>
              <FormattedMessage defaultMessage="Spread evenly again" description="Resets the class-to-lane choices on the results TV page" />
            </Button>
            <Link to="/events/$eventId/results" params={{ eventId }} className="self-center text-sm underline">
              <FormattedMessage defaultMessage="Back to the results" description="Link from the results TV page to the ordinary results page" />
            </Link>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}

/**
 * The space kept clear at the screen's edges: one slider for all four while they are linked,
 * one each once the lock is opened — a television usually crops evenly, and sometimes not.
 */
function PaddingSetting({
  settings,
  setSettings,
}: {
  settings: TvSettings;
  setSettings: (next: TvSettings) => void;
}) {
  const intl = useIntl();
  const { padding, paddingLinked } = settings;
  const sides = [
    ["top", intl.formatMessage({ defaultMessage: "Top", description: "Results TV edge padding: the top edge" })],
    ["right", intl.formatMessage({ defaultMessage: "Right", description: "Results TV edge padding: the right edge" })],
    ["bottom", intl.formatMessage({ defaultMessage: "Bottom", description: "Results TV edge padding: the bottom edge" })],
    ["left", intl.formatMessage({ defaultMessage: "Left", description: "Results TV edge padding: the left edge" })],
  ] as const;
  const slider = (value: number, onChange: (v: number) => void, label: string) => (
    <div className="flex items-center gap-2">
      <input
        type="range"
        min={0}
        max={MAX_PADDING}
        step={2}
        value={value}
        aria-label={label}
        onChange={(e) => onChange(Number(e.currentTarget.value))}
        className="min-w-0 flex-1 accent-primary"
      />
      <span className="w-12 text-right text-xs tabular-nums text-muted-foreground">{value} px</span>
    </div>
  );
  return (
    <div className="grid gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <span className="text-sm font-medium">
          <FormattedMessage defaultMessage="Edge padding" description="Results TV setting: space kept clear at the screen's edges, for a television that crops them" />
        </span>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-7"
          aria-pressed={!paddingLinked}
          title={
            paddingLinked
              ? intl.formatMessage({ defaultMessage: "Set each side on its own", description: "Results TV: unlock the four edge paddings" })
              : intl.formatMessage({ defaultMessage: "Set all four sides together", description: "Results TV: lock the four edge paddings together" })
          }
          aria-label={
            paddingLinked
              ? intl.formatMessage({ defaultMessage: "Set each side on its own", description: "Results TV: unlock the four edge paddings" })
              : intl.formatMessage({ defaultMessage: "Set all four sides together", description: "Results TV: lock the four edge paddings together" })
          }
          onClick={() =>
            setSettings({
              ...settings,
              paddingLinked: !paddingLinked,
              // Locking again takes the largest side for all four, so nothing that was kept
              // clear comes back into the cropped edge.
              padding: paddingLinked
                ? padding
                : (() => {
                    const v = Math.max(padding.top, padding.right, padding.bottom, padding.left);
                    return { top: v, right: v, bottom: v, left: v };
                  })(),
            })
          }
        >
          {paddingLinked ? <LockIcon className="size-4" aria-hidden /> : <LockOpenIcon className="size-4" aria-hidden />}
        </Button>
      </div>
      {paddingLinked
        ? slider(
            padding.top,
            (v) => setSettings({ ...settings, padding: { top: v, right: v, bottom: v, left: v } }),
            intl.formatMessage({ defaultMessage: "All sides", description: "Results TV edge padding: all four edges together" }),
          )
        : sides.map(([side, label]) => (
            <div key={side} className="grid grid-cols-[4rem_1fr] items-center gap-2 text-xs">
              <span className="text-muted-foreground">{label}</span>
              {slider(padding[side], (v) => setSettings({ ...settings, padding: { ...padding, [side]: v } }), label)}
            </div>
          ))}
    </div>
  );
}

/** Scrolls one lane — the page's own element, moved by the loop above. */
function scrollLane(lane: HTMLElement, top: number) {
  lane.scrollTop = top;
}
