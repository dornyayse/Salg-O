import { useParams } from "@tanstack/react-router";
import { BluetoothIcon, BotIcon, FileJsonIcon, PrinterIcon, SparklesIcon, UsbIcon } from "lucide-react";
import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";

import { canRecord, type EventSummary } from "@/api/events";
import {
  AndroidLogo,
  BrowserLogo,
  SportidentLogo,
  WindowsLogo,
} from "@/components/PlatformLogos";
import { serverOrigin } from "@/components/ApiKeyCabinet";
import { ExternalLink } from "@/components/ExternalLink";
import { AssistantSetup } from "@/components/AssistantSetup";
import { PrinterCard } from "@/components/PrinterCard";
import { PrinterLabel } from "@/components/PrinterPill";
import { StationCard } from "@/components/StationCard";
import { useStationLight } from "@/components/StationPill";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Tooltip } from "@/components/ui/tooltip";
import { useLastPrint } from "@/print/lastPrint";
import { useChosenPrinter } from "@/print/thermal";
import { DEMO_PRINTER } from "@/print/demoPrinter";
import { cn } from "@/lib/utils";

/**
 * The two devices at a finish, side by side on the page a competition opens on: the
 * SPORTident station and the slip printer. Each says what the bar's pill says, with room to
 * say what the device is for, and opens the same setup the pill does.
 */
export function DeviceCards({ event }: { event: EventSummary }) {
  return (
    <div className="grid gap-4 empty:hidden sm:grid-cols-2">
      <SportIdentCard event={event} />
      <PrinterHomeCard event={event} />
      <AssistantsCard event={event} />
    </div>
  );
}

/** Where a device can be driven from: the two apps, and a browser. */
type Platform = "windows" | "android" | "browser";

function PlatformMark({
  platform,
  children,
}: {
  platform: Platform;
  children: ReactNode;
}) {
  const logo =
    platform === "windows" ? (
      <WindowsLogo className="size-4" />
    ) : platform === "android" ? (
      <AndroidLogo className="size-4" />
    ) : (
      <BrowserLogo className="size-4" />
    );
  return (
    <Tooltip content={children}>
      <span
        className="inline-flex cursor-help rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
        tabIndex={0}
      >
        {logo}
      </span>
    </Tooltip>
  );
}

/** SPORTident's driver page — `steel_si::SPORTIDENT_DRIVER_URL`. */
const SPORTIDENT_DRIVER_URL = "https://www.sportident.com/products/usb-driver";

/** A link out of a tooltip, in a new tab so the race stays open. */
function SupportLink({ href, children }: { href: string; children: ReactNode }) {
  return (
    <ExternalLink href={href} className="underline underline-offset-2">
      {children}
    </ExternalLink>
  );
}

/**
 * How a SPORTident station connects, as one mark with what that needs: USB for the BSM7 and BSM8,
 * Bluetooth for the Reader BT. On the front page, first in each station's row of marks.
 */
export function ConnectionMark({ kind }: { kind: "usb" | "bluetooth" }) {
  return (
    <Tooltip
      content={
        kind === "usb" ? (
          <FormattedMessage
            defaultMessage="USB. Windows needs the <driver>SPORTident USB driver</driver>, in <app>Salg-O</app> and in a browser alike; Android needs none."
            description="Front page station card: tooltip of the USB mark; the tag links to the driver"
            values={{
              driver: (chunks) => <SupportLink href={SPORTIDENT_DRIVER_URL}>{chunks}</SupportLink>,
            }}
          />
        ) : (
          <FormattedMessage
            defaultMessage="Bluetooth Low Energy only: never paired in the system's settings, <app>Salg-O</app> connects to it itself. In a browser it needs <ble>Web Bluetooth</ble>."
            description="Front page station card: tooltip of the Bluetooth mark beside the Reader BT; the tag links to a browser support table"
            values={{
              ble: (chunks) => <SupportLink href="https://caniuse.com/web-bluetooth">{chunks}</SupportLink>,
            }}
          />
        )
      }
    >
      <span
        className="inline-flex cursor-help rounded-sm text-muted-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
        tabIndex={0}
      >
        {kind === "usb" ? <UsbIcon className="size-4" aria-label="USB" /> : <BluetoothIcon className="size-4" aria-label="Bluetooth" />}
      </span>
    </Tooltip>
  );
}

/** Where a SPORTident station works, as marks with how — on a race's card and the front page. */
export function StationPlatforms() {
  return (
    <>
      <PlatformMark platform="windows">
        <FormattedMessage
          defaultMessage="Windows app: over a USB cable, with the <driver>SPORTident USB driver</driver> installed"
          description="Home page's station card: tooltip of the Windows mark; the tag links to the driver"
          values={{
            driver: (chunks) => (
              <SupportLink href={SPORTIDENT_DRIVER_URL}>
                {chunks}
              </SupportLink>
            ),
          }}
        />
      </PlatformMark>
      <PlatformMark platform="android">
        <FormattedMessage
          defaultMessage="Android app: over a USB-OTG cable"
          description="Home page's station card: tooltip of the Android mark"
        />
      </PlatformMark>
      <PlatformMark platform="browser">
        {/* Two browser APIs, not one: Web Serial on a computer, and WebUSB on Android, where
            Chrome's Web Serial reaches Bluetooth only (`lib/webUsbSerial.ts`). */}
        <FormattedMessage
          defaultMessage="In a browser: Chrome or Edge on a computer, through <serial>Web Serial</serial>; Chrome on Android, through <usb>WebUSB</usb>. Not Firefox or Safari."
          description="Home page's station card: tooltip of the browser mark; the tags link to browser support tables"
          values={{
            serial: (chunks) => (
              <SupportLink href="https://caniuse.com/web-serial">
                {chunks}
              </SupportLink>
            ),
            usb: (chunks) => (
              <SupportLink href="https://caniuse.com/webusb">
                {chunks}
              </SupportLink>
            ),
          }}
        />
      </PlatformMark>
    </>
  );
}

/** Where slips print, as marks with how — on a race's card and the front page. */
export function PrinterPlatforms() {
  return (
    <>
      <PlatformMark platform="windows">
        <FormattedMessage
          defaultMessage="Windows app: a printer installed with its driver"
          description="Home page's printer card: tooltip of the Windows mark"
        />
      </PlatformMark>
      <PlatformMark platform="android">
        <FormattedMessage
          defaultMessage="Android app: a printer paired over Bluetooth"
          description="Home page's printer card: tooltip of the Android mark"
        />
      </PlatformMark>
    </>
  );
}

function SportIdentCard({ event }: { event: EventSummary }) {
  const demo = Boolean(event.demo);
  // Keyed as the bar's station pill keys it — by the race as the address names it — so a
  // demo station chosen here is the one the bar and the dock show.
  const { eventId: addressed } = useParams({ strict: false });
  const key = addressed ?? event.id;
  const { connected, inventedOnly, recent, listeningOn, offered, reconnecting, disconnected } = useStationLight(
    key,
    demo,
  );
  if (!offered) return null;
  return (
    <DeviceCard
      icon={<SportidentLogo className="size-4" />}
      title={
        <FormattedMessage
          defaultMessage="SPORTident"
          description="Heading of the home page's station card"
        />
      }
      platforms={<StationPlatforms />}
      light={connected ? (inventedOnly ? "demo" : "ok") : reconnecting ? "waiting" : disconnected ? "failed" : "off"}
      pulse={recent || reconnecting}
      state={
        reconnecting ? (
          <FormattedMessage
            defaultMessage="Reconnecting…"
            description="Station pill: the station was unplugged or stopped answering and is being opened again"
          />
        ) : disconnected ? (
          <FormattedMessage
            defaultMessage="Disconnected"
            description="Station pill: the station was lost and could not be opened again"
          />
        ) : connected ? (
          recent ? (
            <FormattedMessage
              defaultMessage="Card read"
              description="Station pill: a card was just read"
            />
          ) : (
            <FormattedMessage
              defaultMessage="Listening on {port}"
              description="Home page's station card: a station is connected"
              values={{
                port: <span className="font-mono">{listeningOn}</span>,
              }}
            />
          )
        ) : (
          <FormattedMessage
            defaultMessage="No station"
            description="Station pill: nothing is connected"
          />
        )
      }
      actionIcon={<SportidentLogo className="size-4" />}
      dialogTitle={
        <FormattedMessage
          defaultMessage="Timing station"
          description="Heading of the station card"
        />
      }
    >
      <StationCard key={key} eventId={key} demo={demo} bare />
    </DeviceCard>
  );
}

function PrinterHomeCard({ event }: { event: EventSummary }) {
  const chosen = useChosenPrinter();
  const last = useLastPrint();
  // As the pill: a viewer's page never stores a card read, so it never prints one.
  if (!canRecord(event.role)) return null;
  return (
    <DeviceCard
      icon={<PrinterIcon className="size-4" aria-hidden />}
      title={
        <FormattedMessage
          defaultMessage="Slip printer"
          description="Heading of the printer dialog"
        />
      }
      platforms={<PrinterPlatforms />}
      light={last && !last.ok ? "failed" : chosen === DEMO_PRINTER ? "demo" : chosen ? "ok" : "off"}
      state={<PrinterLabel />}
      actionIcon={<PrinterIcon className="size-4" aria-hidden />}
      dialogTitle={
        <FormattedMessage
          defaultMessage="Slip printer"
          description="Heading of the printer dialog"
        />
      }
    >
      <PrinterCard bare />
    </DeviceCard>
  );
}

function DeviceCard({
  icon,
  title,
  platforms,
  light,
  pulse = false,
  state,
  actionIcon,
  dialogTitle,
  children,
}: {
  icon: ReactNode;
  title: ReactNode;
  /** Where the device works, as marks beside the title. */
  platforms: ReactNode;
  /** As the bar's pills: `demo` is a practice device only, drawn in the demo colour. */
  light: "ok" | "demo" | "off" | "failed" | "waiting";
  pulse?: boolean;
  state: ReactNode;
  /** The device's own mark, on the button that opens its setup. */
  actionIcon: ReactNode;
  dialogTitle: ReactNode;
  children: ReactNode;
}) {
  return (
    <Card>
      <CardHeader>
        <div className="flex items-center justify-between gap-2">
          <CardTitle className="flex items-center gap-2">
            {icon}
            {title}
          </CardTitle>
          <div className="flex items-center gap-1.5">{platforms}</div>
        </div>
      </CardHeader>
      <CardContent className="grid gap-3">
        <p className="flex items-center gap-2 text-sm font-medium">
          <span
            aria-hidden
            className={cn(
              "size-2 shrink-0 rounded-full",
              light === "failed"
                ? "bg-destructive"
                : light === "ok"
                  ? "bg-emerald-500"
                  : light === "demo"
                    ? "bg-demo"
                  : light === "waiting"
                    ? "bg-amber-500"
                    : "bg-muted-foreground/40",
              pulse && "animate-ping",
            )}
          />
          <span>{state}</span>
        </p>
        <Dialog>
          <DialogTrigger asChild>
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="justify-self-start"
            >
              {actionIcon}
              <FormattedMessage
                defaultMessage="Settings"
                description="Home page's station, printer and AI cards: opens the setup"
              />
            </Button>
          </DialogTrigger>
          <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
            <DialogHeader>
              <DialogTitle>{dialogTitle}</DialogTitle>
            </DialogHeader>
            {children}
          </DialogContent>
        </Dialog>
      </CardContent>
    </Card>
  );
}

/**
 * steel driven by an AI assistant or a script — a promotion as much as a card: the two doors,
 * MCP and OpenAPI (`docs/AI_ACCESS.md`), and a dialog that walks through connecting one.
 */
function AssistantsCard({ event }: { event: EventSummary }) {
  const origin = serverOrigin().replace(/\/$/, "");
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <SparklesIcon className="size-4 text-amber-500 dark:text-amber-400" aria-hidden />
          <FormattedMessage defaultMessage="AI assistants" description="Heading of the home page's card about MCP and API keys" />
        </CardTitle>
      </CardHeader>
      <CardContent className="grid gap-3 text-sm">
        <ul className="grid gap-1.5">
          <li className="flex min-w-0 items-center gap-2">
            <BotIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
            <span className="shrink-0">MCP</span>
            <code className="truncate font-mono text-xs text-muted-foreground" title={`${origin}/api/mcp`}>
              {origin}/api/mcp
            </code>
          </li>
          <li className="flex min-w-0 items-center gap-2">
            <FileJsonIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
            <span className="shrink-0">OpenAPI</span>
            <code className="truncate font-mono text-xs text-muted-foreground" title={`${origin}/api/openapi.json`}>
              {origin}/api/openapi.json
            </code>
          </li>
        </ul>
        <Dialog>
          <DialogTrigger asChild>
            <Button type="button" variant="outline" size="sm" className="justify-self-start">
              <SparklesIcon className="size-4 text-amber-500 dark:text-amber-400" aria-hidden />
              <FormattedMessage
                defaultMessage="Settings"
                description="Home page's station, printer and AI cards: opens the setup"
              />
            </Button>
          </DialogTrigger>
          <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
            <DialogHeader>
              <DialogTitle>
                <FormattedMessage
                  defaultMessage="Connect an AI assistant"
                  description="Heading of the AI setup dialog"
                />
              </DialogTitle>
            </DialogHeader>
            <AssistantSetup origin={origin} event={event} />
          </DialogContent>
        </Dialog>
      </CardContent>
    </Card>
  );
}
