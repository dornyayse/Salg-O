import { chooserWasClosed } from "@/lib/deviceFaults";
import { can } from "@/lib/environment";
import { isAStationPort, portSignature, PRINTER_PORT_KEY } from "@/lib/serialPorts";

import { bluetoothPrinterState as state, setBluetoothPrinterState as set } from "./bluetoothPrinterState";

/**
 * A slip printer the page drives through **Web Serial** — the one browser route that works on
 * Windows, and the one that reaches a **Bluetooth Classic** printer (the common cheap ones, the
 * SPORTident printer): the system offers a paired one as a serial port, and Chrome lists it
 * beside the cabled ones. Also a USB printer whose driver makes a COM port. The bytes are the
 * apps' ESC/POS; this is only the port. Chrome and Edge; Firefox on a computer from 151.
 *
 * **Connecting.** The browser's chooser needs a click once. After that the site may open the
 * port again by itself (`navigator.serial.getPorts`), so a reloaded page reconnects with no
 * click — which Web Bluetooth does only patchily. The state is the page's one printer state
 * (`bluetoothPrinterState.ts`), shared with the other two page-driven printers.
 *
 * **Speed.** A Bluetooth port ignores it, a USB one mostly does; a printer on a real serial
 * cable does not, and prints rubbish at the wrong one ([`serialBaud`], chosen beside Connect).
 *
 * **Untried on a real printer.**
 */

/** The standard Serial Port Profile, which a Bluetooth Classic printer offers. */
const SPP = "00001101-0000-1000-8000-00805f9b34fb";
/** Bytes a write carries: small enough that a battery printer's buffer is not overrun. */
const CHUNK = 512;
const BAUD_KEY = "steel.printer.serial.baud";
const PORT_KEY = PRINTER_PORT_KEY;

export const SERIAL_BAUDS = [9600, 19200, 38400, 57600, 115200] as const;

interface PortInfo {
  usbVendorId?: number;
  usbProductId?: number;
  bluetoothServiceClassId?: string | number;
}
interface SerialPortLike {
  readonly writable: WritableStream<Uint8Array> | null;
  open(options: { baudRate: number }): Promise<void>;
  close(): Promise<void>;
  getInfo(): PortInfo;
  addEventListener?(type: "disconnect", listener: () => void): void;
}
interface Serial {
  requestPort(options?: { allowedBluetoothServiceClassIds?: string[] }): Promise<SerialPortLike>;
  getPorts(): Promise<SerialPortLike[]>;
}

function serial(): Serial | undefined {
  return typeof navigator === "undefined" ? undefined : (navigator as unknown as { serial?: Serial }).serial;
}

/** Whether this page may drive a printer on a serial port: a browser that has them, not an app. */
export function serialPrintingHere(): boolean {
  return typeof window !== "undefined" && window.isSecureContext && can.useBrowserSerial() && Boolean(serial());
}

export function serialBaud(): number {
  try {
    const kept = Number(localStorage.getItem(BAUD_KEY));
    if ((SERIAL_BAUDS as readonly number[]).includes(kept)) return kept;
  } catch {
    // No storage: the usual speed.
  }
  return 9600;
}

/** Changes the speed; an open port is closed, and opens again at the next slip. */
export function setSerialBaud(baud: number) {
  try {
    localStorage.setItem(BAUD_KEY, String(baud));
  } catch {
    // Holds for this page.
  }
  void drop();
}

const signature = portSignature;
const nameOf = (port: SerialPortLike) => {
  const info = port.getInfo();
  if (info.usbVendorId != null) return `USB ${info.usbVendorId.toString(16).padStart(4, "0")}:${(info.usbProductId ?? 0).toString(16).padStart(4, "0")}`;
  return info.bluetoothServiceClassId != null ? "Bluetooth" : "Serial";
};

let held: SerialPortLike | null = null;

async function drop() {
  const port = held;
  held = null;
  set({ connected: false });
  try {
    await port?.close();
  } catch {
    // Already gone.
  }
}

async function open(port: SerialPortLike) {
  await port.open({ baudRate: serialBaud() });
  held = port;
  port.addEventListener?.("disconnect", () => {
    if (held === port) {
      held = null;
      set({ connected: false });
    }
  });
  try {
    localStorage.setItem(PORT_KEY, signature(port));
  } catch {
    // Not remembered; Connect again after a reload.
  }
  set({ name: nameOf(port), connected: true, error: null });
}

/** The browser's chooser — a click — then the port, opened. Answers what to call it. */
export async function connectSerialPrinter(): Promise<string> {
  const api = serial();
  if (!api) throw new Error("This browser has no Web Serial.");
  set({ connecting: true, error: null });
  try {
    await drop();
    await open(await api.requestPort({ allowedBluetoothServiceClassIds: [SPP] }));
    return state().name ?? "Serial";
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    // Closing the chooser is not an error to show.
    if (!chooserWasClosed(e)) set({ error: message });
    throw e;
  } finally {
    set({ connecting: false });
  }
}

export function disconnectSerialPrinter() {
  try {
    localStorage.removeItem(PORT_KEY);
  } catch {
    // Nothing kept.
  }
  void drop();
  set({ name: null });
}

/** Opens the port this site was given before, with no click. False: none, or it would not open. */
export async function reconnectSerialPrinter(): Promise<boolean> {
  const api = serial();
  if (!api || held) return Boolean(held);
  let wanted: string | null = null;
  try {
    wanted = localStorage.getItem(PORT_KEY);
  } catch {
    // Any granted port, then.
  }
  // Only the port it was connected on: the one other port a site holds is as likely the
  // station's, and a slip sent there is noise on the reader (`lib/serialPorts.ts`).
  const ports = await api.getPorts().catch(() => []);
  const port = wanted === null ? undefined : ports.find((p) => !isAStationPort(p) && signature(p) === wanted);
  if (!port) return false;
  set({ connecting: true });
  try {
    await open(port);
    return true;
  } catch {
    return false;
  } finally {
    set({ connecting: false });
  }
}

export async function printOverSerial(bytes: Uint8Array) {
  if (!held && !(await reconnectSerialPrinter())) throw new Error("The printer is not connected: press Connect in the printer card.");
  const writable = held?.writable;
  if (!writable) throw new Error("The printer's port is not open for writing.");
  const writer = writable.getWriter();
  try {
    for (let at = 0; at < bytes.length; at += CHUNK) await writer.write(bytes.subarray(at, at + CHUNK));
  } catch (e) {
    // A port that failed is let go, so the next slip opens it afresh.
    writer.releaseLock();
    await drop();
    throw e;
  }
  writer.releaseLock();
}
