import { AstroidIcon, HistoryIcon, PrinterIcon, Trash2Icon, Volume2Icon, VolumeXIcon, XIcon } from "lucide-react";
import * as React from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { PrinterCard } from "@/components/PrinterCard";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { ThermalQr, ThermalStripLine } from "@/components/ThermalStrip";
import { cn } from "@/lib/utils";
import {
  DEMO_PRINTER,
  type DemoSlip,
  setDemoMuted,
  showAgain,
  tearOff,
  useDemoMirrored,
  useDemoMuted,
  useDemoPrinted,
  useDemoSlips,
} from "@/print/demoPrinter";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { useChosenPrinter } from "@/print/thermal";

/**
 * Where the demo printer's paper comes out, and its controls: beside the demo station's, in
 * the same row (`DemoDock`) and dressed the same way. Newest slip on top, the toolbar under.
 *
 * Drawn from the thermal lines, in a monospaced font at the paper's own width, so a line
 * that would wrap or be cut on the roll is wrapped or cut here too — the point of a demo
 * printer is to show what the real one would do, not a nicer version of it.
 *
 * The toolbar is there whenever the demo printer is the chosen one, slips or none, so muting
 * it is a press away before the first card rather than after it.
 */
export function DemoPrinterTray() {
  const intl = useIntl();
  const slips = useDemoSlips();
  // Wherever slips can reach the screen: the demo printer chosen, or a real one with the
  // screen as well.
  const mirrored = useDemoMirrored();
  const chosen = useChosenPrinter() === DEMO_PRINTER || mirrored;
  const muted = useDemoMuted();
  if (!chosen && slips.length === 0) return null;

  const label = (message: string) => ({ "aria-label": message, title: message });
  const muteLabel = muted
    ? intl.formatMessage({
        defaultMessage: "Show the demo printer's slips",
        description: "Button unmuting the demo printer",
      })
    : intl.formatMessage({
        defaultMessage: "Hide the demo printer's slips (it keeps printing)",
        description: "Button muting the demo printer: slips still print but are not shown",
      });

  return (
    <div className="pointer-events-auto flex max-h-[calc(100svh-8rem)] flex-col items-end gap-2">
      <div className="flex min-h-0 flex-col items-end gap-2 overflow-y-auto">
        {slips.map((slip) => (
          <Paper
            key={slip.id}
            slip={slip}
            tearLabel={intl.formatMessage({
              defaultMessage: "Tear off this slip",
              description: "Removes one slip from the demo printer's tray",
            })}
          />
        ))}
      </div>
      <div
        role="group"
        aria-label={intl.formatMessage({
          defaultMessage: "Demo printer",
          description: "Heading of the on-screen tray where the demo printer's slips appear",
        })}
        className="flex shrink-0 items-center gap-1 rounded-full border border-dashed border-demo bg-background/95 p-1 shadow-lg backdrop-blur"
      >
        <PrinterSettings />
        <Button
          type="button"
          size="sm"
          variant={muted ? "secondary" : "ghost"}
          className="size-9 rounded-full"
          onClick={() => setDemoMuted(!muted)}
          {...label(muteLabel)}
        >
          {muted ? <VolumeXIcon className="size-4" aria-hidden /> : <Volume2Icon className="size-4" aria-hidden />}
        </Button>
        <PrintedList />
        {slips.length > 0 ? (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="size-9 rounded-full"
            onClick={() => tearOff()}
            {...label(
              intl.formatMessage({
                defaultMessage: "Clear",
                description: "Removes every slip from the demo printer's tray",
              }),
            )}
          >
            <Trash2Icon className="size-4" aria-hidden />
          </Button>
        ) : null}
      </div>
    </div>
  );
}

/**
 * The toolbar's marks — the demo's and the printer's — as the button that opens the printer's
 * setup, the same dialog as the bar's printer pill.
 */
function PrinterSettings() {
  const intl = useIntl();
  const label = intl.formatMessage({ defaultMessage: "Slip printer", description: "Heading of the printer dialog" });
  return (
    <Dialog>
      <DialogTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="h-9 gap-1 rounded-full px-2.5"
          aria-label={label}
          title={label}
        >
          <AstroidIcon className="size-4 text-demo" aria-hidden />
          <PrinterIcon className="size-4" aria-hidden />
        </Button>
      </DialogTrigger>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{label}</DialogTitle>
        </DialogHeader>
        <PrinterCard bare />
      </DialogContent>
    </Dialog>
  );
}

/**
 * What this page has printed, newest first, and any of it back on the tray with a click. Kept
 * in memory only, so a reload clears it: this is the roll on the desk, not a record.
 */
function PrintedList() {
  const intl = useIntl();
  const printed = useDemoPrinted();
  const [open, setOpen] = React.useState(false);
  const title = intl.formatMessage({
    defaultMessage: "Printed slips",
    description: "Button and heading of the demo printer's list of printed slips",
  });
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="relative size-9 rounded-full"
          aria-label={title}
          title={title}
        >
          <HistoryIcon className="size-4" aria-hidden />
          {printed.length > 0 ? (
            <span className="absolute -top-0.5 -right-0.5 min-w-4 rounded-full bg-primary px-1 text-[10px] leading-4 text-primary-foreground tabular-nums">
              {printed.length}
            </span>
          ) : null}
        </Button>
      </PopoverTrigger>
      <PopoverContent side="top" align="start" className="w-72 p-1">
        <p className="px-2 py-1.5 text-xs font-medium text-muted-foreground">{title}</p>
        {printed.length === 0 ? (
          <p className="px-2 pb-2 text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Nothing printed since this page was opened."
              description="Empty state of the demo printer's list of printed slips"
            />
          </p>
        ) : (
          <ul className="max-h-80 overflow-y-auto">
            {printed.map((slip) => (
              <li key={slip.id}>
                <button
                  type="button"
                  className="flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-left text-sm hover:bg-accent focus-visible:bg-accent focus-visible:outline-none"
                  onClick={() => {
                    showAgain(slip.id);
                    setOpen(false);
                  }}
                >
                  <span className="shrink-0 font-mono text-xs text-muted-foreground tabular-nums">
                    {intl.formatTime(slip.at, { hour: "2-digit", minute: "2-digit", second: "2-digit" })}
                  </span>
                  <span className="min-w-0 flex-1 truncate">{slip.who}</span>
                  <span className="shrink-0 font-mono text-xs tabular-nums">{slip.what}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </PopoverContent>
    </Popover>
  );
}

/** How long a slip stays on the tray before it tears itself off, unless somebody is reading it. */
const SLIP_LIFETIME_MS = 5000;
/** The ring around the ✕: its radius in the 24-unit box, and its length. */
const RING_RADIUS = 10;
const RING_LENGTH = 2 * Math.PI * RING_RADIUS;

/**
 * Tears the slip off after [`SLIP_LIFETIME_MS`] of nobody looking at it, and draws what is left
 * of that onto `ring`. Paused while `paused` says so — the pointer on the slip, or focus in it —
 * and, because it runs on animation frames, while the tab is hidden: a slip printed behind
 * somebody's back is still there when they come back to it.
 */
function useTearsItselfOff(id: number, paused: React.RefObject<boolean>, ring: React.RefObject<SVGCircleElement | null>) {
  React.useEffect(() => {
    let left = SLIP_LIFETIME_MS;
    let last = performance.now();
    let frame = 0;
    const step = (now: number) => {
      if (!paused.current) left -= now - last;
      last = now;
      if (ring.current) ring.current.style.strokeDashoffset = String(RING_LENGTH * (1 - Math.max(left, 0) / SLIP_LIFETIME_MS));
      if (left <= 0) {
        tearOff(id);
        return;
      }
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [id, paused, ring]);
}

function Paper({ slip, tearLabel }: { slip: DemoSlip; tearLabel: string }) {
  const paused = React.useRef(false);
  const ring = React.useRef<SVGCircleElement>(null);
  useTearsItselfOff(slip.id, paused, ring);
  const pause = (on: boolean) => () => {
    paused.current = on;
  };
  return (
    <div
      className="relative shrink-0 bg-white px-3 py-4 font-mono text-[11px] leading-snug text-black shadow-lg ring-1 ring-black/10"
      // The roll's own width: so many characters of font A, and the padding a head leaves.
      style={{ width: `calc(${slip.columns}ch + 1.5rem)` }}
      onPointerEnter={pause(true)}
      onPointerLeave={pause(false)}
      onFocus={pause(true)}
      onBlur={pause(false)}
    >
      <Button
        size="icon"
        variant="ghost"
        className="absolute top-0.5 right-0.5 size-6 text-black/50 hover:bg-black/5 hover:text-black"
        aria-label={tearLabel}
        onClick={() => tearOff(slip.id)}
      >
        {/* What is left before it tears itself off, emptying clockwise from the top. */}
        <svg viewBox="0 0 24 24" className="pointer-events-none absolute inset-0 size-full -rotate-90" aria-hidden>
          <circle
            ref={ring}
            cx="12"
            cy="12"
            r={RING_RADIUS}
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeDasharray={RING_LENGTH}
            strokeDashoffset={0}
          />
        </svg>
        <XIcon className="size-3.5" aria-hidden />
      </Button>
      {slip.lines.map((line, index) =>
        line.qr ? (
          <ThermalQr key={index} link={line.qr} module={line.qrModule} />
        ) : line.strip ? (
          <ThermalStripLine key={index} strip={line.strip} text={line.text} />
        ) : (
          <div
            key={index}
            className={cn(
              "overflow-hidden whitespace-pre",
              line.bold && "font-bold",
              // Double width and height: twice the size, half the characters, as on paper.
              line.double && "text-[22px] leading-tight",
              line.align === "centre" && "text-center",
              line.align === "right" && "text-right",
            )}
          >
            {line.text || " "}
          </div>
        ),
      )}
    </div>
  );
}
