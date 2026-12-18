import { useQuery } from "@tanstack/react-query";
import { AstroidIcon, BluetoothSearchingIcon, PrinterIcon, PrinterCheckIcon, RotateCwIcon } from "lucide-react";
import { BleSearchDialog } from "@/components/BleSearchDialog";
import { FormattedMessage, useIntl } from "react-intl";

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
  canPrintThermally,
  printBytesOnChosenPrinter,
  rememberedPrinterName,
  pairedPrinters,
  printSlipThermally,
  rememberPrinter,
  useChosenPrinter,
} from "@/print/thermal";
import { DEMO_PRINTER, setDemoMirrored, useDemoMirrored } from "@/print/demoPrinter";
import { can } from "@/lib/environment";
import * as React from "react";
import { lazy, Suspense } from "react";

/** Loaded only when a Bluetooth printer is chosen: its Web Bluetooth code is its own chunk. */
const BluetoothPrinterControls = lazy(() =>
  import("@/components/BluetoothPrinterControls").then((m) => ({
    default: m.BluetoothPrinterControls,
  })),
);

/** The picker's entry that opens the BLE search rather than choosing a printer. */
const BLE_SEARCH = "ble-search:open";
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
const NO_PRINTING = "none";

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
          <div className="flex flex-wrap items-end gap-2">
            <div className="grid min-w-56 flex-1 gap-2">
              <Label htmlFor="slip-printer">
                <FormattedMessage
                  defaultMessage="Slips go to"
                  description="Label of the printer picker"
                />
              </Label>
              <Select
                value={chosen ?? NO_PRINTING}
                onValueChange={(value) => {
                  // Not a printer: the search, which chooses one itself.
                  if (value === BLE_SEARCH) {
                    setSearching(true);
                    return;
                  }
                  rememberPrinter(
                    value === NO_PRINTING ? null : value,
                    available.find((printer) => printer.address === value)?.name ??
                      (value === chosen ? rememberedPrinterName() : null),
                  );
                }}
              >
                <SelectTrigger id="slip-printer">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {/* What happens with nothing chosen, and somebody who has chosen a printer
                        needs a way back to it. */}
                  <SelectItem value={NO_PRINTING}>
                    <FormattedMessage
                      defaultMessage="No printing"
                      description="Printer picker option: slips are not printed"
                    />
                  </SelectItem>
                  <SelectItem value={BROWSER_PRINTER}>
                    <FormattedMessage
                      defaultMessage="The browser's print dialog"
                      description="Printer picker option: print through the browser"
                    />
                  </SelectItem>
                  {bluetoothPrintingHere() || chosen === BLUETOOTH_PRINTER ? (
                    <SelectItem value={BLUETOOTH_PRINTER}>
                      <FormattedMessage
                        defaultMessage="Bluetooth printer, from this browser"
                        description="Printer picker option: a BLE thermal printer driven by the page"
                      />
                    </SelectItem>
                  ) : null}
                  {/* A BLE printer chosen from the search: not in the paired list, by its name. */}
                  {chosen?.startsWith(BLE_PREFIX) ? (
                    <SelectItem value={chosen}>
                      <span className="flex items-center gap-2">
                        {rememberedPrinterName() || chosen.slice(BLE_PREFIX.length)}
                        <Badge variant="secondary">Bluetooth LE</Badge>
                      </span>
                    </SelectItem>
                  ) : null}
                  {can.findBluetoothLePrinters() ? (
                    <SelectItem value={BLE_SEARCH}>
                      <BluetoothSearchingIcon aria-hidden />
                      <FormattedMessage
                        defaultMessage="Bluetooth LE printer…"
                        description="Printer picker option opening the BLE printer search"
                      />
                    </SelectItem>
                  ) : null}
                  {/* On every surface: the screen is a printer each of them has. */}
                  <SelectItem value={DEMO_PRINTER} className="text-demo focus:text-demo">
                    <AstroidIcon className="text-demo" aria-hidden />
                    <FormattedMessage
                      defaultMessage="Demo printer, on this screen"
                      description="Printer picker option: slips appear on screen instead of on paper"
                    />
                  </SelectItem>
                  {available.map((printer) => (
                    <SelectItem key={printer.address} value={printer.address}>
                      <span className="flex items-center gap-2">
                        {printer.name}
                        <span className="font-mono text-xs text-muted-foreground">
                          {printer.address}
                        </span>
                      </span>
                    </SelectItem>
                  ))}
                  {/* The one it was told to use, which is not paired with this device any
                        more. Kept in the list rather than silently dropped: a picker that
                        quietly showed the browser instead would be the printing failure this
                        whole card exists to make visible. */}
                  {chosen &&
                  chosen !== DEMO_PRINTER &&
                  chosen !== BROWSER_PRINTER &&
                  chosen !== BLUETOOTH_PRINTER &&
                  !chosen.startsWith(BLE_PREFIX) &&
                  !chosenPrinter ? (
                    <SelectItem value={chosen}>
                      <span className="flex items-center gap-2">
                        <span className="font-mono text-xs">{chosen}</span>
                        <Badge variant="secondary">
                          <FormattedMessage
                            defaultMessage="not there now"
                            description="Badge on a remembered printer the device can no longer see"
                          />
                        </Badge>
                      </span>
                    </SelectItem>
                  ) : null}
                </SelectContent>
              </Select>
            </div>
            {thermal ? (
              <Button
                variant="outline"
                disabled={printers.isFetching}
                onClick={() => void printers.refetch()}
              >
                <RotateCwIcon className="size-4" aria-hidden />
                <FormattedMessage
                  defaultMessage="Look again"
                  description="Button re-reading the device's paired printers"
                />
              </Button>
            ) : null}
          </div>

          {/* What the platform said, when it said something. Bluetooth switched off and
                permission refused are two answers somebody can act on in two taps, and both
                used to be shown as "no printer is paired" — which is advice for a third
                situation and sends them to the wrong screen. */}
          {!thermal ? null : printers.isError ? (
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

          {chosen === BLUETOOTH_PRINTER && bluetoothPrintingHere() ? (
            <Suspense fallback={null}>
              <BluetoothPrinterControls />
            </Suspense>
          ) : null}

          {chosen && chosen !== BROWSER_PRINTER && chosen !== DEMO_PRINTER ? (
            <CodePageChoice />
          ) : null}

          {/* A real printer or the screen: the browser's dialog has nothing to test. */}
          {chosen && chosen !== BROWSER_PRINTER ? (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="outline"
                disabled={test.isFetching}
                onClick={() => void test.refetch()}
              >
                <FormattedMessage
                  defaultMessage="Print a test slip"
                  description="Button printing a sample slip"
                />
              </Button>
            </div>
          ) : null}
        </>
        {/* A real printer and the screen together. Not offered with the demo printer chosen,
            where the screen is already where slips go. */}
        {chosen === DEMO_PRINTER ? null : (
          <div className="flex items-center gap-2 border-t pt-3">
            <label htmlFor="demo-mirror" className="cursor-pointer text-sm font-medium">
              <FormattedMessage
                defaultMessage="Also show every slip on the demo printer"
                description="Label of the switch printing to the demo printer as well as the real one"
              />
            </label>
            <Switch
              id="demo-mirror"
              className="ml-auto"
              checked={mirrored}
              onCheckedChange={setDemoMirrored}
            />
          </div>
        )}

        <div className="flex items-center gap-2 border-t pt-3">
          <label htmlFor="auto-print" className="cursor-pointer text-sm font-medium">
            <FormattedMessage
              defaultMessage="Print a slip for every card this device reads"
              description="Label of the auto-print switch"
            />
          </label>
          <Switch
            id="auto-print"
            className="ml-auto"
            checked={autoPrint}
            onCheckedChange={setAutoPrint}
          />
        </div>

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
    <div className="flex flex-wrap items-end gap-2 border-t pt-3 text-sm">
      <div className="grid gap-1">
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
          <SelectTrigger id="code-encoding" className="w-72">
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
        <div className="grid gap-1">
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
            <SelectTrigger id="code-page" className="w-36">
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
