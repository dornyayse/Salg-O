import { createFileRoute, Link } from "@tanstack/react-router";
import { CheckIcon, MinusIcon, XIcon } from "lucide-react";
import type { ReactNode } from "react";
import { defineMessages, FormattedMessage, type MessageDescriptor, useIntl } from "react-intl";
import { siApple, siBrave, siFirefoxbrowser, siGooglechrome, siLinux, siOpera, siSafari, siVivaldi } from "simple-icons";

import { AppName } from "@/components/AppName";
import { AndroidLogo, WindowsLogo } from "@/components/PlatformLogos";
import { Logo } from "@/components/Logo";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

export const Route = createFileRoute("/compatibility")({
  head: () => ({
    meta: [
      { title: "Kompatibilitás · Compatibility · Salg-O" },
      { name: "description", content: "What Salg-O can do in each app and browser: SPORTident stations, slip printers, running a race offline, and the minimum versions." },
    ],
  }),
  component: CompatibilityPage,
});

/** What a race needs, a column each. */
const NEEDS = defineMessages({
  online: { defaultMessage: "Online", description: "Compatibility table column: using the cloud" },
  offline: { defaultMessage: "Offline", description: "Compatibility table column: running a race with no internet" },
  lanClient: { defaultMessage: "Local network, client", description: "Compatibility table column: joining a race another machine at the venue runs" },
  lanServer: { defaultMessage: "Local network, server", description: "Compatibility table column: running the race for the venue's other devices" },
  usbStation: { defaultMessage: "SI station, USB", description: "Compatibility table column: a SPORTident station on a cable" },
  bleStation: { defaultMessage: "SI station, Bluetooth LE", description: "Compatibility table column: the SPORTident Reader BT" },
  usbPrinter: { defaultMessage: "Slip printer, USB", description: "Compatibility table column" },
  blePrinter: { defaultMessage: "Slip printer, Bluetooth LE", description: "Compatibility table column" },
});
type Need = keyof typeof NEEDS;
const ORDER: Need[] = ["online", "offline", "lanClient", "lanServer", "usbStation", "bleStation", "usbPrinter", "blePrinter"];

const NOTES = defineMessages({
  venueAddress: { defaultMessage: "at the venue machine's address", description: "Compatibility note: a browser joins a race on the local network by opening the machine's address" },
  otg: { defaultMessage: "USB-OTG cable", description: "Compatibility note: a station plugged into a phone" },
  webSerial: { defaultMessage: "Web Serial", description: "Compatibility note: the browser API a station is reached through" },
  driver: { defaultMessage: "with SPORTident's USB driver", description: "Compatibility note: on Windows a station on a cable needs SPORTident's driver installed" },
  webSerialDriver: { defaultMessage: "Web Serial, with SPORTident's USB driver", description: "Compatibility note: Web Serial on Windows, where the station needs its driver" },
  firefoxSerialDriver: { defaultMessage: "Web Serial, from Firefox 151, with SPORTident's USB driver", description: "Compatibility note: Firefox on Windows" },
  webUsb: { defaultMessage: "WebUSB, on a USB-OTG cable", description: "Compatibility note: Chrome on Android reaches a station through WebUSB" },
  webBluetooth: { defaultMessage: "Web Bluetooth", description: "Compatibility note: the browser API a Bluetooth device is reached through" },
  noWebSerial: { defaultMessage: "This browser has neither Web Serial nor WebUSB, the only ways a page reaches a station on a cable.", description: "Compatibility tooltip: why a browser cannot use a USB station" },
  noWebBluetooth: { defaultMessage: "This browser has no Web Bluetooth, the only way a page reaches a Bluetooth device.", description: "Compatibility tooltip: why a browser cannot use a Bluetooth station or printer" },
  needsApp: { defaultMessage: "A browser cannot do this by itself: it needs the app.", description: "Compatibility tooltip: why a browser cannot run a race offline or serve others" },
  flag: { defaultMessage: "Web Bluetooth, behind a browser flag", description: "Compatibility note: Chrome on Linux has Web Bluetooth only with a flag switched on" },
  firefoxSerial: { defaultMessage: "Web Serial, from Firefox 151", description: "Compatibility note: Firefox on a computer has Web Serial since version 151" },
  webUsbPrinter: { defaultMessage: "WebUSB", description: "Compatibility note: the browser API a printer on a cable is reached through" },
  comPort: { defaultMessage: "Web Serial, a printer with a COM port only", description: "Compatibility note: on Windows a page reaches a cabled printer only as a serial port" },
  dialogOnly: { defaultMessage: "A page reaches a printer on a cable only through the system's print dialog, one press a slip: not usable at a finish.", description: "Compatibility tooltip: why a browser has no USB slip printer" },
});

/** A tick, a cross, or either with words: under a tick or a dash, behind a cross (a tooltip). */
type Cell = "yes" | "no" | ["yes" | "part" | "no", MessageDescriptor];
type Cells = Record<Need, Cell>;

/** What each kind of thing can do; a platform's row is one of these, with what differs on it. */
const APP: Cells = { online: "yes", offline: "yes", lanClient: "yes", lanServer: "yes", usbStation: "yes", bleStation: "yes", usbPrinter: "yes", blePrinter: "yes" };
const CHROMIUM: Cells = {
  online: "yes",
  offline: ["no", NOTES.needsApp],
  lanClient: ["yes", NOTES.venueAddress],
  lanServer: ["no", NOTES.needsApp],
  usbStation: ["yes", NOTES.webSerial],
  bleStation: ["yes", NOTES.webBluetooth],
  // Over WebUSB (`print/webUsbPrinter.ts`); Windows differs, below.
  usbPrinter: ["yes", NOTES.webUsbPrinter],
  blePrinter: ["yes", NOTES.webBluetooth],
};
/** Safari, and Firefox on a phone: no Web Serial, no WebUSB, no Web Bluetooth. */
const OTHER: Cells = {
  ...CHROMIUM,
  usbStation: ["no", NOTES.noWebSerial],
  bleStation: ["no", NOTES.noWebBluetooth],
  // The system's print dialog reaches a printer, a press a slip: not what a finish can use.
  usbPrinter: ["no", NOTES.dialogOnly],
  blePrinter: ["no", NOTES.noWebBluetooth],
};

const brand = (icon: { path: string; hex: string }, className = "size-5") => (
  <svg viewBox="0 0 24 24" className={className} aria-hidden>
    <path d={icon.path} fill={icon.hex === "000000" ? "currentColor" : `#${icon.hex}`} />
  </svg>
);

/** Firefox on a computer: Web Serial since 151 (May 2026), and still no Web Bluetooth. */
const FIREFOX: Cells = { ...OTHER, usbStation: ["yes", NOTES.firefoxSerial] };

/** A browser built on another's engine, which does what that one does: its mark, or its name. */
interface Kin {
  name: string;
  icon?: { path: string; hex: string };
}
/**
 * Microsoft Edge's mark. The icon set dropped it (simple-icons, from its release 12), so the
 * path is kept here from the last release that had it (11.0.0, CC0), in Edge's own blue.
 */
const siMicrosoftedge = {
  hex: "0078D7",
  path: "M21.86 17.86q.14 0 .25.12.1.13.1.25t-.11.33l-.32.46-.43.53-.44.5q-.21.25-.38.42l-.22.23q-.58.53-1.34 1.04-.76.51-1.6.91-.86.4-1.74.64t-1.67.24q-.9 0-1.69-.28-.8-.28-1.48-.78-.68-.5-1.22-1.17-.53-.66-.92-1.44-.38-.77-.58-1.6-.2-.83-.2-1.67 0-1 .32-1.96.33-.97.87-1.8.14.95.55 1.77.41.82 1.02 1.5.6.68 1.38 1.21.78.54 1.64.9.86.36 1.77.56.92.2 1.8.2 1.12 0 2.18-.24 1.06-.23 2.06-.72l.2-.1.2-.05zm-15.5-1.27q0 1.1.27 2.15.27 1.06.78 2.03.51.96 1.24 1.77.74.82 1.66 1.4-1.47-.2-2.8-.74-1.33-.55-2.48-1.37-1.15-.83-2.08-1.9-.92-1.07-1.58-2.33T.36 14.94Q0 13.54 0 12.06q0-.81.32-1.49.31-.68.83-1.23.53-.55 1.2-.96.66-.4 1.35-.66.74-.27 1.5-.39.78-.12 1.55-.12.7 0 1.42.1.72.12 1.4.35.68.23 1.32.57.63.35 1.16.83-.35 0-.7.07-.33.07-.65.23v-.02q-.63.28-1.2.74-.57.46-1.05 1.04-.48.58-.87 1.26-.38.67-.65 1.39-.27.71-.42 1.44-.15.72-.15 1.38zM11.96.06q1.7 0 3.33.39 1.63.38 3.07 1.15 1.43.77 2.62 1.93 1.18 1.16 1.98 2.7.49.94.76 1.96.28 1 .28 2.08 0 .89-.23 1.7-.24.8-.69 1.48-.45.68-1.1 1.22-.64.53-1.45.88-.54.24-1.11.36-.58.13-1.16.13-.42 0-.97-.03-.54-.03-1.1-.12-.55-.1-1.05-.28-.5-.19-.84-.5-.12-.09-.23-.24-.1-.16-.1-.33 0-.15.16-.35.16-.2.35-.5.2-.28.36-.68.16-.4.16-.95 0-1.06-.4-1.96-.4-.91-1.06-1.64-.66-.74-1.52-1.28-.86-.55-1.79-.89-.84-.3-1.72-.44-.87-.14-1.76-.14-1.55 0-3.06.45T.94 7.55q.71-1.74 1.81-3.13 1.1-1.38 2.52-2.35Q6.68 1.1 8.37.58q1.7-.52 3.58-.52Z",
};
const EDGE_KIN: Kin = { name: "Edge", icon: siMicrosoftedge };
const CHROMIUM_KIN: Kin[] = [{ name: "Opera", icon: siOpera }, { name: "Vivaldi", icon: siVivaldi }, { name: "Brave", icon: siBrave }];
/**
 * Samsung Internet's mark, which no icon set here carries: Samsung's own drawing, as Wikimedia
 * Commons holds it (public domain there as simple shapes; the mark itself is Samsung's).
 */
function SamsungInternetLogo({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 493 493" className={className} aria-hidden>
      <path
        fill="#7882FF"
        d="M488.5 173c-6.1-45.8-22.3-87.3-50.8-117.7C407.3 26.8 365.8 10.6 320 4.5 276.3-1.300 246.500.100 246.500.100S216.700-1.300 173 4.500C127.200 10.600 85.700 26.800 55.400 55.300 26.800 85.700 10.600 127.200 4.500 173-1.300 216.700.100 246.500.100 246.500s-1.400 29.800 4.400 73.500c6.100 45.800 22.300 87.300 50.800 117.700 30.400 28.600 71.900 44.800 117.600 50.900 43.700 5.800 73.500 4.400 73.500 4.400s29.800 1.400 73.500-4.400c45.800-6.100 87.300-22.300 117.600-50.900 28.600-30.400 44.800-71.900 50.800-117.700 5.800-43.700 4.400-73.500 4.400-73.500s1.500-29.800-4.300-73.500"
      />
      <circle cx="246" cy="245" r="131.500" fill="#FFF" />
      <path
        fill="#4D5CC1"
        d="M333.900 337.700c-33.300 0-73.800-8.500-114.200-23.800-40.400-15.300-76.300-35.900-101.200-58-40.400-35.900-37.900-63.700-32.800-77.100 5.100-13.400 21.700-35.900 75.700-35.900 33.300 0 73.800 8.500 114.200 23.800 40.400 15.300 76.300 35.900 101.200 58 40.400 35.900 37.900 63.700 32.800 77.100-5.100 13.400-21.700 35.900-75.700 35.900M161.500 184.600c-25 0-35.700 6.200-36.800 9-1.100 2.800 2.900 14.600 21.600 31.200 20.900 18.500 53.100 36.900 88.300 50.200 35.200 13.400 71.500 21.100 99.400 21.100 25 0 35.700-6.200 36.800-9 1.100-2.800-2.900-14.600-21.500-31.200-20.900-18.500-53.100-36.900-88.300-50.200-35.200-13.400-71.400-21.100-99.500-21.100z"
      />
      <path fill="#FFF" d="M124.700 194l245.900 93.400c8.200-24.200 9.500-51 2.100-77.400-19.500-70-92-111-162.100-91.500-40.200 11.200-70.800 39.900-85.900 75.500" />
    </svg>
  );
}

/** Chrome's mark and Edge's, for the column that is both. */
const chromeAndEdge = (
  <span className="inline-flex items-center gap-1">
    {brand(siGooglechrome)}
    {brand(siMicrosoftedge)}
  </span>
);

const TEXT = defineMessages({
  app: { defaultMessage: "Salg-O app", description: "Compatibility table row: the installed app" },
  chrome: { defaultMessage: "Chrome, Edge", description: "Compatibility table row: the two browsers most people have, which do the same" },
  chromeAndroid: { defaultMessage: "Chrome, Edge, Samsung Internet", description: "Compatibility table row: the browsers on an Android phone that do the same" },
  firefox: { defaultMessage: "Firefox", description: "Compatibility table row" },
  safari: { defaultMessage: "Safari", description: "Compatibility table row" },
  apple: { defaultMessage: "Apple", description: "Compatibility table group" },
  mac: { defaultMessage: "Mac", description: "Compatibility table: the kind of Apple device a row is about" },
  iphone: { defaultMessage: "iPhone, iPad", description: "Compatibility table: the kind of Apple device a row is about" },
  planned: { defaultMessage: "planned", description: "Compatibility table: marks an app that does not exist yet" },
  poorHost: { defaultMessage: "for a short race only", description: "Compatibility note: an iPhone as the machine running a race" },
});

interface Row {
  /** An app that is being prepared: what it is meant to do, drawn as a plan. */
  planned?: boolean;
  mark: ReactNode;
  /** Which device, where a group has several kinds. */
  on?: MessageDescriptor;
  name: MessageDescriptor;
  /** The browsers that are this one underneath, shown in brackets below it. */
  kin?: Kin[];
  /**
   * The oldest it is built for, a line each: the system, then the web view an app draws with
   * (`vite.config.ts`'s `build.target`, the APK's `minSdk`). Web Serial, WebUSB and Web
   * Bluetooth are all older than that floor, so a cell names the feature and no version of its own.
   */
  from: string[];
  cells: Cells;
}
interface Group {
  name: ReactNode;
  mark: ReactNode;
  rows: Row[];
}

const GROUPS: Group[] = [
  {
    name: "Windows",
    mark: <WindowsLogo className="size-6" />,
    rows: [
      // On Windows a station on a cable is a serial port only once SPORTident's driver is installed.
      { mark: <Logo className="size-5" />, name: TEXT.app, from: ["Windows 10, 11", "WebView2 104+"], cells: { ...APP, usbStation: ["yes", NOTES.driver] } },
      // Windows' printer driver keeps a cabled printer from WebUSB: a page reaches one only as a serial port.
      { mark: chromeAndEdge, name: TEXT.chrome, kin: CHROMIUM_KIN, from: ["104+"], cells: { ...CHROMIUM, usbStation: ["yes", NOTES.webSerialDriver], usbPrinter: ["part", NOTES.comPort] } },
      { mark: brand(siFirefoxbrowser), name: TEXT.firefox, from: ["103+"], cells: { ...FIREFOX, usbStation: ["yes", NOTES.firefoxSerialDriver] } },
    ],
  },
  {
    name: "Android",
    mark: <AndroidLogo className="size-6" />,
    rows: [
      // A phone's station and its printer are on a USB-OTG cable (both: a hub). Chrome there has
      // no Web Serial for a cable, and reaches the station over WebUSB (`lib/webUsbSerial.ts`).
      { mark: <Logo className="size-5" />, name: TEXT.app, from: ["Android 7.0+", "WebView 104+"], cells: { ...APP, usbStation: ["yes", NOTES.otg], usbPrinter: ["yes", NOTES.otg] } },
      {
        // Samsung's phones come with Samsung Internet, on the same engine: named with the two.
        mark: (
          <span className="inline-flex items-center gap-1">
            {chromeAndEdge}
            <SamsungInternetLogo className="size-5" />
          </span>
        ),
        name: TEXT.chromeAndroid,
        kin: CHROMIUM_KIN,
        from: ["104+"],
        cells: { ...CHROMIUM, usbStation: ["yes", NOTES.webUsb], usbPrinter: ["yes", NOTES.webUsb] },
      },
      { mark: brand(siFirefoxbrowser), name: TEXT.firefox, from: ["103+"], cells: OTHER },
    ],
  },
  {
    name: "Linux",
    mark: brand(siLinux, "size-6"),
    rows: [
      { planned: true, mark: <Logo className="size-5" />, name: TEXT.app, from: ["x64, AppImage"], cells: APP },
      { mark: chromeAndEdge, name: TEXT.chrome, kin: CHROMIUM_KIN, from: ["104+"], cells: { ...CHROMIUM, bleStation: ["part", NOTES.flag], blePrinter: ["part", NOTES.flag] } },
      { mark: brand(siFirefoxbrowser), name: TEXT.firefox, from: ["103+"], cells: FIREFOX },
    ],
  },
  {
    name: <FormattedMessage {...TEXT.apple} />,
    mark: brand(siApple, "size-6"),
    rows: [
      { planned: true, mark: <Logo className="size-5" />, on: TEXT.mac, name: TEXT.app, from: ["macOS"], cells: APP },
      { mark: brand(siSafari), on: TEXT.mac, name: TEXT.safari, from: ["15.6+"], cells: OTHER },
      { mark: chromeAndEdge, on: TEXT.mac, name: TEXT.chrome, kin: CHROMIUM_KIN, from: ["104+"], cells: CHROMIUM },
      { mark: brand(siFirefoxbrowser), on: TEXT.mac, name: TEXT.firefox, from: ["103+"], cells: FIREFOX },
      // No cable to a station or a printer on an iPhone; Bluetooth for both.
      {
        planned: true,
        mark: <Logo className="size-5" />,
        on: TEXT.iphone,
        name: TEXT.app,
        from: ["iOS, iPadOS"],
        cells: { ...APP, lanServer: ["part", TEXT.poorHost], usbStation: "no", usbPrinter: "no" },
      },
      // Every browser on an iPhone is Safari underneath, whatever its name.
      {
        mark: brand(siSafari),
        on: TEXT.iphone,
        name: TEXT.safari,
        kin: [{ name: "Chrome", icon: siGooglechrome }, { name: "Firefox", icon: siFirefoxbrowser }, EDGE_KIN],
        from: ["15.6+"],
        cells: OTHER,
      },
    ],
  },
];

/** The first column: what a race needs, kept in sight while the rest is scrolled sideways. */
const FIRST = "sticky left-0 z-10 w-24 min-w-24 px-2 text-left text-xs leading-tight sm:w-36 sm:min-w-36 sm:px-3 sm:text-sm";
/** A column that is a plan: paler, and striped so it is not read as what works today. */
const PLANNED = "bg-[repeating-linear-gradient(135deg,transparent_0_6px,var(--color-muted)_6px_7px)]";
/** The line between two operating systems. */
const EDGE = "border-l";

/**
 * **What works where**: the operating systems across the top, each app and browser a column
 * under its own, and what a race needs down the left, with the oldest version of each.
 * Written by hand from what the code does (`lib/environment.ts`'s capabilities, the transports
 * in `steel_si` and `print/`), so a change there is a change here. Public, the same in every build.
 */
function CompatibilityPage() {
  const intl = useIntl();
  return (
    <div className="page-width grid gap-6 py-10">
      <header className="grid max-w-prose gap-3">
        <h1 className="text-2xl font-bold tracking-tight">
          <FormattedMessage defaultMessage="What works where" description="Title of the compatibility page" />
        </h1>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="<app>Salg-O</app> works in any current browser. The apps add what a browser cannot do: a race without internet, a station on a cable, a slip printer."
            description="Introduction of the compatibility page"
            values={{ app: () => <AppName /> }}
          />
        </p>
      </header>

      <div className="overflow-x-auto rounded-xl border bg-card shadow-sm">
        <table className="w-full min-w-[78rem] border-collapse text-sm">
          <thead>
            {/* The operating systems, each over its own apps and browsers. */}
            <tr className="border-b bg-muted/30">
              <th scope="col" className={cn(FIRST, "bg-muted")} />
              {GROUPS.map((group, at) => (
                <th key={at} scope="colgroup" colSpan={group.rows.length} className={cn("px-3 py-2.5 text-left", EDGE)}>
                  <span className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5">
                    {group.mark}
                    <span className="text-base font-semibold">{group.name}</span>
                  </span>
                </th>
              ))}
            </tr>
            <tr className="border-b align-top">
              <th scope="col" className={cn(FIRST, "bg-card")} />
              {GROUPS.map((group) =>
                group.rows.map((row, i) => (
                  <th key={`${row.name.id}${i}`} scope="col" className={cn("px-1.5 py-2.5 text-center font-normal", i === 0 && EDGE)}>
                    <span className="grid justify-items-center gap-1">
                      {row.mark}
                      {row.on ? <span className="text-[0.7rem] leading-none text-muted-foreground">{intl.formatMessage(row.on)}</span> : null}
                      <span className="text-xs leading-tight font-semibold">{intl.formatMessage(row.name)}</span>
                      {row.kin ? (
                        <span
                          className="flex flex-wrap items-center justify-center gap-x-1 gap-y-0.5 text-[0.65rem] leading-none text-muted-foreground"
                          title={intl.formatMessage(
                            { defaultMessage: "The same underneath: {names}", description: "Compatibility table: the browsers built on the engine of the one above them" },
                            { names: row.kin.map((k) => k.name).join(", ") },
                          )}
                        >
                          {/* Names first, a line each; the marks together, so a bracket never stands alone. */}
                          {row.kin.filter((kin) => !kin.icon).map((kin) => (
                            <span key={kin.name} className="w-full">
                              {kin.name}
                            </span>
                          ))}
                          <span className="inline-flex items-center gap-1 whitespace-nowrap">
                            <span aria-hidden>(</span>
                            {row.kin.filter((kin) => kin.icon).map((kin) => (
                              <span key={kin.name} role="img" aria-label={kin.name} className="inline-flex">
                                {brand(kin.icon!, "size-3.5")}
                              </span>
                            ))}
                            <span aria-hidden>)</span>
                          </span>
                        </span>
                      ) : null}
                      {row.planned ? (
                        <span className="rounded-full border border-dashed px-1.5 text-[0.65rem] leading-4 font-medium text-muted-foreground">
                          {intl.formatMessage(TEXT.planned)}
                        </span>
                      ) : null}
                    </span>
                  </th>
                )),
              )}
            </tr>
            <tr className="border-b text-xs text-muted-foreground">
              <th scope="row" className={cn(FIRST, "bg-card py-2 font-medium")}>
                <FormattedMessage defaultMessage="From version" description="Compatibility table column: the oldest version supported" />
              </th>
              {GROUPS.map((group) =>
                group.rows.map((row, i) => (
                  <td key={`${row.name.id}${i}`} className={cn("px-1.5 py-2 text-center tabular-nums", i === 0 && EDGE)}>
                    {row.from.map((line, at) => (
                      <span key={line} className={cn("block whitespace-nowrap", at > 0 && "text-[0.7rem] opacity-80")}>
                        {line}
                      </span>
                    ))}
                  </td>
                )),
              )}
            </tr>
          </thead>
          <tbody>
            {ORDER.map((need) => (
              <tr key={need} className="border-b last:border-b-0">
                <th scope="row" className={cn(FIRST, "bg-card py-3 font-medium")}>
                  {intl.formatMessage(NEEDS[need])}
                </th>
                {GROUPS.map((group) =>
                  group.rows.map((row, i) => (
                    <td key={`${row.name.id}${i}`} className={cn("px-1.5 py-3 text-center align-top", i === 0 && EDGE, row.planned && PLANNED)}>
                      <Answer cell={row.cells[need]} planned={row.planned} />
                    </td>
                  )),
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <div className="grid max-w-prose gap-2 text-sm text-muted-foreground">
        <p className="flex flex-wrap items-center gap-x-4 gap-y-1">
          <span className="inline-flex items-center gap-1.5">
            <CheckIcon className="size-4 text-emerald-600" aria-hidden />
            <FormattedMessage defaultMessage="works" description="Compatibility legend" />
          </span>
          <span className="inline-flex items-center gap-1.5">
            <MinusIcon className="size-4 text-amber-600" aria-hidden />
            <FormattedMessage defaultMessage="with the condition written under it" description="Compatibility legend" />
          </span>
          <span className="inline-flex items-center gap-1.5">
            <XIcon className="size-4 text-muted-foreground/60" aria-hidden />
            <FormattedMessage defaultMessage="does not work" description="Compatibility legend" />
          </span>
          <span className="inline-flex items-center gap-1.5">
            <CheckIcon className="size-4 text-muted-foreground" aria-hidden />
            <FormattedMessage defaultMessage="planned, in an app being prepared" description="Compatibility legend: a grey tick in a striped column" />
          </span>
          <FormattedMessage defaultMessage="Press a cross to see why." description="Compatibility legend: a cross has a tooltip with the reason" />
        </p>
        <p>
          <FormattedMessage
            defaultMessage="A browser reaches a station or a Bluetooth device only on the secure site (salg-o.hu), not at a venue machine's address."
            description="Compatibility page: footnote"
          />
        </p>
        <p>
          <FormattedMessage
            defaultMessage="In brackets under a browser: the ones built on its engine, which do what it does. Brave may have Web Bluetooth and Web Serial switched off in its settings."
            description="Compatibility page: footnote on the browsers listed in brackets"
          />
        </p>
        <p>
          <FormattedMessage
            defaultMessage="The apps draw their pages with the system's own web view — WebView2 on Windows, Android System WebView on a phone — which keeps itself current; the installer fetches WebView2 where it is missing. Nothing in the table needs a newer version than the one at the top of its column."
            description="Compatibility page: footnote on versions"
          />
        </p>
        <p>
          <Link className="underline underline-offset-4 hover:text-foreground" to="/support">
            <FormattedMessage defaultMessage="Help and bug reports" description="Link to the support page" />
          </Link>
        </p>
      </div>
    </div>
  );
}

function Answer({ cell, planned = false }: { cell: Cell; planned?: boolean }) {
  const intl = useIntl();
  const [state, note] = typeof cell === "string" ? [cell, undefined] : cell;
  const said =
    state === "yes"
      ? intl.formatMessage({ defaultMessage: "works", description: "Compatibility legend" })
      : state === "no"
        ? intl.formatMessage({ defaultMessage: "does not work", description: "Compatibility legend" })
        : intl.formatMessage({ defaultMessage: "with a condition", description: "Compatibility cell, for a screen reader: works with a condition" });
  // Why not, for whoever asks: on hover, on focus, and on a tap.
  if (state === "no" && note) {
    const why = intl.formatMessage(note);
    return (
      <Tooltip content={why}>
        <button type="button" className="inline-grid cursor-help rounded p-1 hover:bg-muted" aria-label={`${said}: ${why}`}>
          <XIcon className="size-4 text-muted-foreground/60 underline decoration-dotted" aria-hidden />
        </button>
      </Tooltip>
    );
  }
  return (
    <span className="inline-grid justify-items-center gap-0.5">
      {state === "yes" ? (
        <CheckIcon className={cn("size-4", planned ? "text-muted-foreground" : "text-emerald-600")} role="img" aria-label={planned ? `${intl.formatMessage(TEXT.planned)}: ${said}` : said} />
      ) : state === "no" ? (
        <XIcon className="m-1 size-4 text-muted-foreground/60" role="img" aria-label={said} />
      ) : (
        <MinusIcon className="size-4 text-amber-600" role="img" aria-label={said} />
      )}
      {note ? <span className="max-w-24 text-[0.7rem] leading-tight text-muted-foreground">{intl.formatMessage(note)}</span> : null}
    </span>
  );
}
