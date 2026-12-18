/**
 * The app's debug network throttle, as the window sees it. The setting lives in the machine
 * (`steel_event/src/throttle.rs`), which holds its own connections to the cloud to it; this
 * holds the window's direct requests to the cloud to the same setting, and draws it.
 * `docs/TESTING_THE_APP.md`, *Slowing the uplink down*.
 *
 * Approximate on purpose: a delay before a request leaves and after its answer arrives, sized by
 * the round trip, the jitter, the bytes and the chance one of its packets was lost; an outage
 * holds it or fails it. A browser's developer tools do this properly for a web page; the app's
 * webview has no such panel, and the machine's own traffic is the part that matters.
 */

import type { AxiosResponse, InternalAxiosRequestConfig } from "axios";
import { useSyncExternalStore } from "react";

import { can } from "@/lib/environment";

/** Mirrors `steel_event::throttle::Throttle`. */
export interface Throttle {
  offline: boolean;
  latency_ms: number;
  jitter_ms: number;
  down_kbps: number;
  up_kbps: number;
  loss_percent: number;
  outage_every_s: number;
  outage_for_s: number;
  outage_cut: boolean;
  include_local: boolean;
}

/** Mirrors `steel_event::throttle::Status`. */
interface Status {
  throttle: Throttle;
  outage_ends_in_ms: number | null;
  next_outage_in_ms: number | null;
}

/** What the page holds: the setting, and the two moments as clock times. */
export interface ThrottleState {
  throttle: Throttle;
  /** When the outage under way ends, epoch ms. */
  outageEndsAt: number | null;
  /** When the next scheduled outage is due, epoch ms. */
  nextOutageAt: number | null;
}

export const OFF: Throttle = {
  offline: false,
  latency_ms: 0,
  jitter_ms: 0,
  down_kbps: 0,
  up_kbps: 0,
  loss_percent: 0,
  outage_every_s: 0,
  outage_for_s: 0,
  outage_cut: false,
  include_local: false,
};

/** `steel_event::throttle::MAX_LOSS_PERCENT`. */
export const MAX_LOSS_PERCENT = 30;

type Shape = Omit<Throttle, "include_local" | "offline">;
const shape = (s: Partial<Shape>): Shape => ({ ...OFF, ...s });

/**
 * Chrome's three with Chrome's figures, so a test here and one in Chrome mean the same; then two
 * of a venue's own, with the losses and drop-outs Chrome has no word for.
 */
export const PRESETS = {
  fast4g: shape({ latency_ms: 165, down_kbps: 8100, up_kbps: 1350 }),
  slow4g: shape({ latency_ms: 563, down_kbps: 1440, up_kbps: 675 }),
  "3g": shape({ latency_ms: 2000, down_kbps: 400, up_kbps: 400 }),
  unstable: shape({
    latency_ms: 563,
    jitter_ms: 400,
    down_kbps: 1440,
    up_kbps: 675,
    loss_percent: 2,
    outage_every_s: 120,
    outage_for_s: 30,
  }),
  weak: shape({
    latency_ms: 900,
    jitter_ms: 800,
    down_kbps: 250,
    up_kbps: 100,
    loss_percent: 5,
    outage_every_s: 60,
    outage_for_s: 30,
  }),
} as const;

export type Preset = keyof typeof PRESETS | "off" | "offline" | "custom";

/** What a preset decides: everything but the switches, which are kept across presets. */
const FIELDS = (Object.keys(OFF) as (keyof Throttle)[]).filter(
  (field): field is keyof Shape =>
    field !== "include_local" && field !== "offline" && field !== "outage_cut",
);

export function presetOf(t: Throttle): Preset {
  if (t.offline) return "offline";
  if (!isOn(t)) return "off";
  const found = (Object.keys(PRESETS) as (keyof typeof PRESETS)[]).find(
    (name) => FIELDS.every((field) => PRESETS[name][field] === t[field]),
  );
  return found ?? "custom";
}

export function isOn(t: Throttle): boolean {
  return (
    t.offline ||
    t.latency_ms > 0 ||
    t.jitter_ms > 0 ||
    t.down_kbps > 0 ||
    t.up_kbps > 0 ||
    t.loss_percent > 0 ||
    (t.outage_every_s > 0 && t.outage_for_s > 0)
  );
}

const IDLE: ThrottleState = {
  throttle: OFF,
  outageEndsAt: null,
  nextOutageAt: null,
};
let current: ThrottleState = IDLE;
let loaded = false;
let polling: number | null = null;
const watchers = new Set<() => void>();

const inOutage = (s: ThrottleState = current) =>
  s.outageEndsAt !== null && s.outageEndsAt > Date.now();
/** On, or in an outage started by hand. */
export const engaged = (s: ThrottleState = current) =>
  isOn(s.throttle) || inOutage(s);

function publish(status: Status) {
  const now = Date.now();
  const next: ThrottleState = {
    throttle: { ...OFF, ...status.throttle },
    outageEndsAt:
      status.outage_ends_in_ms != null ? now + status.outage_ends_in_ms : null,
    nextOutageAt:
      status.next_outage_in_ms != null ? now + status.next_outage_in_ms : null,
  };
  current = next;
  for (const watch of watchers) watch();
}

/**
 * Asks the machine again: every second while engaged, for the drop-outs it starts on its own and
 * their countdown; every five otherwise, because the setting may be changed from elsewhere — the
 * app's other window, or a script — and a window not saying so is the failure the banner exists
 * to prevent.
 */
function poll() {
  if (polling !== null) window.clearTimeout(polling);
  polling = window.setTimeout(
    () =>
      invoke<Status>("network_throttle_state")
        .then(publish, () => {})
        .finally(poll),
    engaged() ? 1000 : 5000,
  );
}

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(command, args);
}

/** Asks the machine once per page load: a reload of the window keeps the machine's setting. */
function load() {
  if (loaded || typeof window === "undefined" || !can.throttleTheNetwork())
    return;
  loaded = true;
  invoke<Status>("network_throttle_state")
    .then(publish, () => {})
    .finally(poll);
}

export async function setThrottle(next: Throttle): Promise<void> {
  publish(await invoke<Status>("network_throttle_set", { throttle: next }));
}

/** An outage now, for `seconds`. */
export async function dropNow(seconds: number): Promise<void> {
  publish(await invoke<Status>("network_throttle_drop", { seconds }));
}

export function useThrottle(): ThrottleState {
  return useSyncExternalStore(
    (notify) => {
      watchers.add(notify);
      load();
      return () => {
        watchers.delete(notify);
      };
    },
    () => current,
    () => IDLE,
  );
}

// ---- the window's own requests ----------------------------------------------------------

function isLocalHost(hostname: string): boolean {
  const h = hostname.replace(/^\[|\]$/g, "").toLowerCase();
  return (
    h === "localhost" ||
    h.endsWith(".local") ||
    /^127\./.test(h) ||
    /^10\./.test(h) ||
    /^192\.168\./.test(h) ||
    /^172\.(1[6-9]|2\d|3[01])\./.test(h) ||
    /^169\.254\./.test(h) ||
    h === "::1" ||
    /^f[cd]/.test(h) ||
    /^fe80:/.test(h)
  );
}

/** Whether a request to `url` leaves this machine for the internet, as the throttle sees it. */
function held(url: string | undefined): boolean {
  if (!engaged() || !url || typeof window === "undefined") return false;
  let target: URL;
  try {
    target = new URL(url, window.location.href);
  } catch {
    return false;
  }
  // The page's own origin is the machine, whose own link to the cloud is throttled there.
  if (target.origin === window.location.origin) return false;
  return current.throttle.include_local || !isLocalHost(target.hostname);
}

const sleep = (ms: number) =>
  ms > 0 ? new Promise((r) => window.setTimeout(r, ms)) : Promise.resolve();

function failed(why: string): Error {
  return new TypeError(`Failed to fetch (network throttle: ${why})`);
}

/** Waits out an outage, or fails the request where it cuts. */
async function throughOutage(): Promise<void> {
  while (inOutage()) {
    if (current.throttle.offline || current.throttle.outage_cut)
      throw failed("outage");
    await sleep(Math.min(1000, (current.outageEndsAt ?? 0) - Date.now()));
  }
  if (current.throttle.offline) throw failed("offline");
}

/** One direction of a request of `bytes`: half the round trip, jitter, transfer, loss. */
function oneWay(bytes: number, kbps: number): number {
  const t = current.throttle;
  let ms =
    t.latency_ms / 2 +
    (Math.random() * t.jitter_ms) / 2 +
    (kbps > 0 ? (bytes * 8) / kbps : 0);
  const p = Math.min(t.loss_percent, MAX_LOSS_PERCENT) / 100;
  if (
    p > 0 &&
    Math.random() < 1 - (1 - p) ** Math.max(1, Math.ceil(bytes / 1460))
  ) {
    let timeout = Math.max(200, t.latency_ms);
    ms += timeout;
    for (let i = 0; i < 6 && Math.random() < p; i++) ms += timeout *= 2;
  }
  return ms;
}

function sizeOf(body: unknown): number {
  if (body == null) return 0;
  if (typeof body === "string") return body.length;
  if (body instanceof Blob) return body.size;
  if (body instanceof ArrayBuffer) return body.byteLength;
  if (ArrayBuffer.isView(body)) return body.byteLength;
  try {
    return JSON.stringify(body).length;
  } catch {
    return 0;
  }
}

const urlOf = (config: InternalAxiosRequestConfig) =>
  config.baseURL && !/^[a-z]+:/i.test(config.url ?? "")
    ? `${config.baseURL}${config.url ?? ""}`
    : config.url;

/** Axios, before a request leaves. */
export async function throttleRequest(
  config: InternalAxiosRequestConfig,
): Promise<InternalAxiosRequestConfig> {
  if (!held(urlOf(config))) return config;
  await throughOutage();
  await sleep(oneWay(sizeOf(config.data), current.throttle.up_kbps));
  return config;
}

/** Axios, after the answer arrived. */
export async function throttleResponse(
  response: AxiosResponse,
): Promise<AxiosResponse> {
  if (!held(urlOf(response.config))) return response;
  const length =
    Number(response.headers?.["content-length"]) || sizeOf(response.data);
  await sleep(oneWay(length, current.throttle.down_kbps));
  await throughOutage();
  return response;
}

/** `fetch`, for what does not go through axios — the sign-in's refreshes among it. Installed once. */
export function installFetchThrottle(): void {
  if (typeof window === "undefined" || !can.throttleTheNetwork()) return;
  const marked = window as unknown as { __steelThrottledFetch?: boolean };
  if (marked.__steelThrottledFetch) return;
  marked.__steelThrottledFetch = true;
  load();
  const original = window.fetch.bind(window);
  window.fetch = async (input, init) => {
    const url =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.href
          : input.url;
    if (!held(url)) return original(input, init);
    await throughOutage();
    await sleep(oneWay(sizeOf(init?.body), current.throttle.up_kbps));
    const response = await original(input, init);
    await sleep(
      oneWay(
        Number(response.headers.get("content-length")) || 0,
        current.throttle.down_kbps,
      ),
    );
    await throughOutage();
    return response;
  };
}
