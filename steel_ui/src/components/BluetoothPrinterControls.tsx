import { DeviceFault } from "@/components/DeviceFault";
import { BluetoothIcon, CableIcon, UsbIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { DeviceBlock } from "@/components/DeviceBlock";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { useBluetoothPrinter } from "@/print/bluetoothPrinterState";
import { connectPagePrinter, disconnectPagePrinter, PAGE_PRINTERS, type PagePrinterKind } from "@/print/pagePrinter";
import { rememberPrinter } from "@/print/thermal";
import { SERIAL_BAUDS, serialBaud, setSerialBaud } from "@/print/webSerialPrinter";

/**
 * Connecting the printer this page drives itself (`print/pagePrinter.ts`): the browser's
 * chooser needs a click, so this says whether the printer is connected now and offers the
 * click when it is not. One component for the three kinds — Bluetooth LE, a serial port, a
 * cable — which differ in a sentence and, for a serial port, its speed.
 */
export function BluetoothPrinterControls({ kind = "bluetooth" }: { kind?: PagePrinterKind }) {
  const printer = useBluetoothPrinter();
  const Icon = kind === "serial" ? CableIcon : kind === "usb" ? UsbIcon : BluetoothIcon;
  const connect = () =>
    void connectPagePrinter(kind)
      .then((name) => rememberPrinter(PAGE_PRINTERS[kind], name))
      .catch(() => {});
  return (
    <div className="grid gap-3 text-sm">
      <DeviceBlock
        icon={<Icon aria-hidden />}
        connected={printer.connected}
        name={
          printer.name ??
          (kind === "serial" ? (
            <FormattedMessage defaultMessage="Printer on a serial port" description="Printer card: the printer a page drives over Web Serial, before one is connected" />
          ) : kind === "usb" ? (
            <FormattedMessage defaultMessage="USB printer" description="Printer card: the printer a page drives over WebUSB, before one is connected" />
          ) : (
            <FormattedMessage defaultMessage="Bluetooth printer" description="Printer card: the printer a page drives over Web Bluetooth, before one is connected" />
          ))
        }
        status={
          printer.connected ? (
            <FormattedMessage defaultMessage="Connected" description="Printer card: the page's printer is connected" />
          ) : printer.name ? (
            <FormattedMessage defaultMessage="Not connected; it reconnects at the next slip if it can be reached" description="Printer card: the page's printer dropped its connection" />
          ) : (
            <FormattedMessage defaultMessage="No printer connected yet" description="Printer card: no printer was connected on this page" />
          )
        }
        help={
          printer.connected ? undefined : kind === "serial" ? (
            <FormattedMessage
              defaultMessage="For a printer the system shows as a serial port: one paired over Bluetooth (pair it in the system's settings first), or one on a cable with a COM port. Connect it once; after a reload this page opens it again by itself."
              description="How to connect a serial-port printer from the browser"
            />
          ) : kind === "usb" ? (
            <FormattedMessage
              defaultMessage="For a printer on a USB cable, on Android, Linux, macOS or ChromeOS. Connect it once; after a reload this page opens it again by itself. On Windows the system keeps the printer to itself: use a serial port there."
              description="How to connect a USB printer from the browser"
            />
          ) : (
            <FormattedMessage
              defaultMessage="Switch the printer on and connect it once. After a reload this page connects it again by itself where the browser allows; otherwise press Connect again."
              description="How to connect a Bluetooth printer from the browser"
            />
          )
        }
      >
        {printer.connected ? (
          <Button size="sm" variant="outline" onClick={() => void disconnectPagePrinter(kind)}>
            <FormattedMessage defaultMessage="Disconnect" description="Button releasing the station" />
          </Button>
        ) : (
          <Button disabled={printer.connecting} loading={printer.connecting} onClick={connect}>
            <FormattedMessage defaultMessage="Connect a printer" description="Button choosing a Bluetooth printer in the browser" />
          </Button>
        )}
      </DeviceBlock>
      {kind === "serial" ? <SerialSpeed /> : null}
      <DeviceFault message={printer.error} />
    </div>
  );
}

/** A serial port's speed: what a printer on a real serial cable needs right, and the others ignore. */
function SerialSpeed() {
  const [baud, setBaud] = useState(serialBaud);
  return (
    <label className="flex items-center gap-2 text-xs text-muted-foreground">
      <span className="min-w-0 flex-1">
        <FormattedMessage defaultMessage="Speed of the port" description="Label of the baud rate of a serial-port printer" />
        <span className="block">
          <FormattedMessage defaultMessage="Only a printer on a serial cable minds it." description="Help under the baud rate of a serial-port printer" />
        </span>
      </span>
      <Select
        value={String(baud)}
        onValueChange={(value) => {
          setBaud(Number(value));
          setSerialBaud(Number(value));
        }}
      >
        <SelectTrigger size="sm" className="w-28 shrink-0">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {SERIAL_BAUDS.map((speed) => (
            <SelectItem key={speed} value={String(speed)}>
              {speed}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </label>
  );
}
