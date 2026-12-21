import { useQuery } from "@tanstack/react-query";
import { AstroidIcon, BluetoothIcon, ChevronRightIcon, BluetoothSearchingIcon, CableIcon, PrinterIcon, PrinterCheckIcon, RotateCwIcon, UsbIcon } from "lucide-react";
import { BleSearchDialog } from "@/components/BleSearchDialog";
import { useConfirm } from "@/components/Confirm";
import { defineMessages, FormattedMessage, useIntl } from "react-intl";

import { RelativeTime } from "@/components/RelativeTime";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { setAutoPrint, useAutoPrint } from "@/print/autoPrint";
import {
  announcePrintFailed,
  announcePrinted,
  forgetLastPrint,
  useLastPrint,
} from "@/print/lastPrint";
import { slipLabels } from "@/print/labels";
import type { SlipData } from "@/print/render";
import { usePrinterProfiles } from "@/api/printerProfiles";
import { usePrintingLevels } from "@/api/printing";
import {
  CODE_PAGE_CANDIDATES,
  CODE_PAGE_CP852,
  ENCODINGS,
  type Encoding,
  codePageTest,
  listedEncoding,
  setChosenCodePage,
  setChosenEncoding,
  storedCodePage,
  storedEncoding,
} from "@/print/escpos";
import { profileForChosenPrinter } from "@/print/printerProfileMatch";
import {
  BLUETOOTH_PRINTER,
  BROWSER_PRINTER,
  SERIAL_PRINTER,
  USB_PRINTER,
  canPrintThermally,
  printBytesOnChosenPrinter,
  rememberedPrinterName,
  pairedPrinters,
  printSlipThermally,
  rememberPrinter,
  useChosenPrinter,
} from "@/print/thermal";
import { DEMO_PRINTER, setDemoMirrored, useDemoMirrored } from "@/print/demoPrinter";
import { useBluetoothPrinter } from "@/print/bluetoothPrinterState";
import { PAGE_PRINTERS, pagePrinterKind } from "@/print/pagePrinter";
import { can } from "@/lib/environment";
import * as React from "react";
import { lazy, Suspense } from "react";

/** Loaded only when a Bluetooth printer is chosen: its Web Bluetooth code is its own chunk. */
const BluetoothPrinterControls = lazy(() =>
  import("@/components/BluetoothPrinterControls").then((m) => ({
    default: m.BluetoothPrinterControls,
  })),
);

/** A BLE printer chosen from that search, on either app (`steel_app::BLE_PREFIX`). */
const BLE_PREFIX = "ble:";

/** Whether this page could drive a BLE printer itself (Web Bluetooth, secure page, not an app). */
function bluetoothPrintingHere(): boolean {
  return (
    typeof window !== "undefined" &&
    window.isSecureContext &&
    "bluetooth" in navigator &&
    can.useWebBluetooth()
  );
}

/** Whether this page may drive a printer on a serial port (Web Serial): a browser, not an app. */
function serialPrintingHere(): boolean {
  return typeof window !== "undefined" && window.isSecureContext && can.useBrowserSerial() && "serial" in navigator;
}

/**
 * Whether this page may drive a printer on a cable (WebUSB). Not on Windows, where the
 * system's driver keeps the printer and the browser cannot take it: a serial port is the way.
 */
function usbPrintingHere(): boolean {
  return (
    typeof window !== "undefined" &&
    window.isSecureContext &&
    can.useBrowserSerial() &&
    "usb" in navigator &&
    !/Windows/i.test(navigator.userAgent)
  );
}

/**
 * Where this device's slips come out, and whether they come out on their own.
 *
 * The same shape as the station card, and for the same reason: at a finish tent the two
 * questions are "is the reader listening" and "is the printer going to print", and both are
 * asked from whichever screen somebody happens to be on. So the printer gets a light in the
 * bar and a card behind it, rather than a setting on a page.
 *
 * # Both halves are this browser's, kept per race, never synced
 *
 * A printer is paired to *one* laptop or phone — see `print/thermal` — and whether a slip
 * follows every card is a property of the desk rather than of the race: this machine has the
 * till roll in it and that one does not. Two helpers at two ends of a finish answer both
 * questions differently and neither is wrong. So nothing here syncs, and nothing here is
 * somebody else's to change.
 *
 * The one thing that is *not* this browser's is the layout: what a slip says belongs to the
 * event's format and is set up once, centrally, under Print templates.
 *
 * # Why "no printing" is the default
 *
 * With nothing chosen no slip is printed. The browser's own print dialog is a destination of
 * its own (`BROWSER_PRINTER`): it works everywhere and needs nothing installed, and it is the
 * wrong shape for a desk that reads fifty cards — one dialog per runner, interrupting the
 * screen somebody is watching — so it is chosen, not fallen into.
 */

/**
 * The picker's value for "no printing", because a Radix select cannot hold an empty string.
 *
 * Every real value is a Bluetooth address, a Windows queue name or a `scheme:` value, and
 * none of them is this word.
 */
/** How slips reach paper: nothing, a printer the platform lists, one the page drives, the screen. */
type Way = "none" | "device" | "usb" | "serial" | "bluetooth" | "ble" | "dialog" | "demo";

/** The way a remembered choice is. */
function wayOf(chosen: string | null): Way {
  if (!chosen) return "none";
  if (chosen === DEMO_PRINTER) return "demo";
  if (chosen === BROWSER_PRINTER) return "dialog";
  if (chosen.startsWith(BLE_PREFIX)) return "ble";
  return pagePrinterKind(chosen) ?? "device";
}

const WAY_NAME = defineMessages({
  none: { defaultMessage: "None", description: "Printer card, a way of printing: no printing" },
  device: { defaultMessage: "Printer", description: "Printer card, a way of printing: a printer this device has paired or installed" },
  usb: { defaultMessage: "USB", description: "Printer card, a way of printing: a printer on a cable, from the browser" },
  serial: { defaultMessage: "Serial port", description: "Printer card, a way of printing: a printer on a serial port, from the browser" },
  bluetooth: { defaultMessage: "Bluetooth", description: "Printer card, a way of printing: a Bluetooth LE printer, from the browser" },
  ble: { defaultMessage: "Bluetooth", description: "Printer card, a way of printing: a Bluetooth LE printer, from the browser" },
  dialog: { defaultMessage: "Dialog", description: "Printer card, a way of printing: the browser's print dialog, kept where it was chosen before" },
  demo: { defaultMessage: "Screen", description: "Printer card, a way of printing: the demo printer on this screen" },
});
const WAY_HINT = defineMessages({
  none: { defaultMessage: "no slips", description: "Printer card, under a way of printing: nothing is printed" },
  device: { defaultMessage: "paired or installed", description: "Printer card, under a way of printing: printers the system knows" },
  usb: { defaultMessage: "on a cable", description: "Printer card, under a way of printing: a USB printer" },
  serial: { defaultMessage: "Bluetooth, COM", description: "Printer card, under a way of printing: what a serial port is in practice" },
  bluetooth: { defaultMessage: "Low Energy", description: "Printer card, under a way of printing: a Bluetooth LE printer" },
  ble: { defaultMessage: "Low Energy", description: "Printer card, under a way of printing: a Bluetooth LE printer" },
  dialog: { defaultMessage: "a press a slip", description: "Printer card, under a way of printing: the browser's print dialog" },
  demo: { defaultMessage: "demo", description: "Printer card, under a way of printing: the demo printer" },
});
const WAY_ICON: Record<Way, React.ReactNode> = {
  none: <PrinterIcon className="size-4" aria-hidden />,
  device: <PrinterCheckIcon className="size-4" aria-hidden />,
  usb: <UsbIcon className="size-4" aria-hidden />,
  serial: <CableIcon className="size-4" aria-hidden />,
  bluetooth: <BluetoothIcon className="size-4" aria-hidden />,
  ble: <BluetoothIcon className="size-4" aria-hidden />,
  dialog: <PrinterIcon className="size-4" aria-hidden />,
  demo: <AstroidIcon className="size-4" aria-hidden />,
};

/** A slip with nobody's run on it, for checking the pairing and the paper. */
function testSlip(intl: ReturnType<typeof useIntl>): SlipData {
  const dash = "—";
  return {
    event: {
      name: intl.formatMessage({
        defaultMessage: "Test slip",
        description: "Event name printed on the test slip",
      }),
      date: "",
    },
    competitor: {
      name: intl.formatMessage({
        defaultMessage: "Nobody at all",
        description: "Competitor name printed on the test slip",
      }),
      club: "",
    },
    class: { name: dash },
    // A test slip belongs to no round — and printing one here is the only way to see that
    // the line is absent rather than blank when a format has nothing to put in it.
    stage: { name: "" },
    // No penalty line: the test slip is a clean run, and "Penalties 0" is the noise this
    // stopped printing.
    result: {
      place: "1",
      time: "12:34",
      headline: "12:34",
      status: "OK",
      penalties: "",
      penalty_time: "",
      finished: "1",
    },
    card: "8000001",
    started_at: dash,
    finished_at: dash,
    printed_at: intl.formatDate(new Date(), {
      dateStyle: "short",
      timeStyle: "short",
    }),
    qr: [],
    splits: [
      { order: "1", control: "31", split: "1:02", elapsed: "1:02" },
      { order: "2", control: "32", split: "2:11", elapsed: "3:13" },
    ],
  };
}

export function PrinterCard({
  bare = false,
}: {
  /** Inside a dialog that already says what this is: no heading, no frame of its own. */
  bare?: boolean;
} = {}) {
  const intl = useIntl();
  const chosen = useChosenPrinter();
  const mirrored = useDemoMirrored();
  const autoPrint = useAutoPrint();
  const last = useLastPrint();
  // Whether a paired printer is reachable from this surface at all. False in an ordinary
  // browser, including one pointed at the machine across the venue network: that page has no
  // bridge, and the machine's own Bluetooth pairings are not its to use.
  const thermal = canPrintThermally();

  // Asked when the card is opened rather than held: pairing happens in the operating
  // system, so the honest moment to look is when somebody is standing here wondering why
  // their printer is not in the list.
  const [searching, setSearching] = React.useState(false);
  const printers = useQuery({
    queryKey: ["thermal-printers"],
    enabled: thermal,
    queryFn: pairedPrinters,
    staleTime: 0,
    // On the desktop a look is a Bluetooth search of a few seconds: asked when the card opens
    // and on "Look again", never on every return to the window.
    refetchOnWindowFocus: false,
  });
  const available = printers.data ?? [];
  const chosenPrinter = available.find((printer) => printer.address === chosen);

  // **The ways slips reach paper here**, as the station card's cable and radio: what this
  // device has, and the one in use. A way pressed with no printer chosen in it yet is held
  // here (`pending`) until one is.
  const [pending, setPending] = React.useState<Way | null>(null);
  const ways: Way[] = [
    "none",
    ...(thermal ? (["device"] as Way[]) : []),
    ...(usbPrintingHere() || chosen === USB_PRINTER ? (["usb"] as Way[]) : []),
    ...(serialPrintingHere() || chosen === SERIAL_PRINTER ? (["serial"] as Way[]) : []),
    ...(bluetoothPrintingHere() || chosen === BLUETOOTH_PRINTER ? (["bluetooth"] as Way[]) : []),
    ...(can.findBluetoothLePrinters() || chosen?.startsWith(BLE_PREFIX) ? (["ble"] as Way[]) : []),
    ...(chosen === BROWSER_PRINTER ? (["dialog"] as Way[]) : []),
    "demo",
  ];
  const way: Way = pending ?? wayOf(chosen);
  // **Leaving a printer that is set up is asked first**: its connection is let go and the
  // choice forgotten, and getting it back is the chooser, a click and often a pairing. Not
  // asked of the screen, which is a press to return to, nor where nothing is chosen.
  const confirm = useConfirm();
  const pagePrinter = useBluetoothPrinter();
  const leave = async () => {
    if (!chosen || chosen === DEMO_PRINTER) return true;
    // A way that was picked and never connected has nothing to lose.
    if (pagePrinterKind(chosen) && !pagePrinter.name) return true;
    return confirm({
      title: intl.formatMessage({ defaultMessage: "Change the printer?", description: "Title of the confirmation before leaving a printer that is set up" }),
      description: intl.formatMessage(
        {
          defaultMessage: "{name} is disconnected and forgotten on this device. To print on it again it has to be chosen and connected again.",
          description: "Confirmation before leaving a printer that is set up",
        },
        { name: rememberedPrinterName() || chosenPrinter?.name || intl.formatMessage(WAY_NAME[wayOf(chosen)]) },
      ),
      confirmLabel: intl.formatMessage({ defaultMessage: "Change", description: "Button confirming a change of printer" }),
    });
  };
  // An app's Bluetooth LE printer is let go of when somebody leaves it, not at the next slip's idle.
  const letGo = (address: string | null | undefined) => {
    if (!address?.startsWith(BLE_PREFIX)) return;
    void import("@tauri-apps/api/core").then(({ invoke }) => invoke("forget_ble_printer", { address })).catch(() => undefined);
  };
  /** Stops using the app's Bluetooth LE printer: let go of, and forgotten on this device. */
  const disconnectBle = async () => {
    if (!(await leave())) return;
    letGo(chosen);
    rememberPrinter(null);
    setPending("ble");
  };
  const choose = async (next: Way) => {
    if (next === way) return;
    if (!(await leave())) return;
    letGo(chosen);
    setPending(null);
    if (next === "none") rememberPrinter(null);
    else if (next === "demo") rememberPrinter(DEMO_PRINTER);
    else if (next === "usb" || next === "serial" || next === "bluetooth") rememberPrinter(PAGE_PRINTERS[next], null);
    else if (next === "device") {
      // The only one there is needs no choosing.
      if (available.length === 1) rememberPrinter(available[0].address, available[0].name);
      else if (wayOf(chosen) !== "device") setPending("device");
    } else if (next === "ble") {
      if (!chosen?.startsWith(BLE_PREFIX)) {
        setPending("ble");
        setSearching(true);
      }
    }
  };

  const test = useQuery({
    queryKey: ["thermal-test", chosen],
    enabled: false,
    // Announced through the same store a real slip uses, so how it went is said in one
    // place — the line at the bottom of this card and the light in the bar — rather than
    // this button growing a private opinion about the printer.
    queryFn: async () => {
      try {
        await printSlipThermally(testSlip(intl), slipLabels(intl));
        announcePrinted();
      } catch (e) {
        announcePrintFailed(e instanceof Error ? e.message : String(e));
      }
      return true;
    },
  });

  return (
    <Card className={cn(bare && "gap-4 border-0 bg-transparent py-0 shadow-none")}>
      {bare ? null : (
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            {chosen ? (
              <PrinterCheckIcon className="size-4" aria-hidden />
            ) : (
              <PrinterIcon className="size-4" aria-hidden />
            )}
            <FormattedMessage
              defaultMessage="Slip printer"
              description="Heading of the printer card"
            />
          </CardTitle>
        </CardHeader>
      )}

      <CardContent className={cn("grid gap-3", bare && "px-0")}>
        <>
          {/* How the slips reach paper, as the station card asks how the cards are read: the
              ways this device has, side by side, and under them the one chosen. */}
          <div className="grid grid-cols-2 rounded-md bg-muted p-0.5 sm:flex" role="group" aria-label={intl.formatMessage({ defaultMessage: "Slips go to", description: "Label of the printer picker" })}>
            {ways.map((one) => (
              <button
                key={one}
                type="button"
                aria-pressed={way === one}
                onClick={() => void choose(one)}
                className={cn(
                  "flex min-w-0 flex-1 cursor-pointer flex-col items-center gap-0.5 rounded-sm px-2 py-1.5 text-sm font-medium transition-colors outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
                  way === one ? "bg-background text-foreground shadow-sm" : "text-muted-foreground hover:text-foreground",
                  one === "demo" && way === one && "text-demo",
                )}
              >
                <span className="flex items-center gap-1.5">
                  {WAY_ICON[one]}
                  {intl.formatMessage(WAY_NAME[one])}
                </span>
                <span className="truncate text-[0.6875rem] font-normal text-muted-foreground">{intl.formatMessage(WAY_HINT[one])}</span>
              </button>
            ))}
          </div>

          {/* A printer the platform lists: its pairings on a phone, its queues on Windows, what
              is on the cable. */}
          {way === "device" ? (
            <div className="flex flex-wrap items-end gap-2 border-t pt-3">
              <div className="grid min-w-56 flex-1 gap-2">
                <Select
                  value={chosenPrinter || (chosen && way === "device" && !pending) ? (chosen ?? undefined) : undefined}
                  onValueChange={async (value) => {
                    // Another of the listed printers is leaving this one too.
                    if (value === chosen || !(await leave())) return;
                    setPending(null);
                    rememberPrinter(value, available.find((printer) => printer.address === value)?.name ?? (value === chosen ? rememberedPrinterName() : null));
                  }}
                >
                  <SelectTrigger id="slip-printer" aria-label={intl.formatMessage({ defaultMessage: "Printer", description: "Label of the list of printers this device can reach" })}>
                    <SelectValue placeholder={intl.formatMessage({ defaultMessage: "Choose a printer", description: "Placeholder of the list of printers this device can reach" })} />
                  </SelectTrigger>
                  <SelectContent>
                    {available.map((printer) => (
                      <SelectItem key={printer.address} value={printer.address}>
                        <span className="flex items-center gap-2">
                          {printer.name}
                          <span className="font-mono text-xs text-muted-foreground">{printer.address}</span>
                        </span>
                      </SelectItem>
                    ))}
                    {/* The one it was told to use, which this device cannot see any more. Kept
                        rather than silently dropped: that would be the printing failure this
                        whole card exists to make visible. */}
                    {chosen && !pending && !chosenPrinter ? (
                      <SelectItem value={chosen}>
                        <span className="flex items-center gap-2">
                          <span className="font-mono text-xs">{chosen}</span>
                          <Badge variant="secondary">
                            <FormattedMessage defaultMessage="not there now" description="Badge on a remembered printer the device can no longer see" />
                          </Badge>
                        </span>
                      </SelectItem>
                    ) : null}
                  </SelectContent>
                </Select>
              </div>
              <Button variant="outline" disabled={printers.isFetching} onClick={() => void printers.refetch()}>
                <RotateCwIcon className="size-4" aria-hidden />
                <FormattedMessage defaultMessage="Look again" description="Button re-reading the device's paired printers" />
              </Button>
            </div>
          ) : null}

          {/* A Bluetooth LE printer found by the app's own radio: its name, and the search. */}
          {way === "ble" ? (
            <div className="flex flex-wrap items-center gap-2 border-t pt-3 text-sm">
              <BluetoothSearchingIcon className="size-4 text-muted-foreground" aria-hidden />
              <span className="min-w-0 flex-1">
                {chosen?.startsWith(BLE_PREFIX) ? (
                  <span className="flex flex-wrap items-center gap-2">
                    {rememberedPrinterName() || chosen.slice(BLE_PREFIX.length)}
                    <Badge variant="secondary">Bluetooth LE</Badge>
                  </span>
                ) : (
                  <span className="text-muted-foreground">
                    <FormattedMessage defaultMessage="Switch the printer on, then search for it." description="Printer card: before a Bluetooth LE printer is chosen" />
                  </span>
                )}
              </span>
              <Button size="sm" variant={chosen?.startsWith(BLE_PREFIX) ? "outline" : "default"} className="ml-auto" onClick={() => setSearching(true)}>
                <FormattedMessage defaultMessage="Search for a printer" description="Button opening the Bluetooth LE printer search" />
              </Button>
              {chosen?.startsWith(BLE_PREFIX) ? (
                <Button size="sm" variant="outline" onClick={() => void disconnectBle()}>
                  <FormattedMessage defaultMessage="Disconnect" description="Button letting go of a Bluetooth LE printer and forgetting it" />
                </Button>
              ) : null}
            </div>
          ) : null}

          {/* Chosen before the dialog stopped being offered: said, so it is not a printer nobody can find. */}
          {way === "dialog" ? (
            <p className="border-t pt-3 text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Slips open the browser's print dialog, one press each. Choose another way above to print without it."
                description="Printer card: the browser's dialog, kept for a device that chose it earlier"
              />
            </p>
          ) : null}

          {/* What the platform said, when it said something. Bluetooth switched off and
                permission refused are two answers somebody can act on in two taps, and both
                used to be shown as "no printer is paired" — which is advice for a third
                situation and sends them to the wrong screen. */}
          {!thermal || way !== "device" ? null : printers.isError ? (
            <p role="alert" className="text-sm text-destructive">
              {printers.error instanceof Error ? printers.error.message : String(printers.error)}
            </p>
          ) : available.length === 0 && !printers.isFetching ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="No paired printer on this device."
                description="Empty state of the paired printer list"
              />
            </p>
          ) : null}

          {(chosen === BLUETOOTH_PRINTER && bluetoothPrintingHere()) ||
          (chosen === SERIAL_PRINTER && serialPrintingHere()) ||
          (chosen === USB_PRINTER && usbPrintingHere()) ? (
            <div className="border-t pt-3">
              <Suspense fallback={null}>
                <BluetoothPrinterControls kind={pagePrinterKind(chosen) ?? "bluetooth"} />
              </Suspense>
            </div>
          ) : null}

          {/* A real printer or the screen: the browser's dialog has nothing to test. */}
          {chosen && chosen !== BROWSER_PRINTER ? (
            <Button
              variant="outline"
              className="w-full sm:w-fit"
              disabled={test.isFetching}
              loading={test.isFetching}
              onClick={() => void test.refetch()}
            >
              <PrinterCheckIcon className="size-4" aria-hidden />
              <FormattedMessage
                defaultMessage="Print a test slip"
                description="Button printing a sample slip"
              />
            </Button>
          ) : null}
        </>
        {/* What this desk does with a card, then with the screen: two switches, one block. */}
        <div className="grid gap-3 rounded-lg border bg-muted/30 p-3">
          <div className="flex items-center gap-3">
            <label htmlFor="auto-print" className="min-w-0 flex-1 cursor-pointer text-sm font-medium">
              <FormattedMessage
                defaultMessage="Print a slip for every card this device reads"
                description="Label of the auto-print switch"
              />
            </label>
            <Switch id="auto-print" className="shrink-0" checked={autoPrint} onCheckedChange={setAutoPrint} />
          </div>
          {/* A real printer and the screen together. Not offered with the demo printer chosen,
              where the screen is already where slips go. */}
          {chosen === DEMO_PRINTER ? null : (
            <div className="flex items-center gap-3">
              <label htmlFor="demo-mirror" className="min-w-0 flex-1 cursor-pointer text-sm font-medium">
                <FormattedMessage
                  defaultMessage="Also show every slip on the demo printer"
                  description="Label of the switch printing to the demo printer as well as the real one"
                />
              </label>
              <Switch id="demo-mirror" className="shrink-0" checked={mirrored} onCheckedChange={setDemoMirrored} />
            </div>
          )}
        </div>

        {/* How the printer gets its accented letters: right for most as it stands, so it is
            folded away, and opened by whoever sees a wrong letter on the paper. */}
        {chosen && chosen !== BROWSER_PRINTER && chosen !== DEMO_PRINTER ? (
          <details className="group rounded-lg border">
            <summary className="flex cursor-pointer list-none items-center gap-2 px-3 py-2.5 text-sm font-medium [&::-webkit-details-marker]:hidden">
              <ChevronRightIcon className="size-4 shrink-0 text-muted-foreground transition-transform group-open:rotate-90" aria-hidden />
              <FormattedMessage defaultMessage="Accented letters" description="Heading of the folded section on the printer's character encoding" />
              <span className="ml-auto hidden truncate text-xs font-normal text-muted-foreground sm:inline">
                <FormattedMessage defaultMessage="if á, é, ő or ű print wrong" description="Hint beside the folded section on the printer's character encoding" />
              </span>
            </summary>
            <div className="border-t px-3 pb-3">
              <CodePageChoice />
            </div>
          </details>
        ) : null}

        {last ? (
          <div
            className={`flex flex-wrap items-center gap-2 border-t pt-3 text-sm ${
              last.ok ? "text-muted-foreground" : "text-destructive"
            }`}
            role={last.ok ? undefined : "alert"}
          >
            {last.ok ? (
              <FormattedMessage
                defaultMessage="Last slip printed {when}."
                description="The last print attempt succeeded"
                values={{
                  when: <RelativeTime at={new Date(last.at).toISOString()} />,
                }}
              />
            ) : null}
            {last.ok && last.paper === "low" ? (
              <span className="font-medium text-amber-700 dark:text-amber-400">
                <FormattedMessage
                  defaultMessage="The printer's paper is running out."
                  description="The thermal printer's near-end sensor says the roll is nearly done"
                />
              </span>
            ) : null}
            {last.ok ? null : (
              <>
                <FormattedMessage
                  defaultMessage="The last slip did not print:"
                  description="The last print attempt failed"
                />
                <span>{last.error}</span>
              </>
            )}
            <Button size="sm" variant="ghost" className="ml-auto" onClick={forgetLastPrint}>
              <FormattedMessage
                defaultMessage="Clear"
                description="Button dismissing the last print outcome"
              />
            </Button>
          </div>
        ) : null}
      </CardContent>
      {can.findBluetoothLePrinters() ? (
        <BleSearchDialog
          open={searching}
          onOpenChange={setSearching}
          onChoose={(device) => {
            rememberPrinter(device.address, device.name || device.address.slice(BLE_PREFIX.length));
            setSearching(false);
          }}
        />
      ) : null}
    </Card>
  );
}

/**
 * How this printer gets its accented letters: by default what the deployment's printer list
 * says for its name (`api/printerProfiles.ts`), otherwise chosen here from the code-page test —
 * one line per encoding and number, and the one that prints right is the one to choose.
 */
function CodePageChoice() {
  const intl = useIntl();
  // Fetched for its side effect: the list is kept in this browser, and read back below on
  // every render, so a list arriving or a printer being named shows at once.
  usePrinterProfiles();
  usePrintingLevels();
  const listed = profileForChosenPrinter();
  const [stored, setStored] = React.useState({ encoding: storedEncoding(), page: storedCodePage() });
  const encoding: Encoding = stored.encoding ?? listedEncoding() ?? "cp852";
  const [error, setError] = React.useState<string | null>(null);
  const [busy, setBusy] = React.useState(false);
  const labelOf = (id: string) => ENCODINGS.find((e) => e.id === id)?.label ?? id;
  const automatic = listed
    ? intl.formatMessage(
        {
          id: "printerCard.automaticFromLevel",
          defaultMessage:
            "Automatic: {encoding} ({level, select, org {{org}'s printers} user {your printers} other {printer list}}, {model})",
          description: "Encoding picker: follow the printer entry that knows this printer, naming the level it is from",
        },
        {
          encoding: labelOf(listed.encoding),
          level: listed.level,
          org: listed.levelName ?? intl.formatMessage({ defaultMessage: "the organisation", description: "An organisation whose name is not known yet" }),
          model: listed.name || listed.mac || "",
        },
      )
    : intl.formatMessage(
        { defaultMessage: "Automatic: {encoding}", description: "Encoding picker: follow the default, the printer list not knowing this printer" },
        { encoding: labelOf("cp852") },
      );
  return (
    <div className="flex flex-wrap items-end gap-2 pt-3 text-sm">
      <div className="grid w-full gap-1 sm:w-auto">
        <Label htmlFor="code-encoding">
          <FormattedMessage defaultMessage="Accented letters: encoding" description="Label of the printer encoding picker" />
        </Label>
        <Select
          value={stored.encoding ?? AUTOMATIC}
          onValueChange={(value) => {
            const chosen = value === AUTOMATIC ? null : (value as Encoding);
            setChosenEncoding(chosen);
            setStored((s) => ({ ...s, encoding: chosen }));
          }}
        >
          <SelectTrigger id="code-encoding" className="w-full sm:w-72">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={AUTOMATIC}>{automatic}</SelectItem>
            {ENCODINGS.map((e) => (
              <SelectItem key={e.id} value={e.id}>
                {e.letter}: {e.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {/* UTF-8 needs no code page: the number only matters for the single-byte encodings. */}
      {encoding !== "utf8" ? (
        <div className="grid w-full gap-1 sm:w-auto">
          <Label htmlFor="code-page">
            <FormattedMessage defaultMessage="Code page" description="Label of the printer code page picker" />
          </Label>
          <Select
            value={stored.page === null ? AUTOMATIC : String(stored.page)}
            onValueChange={(value) => {
              const chosen = value === AUTOMATIC ? null : Number(value);
              setChosenCodePage(chosen);
              setStored((s) => ({ ...s, page: chosen }));
            }}
          >
            <SelectTrigger id="code-page" className="w-full sm:w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={AUTOMATIC}>
                <FormattedMessage
                  defaultMessage="Automatic: {page}"
                  description="Code page picker: follow the printer list or the default"
                  values={{ page: listed?.code_page ?? CODE_PAGE_CP852 }}
                />
              </SelectItem>
              {CODE_PAGE_CANDIDATES.map((n) => (
                <SelectItem key={n} value={String(n)}>
                  {n}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      ) : null}
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        loading={busy}
        onClick={() => {
          setBusy(true);
          setError(null);
          printBytesOnChosenPrinter(codePageTest())
            .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
            .finally(() => setBusy(false));
        }}
      >
        <FormattedMessage defaultMessage="Print the code-page test" description="Button printing one line per code page" />
      </Button>
      <p className="w-full text-muted-foreground">
        <FormattedMessage
          defaultMessage="If á, é, ő or ű are missing or wrong on the slips, print the test. If line e is right, choose UTF-8; otherwise choose the encoding letter and the number of the line that shows them correctly."
          description="When and how to use the code page test"
        />
      </p>
      {error ? (
        <p role="alert" className="w-full text-destructive">
          {error}
        </p>
      ) : null}
    </div>
  );
}

/** The pickers' value for "follow the printer list". */
const AUTOMATIC = "auto";
