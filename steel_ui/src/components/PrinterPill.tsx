import { PrinterIcon, RefreshCwIcon } from "lucide-react";
import * as React from "react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { canRecord, useEvent } from "@/api/events";
import { useArrivedReads } from "@/api/readoutArrivals";
import { rowForRead } from "@/api/readouts";
import { PrinterCard } from "@/components/PrinterCard";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { useAutoPrint } from "@/print/autoPrint";
import { useSlipTemplateCache } from "@/api/printTemplates";
import { useQueryClient } from "@tanstack/react-query";
import { useLastPrint } from "@/print/lastPrint";
import { usePrintingLevels } from "@/api/printing";
import { DEMO_PRINTER, useDemoMirrored } from "@/print/demoPrinter";
import { type PagePrinterKind, pagePrinterKind, reconnectPagePrinter } from "@/print/pagePrinter";
import { BROWSER_PRINTER, rememberedPrinterName, useChosenPrinter } from "@/print/thermal";
import { useBluetoothPrinter } from "@/print/bluetoothPrinterState";
import { useSlipPrinter } from "@/print/useSlipPrinter";
import { LightChip } from "@/components/LightChip";
import { cn } from "@/lib/utils";

/**
 * Whether slips are going to come out, on every screen of an event.
 *
 * The station pill's sibling, and deliberately its twin: the two questions somebody at a
 * finish asks from whatever screen they are on are "is the reader listening" and "is the
 * printer going to print". One was answerable from anywhere and the other was not — the
 * printer had no interface at all, and the switch that made a slip follow every card was a
 * tick box on one format's round page, which meant it did not exist on any other kind of
 * race.
 *
 * Shaped like the station pill — a dot, the printer, and which printer — and the dot carries
 * the state, one meaning each:
 *
 * * **grey** — no printer chosen. Slips still print, through the browser's dialog, one at a
 *   time. That is a working state, not a fault.
 * * **purple** — the demo printer: slips show on screen, nothing comes out of a printer.
 * * **green** — a printer is set up on this device. It does not
 *   blink when a slip goes out: the paper, or the slip on the screen, says that.
 * * **amber** — the paper is low, or the Bluetooth printer this page drives is not connected
 *   (after a reload it is connected again by itself where the browser allows, and retried
 *   while it stays chosen).
 * * **red** — the last slip did not print, and pressing this says why. This is the state the
 *   whole thing exists for; before it, paper that never came out said nothing at all.
 *
 * Only for somebody who may record. A viewer's page never stores a card read, so it can
 * never print one automatically, and a control that could do nothing is a control that
 * teaches the wrong thing about the screen.
 */
export function PrinterPill({ eventId }: { eventId: string }) {
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  const { data: event } = useEvent(eventId);
  const chosen = useChosenPrinter();
  const last = useLastPrint();
  const bluetooth = useBluetoothPrinter();
  // A printer the page drives itself, whichever way (`print/pagePrinter.ts`): one state for all.
  const own = pagePrinterKind(chosen);
  // **A way picked is not a printer**: USB or Bluetooth chosen with nothing ever connected is
  // no printer yet, and is drawn as none. Amber is for one that was connected — on this page,
  // or before a reload, when its name was kept — and is not now.
  const awaited = Boolean(own) && !bluetooth.connected && !bluetooth.name && !rememberedPrinterName();
  const bluetoothDown = Boolean(own) && !bluetooth.connected && !awaited;
  useBluetoothReconnect(own && !bluetooth.connected && !bluetooth.connecting ? own : null);
  // Keeps this device's copy of the format's slip fresh while the competition is open, so a
  // card read prints at once rather than waiting on the network.
  const templateCache = useSlipTemplateCache(event.schema?.schema_id);
  // The organisation's and the user's printers and slips, kept on this device for the slip
  // that prints next (`api/printing.ts`).
  usePrintingLevels(canRecord(event.role));

  if (!canRecord(event.role)) return null;

  const failed = last && !last.ok;

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      {/* Renders nothing. Mounted here because the bar is on every screen of the event, and
          a card can be read while somebody is looking at any of them. */}
      <AutoPrintOnArrival eventId={eventId} />
      <DialogTrigger asChild>
        {/* The station pill's twin in shape: a dot that says whether it works, the device's
            own icon, and which device it is. */}
        <LightChip
          // Tinted like the station's pill: green with a printer chosen, purple the demo one,
          // red after a print failed.
          light={failed ? "failed" : chosen === DEMO_PRINTER ? "demo" : chosen && !awaited ? "ok" : null}
          className="shrink-0 gap-2"
          title={
            failed
              ? intl.formatMessage({
                  defaultMessage: "The last slip did not print",
                  description: "Tooltip of the printer pill when the last slip failed",
                })
              : bluetoothDown
                ? intl.formatMessage({
                    defaultMessage: "The printer is not connected",
                    description: "Tooltip of the printer pill when the printer the page drives is not connected",
                  })
                : intl.formatMessage({
                  defaultMessage: "Where slips print",
                  description: "Tooltip of the printer pill in the event bar",
                })
          }
        >
          <span
            aria-hidden
            className={cn(
              "size-2 rounded-full",
              failed
                ? "bg-destructive"
                : last?.paper === "low" || bluetoothDown
                  ? "bg-amber-500"
                  : chosen === DEMO_PRINTER
                    ? "bg-demo"
                    : chosen && !awaited
                      ? "bg-emerald-500"
                    : "bg-muted-foreground/40",
            )}
          />
          <PrinterIcon className="size-4" aria-hidden />
          <span className="hidden text-xs sm:inline">
            <PrinterLabel />
          </span>
        </LightChip>
      </DialogTrigger>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage
              defaultMessage="Slip printer"
              description="Heading of the printer dialog"
            />
          </DialogTitle>
        </DialogHeader>
        <PrinterCard bare />
        <SlipTemplateStatus eventId={eventId} cache={templateCache} />
      </DialogContent>
    </Dialog>
  );
}

/** How often a chosen Bluetooth printer that is not connected is tried again. */
const BLUETOOTH_RETRY_MS = 20_000;

/**
 * Connects the chosen Bluetooth printer again with no click — after a reload, or once it is
 * back in range — loading the Web Bluetooth code only when there is something to connect.
 */
function useBluetoothReconnect(wanted: PagePrinterKind | null) {
  React.useEffect(() => {
    if (!wanted) return;
    let stopped = false;
    const attempt = () => {
      if (!stopped) void reconnectPagePrinter(wanted, rememberedPrinterName()).catch(() => false);
    };
    attempt();
    const timer = window.setInterval(attempt, BLUETOOTH_RETRY_MS);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [wanted]);
}

/** Which printer slips go to on this device, as the pill and the home page's card name it. */
export function PrinterLabel() {
  const chosen = useChosenPrinter();
  const mirrored = useDemoMirrored();
  const page = useBluetoothPrinter();
  // A device's name in the station pill's type, so the two pills read alike; "No printer" is a
  // sentence, as "No station" is. A way the page drives, with no printer ever connected on it,
  // is no printer either.
  if (!chosen || (pagePrinterKind(chosen) && !page.connected && !page.name && !rememberedPrinterName())) {
    return (
      <FormattedMessage
        defaultMessage="No printer"
        description="Printer pill: no slips are printed"
      />
    );
  }
  if (chosen === BROWSER_PRINTER) {
    return (
      <FormattedMessage
        defaultMessage="Browser"
        description="Printer pill: slips go through the browser's print dialog"
      />
    );
  }
  return (
    <span className="font-mono">
      {chosen === DEMO_PRINTER ? (
        <FormattedMessage
          defaultMessage="Demo"
          description="Printer pill: slips appear on screen instead of on paper"
        />
      ) : (
        (rememberedPrinterName() ?? (
          <FormattedMessage
            defaultMessage="Printer ready"
            description="Printer pill: a thermal printer is chosen"
          />
        ))
      )}
      {/* And the screen as well — see the printer dialog's switch. */}
      {mirrored && chosen !== DEMO_PRINTER ? " + Demo" : null}
    </span>
  );
}

/**
 * Which slip prints, where it comes from, and a way to fetch it again now.
 *
 * A competition's own slip comes with the competition's data; the format's is kept on this
 * device and checked for a newer one every few minutes (`useSlipTemplateCache`). Either way a
 * slip prints from what is already here.
 */
function SlipTemplateStatus({
  eventId,
  cache,
}: {
  eventId: string;
  cache: ReturnType<typeof useSlipTemplateCache>;
}) {
  const intl = useIntl();
  const queryClient = useQueryClient();
  const { data: event } = useEvent(eventId);
  const [busy, setBusy] = useState(false);
  const own = Boolean(event.print_template);
  const refresh = async () => {
    setBusy(true);
    try {
      await Promise.all([
        cache.refetch(),
        queryClient.refetchQueries({ queryKey: ["events"], exact: false }),
      ]);
    } finally {
      setBusy(false);
    }
  };
  const fetched = cache.dataUpdatedAt
    ? intl.formatTime(new Date(cache.dataUpdatedAt), { hour: "2-digit", minute: "2-digit" })
    : null;

  return (
    <div className="flex flex-wrap items-center gap-3 rounded-md border p-3 text-sm">
      <div className="min-w-0 flex-1">
        <p className="font-medium">
          <FormattedMessage defaultMessage="Print template" description="Heading of a preset's slip section" />
        </p>
        <p className="text-xs text-muted-foreground">
          {own ? (
            <FormattedMessage
              defaultMessage="This competition's own slip, which comes with its data."
              description="Printer dialog: the slip is the competition's own"
            />
          ) : fetched ? (
            <FormattedMessage
              defaultMessage="The format's slip, kept on this device and printed from here. Last fetched at {time}; checked again every few minutes."
              description="Printer dialog: the format's slip, cached on the device"
              values={{ time: fetched }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="The format's slip. Not on this device yet: the first slip fetches it."
              description="Printer dialog: no cached slip yet"
            />
          )}
        </p>
        {cache.isError ? (
          <p className="text-xs text-destructive">
            <FormattedMessage
              defaultMessage="Could not fetch it just now; the copy on this device prints."
              description="Printer dialog: refreshing the slip failed"
            />
          </p>
        ) : null}
      </div>
      <Button size="sm" variant="outline" disabled={busy} onClick={() => void refresh()}>
        <RefreshCwIcon className={cn("size-4", busy && "animate-spin")} aria-hidden />
        <FormattedMessage defaultMessage="Refresh" description="Fetches the print template again now" />
      </Button>
    </div>
  );
}

/**
 * A slip for every card this page stores, when the desk has asked for one.
 *
 * **Reads this page stored, and no others** — the same rule the assign prompt follows
 * (`api/readoutArrivals`): the machine that read the card is the machine with the paper in
 * it, and a browser three tables away printing a slip for somebody else's card is a slip
 * nobody collects.
 *
 * It lives in the bar rather than on a results screen because a card arrives whatever page
 * somebody is on. It used to hang off one format's round page, which meant automatic
 * printing quietly did not exist for any other kind of event — the bug this component is the
 * fix for.
 *
 * The row is fetched back rather than built from the read: the numbers on the slip have to be
 * the ones on the screen, which means the format's own reading of the card
 * (`annotate_readouts`) rather than a second opinion worked out here.
 */
function AutoPrintOnArrival({ eventId }: { eventId: string }) {
  const { data: event } = useEvent(eventId);
  const autoPrint = useAutoPrint();
  const print = useSlipPrinter({
    schemaId: event.schema?.schema_id,
    // The competition's own slip, which it carries.
    slip: event.print_template,
    // Which format, so the slip can name the round the card was read into.
    pluginId: event.schema?.plugin_id,
    event: {
      id: event.id,
      name: event.name,
      date: event.date,
      // Decides whether the slip carries a code to the runner's own result: a private race
      // has no page to send them to.
      visibility: event.visibility,
      slip_password: event.slip_password,
    },
  });

  useArrivedReads([eventId, event.id, event.slug], (read) => {
    if (!autoPrint || !read.cardNumber) return;
    void (async () => {
      // The row it became — a re-read of the same card keeps the id it already had, and
      // looking this up by the id this page generated silently printed nothing.
      const row = await rowForRead(eventId, read);
      // Nothing found is not a failure worth a red light: the read landed, and the row it
      // becomes is the format's to produce a moment later.
      if (!row) return;
      // **Nobody's card, nobody's slip.** A read that matches no entry has no name, no
      // class and no result on it — a slip for one is a blank piece of paper that somebody
      // at the desk then has to look at and throw away, printed at the exact moment they
      // are busy asking whose card it was. It prints when they say, from the row, and not
      // before.
      // Nobody is still nobody. An arrival with no runner prints nothing — the slip would
      // be a blank page handed over at the moment the desk is asking whose card it is — and
      // the assignment that follows announces itself, which is when it prints.
      if (!String(row.competitor_id ?? "")) return;
      await print(row);
    })().catch(() => {
      // Already announced by the printer — see `print/lastPrint`, which is what the pill
      // above draws. Swallowed here so an automatic print cannot become an unhandled
      // rejection on a page nobody is watching the console of.
    });
  });

  return null;
}
