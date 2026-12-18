import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { type Backend, apis } from "./client";
import { useStationLive } from "./stationLive";

/**
 * The timing station plugged into the machine serving this page.
 *
 * Always the `local` backend, and that is the whole design: a serial port belongs to one
 * machine, so the machine it is plugged into offers it over HTTP and any browser at the
 * venue drives it. The browser's own Web Serial API cannot do this job — it is
 * secure-context only, so a page on `http://192.168.1.9:1421` may not use it at all, and
 * it exists only in Chromium.
 */
export const STATION_PATH = "/api/station";

/** Something plugged in that might be a station — mirrors `steel_si::DeviceCandidate`. */
export interface DeviceCandidate {
  /** A serial path, or `hid:{vid}:{pid}`. Built by the server, never by this client. */
  id: string;
  label: string;
  kind: "serial" | "hid";
  /**
   * The machine names this one as a SPORTident. Enough to put it at the top and pick it
   * for the operator; not a promise that the station answers, which only connecting can
   * tell.
   */
  sportident?: boolean;
  /**
   * Set when the device is plugged in and cannot be opened — a reader with no driver
   * bound, most often. The text says what to do about it and is shown as it arrives.
   */
  unavailable?: string | null;
  /** Where the driver it is missing can be downloaded, when that is the reason. */
  driver_url?: string | null;
}

/** One punch as the card stores it — mirrors `steel_si::Punch`. */
export interface SiCardPunch {
  kind: "Control" | "Start" | "Finish" | "Check" | "Clear";
  /** Control code; 0 for the special punches, which are named by `kind`. */
  code: number;
  /** Seconds since midnight, or absent when the slot held no time. */
  time_of_day?: number | null;
  day_of_week?: number | null;
}

/** Everything written on a card — mirrors `steel_si::SiCard`. */
export interface SiCard {
  number: number;
  family: string;
  start?: SiCardPunch | null;
  finish?: SiCardPunch | null;
  check?: SiCardPunch | null;
  clear?: SiCardPunch | null;
  punches: SiCardPunch[];
  /** A SIAC's battery, when its block 3 was read — mirrors `steel_si::card::CardBattery`. */
  battery?: { millivolts?: number | null; low_millivolts?: number | null; low: boolean; fitted?: number[] | null } | null;
}

/** One thing the station said — mirrors `steel_event::StationEvent`. */
export interface StationEvent {
  at: string;
  type: "card_inserted" | "card_read" | "card_removed" | "punch" | "raw" | "error";
  number?: number;
  family?: string;
  message?: string;
  /**
   * On `card_read`: what the station read off the card. Separate from the insert, which
   * is only "a card arrived" — the punches come out of the card's memory afterwards.
   */
  card?: SiCard;
  /** On `punch`: what a station in autosend sent, decoded where it could be. */
  punch?: StationPunch | null;
}

/** Mirrors `steel_event::StationStatus`. */
export interface StationStatus {
  connected: boolean;
  device?: string | null;
  label?: string | null;
  connected_at?: string | null;
  error?: string | null;
  /** Lost without being let go — unplugged, or stopped answering — and being opened again. */
  reconnecting?: boolean;
  /** When the machine gave up opening a lost station again; red for a while, then no station. */
  disconnected_at?: string | null;
  /** What the station said about itself when it was opened (`steel_si::protocol::StationInfo`). */
  station?: StationInfo | null;
  /** What is wrong with it as the station cards are read on, worst first. */
  problems?: StationProblem[];
  /** The baud rate it answered at. */
  baud?: number | null;
  events: StationEvent[];
}

/** A station's operating mode; `{ beacon: n }` / `{ other: n }` for the numbered ones. */
export type StationOperatingMode =
  | "d_control"
  | "control"
  | "start"
  | "finish"
  | "readout"
  | "clear"
  | "check"
  | "printout"
  | "start_with_time"
  | "finish_with_time"
  | { beacon: number }
  | { other: number };

/** Mirrors `steel_si::protocol::system_data::StationInfo`. */
export interface StationInfo {
  serial: number;
  firmware: string;
  product_config: number;
  product: string;
  master: boolean;
  mode: StationOperatingMode;
  code: number;
  extended_protocol: boolean;
  autosend: boolean;
  handshake: boolean;
  sprint: boolean;
  beeps: boolean;
  flashes: boolean;
  operating_minutes: number;
  battery?: {
    voltage?: number | null;
    state: "ok" | "low" | "critical" | "unknown";
    used_percent?: number | null;
  } | null;
}

/** Mirrors `steel_si::protocol::system_data::Problem`. */
export type StationProblem = { severity: "info" | "warning" | "severe" } & (
  | { kind: "not_readout"; mode: StationOperatingMode }
  | { kind: "legacy_protocol" }
  | { kind: "autosend" }
  | { kind: "no_handshake" }
  | { kind: "battery_low"; voltage?: number | null }
  | { kind: "old_firmware"; current: string; latest: number }
);

/** What is plugged into this machine. Asked once when the screen opens. */
/** Mirrors `steel_event::station::StationDevices`. */
export interface StationDevices {
  /** False where this build has no way to reach a station at all — Android, today. */
  supported: boolean;
  /** Why not, when it is false. Written for somebody holding the device. */
  unsupported_reason?: string;
  devices: DeviceCandidate[];
}

/**
 * What is plugged into the machine, and whether it could be used if anything were.
 *
 * "Nothing found" and "this device cannot" are the same empty list and very different
 * situations: the first means check the cable, the second means stop looking. A server
 * that predates the distinction sends a bare array, which is read as the first — the same
 * thing it has always meant.
 */
export function useStationDevices(enabled: boolean, backend: Backend = "local", pollMs?: number) {
  return useQuery({
    queryKey: ["station-devices", backend],
    enabled,
    // Asked again on a timer only where a caller is watching for a station being plugged in
    // (`StationArrival`); otherwise when somebody opens the station's setup.
    refetchInterval: pollMs ?? false,
    queryFn: async (): Promise<StationDevices> => {
      const { data } = await apis[backend].get<StationDevices | DeviceCandidate[]>(
        `${STATION_PATH}/devices`,
      );
      if (Array.isArray(data)) return { supported: true, devices: data };
      return { supported: data.supported, unsupported_reason: data.unsupported_reason,
               devices: Array.isArray(data.devices) ? data.devices : [] };
    },
  });
}

/**
 * How often to ask, when nothing is streaming.
 *
 * Two seconds is the wrong number for a card read — see `api/stationStream` — and the right
 * number for the state a screen must not be caught out by while it has no better source.
 */
const POLL_MS = 2000;

/**
 * And how often to ask when something is.
 *
 * Not zero. The stream is the fast path, not a guarantee: a client that fell behind the
 * server's buffer, a proxy that quietly swallowed the body, a connection that is open and
 * dead. A minute is often enough that any of those is corrected before anybody notices, and
 * rare enough that it is not a poll.
 */
const HEARTBEAT_MS = 60_000;

/**
 * What the machine is holding, and what it has heard lately.
 *
 * The station's changes arrive by stream where one can be opened (`api/stationStream`),
 * which writes into this query's cache — so every screen goes on reading this one hook and
 * none of them knows which way the news came. What is left here is the safety net, and it is
 * deliberately still here: a phone that walks out of range catches up on its next ask rather
 * than needing the stream to have been perfect, and a machine on a release without the
 * stream route keeps exactly the behaviour it has always had.
 */
export function useStationStatus(enabled: boolean, backend: Backend = "local") {
  // Every caller of this hook slows down together — see `api/stationLive` for why that has
  // to be a store rather than an argument.
  const streaming = useStationLive();
  return useQuery({
    queryKey: ["station-status", backend],
    enabled,
    refetchInterval: streaming ? HEARTBEAT_MS : POLL_MS,
    queryFn: async () => {
      const { data } = await apis[backend].get<StationStatus>(STATION_PATH);
      return data;
    },
  });
}

/** One punch a station kept or sent — mirrors `steel_si::protocol::punches::StationPunch`. */
export interface StationPunch {
  card: number;
  code: number;
  time_of_day: number;
  day_of_week?: number | null;
  date?: [number, number, number] | null;
  millis?: number | null;
}

/** What `GET /api/station/backup` answers: the station, and every punch in its memory. */
export interface StationBackup {
  station: StationInfo;
  punches: StationPunch[];
  /** A readout station's memory: the cards it read, and SI6 cards found and not decoded. */
  cards?: { cards: SiCard[]; skipped: number[] } | null;
}

/**
 * Reads the connected station's backup memory, on asking: several seconds for a full one,
 * during which the station should not be given cards.
 */
export function useReadStationBackup(backend: Backend = "local") {
  return useMutation({
    mutationFn: async (): Promise<StationBackup> =>
      (await apis[backend].get<StationBackup>(`${STATION_PATH}/backup`, { timeout: 180_000 })).data,
  });
}

/** A Reader BT the machine found over Bluetooth: connect with `useConnectStation` and its `id`. */
export interface FoundReaderBt {
  id: string;
  label: string;
}

/** Listens for Reader BTs for eight seconds, on the machine (`POST /api/station/bluetooth-scan`). */
export function useScanReaderBt(backend: Backend = "local") {
  return useMutation({
    mutationFn: async (): Promise<FoundReaderBt[]> =>
      (await apis[backend].post<FoundReaderBt[]>(`${STATION_PATH}/bluetooth-scan`, {}, { timeout: 30_000 })).data,
  });
}

export function useConnectStation(backend: Backend = "local") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ device, baud }: { device: string; baud?: number }) => {
      const { data } = await apis[backend].post<StationStatus>(STATION_PATH, { device, baud });
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["station-status", backend] }),
  });
}

export function useDisconnectStation(backend: Backend = "local") {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      const { data } = await apis[backend].delete<StationStatus>(STATION_PATH);
      return data;
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["station-status", backend] }),
  });
}

/** Sets the station's clock from this machine's. */
export function useSetStationTime(backend: Backend = "local") {
  return useMutation({
    mutationFn: async () => {
      const { data } = await apis[backend].post<{ set_to: string }>(`${STATION_PATH}/time`);
      return data;
    },
  });
}
