import { chooserWasClosed } from "@/lib/deviceFaults";
import { can } from "@/lib/environment";

import { bluetoothPrinterState as state, setBluetoothPrinterState as set } from "./bluetoothPrinterState";

/**
 * A slip printer on a cable, driven by the page through **WebUSB** — for Chrome on Android, and
 * Chrome or Edge on Linux, macOS and ChromeOS, with no app installed. A printer of the USB
 * printer class takes raw bytes on one bulk endpoint, so this claims that interface and writes
 * the apps' ESC/POS to it (the apps do the same: `tauri-plugin-si-usb`, `usb_printer.rs`).
 *
 * **Not on Windows**: its printer driver owns the device and the browser may not take it, so
 * claiming fails there — Web Serial (`webSerialPrinter.ts`) is the route on Windows, for a
 * printer that offers a COM port or is paired over Bluetooth.
 *
 * **Connecting.** The chooser needs a click once; the site may then open the device again by
 * itself (`navigator.usb.getDevices`), so a reload reconnects with no click.
 *
 * **Untried on a real printer.**
 */

const PRINTER_CLASS = 7;
const CHUNK = 4096;

interface Endpoint {
  endpointNumber: number;
  direction: "in" | "out";
  type: "bulk" | "interrupt" | "isochronous";
}
interface Alternate {
  interfaceClass: number;
  endpoints: Endpoint[];
}
interface UsbInterface {
  interfaceNumber: number;
  alternate: Alternate;
  claimed: boolean;
}
interface UsbDevice {
  productName?: string;
  manufacturerName?: string;
  vendorId: number;
  productId: number;
  opened: boolean;
  configuration: { interfaces: UsbInterface[] } | null;
  open(): Promise<void>;
  close(): Promise<void>;
  selectConfiguration(value: number): Promise<void>;
  claimInterface(number: number): Promise<void>;
  transferOut(endpoint: number, data: BufferSource): Promise<{ status: string; bytesWritten: number }>;
}
interface Usb {
  requestDevice(options: { filters: { classCode: number }[] }): Promise<UsbDevice>;
  getDevices(): Promise<UsbDevice[]>;
  addEventListener?(type: "disconnect", listener: (event: { device: UsbDevice }) => void): void;
}

function usb(): Usb | undefined {
  return typeof navigator === "undefined" ? undefined : (navigator as unknown as { usb?: Usb }).usb;
}

/** Whether this page may drive a printer on a cable: a browser with WebUSB, not an app. */
export function usbPrintingHere(): boolean {
  return typeof window !== "undefined" && window.isSecureContext && can.useBrowserSerial() && Boolean(usb());
}

let held: { device: UsbDevice; out: number } | null = null;
let watching = false;

/** Where a printer takes bytes: its printer-class interface and that interface's bulk endpoint out. */
function pipe(device: UsbDevice) {
  for (const face of device.configuration?.interfaces ?? []) {
    if (face.alternate.interfaceClass !== PRINTER_CLASS) continue;
    const out = face.alternate.endpoints.find((e) => e.direction === "out" && e.type === "bulk");
    if (out) return { face, out: out.endpointNumber };
  }
  return null;
}

async function open(device: UsbDevice) {
  if (!device.opened) await device.open();
  if (!device.configuration) await device.selectConfiguration(1);
  const found = pipe(device);
  if (!found) throw new Error("That device is not a printer the page can send a slip to.");
  if (!found.face.claimed) await device.claimInterface(found.face.interfaceNumber);
  held = { device, out: found.out };
  const api = usb();
  if (api && !watching) {
    watching = true;
    api.addEventListener?.("disconnect", (event) => {
      if (held?.device === event.device) {
        held = null;
        set({ connected: false });
      }
    });
  }
  set({ name: device.productName || device.manufacturerName || "USB printer", connected: true, error: null });
}

async function drop() {
  const was = held;
  held = null;
  set({ connected: false });
  try {
    await was?.device.close();
  } catch {
    // Already gone.
  }
}

/** The browser's chooser — a click — then the printer, claimed. Answers its name. */
export async function connectUsbPrinter(): Promise<string> {
  const api = usb();
  if (!api) throw new Error("This browser has no WebUSB.");
  set({ connecting: true, error: null });
  try {
    await drop();
    await open(await api.requestDevice({ filters: [{ classCode: PRINTER_CLASS }] }));
    return state().name ?? "USB printer";
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    if (!chooserWasClosed(e)) set({ error: message });
    throw e;
  } finally {
    set({ connecting: false });
  }
}

export function disconnectUsbPrinter() {
  void drop();
  set({ name: null });
}

/** Opens a printer this site was given before, with no click. False: none, or it would not open. */
export async function reconnectUsbPrinter(): Promise<boolean> {
  const api = usb();
  if (!api || held) return Boolean(held);
  const devices = await api.getDevices().catch(() => []);
  for (const device of devices) {
    set({ connecting: true });
    try {
      await open(device);
      return true;
    } catch {
      // Not a printer, or held by something else: the next one.
    } finally {
      set({ connecting: false });
    }
  }
  return false;
}

export async function printOverUsb(bytes: Uint8Array) {
  if (!held && !(await reconnectUsbPrinter())) throw new Error("The printer is not connected: press Connect in the printer card.");
  const to = held;
  if (!to) return;
  try {
    for (let at = 0; at < bytes.length; at += CHUNK) {
      const sent = await to.device.transferOut(to.out, bytes.slice(at, at + CHUNK));
      if (sent.status !== "ok") throw new Error(`The printer stopped taking the slip (${sent.status}): is it out of paper?`);
    }
  } catch (e) {
    await drop();
    throw e;
  }
}
