import { chooserWasClosed } from "@/lib/deviceFaults";
import { bluetoothPrinterState, setBluetoothPrinterState as set } from "./bluetoothPrinterState";

/**
 * A Bluetooth Low Energy thermal printer driven by the page itself (Web Bluetooth) — slips with
 * no app installed, in Chrome or Edge on a laptop or an Android phone. The bytes are the same
 * ESC/POS the apps send (`print/escpos.ts`, `docToEscPos.ts`); this is only the radio.
 *
 * **Which printers.** Only those with a BLE write characteristic — many cheap 58 mm ones, not
 * every model; a Classic-only (SPP) printer does not appear here. The browser's chooser lists
 * any device nearby, and the page then looks for a writable characteristic among the services
 * such printers are known to use ([`SERVICES`]).
 *
 * **Connecting.** Choosing a device needs a click; after that the browser remembers that this
 * site may use it, and a reloaded page asks for it back ([`reconnectBluetoothPrinter`],
 * `navigator.bluetooth.getDevices`) and connects with no click — where the browser offers that
 * (Chrome with the new Bluetooth permissions; elsewhere a reload needs "Connect" again). A link
 * that dropped is reconnected the same way. The printer pill says which
 * (`bluetoothPrinterState.ts`).
 *
 * **Writing.** In chunks: with response where the printer offers it (the browser splits a long
 * write itself), otherwise twenty bytes at a time — every BLE link carries that — with a short
 * pause so a printer with a small buffer is not overrun.
 */

/** Services BLE thermal printers are known to put their write characteristic in. */
const SERVICES = [
  "000018f0-0000-1000-8000-00805f9b34fb", // the common generic one (2AF1 to write)
  "e7810a71-73ae-499d-8c15-faa9aef0c3f2", // Xprinter and kin
  "49535343-fe7d-4ae5-8fa9-9fafd205e455", // Microchip/ISSC transparent UART
  "0000ff00-0000-1000-8000-00805f9b34fb",
  "0000ffe0-0000-1000-8000-00805f9b34fb", // HM-10 style modules
  "6e400001-b5a3-f393-e0a9-e50e24dcca9e", // Nordic UART
];

/** Bytes per write when the printer only takes writes without response. */
const SMALL_CHUNK = 20;
/** Bytes per write with response; the browser splits a long one into prepared writes. */
const LARGE_CHUNK = 180;
/** Pause between unacknowledged chunks, in milliseconds. */
const PAUSE_MS = 8;

interface Properties {
  write: boolean;
  writeWithoutResponse: boolean;
}
interface Characteristic {
  uuid: string;
  properties: Properties;
  writeValueWithResponse(value: BufferSource): Promise<void>;
  writeValueWithoutResponse(value: BufferSource): Promise<void>;
}
interface Service {
  getCharacteristics(): Promise<Characteristic[]>;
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
interface Bluetooth {
  requestDevice(options: { acceptAllDevices: true; optionalServices: string[] }): Promise<Device>;
  /** The devices this site was allowed before — absent where the browser does not keep them. */
  getDevices?(): Promise<Device[]>;
}

let device: Device | null = null;
let target: Characteristic | null = null;

function bluetooth(): Bluetooth | undefined {
  return (navigator as unknown as { bluetooth?: Bluetooth }).bluetooth;
}

/** Whether this page can reach a Bluetooth printer at all. */
export function bluetoothPrintingHere(): boolean {
  return typeof window !== "undefined" && window.isSecureContext && Boolean(bluetooth());
}

/** The writable characteristic of a connected printer, from the known services. */
async function findTarget(server: GattServer): Promise<Characteristic> {
  for (const uuid of SERVICES) {
    try {
      const service = await server.getPrimaryService(uuid);
      const characteristics = await service.getCharacteristics();
      const writable = characteristics.find((c) => c.properties.write || c.properties.writeWithoutResponse);
      if (writable) return writable;
    } catch {
      // Not this printer's service.
    }
  }
  throw new Error("this device has no Bluetooth printing service steel knows");
}

/** Devices whose disconnection is already listened for. */
const watched = new WeakSet<Device>();

async function attach(chosen: Device) {
  if (!watched.has(chosen)) {
    watched.add(chosen);
    chosen.addEventListener("gattserverdisconnected", () => {
      if (device !== chosen) return;
      target = null;
      set({ connected: false });
    });
  }
  const server = await chosen.gatt?.connect();
  if (!server) throw new Error("the printer did not accept a connection");
  target = await findTarget(server);
  device = chosen;
  set({ name: chosen.name ?? "Bluetooth printer", connected: true, error: null });
}

/** Asks the browser for a printer — its chooser needs a click — and connects to it. */
export async function connectBluetoothPrinter(): Promise<string> {
  const api = bluetooth();
  if (!api) throw new Error("this browser has no Bluetooth");
  set({ connecting: true, error: null });
  try {
    const chosen = await api.requestDevice({ acceptAllDevices: true, optionalServices: SERVICES });
    released = false;
    await attach(chosen);
    return bluetoothPrinterState().name ?? "Bluetooth printer";
  } catch (err) {
    const message = (err as Error).message;
    if (!chooserWasClosed(err)) set({ error: message });
    throw err;
  } finally {
    set({ connecting: false });
  }
}

export function disconnectBluetoothPrinter() {
  released = true;
  device?.gatt?.disconnect();
  device = null;
  target = null;
  set({ name: null, connected: false });
}

let reconnecting: Promise<boolean> | null = null;
/** Let go with "Disconnect": not taken back until somebody connects again. */
let released = false;

/**
 * Connects again, with no click, to the printer this site was allowed before — the one named
 * `name`, or the only one. `false` when the browser keeps no such permission or the printer is
 * not in range; the pill stays amber and "Connect" is the way.
 */
export function reconnectBluetoothPrinter(name: string | null): Promise<boolean> {
  reconnecting ??= (async () => {
    try {
      if (target) return true;
      if (released) return false;
      let candidate = device;
      if (!candidate) {
        const devices = (await bluetooth()?.getDevices?.()) ?? [];
        candidate = devices.find((d) => name && d.name === name) ?? (devices.length === 1 ? devices[0] : null);
      }
      if (!candidate) return false;
      set({ connecting: true, name: candidate.name ?? name });
      await attach(candidate);
      return true;
    } catch {
      return false;
    } finally {
      set({ connecting: false });
      reconnecting = null;
    }
  })();
  return reconnecting;
}

/** Sends the slip's bytes, reconnecting first if the link dropped or the page was reloaded. */
export async function printOverBluetooth(bytes: Uint8Array, name: string | null = null) {
  if (!target && !(await reconnectBluetoothPrinter(name))) {
    throw new Error("the Bluetooth printer is not connected: switch it on, then press Connect in the printer settings");
  }
  const characteristic = target;
  if (!characteristic) throw new Error("the Bluetooth printer is not connected");
  const withResponse = characteristic.properties.write;
  const chunk = withResponse ? LARGE_CHUNK : SMALL_CHUNK;
  for (let at = 0; at < bytes.length; at += chunk) {
    // A copy rather than a view: each write owns its own buffer.
    const piece = bytes.slice(at, Math.min(at + chunk, bytes.length)) as Uint8Array<ArrayBuffer>;
    if (withResponse) {
      await characteristic.writeValueWithResponse(piece);
    } else {
      await characteristic.writeValueWithoutResponse(piece);
      await new Promise((resolve) => setTimeout(resolve, PAUSE_MS));
    }
  }
}

if (typeof window !== "undefined") window.addEventListener("pagehide", () => device?.gatt?.disconnect());
