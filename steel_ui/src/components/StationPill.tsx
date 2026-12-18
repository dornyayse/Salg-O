import { useNow } from "@/lib/now";
import { onAMachine } from "@/lib/environment";
import { AstroidIcon, BluetoothIcon, FlagIcon, UsbIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { useBrowserStation } from "@/api/browserStation";
import { useStationMode } from "@/api/stationMode";
import { useEvent } from "@/api/events";
import { useStationStatus } from "@/api/station";
import { SportidentLogo } from "@/components/PlatformLogos";
import { DemoPrinterTray } from "@/components/DemoPrinterTray";
import { InventedStationDock, useInventedStation } from "@/components/InventedStation";
import { StationCard, showCableTab } from "@/components/StationCard";
import { StationArrival } from "@/components/StationArrival";
import { ReadoutRoutingLabel, ReadoutRoutingPanel, useReadoutRouting } from "@/components/ReadoutRouting";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { LightChip } from "@/components/LightChip";
import { cn } from "@/lib/utils";

/**
 * The station's light, for the pill and the home page's card alike: whether one is listening,
 * whether a card was just read, which cable, and whether there is anything here to offer at all
 * — no station, a browser that could not drive one, and no invented one to reach for.
 */
export function useStationLight(eventId: string, demo: boolean) {
  const app = onAMachine();
  // Ticking each second: "a card was just read" is eight seconds of pulse, then not.
  const now = useNow(1000);
  // A demo event can be listening to a station that is not there — see `InventedStation`.
  const invented = useInventedStation(eventId);
  const { data: event } = useEvent(eventId);
  const machine = useStationStatus(Boolean(app));
  const browser = useBrowserStation();
  const mode = useStationMode();

  // Either kind of station counts: the one plugged into the machine serving this page,
  // or the one plugged into the computer looking at it. To the person at the tent they
  // are the same question.
  const connected =
    Boolean(machine.data?.connected) || browser.connected || (demo && invented.selected);
  // Listening only to the invented station: purple in the bar rather than green, so a practice
  // run never passes for a real reader at a glance.
  const inventedOnly = connected && !machine.data?.connected && !browser.connected;
  const events = machine.data?.connected ? (machine.data.events ?? []) : browser.events;
  const lastCard = [...events]
    .reverse()
    .find((entry) => ("event" in entry ? entry.event.type : entry.type) === "card_inserted");
  const recent =
    lastCard && now - Date.parse(lastCard.at) < 8000 ? true : false;
  // Which station is listening, rather than that one is: at a tent with two laptops and a spare
  // reader, "listening" does not say which cable to wiggle.
  const listeningOn = machine.data?.connected
    ? portName(machine.data.device, machine.data.label)
    : browser.connected
      ? // A browser is never told the port's name — Web Serial hands over a handle, not a path.
        "USB"
      : "Demo";

  // Nothing to show and nothing to offer: no station here, this browser could not drive
  // one either, and there is no invented one to reach for. The card behind the pill would
  // only explain an absence.
  const offered = Boolean(app) || browser.unavailable === null || connected || demo;
  // The machine lost its station without anybody letting it go and is opening it again.
  const reconnecting = !connected && Boolean(machine.data?.reconnecting);
  // ...and gave up: red for a while, so a station that went at the finish is noticed, then
  // simply no station.
  const disconnected = useRecentlyDisconnected(connected ? null : machine.data?.disconnected_at);
  // A station that will punch or erase the cards held on it, not read them: red in every bar.
  const misconfigured =
    Boolean(machine.data?.connected && machine.data.problems?.some((p) => p.severity === "severe")) ||
    (browser.connected && browser.problems.some((p) => p.severity === "severe"));
  // Which way the station reaches this race, for its mark in the bar. A machine's Reader BT is
  // held like a cable under a `bt:` id; a lost one is told by the id it was held under.
  const machineBt = Boolean(machine.data?.device?.startsWith("bt:"));
  const kind: "usb" | "bluetooth" | "demo" | null = machine.data?.connected
    ? machineBt
      ? "bluetooth"
      : "usb"
    : browser.connected
      ? browser.bluetooth
        ? "bluetooth"
        : "usb"
      : connected
        ? "demo"
        : reconnecting || disconnected
          ? machineBt
            ? "bluetooth"
            : "usb"
          : null;
  return { event, connected, inventedOnly, recent, listeningOn, mode, offered, reconnecting, disconnected, misconfigured, kind };
}

/** How long a station given up as disconnected is shown red before it reads as none. */
const DISCONNECTED_SHOWN_MS = 30_000;

/** Whether `at` is within the last half minute, re-rendering when it stops being. */
function useRecentlyDisconnected(at: string | null | undefined): boolean {
  const until = at ? Date.parse(at) + DISCONNECTED_SHOWN_MS : 0;
  // Re-read the time when the half minute runs out, so the red goes without a poll.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const left = until - Date.now();
    if (left <= 0) return;
    const timer = window.setTimeout(() => setNow(Date.now()), left + 50);
    return () => window.clearTimeout(timer);
  }, [until]);
  return until > now;
}

/**
 * Whether the reader is listening, on every screen of an event.
 *
 * The complaint this answers: it was never clear when the station was active. It could
 * only be found on one page, it said nothing anywhere else, and "connected" and "nothing
 * plugged in" looked the same from two feet away — which at a download tent is the
 * difference between a queue moving and a queue not.
 *
 * So it is a light in the bar, with five states and one meaning each. Grey is a dot; every
 * other state is the mark of the way the station is connected — USB, Bluetooth, or the demo's
 * (purple rather than green) — in the state's colour, so the bar says which station too:
 *
 * * **grey** — no station. Nothing is being read, and nothing will be.
 * * **amber, pulsing** — the station went away without being let go (a pulled cable) and
 *   the machine is opening it again. Cards are not being read until it turns green.
 * * **red** — it did not come back within ten seconds and was given up; for half a minute,
 *   then grey.
 * * **green, steady** — connected and listening. Cards will be read.
 * * **green, pulsing** — a card was seen in the last few seconds. This is the state that
 *   proves the whole chain works, and it is why the pill animates rather than just
 *   changing colour: an operator holds a card to the station and watches the bar.
 *
 * Pressing it opens the station itself, so the device is one tap from anywhere rather
 * than four clicks into settings.
 */
export function StationPill({ eventId, demo = false }: { eventId: string; demo?: boolean }) {
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  const { event, connected, inventedOnly, recent, mode, offered, reconnecting, disconnected, misconfigured, kind } =
    useStationLight(eventId, demo);
  // Which round reads are filed under, on a race with more than one: the other half of "where
  // does a card go", so in the same pill and the same dialog.
  const routing = useReadoutRouting(eventId);

  if (!offered && !routing) return null;
  const app = onAMachine();

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <LightChip
          // The whole chip in the light's colour while a station is on, so "listening" reads
          // from across the tent and not only from the mark.
          light={
            !kind
              ? null
              : misconfigured || (!connected && disconnected)
                ? "failed"
                : reconnecting
                  ? "waiting"
                  : inventedOnly
                    ? "demo"
                    : "ok"
          }
          // From `lg` up: the dot and the mark in a fixed block, then a column cut short with an
          // ellipsis — the reader's mode over the round (no round line on a race with one).
          // Which station, on which port, is the dialog's to say, not the bar's.
          className="gap-2 lg:h-auto lg:max-w-52 lg:py-1"
          aria-label={intl.formatMessage({
            defaultMessage: "Timing station",
            description: "Heading of the station card",
          })}
        >
          <span className="flex shrink-0 items-center gap-2">
            {/* Grey dot for no station; otherwise the way it is connected — USB, Bluetooth or
                the demo's — in the light's colour, so the bar says which station as well as
                whether. */}
            {kind ? (
              <StationKindIcon
                kind={kind}
                className={cn(
                  "size-3.5",
                  misconfigured || (!connected && disconnected)
                    ? "text-destructive"
                    : reconnecting
                      ? "text-amber-500"
                      : inventedOnly
                        ? "text-demo"
                        : "text-emerald-600 dark:text-emerald-400",
                  (recent || reconnecting) && "animate-pulse",
                )}
              />
            ) : (
              <span aria-hidden className="size-2 rounded-full bg-muted-foreground/40" />
            )}
            {/* The same mark whether or not anything is in it: the dot beside it says which. */}
            <SportidentLogo className="size-4" />
          </span>
          {/* At the start the reader ticks runners off rather than reading runs out — said in
              the bar, because a reader in the wrong mode files a morning's starts as nothing at
              all. */}
          <span className="hidden min-w-0 text-left leading-tight lg:grid">
            <span className="truncate text-xs font-medium">
              {mode === "start" ? (
                <FormattedMessage defaultMessage="Start check" description="Reader mode: a card at the start ticks its runner off" />
              ) : (
                <FormattedMessage defaultMessage="Readout" description="Reader mode: cards are read out at the finish" />
              )}
            </span>
            {routing?.label ? (
              <span className={cn("truncate text-xs", routing.accepting ? "text-muted-foreground" : "text-destructive")}>
                {routing.label}
              </span>
            ) : null}
          </span>
          {/* Below `lg`, on the bar's second row: a flag at the start, and the round. */}
          {mode === "start" ? (
            <FlagIcon className="size-3.5 lg:hidden" aria-hidden />
          ) : null}
          {routing ? (
            <span className="contents lg:hidden">
              <ReadoutRoutingLabel routing={routing} />
            </span>
          ) : null}
        </LightChip>
      </DialogTrigger>
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage
              defaultMessage="Timing station"
              description="Heading of the station card"
            />
          </DialogTitle>
        </DialogHeader>
        {routing ? <ReadoutRoutingPanel eventId={eventId} /> : null}
        {offered ? <StationCard key={eventId} eventId={eventId} demo={demo} bare /> : null}
      </DialogContent>
      {/* On a machine: a station plugged in while none is connected opens this dialog, on its
          cable tab, where the machine has already picked the station that arrived. */}
      {app ? (
        <StationArrival
          onArrive={() => {
            showCableTab();
            setOpen(true);
          }}
        />
      ) : null}
      {demo ? (
        // The demo devices' toolbars, in one row in the bottom-right corner: the printer's
        // beside the station's, on every screen of a demo race and nowhere else. Each draws
        // nothing until it is chosen. Never on paper (`/print`).
        // Above a page's save bar while there is one (`--save-bar-offset`, `DraftSave`), so
        // its buttons are never under the tools.
        <div className="pointer-events-none fixed right-4 bottom-[calc(var(--save-bar-offset,0px)+5rem)] z-40 flex flex-wrap items-end justify-end gap-2 lg:bottom-[calc(var(--save-bar-offset,0px)+1.5rem)] print:hidden">
          <DemoPrinterTray />
          <InventedStationDock
            eventId={eventId}
            pluginId={event?.schema?.plugin_id}
            round={event?.active_stage ?? null}
            onOpenStation={() => setOpen(true)}
          />
        </div>
      ) : null}
    </Dialog>
  );
}

/**
 * A cable as somebody would name it: `COM3`, `ttyUSB0`. A HID reader has no port, only ids,
 * so its label — the reader's own name — says it better.
 */
export function portName(device: string | null | undefined, label: string | null | undefined): string {
  if (!device) return label || "USB";
  if (device.startsWith("hid:")) return label || "USB";
  return device.split(/[\\/]/).pop() || device;
}

/** The mark for the way a station is connected. */
function StationKindIcon({ kind, className }: { kind: "usb" | "bluetooth" | "demo"; className: string }) {
  const Icon = kind === "usb" ? UsbIcon : kind === "bluetooth" ? BluetoothIcon : AstroidIcon;
  return <Icon className={className} aria-hidden />;
}
