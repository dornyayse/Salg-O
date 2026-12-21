/**
 * **Whose serial port is whose.** A browser hands a page every port it was ever given, with
 * nothing to say what is on the end of one. Two things here open ports by themselves — the
 * station (`api/browserStation.ts`) and the slip printer (`print/webSerialPrinter.ts`) — and
 * each must leave the other's alone: a station's probe sent to a printer prints rubbish and
 * holds its port, and a slip sent to a station is noise on the reader.
 */

/** Where the printer's port is remembered: its signature, written when it is connected. */
export const PRINTER_PORT_KEY = "steel.printer.serial.port";

/** Silicon Labs' vendor id: the bridge in a SPORTident station. Never a printer's port. */
const STATION_VENDOR = 0x10c4;

interface PortInfo {
  usbVendorId?: number;
  usbProductId?: number;
  bluetoothServiceClassId?: string | number;
}
/** Any port: what it says of itself is asked for, and a port that says nothing is nobody's. */
const infoOf = (port: object): PortInfo => (port as { getInfo?: () => PortInfo }).getInfo?.() ?? {};

/** A port as the browser describes it: enough to find the same one among those granted. */
export function portSignature(port: object): string {
  const info = infoOf(port);
  if (info.usbVendorId != null) return `usb:${info.usbVendorId}:${info.usbProductId}`;
  return info.bluetoothServiceClassId != null ? `bt:${info.bluetoothServiceClassId}` : "port";
}

/** Whether a port is a station's by what it says it is. */
export function isAStationPort(port: object): boolean {
  return infoOf(port).usbVendorId === STATION_VENDOR;
}

/** Whether a port is the one the slip printer was connected on. */
export function isThePrinterPort(port: object): boolean {
  try {
    const kept = localStorage.getItem(PRINTER_PORT_KEY);
    return kept !== null && !isAStationPort(port) && portSignature(port) === kept;
  } catch {
    return false;
  }
}
