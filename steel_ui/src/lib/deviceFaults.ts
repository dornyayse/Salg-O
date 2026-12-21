/**
 * **What went wrong with a device, in a person's terms.** A browser's device features — Web
 * Serial, WebUSB, Web Bluetooth — fail in their own words ("Failed to execute 'requestDevice'
 * on 'USB': No device selected."), which name the call and not what to do. The stations and
 * printers a page drives keep the browser's message; this reads it, where it is shown
 * (`components/DeviceFault.tsx`), into one of a few kinds a sentence exists for.
 */
export type DeviceFaultKind =
  | "closed" // the chooser was closed without choosing: nothing went wrong
  | "held" // the system, a driver or another program has the device
  | "portBusy" // a serial port another tab or program has open
  | "gone" // unplugged, switched off, out of power
  | "bluetoothOff"
  | "outOfReach" // a Bluetooth device that did not answer
  | "silent" // connected, and nothing came back
  | "notConnected"
  | "unsupported"
  | "other";

const KINDS: [DeviceFaultKind, RegExp][] = [
  ["closed", /no (device|port) selected|user cancell?ed|chooser/i],
  ["bluetoothOff", /bluetooth adapter (is )?not available|bluetooth is (switched |turned )?off|adapter is off/i],
  ["held", /access denied|securityerror|unable to claim|claiminterface|in use by|protected (interface )?class/i],
  ["portBusy", /failed to open serial port|port is already open|already open/i],
  ["outOfReach", /gatt|connection attempt failed|out of range|not in range|unreachable/i],
  ["gone", /device (has been|was) lost|has been disconnected|was disconnected|device unavailable|transfer error|networkerror|the device (is|has) (gone|disconnected)|not plugged in/i],
  ["silent", /did not answer|no answer|did not describe itself|timed out|timeout|refused the request/i],
  ["notConnected", /not connected|no station is connected/i],
  ["unsupported", /has no web (serial|bluetooth)|has no webusb|not supported|notsupportederror/i],
];

/** Which kind a failure is, from what the browser said. */
export function deviceFaultKind(message: string): DeviceFaultKind {
  return KINDS.find(([, pattern]) => pattern.test(message))?.[0] ?? "other";
}

/** A failure's own words, whatever was thrown. */
export function faultMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Whether somebody only closed the browser's chooser without picking a device — which is a
 * decision, and is never shown as an error.
 */
export function chooserWasClosed(error: unknown): boolean {
  return deviceFaultKind(faultMessage(error)) === "closed";
}
