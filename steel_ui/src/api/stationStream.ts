import { useQueryClient } from "@tanstack/react-query";
import * as React from "react";

import { API_BASE_URLS, type Backend, bearerToken } from "./client";
import { STATION_PATH, type StationEvent, type StationStatus } from "./station";
import { setStationLive } from "./stationLive";

/**
 * The station's changes as they happen, instead of a question every two seconds.
 *
 * # Why the poll was the wrong shape for this
 *
 * A card lands on the station and the desk has about as long as it takes the runner to look
 * up. Two seconds of that is spent waiting for the next poll — and the prompt that asks
 * whose run it was, on an event where the card matches no entry, is exactly the thing that
 * has to be on screen while they are still standing there. The rest of the time the poll is
 * a request per screen per two seconds, all afternoon, over the wifi a race is being run on,
 * and almost every one of them says nothing has happened.
 *
 * # Why this is `fetch` and not an `EventSource`
 *
 * `EventSource` cannot set a header. The venue surface — a helper's phone on
 * `http://192.168.1.9:1421` — is not on loopback, so it is not the machine's local operator
 * and its requests must carry a bearer like every other one. The only way to give an
 * `EventSource` a token is to put it in the URL, where it lands in every access log between
 * the phone and the machine.
 *
 * So the stream is read from a `fetch` body, with the same token axios would have attached
 * (`bearerToken`). What that costs is the reconnect an `EventSource` does for free, which is
 * the loop below.
 *
 * # It does not replace the poll
 *
 * Everything reads `useStationStatus` and goes on doing so: this writes into that query's
 * cache. The poll stays as the slow safety net — for a client that fell behind the server's
 * buffer, a proxy that swallows a stream, and a machine on a release without the route — and
 * `useStationStatus` slows it to a heartbeat while this is connected. A screen must never be
 * *worse* off for having tried the stream.
 */

/** Where the machine publishes its station. Mirrors the route in `steel_event::station`. */
const STREAM_PATH = `${STATION_PATH}/stream`;

/** How long to wait before trying again, and how far that backs off. */
const RETRY_MS = 1000;
const RETRY_MAX_MS = 15_000;

/**
 * Merges one message into what the screens already hold.
 *
 * The server sends the whole ring once and only what is new afterwards — see the route's
 * own documentation — so this is the same operation every time: take the connection as the
 * message states it, and append its events to the ones already here. Appending to nothing is
 * how the first message seeds an empty cache.
 *
 * Capped at the ring's own size, because a screen open all afternoon would otherwise hold
 * every card the station has read since it opened.
 */
const KEPT = 64;

export function mergeStationStatus(
  held: StationStatus | undefined,
  message: StationStatus,
): StationStatus {
  const events: StationEvent[] = [...(held?.events ?? []), ...message.events];
  return { ...message, events: events.slice(-KEPT) };
}

export function useStationStream(enabled: boolean, backend: Backend = "local"): boolean {
  const queryClient = useQueryClient();
  const [live, setLive] = React.useState(false);

  React.useEffect(() => {
    if (!enabled || typeof window === "undefined") return;
    const controller = new AbortController();
    let stopped = false;
    let wait = RETRY_MS;
    let timer = 0;

    const read = async () => {
      const token = await bearerToken();
      const response = await fetch(`${API_BASE_URLS[backend]}${STREAM_PATH}`, {
        headers: {
          Accept: "text/event-stream",
          ...(token ? { Authorization: `Bearer ${token}` } : {}),
        },
        signal: controller.signal,
      });
      if (!response.ok || !response.body) {
        // A machine on an older release answers 404 here and is perfectly healthy; there is
        // nothing to say about it, because the poll is already doing the job.
        throw new Error(`the station stream answered ${response.status}`);
      }

      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      // Connected only once the body is open, not when the request was made: a proxy that
      // accepts and then holds a stream would otherwise turn off the poll behind it.
      setLive(true);
      setStationLive(true);
      wait = RETRY_MS;

      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });
        // Frames are separated by a blank line. Anything after the last one is a partial
        // frame and stays in the buffer — a card read is comfortably larger than one TCP
        // segment, so this is the ordinary case rather than an edge one.
        const frames = buffer.split("\n\n");
        buffer = frames.pop() ?? "";
        for (const frame of frames) {
          const data = frame
            .split("\n")
            .filter((line) => line.startsWith("data:"))
            .map((line) => line.slice(5).trimStart())
            .join("\n");
          // Keep-alives are comment frames and carry no data. They are the point of the
          // connection staying open, and they say nothing.
          if (!data) continue;
          let message: StationStatus;
          try {
            message = JSON.parse(data) as StationStatus;
          } catch {
            continue;
          }
          queryClient.setQueryData<StationStatus>(["station-status", backend], (held) =>
            mergeStationStatus(held, message),
          );
        }
      }
    };

    const run = () => {
      void read()
        .catch(() => {
          // Every ending is the same ending: the machine went away, the phone's radio slept,
          // the route is not there. None of them is worth showing anybody — the poll is
          // still answering — so this backs off and tries again quietly.
        })
        .finally(() => {
          setStationLive(false);
          if (stopped) return;
          setLive(false);
          timer = window.setTimeout(run, wait);
          wait = Math.min(wait * 2, RETRY_MAX_MS);
        });
    };
    run();

    return () => {
      stopped = true;
      setStationLive(false);
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [enabled, backend, queryClient]);

  return live;
}
