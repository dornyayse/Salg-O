/**
 * "This race just changed", pushed: one `GET /api/events/{id}/live` stream (Server-Sent Events,
 * `steel_event::live`) per open race, shared by everything on the page that wants to know.
 *
 * A card read reaches the cloud from the tent in about a third of a second
 * (`steel_event/tests/three_machines.rs`, `sync_latency_during_a_busy_finish`); what made a page
 * feel slow was the page, which asked again only on its refresh clock — every thirty seconds by
 * default. With this the page asks the moment it is told, bursts merged, and the clock stays
 * behind it for the stretch a connection is down.
 *
 * Read with `fetch`, not `EventSource`: an `EventSource` cannot send the sign-in or a race's
 * password, so a race that is not public would never go live for the people running it. The
 * stream is the page's own server's — the cloud, or on a machine the machine (`API_BASE_URLS`).
 */

import { useLatest } from "@/lib/useLatest";
import { useCallback, useEffect, useSyncExternalStore } from "react";

import { API_BASE_URLS, bearerToken } from "@/api/client";
import { EVENT_PASSWORD_HEADER, eventPassword } from "@/lib/eventPassword";

type Listener = () => void;

// ---- whether to listen at all ----------------------------------------------------------

/**
 * **Live is a choice**, kept per device beside the refresh interval — and two of them, because
 * two kinds of page want opposite defaults:
 *
 * - `work`, **on** unless switched off: the screens a race is run from, and a hall's screen.
 *   A card read at the finish is on the next desk in a second.
 * - `results`, **off** unless switched on: a results page read like any other page, by a crowd.
 *   Nobody reading a table needs it to move under them, and a connection held open by every
 *   spectator is the first thing a large race's server runs out of. An organiser may switch
 *   it on, for a screen they leave showing.
 *
 * Off is the page as it was before the stream: no connection, the countdown, the clock alone.
 */
export type LiveKind = "work" | "results";
const KEYS: Record<LiveKind, string> = { work: "steel.refresh.live", results: "steel.results.live" };
const choiceWatchers = new Set<() => void>();
const enabled: Record<LiveKind, boolean | null> = { work: null, results: null };

function liveEnabled(kind: LiveKind): boolean {
  if (enabled[kind] === null) {
    const held = typeof window === "undefined" ? null : window.localStorage.getItem(KEYS[kind]);
    enabled[kind] = kind === "work" ? held !== "off" : held === "on";
  }
  return enabled[kind] === true;
}

/** Whether pages of this kind listen to their race's stream, and the way to change it. */
export function useLiveChoice(kind: LiveKind = "work"): [boolean, (on: boolean) => void] {
  const on = useSyncExternalStore(
    (notify) => {
      choiceWatchers.add(notify);
      return () => {
        choiceWatchers.delete(notify);
      };
    },
    () => liveEnabled(kind),
    () => kind === "work",
  );
  const set = (next: boolean) => {
    enabled[kind] = next;
    try {
      window.localStorage.setItem(KEYS[kind], next ? "on" : "off");
    } catch {
      // Not being able to remember it is not a reason not to do it.
    }
    for (const watch of choiceWatchers) watch();
  };
  return [on, set];
}

interface Stream {
  listeners: Set<Listener>;
  live: boolean;
  watchers: Set<() => void>;
  stop: AbortController;
}

const streams = new Map<string, Stream>();
/** Told whenever any race's stream goes up or down. */
const everyone = new Set<() => void>();

function setLive(stream: Stream, live: boolean) {
  if (stream.live === live) return;
  stream.live = live;
  for (const watch of stream.watchers) watch();
  for (const watch of everyone) watch();
}

/** Keeps the race's one stream open while anything listens; tells every listener of a change. */
function open(eventId: string): Stream {
  const held = streams.get(eventId);
  if (held) return held;
  const stream: Stream = { listeners: new Set(), live: false, watchers: new Set(), stop: new AbortController() };
  streams.set(eventId, stream);
  const tell = () => {
    for (const listener of stream.listeners) listener();
  };
  void (async () => {
    let backoff = 1000;
    let connectedBefore = false;
    while (!stream.stop.signal.aborted) {
      try {
        // A fresh token on every (re)connection; a back-off between them, doubling to half a minute.
        const token = await bearerToken().catch(() => null);
        const password = eventPassword(eventId);
        const res = await fetch(`${API_BASE_URLS.online}/api/events/${encodeURIComponent(eventId)}/live`, {
          headers: {
            accept: "text/event-stream",
            ...(token ? { authorization: `Bearer ${token}` } : {}),
            ...(password ? { [EVENT_PASSWORD_HEADER]: password } : {}),
          },
          cache: "no-store",
          signal: stream.stop.signal,
        });
        if (!res.ok || !res.body) throw new Error(`live stream answered ${res.status}`);
        const reader = res.body.getReader();
        const decoder = new TextDecoder();
        let held = "";
        for (;;) {
          const { value, done } = await reader.read();
          if (done) break;
          held += decoder.decode(value, { stream: true });
          for (let end = held.indexOf("\n\n"); end >= 0; end = held.indexOf("\n\n")) {
            const event = /^event: *(.*)$/m.exec(held.slice(0, end))?.[1]?.trim();
            held = held.slice(end + 2);
            if (event === "ready") {
              backoff = 1000;
              setLive(stream, true);
              // Once on *re*connecting, for whatever happened while it was down. Not on the
              // first: the page asked for everything as it opened, a moment before, and
              // telling it then was every public board asking for its table twice.
              if (connectedBefore) tell();
              connectedBefore = true;
            } else if (event === "changed") tell();
          }
        }
      } catch {
        // Aborted on leaving, or the connection dropped: either way, below.
      }
      if (stream.stop.signal.aborted) return;
      setLive(stream, false);
      await new Promise((r) => window.setTimeout(r, backoff));
      backoff = Math.min(backoff * 2, 30_000);
    }
  })();
  return stream;
}

function release(eventId: string, stream: Stream) {
  if (stream.listeners.size > 0 || stream.watchers.size > 0) return;
  stream.stop.abort();
  streams.delete(eventId);
  if (stream.live) for (const watch of everyone) watch();
}

/**
 * Calls `onChange` when the race changes — at most once per `debounceMs`, a burst of card reads
 * being one ask — and once on (re)connecting. `eventId` empty listens to nothing.
 */
export function useRaceChanges(eventId: string, onChange: () => void, debounceMs = 1000, kind: LiveKind = "work"): void {
  const latest = useLatest(onChange);
  const [on] = useLiveChoice(kind);
  useEffect(() => {
    if (!on || !eventId || typeof window === "undefined") return;
    let timer: number | null = null;
    let lastAsk = 0;
    const listener = () => {
      if (timer !== null) return;
      const wait = Math.max(0, lastAsk + debounceMs - Date.now());
      timer = window.setTimeout(() => {
        timer = null;
        lastAsk = Date.now();
        latest.current();
      }, wait);
    };
    const stream = open(eventId);
    stream.listeners.add(listener);
    return () => {
      stream.listeners.delete(listener);
      if (timer !== null) window.clearTimeout(timer);
      release(eventId, stream);
    };
  }, [eventId, debounceMs, on, latest]);
}

/** Whether the race's stream is connected — the page is told rather than asking. */
export function useRaceLive(eventId: string, kind: LiveKind = "work"): boolean {
  const [on] = useLiveChoice(kind);
  const subscribe = useCallback(
    (notify: () => void) => {
      if (!on || !eventId || typeof window === "undefined") return () => {};
      const stream = open(eventId);
      stream.watchers.add(notify);
      return () => {
        stream.watchers.delete(notify);
        release(eventId, stream);
      };
    },
    [eventId, on],
  );
  const live = useSyncExternalStore(subscribe, () => (eventId ? (streams.get(eventId)?.live ?? false) : false), () => false);
  return on && live;
}

/** Whether any race open on this page is live, for the one refresh control the page has. */
export function useAnyRaceLive(kind: LiveKind = "work"): boolean {
  const [on] = useLiveChoice(kind);
  const live = useSyncExternalStore(
    (notify) => {
      everyone.add(notify);
      return () => {
        everyone.delete(notify);
      };
    },
    () => [...streams.values()].some((s) => s.live),
    () => false,
  );
  return on && live;
}
