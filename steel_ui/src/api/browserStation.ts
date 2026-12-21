import { chooserWasClosed } from "@/lib/deviceFaults";
import { isThePrinterPort } from "@/lib/serialPorts";
import { useEffect, useSyncExternalStore } from "react";

import {
  CMD_SET_TIME,
  encodeFrame,
  type Frame,
  FrameDecoder,
  interpret,
  setTimePayload,
  type StationEvent,
} from "@/lib/sportident";
import { can } from "@/lib/environment";
import type { SiCard, StationBackup, StationInfo, StationProblem, StationPunch } from "@/api/station";
import { stationWasm } from "@/lib/stationWasm";
import { apis } from "@/api/client";
import { nextCardStep } from "@/lib/siCardWasm";
import { overWebUsb, webUsbSerial } from "@/lib/webUsbSerial";

/**
 * A station plugged into **this** computer, driven by the browser itself.
 *
 * The other way round from `@/api/station`, and for a different situation. That one is a
 * station plugged into the machine running the race, driven over HTTP by whoever is
 * looking; this is a station plugged into the laptop the page is open on, driven by the
 * page. It is what lets somebody run a small event with a station, a browser and nothing
 * installed at all.
 *
 * # When it is available
 *
 * Web Serial is **secure-context only** and Chromium-only. So:
 *
 * * on steel_online, which has a certificate — yes;
 * * Chrome on **Android**, whose Web Serial reaches Bluetooth and not a USB-OTG cable — over
 *   WebUSB instead (`lib/webUsbSerial.ts`), the station's CP210x bridge driven directly, behind
 *   the same port shape so nothing below here knows;
 * * on a steel_app serving over plain HTTP at a venue — no, and there the machine-side
 *   station is the answer, which is why both exist;
 * * on a steel_app that one day serves HTTPS — yes, with nothing here to change;
 * * inside the desktop app's own window — **deliberately not**, even though it would
 *   work. That machine has drivers, holds the port for the whole race through its own
 *   reader, and two things opening one serial port fight over it. The app's window uses
 *   the app's station.
 */
export interface BrowserStation {
  /** Whether this browser could talk to a station at all. */
  supported: boolean;
  /**
   * A station this browser has already been given permission for.
   *
   * Web Serial only shows the picker on a click, but a port granted once can be opened
   * again with no gesture at all — so a station stays recognised across visits instead of
   * asking every time, which is what "it does not see my station" usually means.
   */
  remembered: boolean;
  /** Why not, in the terms somebody can act on. */
  unavailable: "insecure" | "unsupported" | "desktop-app" | null;
  connected: boolean;
  /** Connected through a Reader BT over Web Bluetooth rather than a cable. */
  bluetooth: boolean;
  error: string | null;
  events: { at: string; event: StationEvent }[];
  /** What the station said about itself when it was opened, and what is wrong with it. */
  station: StationInfo | null;
  problems: StationProblem[];
  /** The baud rate it answered at. */
  baud: number | null;
  /** `pick` forces the browser's chooser even when a port is remembered. */
  connect: (options?: { pick?: boolean }) => Promise<void>;
  /** Everything in the station's backup memory: the punches it gave, or the cards it read. */
  readBackup: () => Promise<StationBackup>;
  disconnect: () => Promise<void>;
  setClock: () => Promise<void>;
}

/** How many events are kept on screen. A card read is two of them. */
const EVENT_LIMIT = 32;

/**
 * The desktop app's window, which must use the app's own station rather than this.
 *
 * A browser pointed at the app's HTTP server is *not* inside the app, which is exactly
 * the distinction wanted: same machine, same origin, different situation — `APP` against
 * `APP_HTTP`. Expressed as the capability rather than the place, so the reason travels
 * with the check.
 */
function insideDesktopApp(): boolean {
  return !can.useBrowserSerial();
}

/** Why this browser cannot drive a station directly, if it cannot. */
export function browserStationUnavailable(): BrowserStation["unavailable"] {
  if (typeof window === "undefined") return "unsupported";
  if (insideDesktopApp()) return "desktop-app";
  // Chrome on Android: WebUSB, since its Web Serial reaches Bluetooth and not the cable.
  if (overWebUsb()) return window.isSecureContext ? null : "insecure";
  if (!("serial" in navigator)) {
    // Chromium has it; Firefox and Safari do not, and an insecure page reports it missing
    // too — so the secure-context check comes first to give the accurate reason.
    return window.isSecureContext ? "unsupported" : "insecure";
  }
  if (!window.isSecureContext) return "insecure";
  return null;
}

/** Where ports come from: Web Serial, or — on Android — the WebUSB stand-in for it. */
function serialHere(): SerialLike | undefined {
  if (overWebUsb()) return webUsbSerial;
  return (navigator as unknown as { serial?: SerialLike }).serial;
}

interface SerialLike {
  requestPort(): Promise<SerialPortLike>;
  /** Ports this origin has already been granted, across visits. */
  getPorts(): Promise<SerialPortLike[]>;
}
interface SerialPortLike {
  open(options: { baudRate: number }): Promise<void>;
  close(): Promise<void>;
  readable: ReadableStream<Uint8Array> | null;
  writable: WritableStream<Uint8Array> | null;
}

/** Mirrors `steel_event::SI_CARD_PATH`. */
const SI_CARD_PATH = "/api/si/card";

/** The commands that read a card and say it was read — mirrors `steel_si::Command`. */
const GET_CARD5 = 0xb1;
const GET_CARD6 = 0xe1;
const GET_CARD8_PLUS = 0xef;
const BEEP = 0xf9;
const GET_SYSTEM_DATA = 0x83;
const GET_BACKUP = 0x81;
/** Two beeps when the read is done, as the machine's station gives (`station.rs`). */
const BEEPS_ON_READ = 2;
/** How long one reply may take, and how a block read is retried — as `steel_si::reader`. */
const REPLY_MS = 2000;
const BLOCK_ATTEMPTS = 3;
const BLOCK_RETRY_MS = 500;

/**
 * **One connection per page**, shared by every screen that shows the station.
 *
 * The bar's pill, the station dialog and the round prompt each ask for it; as a hook with its
 * own state each of them opened the port, and with card reading — which talks back to the
 * station — two of them would ask the same card for its memory at once. So the port, the
 * events and the reading live here, once, and the hook only subscribes.
 */
interface State {
  connected: boolean;
  error: string | null;
  events: { at: string; event: StationEvent }[];
  remembered: boolean;
  /** A Reader BT connected over Web Bluetooth (`api/readerBtWeb`), feeding the same events. */
  bluetooth: boolean;
  station: StationInfo | null;
  problems: StationProblem[];
  baud: number | null;
}
let state: State = {
  connected: false,
  error: null,
  events: [],
  remembered: false,
  bluetooth: false,
  station: null,
  problems: [],
  baud: null,
};
const listeners = new Set<() => void>();
const set = (patch: Partial<State>) => {
  state = { ...state, ...patch };
  for (const listener of listeners) listener();
};
const record = (event: StationEvent) =>
  set({ events: [...state.events, { at: new Date().toISOString(), event }].slice(-EVENT_LIMIT) });

/**
 * A reader that is not on a cable — the Reader BT over Web Bluetooth — speaking through this
 * page's station, so its reads go wherever a cable station's go: the round chooser, the
 * readouts, the slip. Only one of the two is expected at a time; both at once simply merge.
 */
export const bluetoothFeed = {
  record,
  connected: (on: boolean, error: string | null = null) => set({ bluetooth: on, ...(error !== null ? { error } : {}) }),
};

let port: SerialPortLike | null = null;
let reading: ReadableStreamDefaultReader<Uint8Array> | null = null;
let stopping = false;
let askedForRemembered = false;
/** The one request waiting for its reply: the protocol is half-duplex. */
let waiting: { command: number; resolve: (frame: Frame) => void; reject: (e: Error) => void } | null = null;
/** Cards being read now, so a card's second insert frame does not start a second read. */
const readingCards = new Set<number>();
/**
 * Cards read and **still on the station**. A station repeats its insert frame for a card left
 * in it, and each one read the card again and beeped again, every few seconds, for as long as
 * it lay there. Read once; read again only after it has been lifted off.
 */
const readAndStillOn = new Set<number>();

async function disconnect() {
  stopping = true;
  try {
    await reading?.cancel();
  } catch {
    // Already gone: the cable was pulled, which is the ordinary way this ends.
  }
  reading = null;
  try {
    await port?.close();
  } catch {
    // As above.
  }
  port = null;
  readAndStillOn.clear();
  waiting?.reject(new Error("the station was disconnected"));
  waiting = null;
  set({ connected: false, station: null, problems: [], baud: null });
}

/** The station's 128 bytes of system data, or null when it does not answer. */
async function systemData(): Promise<string | null> {
  try {
    const reply = await command(GET_SYSTEM_DATA, [0, 128]);
    // `CN1 CN0 ADR`, then the memory.
    return reply.data.length > 3 ? hex(reply.data.subarray(3)) : null;
  } catch {
    return null;
  }
}

/**
 * Asks the station to describe itself, and when nothing answers tries the other rate a station
 * speaks (38400 <-> 4800) — as the machine's station does (`steel_event::station`). One that
 * answers at neither is left open at the rate asked for, and reads cards as before.
 */
async function probe(chosen: SerialPortLike, baudRate: number) {
  let memory = await systemData();
  let baud = baudRate;
  if (!memory && !overWebUsb()) {
    const other = baudRate === 4800 ? 38400 : 4800;
    await closeQuietly();
    await openAt(chosen, other);
    memory = await systemData();
    if (memory) {
      baud = other;
    } else {
      await closeQuietly();
      await openAt(chosen, baudRate);
    }
  }
  set({ baud });
  if (!memory) return;
  const described = await stationWasm({ op: "describe", memory });
  if (described?.station) {
    set({
      station: described.station as StationInfo,
      problems: (described.problems as StationProblem[] | undefined) ?? [],
    });
  }
  lastSystemData = memory;
}

/** The system data of the last description, which the backup read plans from. */
let lastSystemData: string | null = null;

/** Lets the port go without saying the station was disconnected: it is about to be reopened. */
async function closeQuietly() {
  stopping = true;
  try {
    await reading?.cancel();
  } catch {
    // Gone already.
  }
  reading = null;
  try {
    await port?.close();
  } catch {
    // As above.
  }
  port = null;
}

/** A punch the station sent by itself, decoded, onto the feed. */
async function recordPunch(frame: Frame) {
  const answer = await stationWasm({ op: "punch", data: hex(frame.data) }).catch(() => null);
  record({ type: "punch", punch: (answer?.punch as StationPunch | null | undefined) ?? null } as StationEvent);
}

/** Everything in the connected station's backup memory, read a block at a time. */
async function readBackup(): Promise<StationBackup> {
  const memory = (await systemData()) ?? lastSystemData;
  if (!memory) throw new Error("the station does not describe itself, so its memory cannot be found");
  const plan = await stationWasm({ op: "backup_plan", memory });
  if (!plan || typeof plan.error === "string") throw new Error(String(plan?.error ?? "the station's memory could not be planned"));
  const described = await stationWasm({ op: "describe", memory });
  const ranges = plan.ranges as [number, number][];
  const block = plan.block as number;
  const parts: string[] = [];
  for (const [start, end] of ranges) {
    for (let at = start; at < end; ) {
      const len = Math.min(block, end - at);
      let data: Uint8Array | null = null;
      let last: unknown = null;
      for (let attempt = 0; attempt < BLOCK_ATTEMPTS && !data; attempt += 1) {
        if (attempt > 0) await new Promise((r) => setTimeout(r, BLOCK_RETRY_MS));
        try {
          const reply = await command(GET_BACKUP, [(at >> 16) & 0xff, (at >> 8) & 0xff, at & 0xff, len]);
          // `CN1 CN0 ADR2 ADR1 ADR0`, then the memory.
          if (reply.data.length > 5) data = reply.data.subarray(5);
        } catch (err) {
          last = err;
        }
      }
      if (!data) throw last instanceof Error ? last : new Error("the station's memory could not be read");
      parts.push(hex(data));
      at += len;
    }
  }
  const decoded = await stationWasm({
    op: "backup",
    data: parts.join(""),
    holds_cards: plan.holds_cards,
    legacy: plan.legacy,
    code: plan.code,
  });
  if (!decoded || typeof decoded.error === "string") throw new Error(String(decoded?.error ?? "the memory could not be decoded"));
  return {
    station: described?.station as StationInfo,
    punches: (decoded.punches as StationPunch[] | undefined) ?? [],
    cards: (decoded.cards as StationBackup["cards"]) ?? null,
  };
}

/** Sends one command and waits for the station's answer to it. */
async function command(code: number, data: number[] = []): Promise<Frame> {
  const writable = port?.writable;
  if (!writable) throw new Error("no station is connected to this browser");
  if (waiting) throw new Error("the station is busy");
  const answer = new Promise<Frame>((resolve, reject) => {
    waiting = { command: code, resolve, reject };
    setTimeout(() => {
      if (waiting?.command === code) {
        waiting = null;
        reject(new Error(`the station did not answer command ${code.toString(16)}`));
      }
    }, REPLY_MS);
  });
  const writer = writable.getWriter();
  try {
    await writer.write(encodeFrame({ command: code, data: Uint8Array.from(data) }));
  } finally {
    writer.releaseLock();
  }
  return answer;
}

/**
 * The next step for a card read this far: decided in the page by `steel_si` built to
 * WebAssembly (`lib/siCardWasm`), and by the server — the same Rust — only if that did not load.
 */
async function nextStep(request: object): Promise<{ need?: number[]; card?: SiCard }> {
  const here = await nextCardStep(request);
  if (here) {
    if (here.error) throw new Error(here.error);
    return here as { need?: number[]; card?: SiCard };
  }
  return (await apis.online.post<{ need?: number[]; card?: SiCard }>(SI_CARD_PATH, request)).data;
}

const hex = (bytes: Uint8Array) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

/** One block of a card's memory, retried as SPORTident's reader retries it. */
async function readBlock(get: number, block: number): Promise<Uint8Array> {
  let last: unknown = null;
  for (let attempt = 0; attempt < BLOCK_ATTEMPTS; attempt += 1) {
    if (attempt > 0) await new Promise((r) => setTimeout(r, BLOCK_RETRY_MS));
    try {
      const reply = await command(get, [block]);
      // Two station-code bytes, the block number answered for, then the block.
      if (reply.data[2] === block && reply.data.length >= 3 + 128) return reply.data.subarray(3, 3 + 128);
      last = new Error("a card block reply of the wrong shape");
    } catch (err) {
      last = err;
    }
  }
  throw last instanceof Error ? last : new Error("the card could not be read");
}

/**
 * **Reads the card on the station**, the way the machine's reader does: an insert frame only
 * says a card arrived; its punches are in its memory and come out a block at a time when
 * asked. The blocks go to the server, whose `steel_si` says which more it needs and then what
 * the card holds — the same decoder the machine's station uses. Two beeps when it is done:
 * the only thing that tells the person holding the card they may take it away.
 */
/** Where a SIAC keeps its battery's state: read after the punches, and optional. */
const SIAC_BATTERY_BLOCK = 3;

async function readCard(number: number, family: string) {
  if (readingCards.has(number) || readAndStillOn.has(number)) return;
  readingCards.add(number);
  try {
    let card: SiCard | null = null;
    if (family === "si5") {
      const reply = await command(GET_CARD5);
      if (reply.data.length !== 2 + 128) throw new Error(`an SI5 readout of ${reply.data.length} bytes`);
      const data = await nextStep({ family, number, si5: hex(reply.data.subarray(2)) });
      card = data.card ?? null;
    } else {
      const get = family === "si6" ? GET_CARD6 : GET_CARD8_PLUS;
      const blocks: { block: number; data: string }[] = [];
      // Blocks the station would not give; only an optional one may end up here (a SIAC's
      // battery) — the decoder never stops asking for a block that holds punches.
      const unreadable: number[] = [];
      for (let round = 0; round < 5 && !card; round += 1) {
        const data = await nextStep({ family, number, blocks, unreadable });
        if (data.card) card = data.card;
        for (const block of data.need ?? []) {
          try {
            blocks.push({ block, data: hex(await readBlock(get, block)) });
          } catch (err) {
            if (block !== SIAC_BATTERY_BLOCK || unreadable.includes(block)) throw err;
            unreadable.push(block);
          }
        }
      }
    }
    if (!card) throw new Error("the card could not be read");
    record({ type: "card_read", card });
    readAndStillOn.add(number);
    // A beep that failed has not undone the read, and is said rather than swallowed: the person
    // holding the card was not told to take it away, and the desk should know why.
    await command(BEEP, [BEEPS_ON_READ]).catch((err: Error) => {
      record({ type: "error", message: `card ${number} read, but the station did not beep: ${err.message}` });
    });
  } catch (err) {
    const message = (err as { response?: { data?: unknown }; message?: string }).response?.data ?? (err as Error).message;
    record({ type: "error", message: `card ${number}: ${String(message)}` });
  } finally {
    readingCards.delete(number);
  }
}

/** A card's memory as the server sends an invented one (`invent_readout`'s `memory`), hex. */
export interface CardMemory {
  family: string;
  number: number;
  si5?: string;
  blocks?: { block: number; data: string }[];
}

/**
 * Reads a card from memory handed over rather than from a station: the loop {@link readCard}
 * runs — the decoder asking for blocks until it has the card — with each block answered from
 * `memory` instead of the cable. What an invented run goes through, so it costs the page what a
 * real one does.
 */
export async function readCardFrom(memory: CardMemory): Promise<SiCard> {
  if (memory.si5) {
    const data = await nextStep({ family: memory.family, number: memory.number, si5: memory.si5 });
    if (!data.card) throw new Error("the card could not be read");
    return data.card;
  }
  const blocks: { block: number; data: string }[] = [];
  for (let round = 0; round < 4; round += 1) {
    const data = await nextStep({ family: memory.family, number: memory.number, blocks });
    if (data.card) return data.card;
    for (const block of data.need ?? [])
      // A block the card does not use reads as erased memory, as it would off a station.
      blocks.push({ block, data: memory.blocks?.find((b) => b.block === block)?.data ?? "ee".repeat(128) });
  }
  throw new Error("the card could not be read");
}

/** Opens the port at `baudRate` and starts the loop that hears the station. */
async function openAt(chosen: SerialPortLike, baudRate: number) {
  await chosen.open({ baudRate });
  port = chosen;
  stopping = false;
  set({ connected: true });

  const decoder = new FrameDecoder();
  const stream = chosen.readable;
  if (!stream) throw new Error("that port cannot be read from");
  const reader = stream.getReader();
  reading = reader;

  // The read loop runs until the port is closed or the cable is pulled. A frame answering
  // the command being waited for goes to it; everything else is the station speaking.
  void (async () => {
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        if (value) decoder.push(value);
        for (;;) {
          const item = decoder.next();
          if (!item) break;
          if (item.kind === "frame") {
            if (waiting && waiting.command === item.frame.command) {
              const { resolve } = waiting;
              waiting = null;
              resolve(item.frame);
              continue;
            }
            const event = interpret(item.frame);
            if (event) {
              if (event.type === "card_removed") readAndStillOn.delete(event.number);
              // A repeat of a card already read and still lying there is not news.
              if (event.type === "card_inserted" && readAndStillOn.has(event.number)) continue;
              if (event.type === "punch") {
                void recordPunch(item.frame);
                continue;
              }
              record(event);
              if (event.type === "card_inserted") void readCard(event.number, event.family);
            }
          } else if (item.kind === "nak" && waiting) {
            const { reject } = waiting;
            waiting = null;
            reject(new Error("the station refused the request"));
          } else if (item.kind === "error") {
            record({ type: "error", message: item.message });
          }
        }
      }
    } catch (err) {
      if (!stopping) {
        set({ error: (err as Error).message });
        record({ type: "error", message: (err as Error).message });
      }
    } finally {
      // Only this loop's own end: one replaced by a reopen at another baud rate is not the
      // station going away.
      if (reading === reader || reading === null) set({ connected: false });
    }
  })();
}

async function connect(baudRate: number, options?: { pick?: boolean }) {
  set({ error: null });
  if (browserStationUnavailable()) return;
  try {
    const serial = serialHere();
    if (!serial) return;
    // A port granted on an earlier visit can be opened straight away. Only a *new* one
    // needs the picker, which the browser will only show on a click — that permission
    // model is a feature, and remembering what it already granted is the half of it
    // that makes the screen useful.
    // Never the slip printer's port, which this origin holds as well (`lib/serialPorts.ts`).
    const granted = options?.pick ? [] : (await serial.getPorts().catch(() => [])).filter((p) => !isThePrinterPort(p));
    const chosen = granted[0] ?? (await serial.requestPort());
    set({ events: [] });
    await openAt(chosen, baudRate);
    await probe(chosen, baudRate);
  } catch (err) {
    // The person closing the picker without choosing is not a fault, and is not said as one.
    if (!chooserWasClosed(err)) set({ error: (err as Error).message });
    await disconnect();
  }
}

async function setClock() {
  const writable = port?.writable;
  if (!writable) {
    set({ error: "no station is connected to this browser" });
    return;
  }
  const writer = writable.getWriter();
  try {
    await writer.write(encodeFrame({ command: CMD_SET_TIME, data: setTimePayload(new Date()) }));
  } catch (err) {
    set({ error: (err as Error).message });
  } finally {
    writer.releaseLock();
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useBrowserStation(baudRate = 38400): BrowserStation {
  const unavailable = browserStationUnavailable();
  const snapshot = useSyncExternalStore(subscribe, () => state, () => state);

  // What this browser has been given before, asked once a page — not once per screen showing
  // the station. Exactly one, already permitted: open it.
  useEffect(() => {
    if (unavailable || askedForRemembered) return;
    askedForRemembered = true;
    void serialHere()
      ?.getPorts()
      .then((all) => {
        // The slip printer's port is not a station remembered.
        const ports = all.filter((p) => !isThePrinterPort(p));
        set({ remembered: ports.length > 0 });
        if (ports.length === 1 && !port) void connect(baudRate);
      })
      .catch(() => {});
  }, [baudRate, unavailable]);

  return {
    supported: unavailable === null,
    remembered: snapshot.remembered,
    unavailable,
    connected: snapshot.connected || snapshot.bluetooth,
    bluetooth: snapshot.bluetooth,
    error: snapshot.error,
    events: snapshot.events,
    station: snapshot.station,
    problems: snapshot.problems,
    baud: snapshot.baud,
    connect: (options) => connect(baudRate, options),
    readBackup,
    disconnect,
    setClock,
  };
}

// A page that goes away lets the port go, or the next tab finds it held by a page nobody is
// looking at.
if (typeof window !== "undefined") window.addEventListener("pagehide", () => void disconnect());
