import { DeviceFault } from "@/components/DeviceFault";
import { DeviceBlock } from "@/components/DeviceBlock";
import type * as React from "react";
import { useHasStartDesk } from "@/api/plugins";
import { can, onAMachine } from "@/lib/environment";
import { AstroidIcon, BluetoothIcon, PlugIcon, PlugZapIcon, RadioIcon, UsbIcon } from "lucide-react";
import { lazy, Suspense, useId, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type BrowserStation, useBrowserStation } from "@/api/browserStation";
import { readerBtUnavailable } from "@/api/readerBtAvailable";
import {
  type StationEvent,
  useConnectStation,
  useDisconnectStation,
  useSetStationTime,
  useStationDevices,
  useStationStatus,
  type StationStatus,
} from "@/api/station";
import { useConfirm } from "@/components/Confirm";
import { InventedStationSettings, useInventedStation } from "@/components/InventedStation";
import { useEvent } from "@/api/events";
import { ExternalLink } from "@/components/ExternalLink";
import { RequestError } from "@/components/RequestError";
import { MachineReaderBt } from "@/components/MachineReaderBt";
import { StationDescription } from "@/components/StationDescription";
import { Badge } from "@/components/ui/badge";
import { RelativeTime } from "@/components/RelativeTime";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";
import { type StationMode, setStationMode, useStationMode } from "@/api/stationMode";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

/**
 * The Reader BT, loaded only where the browser could use one: its Bluetooth code and its own
 * WebAssembly are a download a page reading cards off a cable never needs.
 */
const ReaderBtSection = lazy(() => import("@/components/ReaderBtSection").then((m) => ({ default: m.ReaderBtSection })));

/**
 * Whichever timing station this page can actually reach.
 *
 * Two of them exist, for two different situations, and the page shows both when both
 * apply:
 *
 * * **On this machine** — a station plugged into the machine that served the page, driven
 *   over HTTP. Works from any browser at the venue over plain HTTP, which is what the
 *   helper at the download tent has.
 * * **In this browser** — a station plugged into the computer the page is open on, driven
 *   by the page itself over Web Serial. Needs a secure context, so it works on the cloud
 *   and on localhost and not on a venue machine's plain-HTTP address. It is what lets
 *   somebody run a small event with a browser and a cable and nothing installed.
 *
 * Inside the desktop app's own window the browser one is deliberately absent: that
 * machine has drivers and holds the port through its own reader, and two things opening
 * one serial port fight over it.
 */
export function StationCard(props: {
  /** Absent outside an event — the invented station belongs to one. */
  eventId?: string;
  demo?: boolean;
  /** Inside a dialog that already says what this is: no heading, no frame of its own. */
  bare?: boolean;
} = {}) {
  const { eventId, demo = false, bare = false } = props;
  const startDesk = useHasStartDesk(eventId);
  const intl = useIntl();
  const confirm = useConfirm();
  const app = onAMachine();
  const devices = useStationDevices(Boolean(app));
  const status = useStationStatus(Boolean(app));
  const connect = useConnectStation();
  const disconnect = useDisconnectStation();
  const setTime = useSetStationTime();
  const browser = useBrowserStation();
  const [device, setDevice] = useState("");
  const invented = useInventedStationSelected(demo ? eventId : undefined);
  const inventedStation = useInventedStation(eventId ?? "");
  const [transport, setTransport] = useTransport(demo && Boolean(eventId), invented);

  // **One way in at a time.** Switching the tab turns off whatever is listening another way —
  // the invented station, a cable (the machine's or this browser's), a Reader BT (the
  // machine's or this browser's) — after saying which: two stations feeding one race is a card
  // read twice, or a practice card filed beside a real one.
  const switchTransport = async (next: Transport) => {
    if (next === transport) return;
    const machineBt = Boolean(held?.connected && held.device?.startsWith("bt:"));
    const machineUsb = Boolean(held?.connected) && !machineBt;
    // The browser's Bluetooth client is loaded only where a reader can be used; where it was
    // never loaded, nothing is connected through it.
    const readerBt = readerBtUnavailable() === null ? await import("@/api/readerBtWeb") : null;
    const browserBt = browser.bluetooth || Boolean(readerBt?.readerBtState().connected);
    // `browser.connected` covers a Reader BT as well; a cable is the rest of it.
    const browserUsb = browser.connected && !browser.bluetooth;
    const off: { name: string; stop: () => unknown }[] = [];
    if (next !== "demo" && invented)
      off.push({
        name: intl.formatMessage({ defaultMessage: "the demo station", description: "Station switched off when changing how the station connects" }),
        stop: () => inventedStation.select(false),
      });
    if (next !== "usb" && (machineUsb || browserUsb))
      off.push({
        name: intl.formatMessage({ defaultMessage: "the USB station", description: "Station switched off when changing how the station connects" }),
        stop: async () => {
          if (machineUsb) await disconnect.mutateAsync();
          if (browserUsb) await browser.disconnect();
        },
      });
    if (next !== "bluetooth" && (machineBt || browserBt))
      off.push({
        name: intl.formatMessage({ defaultMessage: "the Reader BT", description: "Station switched off when changing how the station connects" }),
        stop: async () => {
          if (machineBt) await disconnect.mutateAsync();
          if (browserBt) readerBt?.disconnectReaderBt();
        },
      });
    if (off.length) {
      const ok = await confirm({
        title: intl.formatMessage({ defaultMessage: "Switch the station?", description: "Title asking before changing how the station connects while one is on" }),
        description: intl.formatMessage(
          {
            defaultMessage: "This turns off {stations}. Card reads come in one way at a time.",
            description: "Body asking before changing how the station connects; stations is a list such as 'the demo station and the USB station'",
          },
          { stations: intl.formatList(off.map((o) => o.name), { type: "conjunction" }) },
        ),
        confirmLabel: intl.formatMessage({ defaultMessage: "Switch", description: "Button changing how the station connects, turning the current one off" }),
      });
      if (!ok) return;
      for (const station of off) await station.stop();
    }
    setTransport(next);
  };

  const held = status.data;
  // The machine's station is a Reader BT when its device is a Bluetooth one (`bt:…`).
  const heldOverBt = Boolean(held?.connected && held.device?.startsWith("bt:"));
  const candidates = devices.data?.devices ?? [];
  // A platform with no way to reach a station at all. Said once, in place of the list and
  // the picker: on a phone every one of those controls leads nowhere, and an empty list
  // reads as "check the cable" — which is the wrong thing to go and do.
  const cannotHost = devices.data ? !devices.data.supported : false;

  // What is plugged in and openable, and what is plugged in and not. The second list is
  // the one worth showing without being asked for: a reader whose driver is missing is
  // absent from every other view of the machine, so saying nothing here reads as "no
  // cable" and sends somebody looking for the wrong fault.
  const connectable = candidates.filter((candidate) => !candidate.unavailable);
  const blocked = candidates.filter((candidate) => candidate.unavailable);

  // Chosen for the operator rather than waited for. The station the machine names is the
  // one they meant; if there is exactly one thing plugged in, it is also the one they
  // meant. Anything they pick themselves wins from then on.
  const suggested =
    connectable.find((candidate) => candidate.sportident) ??
    (connectable.length === 1 ? connectable[0] : undefined);
  const chosen = device || suggested?.id || "";

  // Not served by an app, and this browser cannot drive a station either. The card used
  // to disappear here, which is the worst answer: somebody looking for their station
  // finds nothing at all and cannot tell whether it is missing, broken or unsupported.
  // It now says which, because every one of these has a different next step.
  const stationless = !app && browser.unavailable !== null;

  const syncClock = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Set the station's clock from this machine?",
        description: "Title of the station clock confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "Punch times come from the station's clock, so a station set wrong produces a whole field of times that are wrong the same way and look plausible. Only do this before the race — changing it mid-race makes the punches before and after disagree.",
        description: "Body of the station clock confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Set the clock",
        description: "Button setting the station clock",
      }),
    });
    if (ok) setTime.mutate();
  };

  return (
    <Card className={cn(bare && "gap-4 border-0 bg-transparent py-0 shadow-none")}>
      {/* The station that is not there, offered like any other device — see
          `InventedStation`. Only on a demo event, where there is nothing real to plug in
          and the chain from card to result is the thing being rehearsed. */}
      {/* What a card on this reader is for, before which reader: the same box reads runs
          out at the finish and ticks runners off at the start. */}
      {/* Not offered on an event with no start desk — start times turned off, or a format
          without one: there is nobody there to tick off (`useHasStartDesk`). */}
      {startDesk === false ? null : <StationModeToggle bare={bare} />}
      {/* How the station reaches this screen: a cable, Bluetooth, or (on a demo race) the
          invented one. Each shows only its own setup below. */}
      <TransportToggle value={transport} onChange={(next) => void switchTransport(next)} demo={demo && Boolean(eventId)} bare={bare} />
      {bare ? null : (
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          {held?.connected ? (
            <PlugZapIcon className="size-4" aria-hidden />
          ) : (
            <PlugIcon className="size-4" aria-hidden />
          )}
          <FormattedMessage
            defaultMessage="Timing station"
            description="Heading of the station card"
          />
          {held?.connected || browser.connected ? (
            <Badge variant="secondary" className="ml-auto">
              <FormattedMessage
                defaultMessage="Connected"
                description="The station is open on this machine"
              />
            </Badge>
          ) : null}
        </CardTitle>
      </CardHeader>
      )}

      <CardContent className={cn("grid gap-3", bare && "px-0")}>
        {transport === "demo" && eventId ? <DemoPanel eventId={eventId} /> : null}
        {transport === "bluetooth" ? (
          <BluetoothPanel
            app={Boolean(app)}
            usbHeld={Boolean(held?.connected) && !heldOverBt}
            readerBt={heldOverBt ? held : null}
            onDisconnect={() => disconnect.mutate()}
            disconnecting={disconnect.isPending}
            eventId={eventId}
          />
        ) : null}
        {transport !== "usb" ? null : (
          <>
        {/* A Reader BT the machine holds is its station too, but it is shown — and let go —
            under Bluetooth, where it was connected. */}
        {app && heldOverBt ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="A Reader BT is connected. Disconnect it under Bluetooth to use a station on a cable instead."
              description="USB panel of the station card while a Reader BT is held"
            />
          </p>
        ) : !app ? null : held?.connected ? (
          <DeviceBlock
            icon={<UsbIcon aria-hidden />}
            connected
            name={held.label ?? held.device}
            status={
              <>
                <FormattedMessage defaultMessage="Connected" description="The station is open on this machine" />
                <span className="ml-2 font-mono text-muted-foreground">{held.device}</span>
              </>
            }
          >
            <Button size="sm" variant="outline" disabled={setTime.isPending} loading={setTime.isPending} onClick={syncClock}>
              <FormattedMessage defaultMessage="Set the clock" description="Button setting the station clock" />
            </Button>
            <Button size="sm" variant="outline" disabled={disconnect.isPending} loading={disconnect.isPending} onClick={() => disconnect.mutate()}>
              <FormattedMessage defaultMessage="Disconnect" description="Button releasing the station" />
            </Button>
          </DeviceBlock>
        ) : (
          // `min-w-0` down the chain: a device's name ("SPORTident USB to UART Bridge Controller
          // (597675)") would otherwise size the column, and the dialog, past a phone's width.
          <div className="flex min-w-0 flex-col gap-2 sm:flex-row sm:items-end">
            <div className="grid min-w-0 flex-1 gap-2">
              <Label htmlFor="station-device">
                <FormattedMessage
                  defaultMessage="Plugged in"
                  description="Label of the station device picker"
                />
              </Label>
              <Select value={chosen} onValueChange={setDevice}>
                <SelectTrigger id="station-device" className="w-full min-w-0">
                  <SelectValue
                    placeholder={intl.formatMessage({
                      defaultMessage: "Pick the cable",
                      description: "Placeholder of the station device picker",
                    })}
                  />
                </SelectTrigger>
                <SelectContent>
                  {connectable.map((candidate) => (
                    <SelectItem key={candidate.id} value={candidate.id}>
                      <span className="flex items-center gap-2">
                        {candidate.label}
                        {candidate.sportident ? (
                          <Badge variant="secondary">
                            <FormattedMessage
                              defaultMessage="SPORTident"
                              description="Badge on a device the machine names as a SPORTident"
                            />
                          </Badge>
                        ) : null}
                      </span>
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <Button
              className="w-full sm:w-auto"
              disabled={!chosen || connect.isPending}
              loading={connect.isPending}
              onClick={() => connect.mutate({ device: chosen })}
            >
              <FormattedMessage
                defaultMessage="Connect"
                description="Button opening the station"
              />
            </Button>
          </div>
        )}

        {app && held?.connected && held.station ? (
          <StationDescription station={held.station} problems={held.problems ?? []} baud={held.baud} />
        ) : null}

        {/* Plugged in, and not openable. Shown outside the picker on purpose: it cannot
            be chosen, and it is the one line on this screen with something to do about
            it. The reason comes from the machine, in its own words. */}
        {app && !held?.connected
          ? blocked.map((candidate) => (
              <p key={candidate.id} role="alert" className="text-sm break-words text-destructive [overflow-wrap:anywhere]">
                <FormattedMessage
                  defaultMessage="{device} — {reason}"
                  description="A device that is plugged in but cannot be opened, and why"
                  values={{ device: candidate.label, reason: candidate.unavailable }}
                />
                {candidate.driver_url ? (
                  <>
                    {" "}
                    <ExternalLink href={candidate.driver_url} className="underline underline-offset-2">
                      <FormattedMessage
                        defaultMessage="Download the driver"
                        description="Link to the driver a plugged-in station is missing"
                      />
                    </ExternalLink>
                  </>
                ) : null}
              </p>
            ))
          : null}

        {app && cannotHost ? (
          // Not "nothing is plugged in". This device could not use a reader if one were,
          // and telling somebody to check the cable would send them after a fault that is
          // not there. The reason comes from the server, which is the side that knows
          // which transports its build has.
          <p className="text-sm text-muted-foreground">
            {devices.data?.unsupported_reason ?? (
              <FormattedMessage
                defaultMessage="This device cannot open a station reader."
                description="Shown where the platform has no way to reach a station at all"
              />
            )}
          </p>
        ) : app && connectable.length === 0 && blocked.length === 0 && !held?.connected ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="No reader is plugged into this machine."
              description="Empty state of the station device list"
            />
          </p>
        ) : null}

        {connect.isError ? <RequestError error={connect.error} /> : null}
        {setTime.isSuccess ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Clock set."
              description="Confirmation that the station clock was set"
            />
          </p>
        ) : null}
        {setTime.isError ? <RequestError error={setTime.error} /> : null}
        {/* Not a Reader BT's failure: that is said on its own tab, and a cable is not at fault. */}
        {held?.error && !held.connected && !/^opening bt:/.test(held.error) ? (
          <p role="alert" className="text-sm break-words text-destructive [overflow-wrap:anywhere]">
            {held.error}
          </p>
        ) : null}

        {held?.connected ? <StationFeed events={held.events} /> : null}

        {browser.supported ? <BrowserStationSection station={browser} /> : null}
        {stationless ? <WhyNoStation reason={browser.unavailable} /> : null}
          </>
        )}
      </CardContent>
    </Card>
  );
}

/**
 * Why this page cannot see a station, in the terms of the next thing to do about it.
 *
 * Three reasons and three different answers, which is the whole point of saying it rather
 * than rendering nothing.
 */
function WhyNoStation({ reason }: { reason: BrowserStation["unavailable"] }) {
  return (
    <div className="grid gap-2 rounded-md border border-dashed px-3 py-2.5">
      <div className="flex items-center gap-2">
        <UsbIcon className="size-4 shrink-0" aria-hidden />
        <span className="font-medium">
          <FormattedMessage
            defaultMessage="No station on this page"
            description="Heading shown when neither station option is available"
          />
        </span>
      </div>
      <p className="text-sm text-muted-foreground">
        {reason === "insecure" ? (
          <FormattedMessage
            defaultMessage="A browser only talks to a station over a secure connection, and this page was served over plain HTTP. Open it over HTTPS, or from the machine itself, and the station appears here."
            description="Why the browser cannot use a station: the page is not a secure context"
          />
        ) : reason === "desktop-app" ? (
          <FormattedMessage
            defaultMessage="Inside the desktop app the station is handled by the app itself, which holds it for the whole race."
            description="Why the browser station is not offered inside the desktop app"
          />
        ) : (
          <FormattedMessage
            defaultMessage="This browser cannot talk to a station. Chrome and Edge can; Firefox and Safari cannot."
            description="Why the browser cannot use a station: no Web Serial support"
          />
        )}
      </p>
    </div>
  );
}

/**
 * A station plugged into the computer this page is open on.
 *
 * The browser asks which device every time and remembers nothing unless told to, which is
 * the permission model doing its job: a page cannot go looking at what somebody has
 * plugged in.
 */
function BrowserStationSection({ station }: { station: BrowserStation }) {
  const intl = useIntl();
  const confirm = useConfirm();

  const syncClock = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Set the station's clock from this computer?",
        description: "Title of the browser station clock confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "Punch times come from the station's clock, so a station set wrong produces a whole field of times that are wrong the same way and look plausible. Only do this before the race.",
        description: "Body of the browser station clock confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Set the clock",
        description: "Button setting the station clock",
      }),
    });
    if (ok) await station.setClock();
  };

  return (
    <div className="grid gap-3 border-t pt-3">
      <DeviceBlock
        icon={<UsbIcon aria-hidden />}
        connected={station.connected}
        name={<FormattedMessage defaultMessage="A station on this computer" description="Heading of the browser-driven station section" />}
        status={
          station.connected ? (
            <FormattedMessage defaultMessage="Connected" description="The station is open on this machine" />
          ) : station.remembered ? (
            <FormattedMessage defaultMessage="Not connected; this browser knows a cable from before" description="Station dialog: the browser's station is not open, and a port was granted earlier" />
          ) : (
            <FormattedMessage defaultMessage="No station connected yet" description="Station dialog: the browser's station was never connected" />
          )
        }
      >
        {station.connected ? (
          <>
            <Button size="sm" variant="outline" onClick={syncClock}>
              <FormattedMessage defaultMessage="Set the clock" description="Button setting the station clock" />
            </Button>
            <Button size="sm" variant="outline" onClick={() => void station.disconnect()}>
              <FormattedMessage defaultMessage="Disconnect" description="Button releasing the station" />
            </Button>
          </>
        ) : (
          <>
            {station.remembered ? (
              <Button onClick={() => void station.connect()}>
                <FormattedMessage defaultMessage="Connect" description="Button opening the station this browser already knows" />
              </Button>
            ) : null}
            <Button variant={station.remembered ? "outline" : "default"} onClick={() => void station.connect({ pick: true })}>
              <FormattedMessage defaultMessage="Choose a cable" description="Button opening the browser's serial port picker" />
            </Button>
          </>
        )}
      </DeviceBlock>

      <DeviceFault message={station.error} />

      {station.connected && station.station ? (
        <StationDescription station={station.station} problems={station.problems} baud={station.baud} />
      ) : null}

      {station.connected ? (
        <StationFeed events={station.events.map((e) => ({ at: e.at, ...e.event }))} />
      ) : null}
    </div>
  );
}

/**
 * What the station has said lately, newest first.
 *
 * Worth showing even when nothing is being recorded from it yet: it is how somebody
 * proves the cable works, by touching a card to the station and watching a line appear.
 */
function StationFeed({ events }: { events: StationEvent[] }) {
  const recent = [...events].reverse().slice(0, 8);

  if (recent.length === 0) {
    return (
      <p className="flex items-center gap-2 border-t pt-3 text-sm text-muted-foreground">
        <RadioIcon className="size-4" aria-hidden />
        <FormattedMessage
          defaultMessage="Listening. Touch a card to the station to check it."
          description="Empty state of the live station feed"
        />
      </p>
    );
  }

  return (
    <ul className="grid gap-1 border-t pt-3">
      {recent.map((event, index) => (
        <li key={`${event.at}-${index}`} className="flex items-center gap-2 text-sm">
          {/* Through the shared component, so it follows the reader's choice between
              "2 minutes ago" and 14:52. This is the list where that matters most: a card
              read is reconciled against a clock on a wall, and an age makes whoever is at
              the finish do the subtraction. */}
          <span className="font-mono text-xs text-muted-foreground">
            <RelativeTime at={event.at} />
          </span>
          <span>
            {event.type === "card_inserted" ? (
              <FormattedMessage
                defaultMessage="Card {number} on the station"
                description="A card was placed on the station"
                values={{ number: event.number }}
              />
            ) : event.type === "card_read" ? (
              <FormattedMessage
                // An explicit id, like every message here with a plural in it: the
                // extractor and the bundler hash those two different ways, and the
                // message then renders as its own id. See `scripts/check-message-ids.mjs`.
                id="station.card-read"
                defaultMessage="Card {number} read, {punches, plural, one {# control} other {# controls}}"
                description="A card's contents were read off it"
                values={{
                  number: event.card?.number,
                  punches: event.card?.punches.length ?? 0,
                }}
              />
            ) : null}
            {event.type === "card_read" && event.card?.battery?.low ? (
              <span className="ml-2 font-medium text-amber-700 dark:text-amber-400">
                <FormattedMessage
                  defaultMessage="— the card's battery is low"
                  description="Station feed: a SIAC just read reports a low battery"
                />
              </span>
            ) : null}
            {event.type === "card_read" ? null : event.type === "card_removed" ? (
              <FormattedMessage
                defaultMessage="Card {number} lifted off"
                description="A card was removed from the station"
                values={{ number: event.number }}
              />
            ) : event.type === "error" && event.message ? (
              // Said in full: a card that did not read is somebody standing at the station,
              // and the reason is what the person at the desk acts on.
              <span className="min-w-0 text-destructive [overflow-wrap:anywhere]">{event.message}</span>
            ) : (
              <span className="font-mono text-xs">{event.type}</span>
            )}
          </span>
        </li>
      ))}
    </ul>
  );
}

type Transport = "usb" | "bluetooth" | "demo";
const TRANSPORT_KEY = "steel.stationTransport";

/** Opens the station's setup on its cable tab next time — for a station just plugged in. */
export function showCableTab() {
  try {
    window.localStorage?.setItem(TRANSPORT_KEY, "usb");
  } catch {
    // Private browsing: the tab it opens on is the one last chosen.
  }
}

/** Whether this device has the invented station switched on for the event. */
function useInventedStationSelected(eventId: string | undefined) {
  // Hooks cannot be skipped, so an event-less card asks about an event that never exists.
  return useInventedStation(eventId ?? "").selected && Boolean(eventId);
}

/**
 * Which way the station reaches this screen, remembered on this device. Starts on what is in
 * use: the invented station when it is on, a cable otherwise. Demo is offered only on a demo
 * race, and falls back to a cable anywhere else.
 */
function useTransport(demoOffered: boolean, invented: boolean): [Transport, (next: Transport) => void] {
  const [chosen, setChosen] = useState<Transport | null>(() => {
    try {
      const held = window.localStorage?.getItem(TRANSPORT_KEY);
      return held === "usb" || held === "bluetooth" || held === "demo" ? held : null;
    } catch {
      return null;
    }
  });
  const fallback: Transport = invented && demoOffered ? "demo" : "usb";
  const value = chosen === "demo" && !demoOffered ? fallback : (chosen ?? fallback);
  const set = (next: Transport) => {
    setChosen(next);
    try {
      window.localStorage?.setItem(TRANSPORT_KEY, next);
    } catch {
      // Private browsing: the choice holds for this visit.
    }
  };
  return [value, set];
}

/** USB, Bluetooth or the demo station, as one segmented control. */
function TransportToggle({
  value,
  onChange,
  demo,
  bare,
}: {
  value: Transport;
  onChange: (next: Transport) => void;
  demo: boolean;
  bare: boolean;
}) {
  const option = (which: Transport, icon: React.ReactNode, label: React.ReactNode, hint: React.ReactNode) => (
    <button
      type="button"
      aria-pressed={value === which}
      onClick={() => onChange(which)}
      className={cn(
        "flex min-w-0 flex-1 cursor-pointer flex-col items-center gap-0.5 rounded-sm px-2 py-1.5 text-sm font-medium transition-colors outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
        value === which ? "bg-background text-foreground shadow-sm" : "text-muted-foreground hover:text-foreground",
      )}
    >
      <span className="flex items-center gap-1.5">
        {icon}
        {label}
      </span>
      <span className="truncate text-[0.6875rem] font-normal text-muted-foreground">{hint}</span>
    </button>
  );
  return (
    <div className={cn("flex rounded-md bg-muted p-0.5", !bare && "mx-4 sm:mx-6")} role="group">
      {option(
        "usb",
        <UsbIcon className="size-4" aria-hidden />,
        "USB",
        // SPORTident's product names, in every language.
        "BSM7, BSM8 Mini Reader",
      )}
      {option("bluetooth", <BluetoothIcon className="size-4" aria-hidden />, "Bluetooth", "Reader BT")}
      {demo
        ? option(
            "demo",
            <AstroidIcon className="size-4" aria-hidden />,
            <FormattedMessage defaultMessage="Demo" description="Station transport: the invented station of a demo race" />,
            <FormattedMessage defaultMessage="Invented station" description="Hint under the Demo option of the station transport" />,
          )
        : null}
    </div>
  );
}

/** The Reader BT: searched for by the app, or paired from this browser; or why neither can. */
function BluetoothPanel({
  app,
  usbHeld,
  readerBt,
  onDisconnect,
  disconnecting,
  eventId,
}: {
  app: boolean;
  usbHeld: boolean;
  /** The Reader BT this machine holds, when it holds one. */
  readerBt?: StationStatus | null;
  onDisconnect?: () => void;
  disconnecting?: boolean;
  eventId?: string;
}) {
  if (app && readerBt) {
    return (
      <DeviceBlock
        icon={<BluetoothIcon aria-hidden />}
        connected
        name={readerBt.label ?? "Reader BT"}
        status={
          <>
            <FormattedMessage defaultMessage="Connected" description="The station is open on this machine" />
            <span className="ml-2 font-mono text-muted-foreground">{readerBt.device?.replace(/^bt:/, "")}</span>
          </>
        }
      >
        <Button size="sm" variant="outline" disabled={disconnecting} loading={disconnecting} onClick={onDisconnect}>
          <FormattedMessage defaultMessage="Disconnect" description="Button releasing the station" />
        </Button>
      </DeviceBlock>
    );
  }
  if (app) {
    if (usbHeld) {
      return (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="A USB station is connected. Disconnect it under USB to use a Reader BT instead."
            description="Bluetooth panel of the station card while a cable station is held"
          />
        </p>
      );
    }
    return can.reachAReaderBt() ? (
      <MachineReaderBt />
    ) : (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This device cannot reach a Reader BT."
          description="Bluetooth panel of the station card where the machine has no Bluetooth route"
        />
      </p>
    );
  }
  const unavailable = readerBtUnavailable();
  if (unavailable === null) {
    return (
      <Suspense fallback={null}>
        <ReaderBtSection eventId={eventId} />
      </Suspense>
    );
  }
  return (
    <p className="text-sm text-muted-foreground">
      {unavailable === "insecure" ? (
        <FormattedMessage
          defaultMessage="Bluetooth needs a secure page. Open Salg-O on its https address, or use the app."
          description="Bluetooth panel of the station card on a plain-HTTP page"
        />
      ) : (
        <FormattedMessage
          defaultMessage="This browser cannot reach Bluetooth devices. Use Chrome or Edge, or the Salg-O app."
          description="Bluetooth panel of the station card in a browser without Web Bluetooth"
        />
      )}
    </p>
  );
}

/**
 * The demo race's invented station: where it is, on or off, and its settings in place.
 */
function DemoPanel({ eventId }: { eventId: string }) {
  const { data: event } = useEvent(eventId);
  const station = useInventedStation(eventId);
  return (
    <div className="grid gap-3">
      <InventedStationChoice eventId={eventId} bare />
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="When it is on, its controls float at the bottom right of every page of this race: play and pause, three cards on demand, the last card again, and these settings behind the gear."
          description="Where the invented station's controls are, in the station card's Demo panel"
        />
      </p>
      {station.selected ? <InventedStationSettings eventId={eventId} pluginId={event.schema?.plugin_id} /> : null}
    </div>
  );
}

/** Readout or start, as two halves of one control: one of them is always what the reader does. */
function StationModeToggle({ bare }: { bare: boolean }) {
  const mode = useStationMode();
  const option = (value: StationMode, label: React.ReactNode) => (
    <button
      type="button"
      aria-pressed={mode === value}
      onClick={() => setStationMode(value)}
      className={cn(
        "flex-1 rounded-sm px-3 py-1.5 text-sm font-medium transition-colors outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50",
        mode === value ? "bg-background text-foreground shadow-sm" : "text-muted-foreground hover:text-foreground",
      )}
    >
      {label}
    </button>
  );
  return (
    <div className={cn("flex rounded-md bg-muted p-0.5", !bare && "mx-4 sm:mx-6")} role="group">
      {option(
        "readout",
        <FormattedMessage defaultMessage="Readout" description="Reader mode: cards are read out at the finish" />,
      )}
      {option(
        "start",
        <FormattedMessage defaultMessage="Start check" description="Reader mode: a card at the start ticks its runner off" />,
      )}
    </div>
  );
}

function InventedStationChoice({ eventId, bare }: { eventId: string; bare: boolean }) {
  const station = useInventedStation(eventId);
  const id = useId();
  return (
    <div className={cn("grid gap-2 rounded-md border border-dashed border-demo bg-demo/5 px-3 py-2.5", !bare && "mx-4 sm:mx-6")}>
      <div className="flex flex-wrap items-center gap-2 text-demo">
        <AstroidIcon className="size-4 shrink-0" aria-hidden />
        <label htmlFor={id} className="cursor-pointer text-sm font-medium">
          <FormattedMessage
            defaultMessage="Invented station"
            description="Name of the invented station in the station card"
          />
        </label>
        {/* On or off, one control: the station is in use or it is not. */}
        <Switch
          id={id}
          className="ml-auto"
          checked={station.selected}
          onCheckedChange={(on) => station.select(on)}
        />
      </div>
    </div>
  );
}
