import { chooserWasClosed } from "@/lib/deviceFaults";
import { useSyncExternalStore } from "react";

import type { SiCard } from "@/api/station";
import { bluetoothFeed } from "@/api/browserStation";
import { bluetooth, readerBtUnavailable } from "@/api/readerBtAvailable";
import { readerBt } from "@/lib/readerBtWasm";

/**
 * A SPORTident **Reader BT** reached from the page over Web Bluetooth — a card reader with no
 * cable, no driver and no app, in Chrome or Edge on a laptop or an Android phone.
 *
 * The page owns the Bluetooth connection; the protocol is `steel_si::reader_bt` built to
 * WebAssembly (`readerBt` in `lib/siCardWasm.ts`): what to write where, and what each
 * notification says. Reads go into the page station's events (`bluetoothFeed`), so they are
 * filed, assigned and printed exactly as a cable station's are.
 *
 * Connected: AUTOSEND is switched on (it resets with every connection), so a card held to the
 * reader arrives as a complete readout with no request; on a reader too old for AUTOSEND the
 * card-in notice is answered with a readout request instead. Each kept read is answered with
 * the reader's OK feedback, which it does not give by itself in readout mode.
 *
 * `readMemory` downloads the reader's own backup — every card it read in each session — for
 * the reads a page that was closed, asleep or out of range never received.
 */

interface Characteristic {
  uuid: string;
  value?: DataView | null;
  startNotifications(): Promise<Characteristic>;
  readValue(): Promise<DataView>;
  writeValueWithResponse(value: BufferSource): Promise<void>;
  addEventListener(
    type: "characteristicvaluechanged",
    listener: (event: Event) => void,
  ): void;
}
interface Service {
  getCharacteristic(uuid: string): Promise<Characteristic>;
}
interface GattServer {
  connected: boolean;
  connect(): Promise<GattServer>;
  disconnect(): void;
  getPrimaryService(uuid: string): Promise<Service>;
}
interface Device {
  name?: string;
  gatt?: GattServer;
  addEventListener(type: "gattserverdisconnected", listener: () => void): void;
}
export interface Bluetooth {
  requestDevice(options: {
    filters: object[];
    optionalServices: string[];
  }): Promise<Device>;
}

interface Gatt {
  services: string[];
  scan_for: string;
  name_prefix: string;
  characteristics: {
    name: string;
    uuid: string;
    service: string;
    notifies: boolean;
  }[];
}

export interface ReaderInfo {
  serial_number: number;
  sw_version: string;
}

/** One session of the reader's memory, from its table. */
export interface ReaderSession {
  session: number;
  readouts: number;
}

interface State {
  connected: boolean;
  connecting: boolean;
  name: string | null;
  battery: number | null;
  info: ReaderInfo | null;
  error: string | null;
}

let state: State = {
  connected: false,
  connecting: false,
  name: null,
  battery: null,
  info: null,
  error: null,
};
const listeners = new Set<() => void>();
const set = (patch: Partial<State>) => {
  state = { ...state, ...patch };
  for (const listener of listeners) listener();
};

let device: Device | null = null;
const characteristics = new Map<string, Characteristic>();
/** Whoever is waiting for the next message of a kind — a session page, a session's data. */
const awaiting = new Map<string, (answer: Record<string, unknown>) => void>();


export { readerBtUnavailable } from "@/api/readerBtAvailable";

const unhex = (text: string) =>
  new Uint8Array((text.match(/../g) ?? []).map((b) => Number.parseInt(b, 16)));
const hexOf = (view: DataView) =>
  Array.from(
    new Uint8Array(view.buffer, view.byteOffset, view.byteLength),
    (b) => b.toString(16).padStart(2, "0"),
  ).join("");

async function call(request: {
  op: string;
  [key: string]: unknown;
}): Promise<Record<string, unknown>> {
  const answer = await readerBt(request);
  if (!answer) throw new Error("the Reader BT decoder did not load");
  if (typeof answer.error === "string") throw new Error(answer.error);
  return answer;
}

/** Writes one request to the characteristic it belongs to. */
async function send(request: { kind: string; [key: string]: unknown }) {
  const encoded = await call({ op: "encode", request });
  const characteristic = characteristics.get(encoded.characteristic as string);
  if (!characteristic) throw new Error("the reader is not connected");
  const bytes = unhex(encoded.data as string);
  await characteristic.writeValueWithResponse(bytes);
}

async function onNotification(name: string, view: DataView) {
  let answer: Record<string, unknown>;
  try {
    answer = await call({
      op: "notify",
      characteristic: name,
      data: hexOf(view),
    });
  } catch (err) {
    bluetoothFeed.record({
      type: "error",
      message: `Reader BT: ${(err as Error).message}`,
    });
    return;
  }
  if (typeof answer.battery === "number") {
    set({ battery: answer.battery });
    return;
  }
  const message = answer.message as Record<string, unknown> | undefined;
  if (!message) return;
  const kind = message.message as string;
  const waiter = awaiting.get(kind);
  if (waiter) {
    awaiting.delete(kind);
    waiter(answer);
    return;
  }
  switch (kind) {
    case "card_state": {
      const number = message.card_number as number;
      if (message.inserted) {
        bluetoothFeed.record({
          type: "card_inserted",
          number,
          family: "reader_bt",
        });
        // With AUTOSEND the readout follows by itself and this notice is never sent; without
        // it (firmware before 2.0.0), the card has to be asked for.
        await send({ kind: "read_card", complete: false }).catch(() => {});
      } else {
        bluetoothFeed.record({ type: "card_removed", number });
      }
      break;
    }
    case "readout": {
      const card = answer.card as SiCard | undefined;
      if (!card) break;
      bluetoothFeed.record({ type: "card_read", card });
      // The reader gives no feedback of its own in readout mode: this is the beep that tells
      // the runner they may go.
      await send({ kind: "feedback", feedback: "ok" }).catch(() => {});
      break;
    }
    case "device_info":
      set({
        info: {
          serial_number: message.serial_number as number,
          sw_version: message.sw_version as string,
        },
      });
      break;
  }
}

/** Asks the browser for a Reader BT (its chooser needs a click) and starts reading cards from it. */
export async function connectReaderBt() {
  const api = bluetooth();
  if (!api) throw new Error("this browser has no Bluetooth");
  set({ connecting: true, error: null });
  try {
    const gatt = (await call({ op: "gatt" })) as unknown as Gatt;
    const chosen = await api.requestDevice({
      filters: [
        { services: [gatt.scan_for] },
        { namePrefix: gatt.name_prefix },
      ],
      optionalServices: gatt.services,
    });
    const server = await chosen.gatt?.connect();
    if (!server) throw new Error("the reader did not accept a connection");
    device = chosen;
    characteristics.clear();
    await call({ op: "reset" });
    for (const c of gatt.characteristics) {
      try {
        const service = await server.getPrimaryService(c.service);
        const characteristic = await service.getCharacteristic(c.uuid);
        characteristics.set(c.name, characteristic);
        if (c.notifies) {
          characteristic.addEventListener(
            "characteristicvaluechanged",
            (event) => {
              const value = (event.target as unknown as Characteristic).value;
              if (value) void onNotification(c.name, value);
            },
          );
          await characteristic.startNotifications();
        }
      } catch {
        // The battery service is optional; the card and settings ones are checked below.
      }
    }
    if (
      !characteristics.has("card_data") ||
      !characteristics.has("card_state")
    ) {
      server.disconnect();
      throw new Error(
        "this is not a Reader BT, or its card service is missing",
      );
    }
    chosen.addEventListener("gattserverdisconnected", () => {
      device = null;
      characteristics.clear();
      set({ connected: false, battery: null });
      bluetoothFeed.connected(false);
    });
    set({ connected: true, name: chosen.name ?? "Reader BT" });
    bluetoothFeed.connected(true, null);
    await send({ kind: "set_autosend", enabled: true }).catch(() => {});
    await send({ kind: "read_device_info" }).catch(() => {});
    const battery = characteristics.get("battery_level");
    if (battery) {
      const value = await battery.readValue().catch(() => null);
      if (value && value.byteLength > 0) set({ battery: value.getUint8(0) });
    }
  } catch (err) {
    const message = (err as Error).message;
    // Closing the chooser is not an error worth showing.
    if (!chooserWasClosed(err)) set({ error: message });
    throw err;
  } finally {
    set({ connecting: false });
  }
}

export function disconnectReaderBt() {
  device?.gatt?.disconnect();
}

function next(
  kind: string,
  timeoutMs = 15_000,
): Promise<Record<string, unknown>> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      awaiting.delete(kind);
      reject(new Error("the reader did not answer"));
    }, timeoutMs);
    awaiting.set(kind, (answer) => {
      clearTimeout(timer);
      resolve(answer);
    });
  });
}

/** The reader's session table, newest first: every page of it. */
export async function readerSessions(): Promise<ReaderSession[]> {
  const sessions: ReaderSession[] = [];
  for (let page = 0, pages = 1; page < pages && page < 64; page += 1) {
    const answer = next("session_page");
    await send({ kind: "read_sessions", page });
    const message = (await answer).message as Record<string, unknown>;
    pages = message.total_pages as number;
    for (const entry of message.entries as {
      session: number;
      readouts: number;
    }[]) {
      sessions.push({ session: entry.session, readouts: entry.readouts });
    }
  }
  return sessions;
}

/** Every card the reader keeps from one session, as the cards a station read would give. */
export async function readerSessionCards(session: number): Promise<SiCard[]> {
  const answer = next("session_data", 60_000);
  await send({ kind: "read_session", session });
  return ((await answer).cards as SiCard[] | undefined) ?? [];
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The reader's state as it is now, outside React — for a handler deciding what to turn off. */
export function readerBtState() {
  return state;
}

export function useReaderBt() {
  const snapshot = useSyncExternalStore(
    subscribe,
    () => state,
    () => state,
  );
  return { ...snapshot, unavailable: readerBtUnavailable() };
}

if (typeof window !== "undefined")
  window.addEventListener("pagehide", () => disconnectReaderBt());
