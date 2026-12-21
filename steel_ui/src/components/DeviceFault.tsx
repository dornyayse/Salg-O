import { defineMessages, useIntl } from "react-intl";

import { deviceFaultKind, type DeviceFaultKind } from "@/lib/deviceFaults";

const SAID = defineMessages({
  held: {
    defaultMessage: "The system would not hand the device over: its own driver or another program is holding it. Close whatever else uses it and try again.",
    description: "A device (station, printer) the browser could not take because something else holds it",
  },
  portBusy: {
    defaultMessage: "The port would not open: another tab or another program has it open. Close that and try again.",
    description: "A serial port that is already open elsewhere",
  },
  gone: {
    defaultMessage: "The device stopped answering. Is the cable in, and is it switched on?",
    description: "A device that was unplugged or switched off",
  },
  bluetoothOff: {
    defaultMessage: "Bluetooth is switched off on this device. Switch it on and try again.",
    description: "Bluetooth is not available on the computer or phone",
  },
  outOfReach: {
    defaultMessage: "The device could not be reached over Bluetooth. Switch it on, bring it nearer, and try again.",
    description: "A Bluetooth device that did not connect",
  },
  silent: {
    defaultMessage: "It connected, and nothing came back. Is this the right device, and is it switched on?",
    description: "A device that was opened and did not answer",
  },
  notConnected: {
    defaultMessage: "No device is connected. Connect one first.",
    description: "Something was asked of a device that is not connected",
  },
  unsupported: {
    defaultMessage: "This browser cannot reach such a device. Use Chrome or Edge, or the Salg-O app.",
    description: "The browser lacks the feature a device needs",
  },
  other: {
    defaultMessage: "Something went wrong with the device.",
    description: "A device failure of no known kind; the browser's own words follow it",
  },
});

/**
 * A device's failure, said for a person (`lib/deviceFaults.ts`), with what the browser itself
 * said under it in small type — the words somebody will be asked for when they report it.
 * Nothing at all for a chooser that was only closed.
 */
export function DeviceFault({ message, className }: { message: string | null | undefined; className?: string }) {
  const intl = useIntl();
  if (!message) return null;
  const kind: DeviceFaultKind = deviceFaultKind(message);
  if (kind === "closed") return null;
  return (
    <div role="alert" className={className ?? "grid gap-0.5 text-sm"}>
      <p className="text-destructive">{intl.formatMessage(SAID[kind])}</p>
      <p className="font-mono text-[0.7rem] break-words text-muted-foreground [overflow-wrap:anywhere]">{message}</p>
    </div>
  );
}
