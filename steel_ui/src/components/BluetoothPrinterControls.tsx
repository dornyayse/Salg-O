import { BluetoothIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { Button } from "@/components/ui/button";
import { rememberPrinter, BLUETOOTH_PRINTER } from "@/print/thermal";
import { useBluetoothPrinter } from "@/print/bluetoothPrinterState";
import { connectBluetoothPrinter, disconnectBluetoothPrinter } from "@/print/webBlePrinter";

/**
 * Connecting the Bluetooth printer this page drives (`print/webBlePrinter.ts`): the browser's
 * chooser needs a click, and forgets the printer when the page is reloaded, so this says
 * whether it is connected now and offers the click when it is not.
 */
export function BluetoothPrinterControls() {
  const printer = useBluetoothPrinter();
  return (
    <div className="grid gap-2 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <BluetoothIcon className="size-4 text-muted-foreground" aria-hidden />
        {printer.connected ? (
          <>
            <FormattedMessage
              defaultMessage="Connected to {name}."
              description="The Bluetooth printer this page drives is connected"
              values={{ name: printer.name }}
            />
            <Button size="sm" variant="outline" className="ml-auto" onClick={disconnectBluetoothPrinter}>
              <FormattedMessage defaultMessage="Disconnect" description="Button releasing the station" />
            </Button>
          </>
        ) : (
          <>
            <span className="text-muted-foreground">
              {printer.name ? (
                <FormattedMessage
                  defaultMessage="{name} is not connected; it reconnects at the next slip if it is in range."
                  description="The Bluetooth printer chosen on this page dropped its connection"
                  values={{ name: printer.name }}
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Switch the printer on and connect it once. After a reload this page connects it again by itself where the browser allows; otherwise press Connect again."
                  description="How to connect a Bluetooth printer from the browser"
                />
              )}
            </span>
            <Button
              size="sm"
              className="ml-auto"
              disabled={printer.connecting}
              loading={printer.connecting}
              onClick={() =>
                void connectBluetoothPrinter()
                  .then((name) => rememberPrinter(BLUETOOTH_PRINTER, name))
                  .catch(() => {})
              }
            >
              <FormattedMessage defaultMessage="Connect a printer" description="Button choosing a Bluetooth printer in the browser" />
            </Button>
          </>
        )}
      </div>
      {printer.error ? (
        <p role="alert" className="text-destructive">
          {printer.error}
        </p>
      ) : null}
    </div>
  );
}
