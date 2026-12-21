/**
 * **The printers a page drives itself**, by the browser feature each goes through: Web
 * Bluetooth (`webBlePrinter.ts`), Web Serial (`webSerialPrinter.ts`), WebUSB
 * (`webUsbPrinter.ts`). One at a time — whichever is chosen — so they share one connection
 * state (`bluetoothPrinterState.ts`) and one set of controls. Each module is its own chunk,
 * loaded when its printer is chosen.
 */
export type PagePrinterKind = "bluetooth" | "serial" | "usb";

/** The remembered choice for each: no address any platform could name. */
export const PAGE_PRINTERS: Record<PagePrinterKind, string> = {
  bluetooth: "webble:printer",
  serial: "webserial:printer",
  usb: "webusb:printer",
};

/** Which of them a remembered choice is; none for any other printer. */
export function pagePrinterKind(address: string | null | undefined): PagePrinterKind | null {
  return (Object.keys(PAGE_PRINTERS) as PagePrinterKind[]).find((kind) => PAGE_PRINTERS[kind] === address) ?? null;
}

/** The chooser, a click: answers the printer's name. */
export async function connectPagePrinter(kind: PagePrinterKind): Promise<string> {
  if (kind === "serial") return (await import("./webSerialPrinter")).connectSerialPrinter();
  if (kind === "usb") return (await import("./webUsbPrinter")).connectUsbPrinter();
  return (await import("./webBlePrinter")).connectBluetoothPrinter();
}

export async function disconnectPagePrinter(kind: PagePrinterKind) {
  if (kind === "serial") (await import("./webSerialPrinter")).disconnectSerialPrinter();
  else if (kind === "usb") (await import("./webUsbPrinter")).disconnectUsbPrinter();
  else (await import("./webBlePrinter")).disconnectBluetoothPrinter();
}

/** Connects the chosen one again with no click, where the browser kept the permission. */
export async function reconnectPagePrinter(kind: PagePrinterKind, name: string | null): Promise<boolean> {
  if (kind === "serial") return (await import("./webSerialPrinter")).reconnectSerialPrinter();
  if (kind === "usb") return (await import("./webUsbPrinter")).reconnectUsbPrinter();
  return (await import("./webBlePrinter")).reconnectBluetoothPrinter(name);
}

export async function printOnPagePrinter(kind: PagePrinterKind, bytes: Uint8Array, name: string | null) {
  if (kind === "serial") return (await import("./webSerialPrinter")).printOverSerial(bytes);
  if (kind === "usb") return (await import("./webUsbPrinter")).printOverUsb(bytes);
  return (await import("./webBlePrinter")).printOverBluetooth(bytes, name);
}
