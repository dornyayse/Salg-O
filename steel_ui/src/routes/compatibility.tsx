import { createFileRoute, Link } from "@tanstack/react-router";
import { CheckIcon, MinusIcon, XIcon } from "lucide-react";
import { defineMessages, FormattedMessage, type MessageDescriptor, useIntl } from "react-intl";

import { AppName } from "@/components/AppName";

export const Route = createFileRoute("/compatibility")({
  head: () => ({
    meta: [
      { title: "Kompatibilitás · Compatibility · Salg-O" },
      { name: "description", content: "What Salg-O can do in each app and browser: SPORTident stations, slip printers, running a race offline, and the minimum versions." },
    ],
  }),
  component: CompatibilityPage,
});

/** Where Salg-O runs, a column each. */
const COLUMNS = defineMessages({
  windows: { defaultMessage: "Windows app", description: "Compatibility table column" },
  android: { defaultMessage: "Android app", description: "Compatibility table column" },
  chrome: { defaultMessage: "Chrome or Edge on a computer", description: "Compatibility table column" },
  chromeAndroid: { defaultMessage: "Chrome on Android", description: "Compatibility table column" },
  firefox: { defaultMessage: "Firefox", description: "Compatibility table column" },
  safari: { defaultMessage: "Safari, iPhone and iPad", description: "Compatibility table column" },
});
type Column = keyof typeof COLUMNS;
const ORDER: Column[] = ["windows", "android", "chrome", "chromeAndroid", "firefox", "safari"];

/** The oldest version each is built for (`vite.config.ts`'s `build.target`, the APK's `minSdk`, WebView2). */
const MINIMUM: Record<Column, string> = {
  windows: "Windows 10",
  android: "Android 7.0",
  chrome: "104",
  chromeAndroid: "104",
  firefox: "103",
  safari: "15.6",
};

const NOTES = defineMessages({
  viaApp: { defaultMessage: "through an app on the same network", description: "Compatibility note: a browser reaches an offline race only by way of an app at the venue" },
  tabs: { defaultMessage: "in tabs", description: "Compatibility note: a browser opens several races as tabs" },
  otg: { defaultMessage: "USB-OTG cable", description: "Compatibility note: a station plugged into a phone" },
  webSerial: { defaultMessage: "Web Serial, on the secure site", description: "Compatibility note: the browser API a station is reached through" },
  webBluetooth: { defaultMessage: "Web Bluetooth, on the secure site", description: "Compatibility note: the browser API a Bluetooth device is reached through" },
  untried: { defaultMessage: "not yet tried on the real device", description: "Compatibility note: written from the documentation, not tested on hardware" },
  dialog: { defaultMessage: "the system's print dialog", description: "Compatibility note: a browser prints a slip through the print dialog" },
  asSerial: { defaultMessage: "as a serial port; not yet tried", description: "Compatibility note: a classic Bluetooth printer on Windows" },
  whileOpen: { defaultMessage: "while the page stays open", description: "Compatibility note: a browser prints every read only while its tab is open" },
  itself: { defaultMessage: "updates itself", description: "Compatibility note: the Windows app replaces itself with a newer version" },
  play: { defaultMessage: "through Google Play", description: "Compatibility note: the Android app is updated by Google Play" },
  always: { defaultMessage: "always the newest", description: "Compatibility note: a website needs no update" },
});

/** The rows and their groups, as messages: named so the build gives each its id. */
const TEXT = defineMessages({
  t0: { defaultMessage: "Every day", description: "Compatibility table group" },
  t1: { defaultMessage: "Results, start lists and entries", description: "Compatibility table row" },
  t2: { defaultMessage: "Organising a competition: categories, courses, the draw, settings", description: "Compatibility table row" },
  t3: { defaultMessage: "At the race", description: "Compatibility table group" },
  t4: { defaultMessage: "Running a race with no internet", description: "Compatibility table row" },
  t5: { defaultMessage: "Serving the race to the phones and laptops on the venue's network", description: "Compatibility table row" },
  t6: { defaultMessage: "Several races open side by side", description: "Compatibility table row" },
  t7: { defaultMessage: "SPORTident", description: "Compatibility table group" },
  t8: { defaultMessage: "A station on a USB cable", description: "Compatibility table row" },
  t9: { defaultMessage: "A Reader BT over Bluetooth", description: "Compatibility table row" },
  t10: { defaultMessage: "Writing to the card on the station", description: "Compatibility table row" },
  t11: { defaultMessage: "Slips", description: "Compatibility table group" },
  t12: { defaultMessage: "A printer installed in the system", description: "Compatibility table row" },
  t13: { defaultMessage: "A thermal printer over Bluetooth (classic)", description: "Compatibility table row" },
  t14: { defaultMessage: "A thermal printer over Bluetooth Low Energy", description: "Compatibility table row" },
  t15: { defaultMessage: "A slip for every card read, without a press", description: "Compatibility table row" },
  t16: { defaultMessage: "Keeping current", description: "Compatibility table group" },
  t17: { defaultMessage: "Updates", description: "Compatibility table row" },
});

type Cell = "yes" | "no" | ["yes" | "part" | "no", MessageDescriptor];
interface Row {
  what: MessageDescriptor;
  cells: Record<Column, Cell>;
}
const all = (cell: Cell): Record<Column, Cell> => ({ windows: cell, android: cell, chrome: cell, chromeAndroid: cell, firefox: cell, safari: cell });

const GROUPS: { title: MessageDescriptor; rows: Row[] }[] = [
  {
    title: TEXT.t0,
    rows: [
      { what: TEXT.t1, cells: all("yes") },
      { what: TEXT.t2, cells: all("yes") },
    ],
  },
  {
    title: TEXT.t3,
    rows: [
      {
        what: TEXT.t4,
        cells: { windows: "yes", android: "yes", chrome: ["part", NOTES.viaApp], chromeAndroid: ["part", NOTES.viaApp], firefox: ["part", NOTES.viaApp], safari: ["part", NOTES.viaApp] },
      },
      {
        what: TEXT.t5,
        cells: { ...all("no"), windows: "yes", android: "yes" },
      },
      {
        what: TEXT.t6,
        cells: { ...all(["yes", NOTES.tabs]), windows: "yes", android: "no" },
      },
    ],
  },
  {
    title: TEXT.t7,
    rows: [
      {
        what: TEXT.t8,
        cells: { windows: "yes", android: ["yes", NOTES.otg], chrome: ["yes", NOTES.webSerial], chromeAndroid: "no", firefox: "no", safari: "no" },
      },
      {
        what: TEXT.t9,
        cells: { windows: ["part", NOTES.untried], android: ["part", NOTES.untried], chrome: ["part", NOTES.untried], chromeAndroid: ["part", NOTES.untried], firefox: "no", safari: "no" },
      },
      {
        what: TEXT.t10,
        cells: { ...all("no"), windows: "yes", android: "yes" },
      },
    ],
  },
  {
    title: TEXT.t11,
    rows: [
      {
        what: TEXT.t12,
        cells: { ...all(["yes", NOTES.dialog]), windows: "yes", android: "no" },
      },
      {
        what: TEXT.t13,
        cells: { ...all("no"), windows: ["part", NOTES.asSerial], android: "yes" },
      },
      {
        what: TEXT.t14,
        cells: { windows: "yes", android: "yes", chrome: ["yes", NOTES.webBluetooth], chromeAndroid: ["yes", NOTES.webBluetooth], firefox: "no", safari: "no" },
      },
      {
        what: TEXT.t15,
        cells: { windows: "yes", android: "yes", chrome: ["part", NOTES.whileOpen], chromeAndroid: ["part", NOTES.whileOpen], firefox: "no", safari: "no" },
      },
    ],
  },
  {
    title: TEXT.t16,
    rows: [
      {
        what: TEXT.t17,
        cells: { ...all(["yes", NOTES.always]), windows: ["yes", NOTES.itself], android: ["yes", NOTES.play] },
      },
    ],
  },
];

/**
 * **What works where**: each app and browser a column, each thing a race needs a row, with the
 * oldest version each column is built for. Written by hand from what the code does
 * (`lib/environment.ts`'s capabilities, the transports in `steel_si` and `print/`), so a change
 * there is a change here. Public, and the same in every build.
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
        <table className="w-full min-w-[56rem] border-collapse text-sm">
          <thead>
            <tr className="border-b bg-muted/30 align-bottom">
              <th scope="col" className="w-64 px-4 py-3 text-left font-medium" />
              {ORDER.map((column) => (
                <th key={column} scope="col" className="px-3 py-3 text-center font-semibold">
                  {intl.formatMessage(COLUMNS[column])}
                </th>
              ))}
            </tr>
            <tr className="border-b text-xs text-muted-foreground">
              <th scope="row" className="px-4 py-2 text-left font-medium">
                <FormattedMessage defaultMessage="Oldest version" description="Compatibility table: the row of minimum versions" />
              </th>
              {ORDER.map((column) => (
                <td key={column} className="px-3 py-2 text-center tabular-nums">
                  {MINIMUM[column]}
                </td>
              ))}
            </tr>
          </thead>
          {GROUPS.map((group) => (
            <tbody key={group.title.id}>
              <tr className="border-b bg-muted/15">
                <th scope="colgroup" colSpan={ORDER.length + 1} className="px-4 py-2 text-left text-xs font-semibold tracking-wide text-muted-foreground uppercase">
                  {intl.formatMessage(group.title)}
                </th>
              </tr>
              {group.rows.map((row) => (
                <tr key={row.what.id} className="border-b last:border-b-0">
                  <th scope="row" className="px-4 py-2.5 text-left font-normal">
                    {intl.formatMessage(row.what)}
                  </th>
                  {ORDER.map((column) => (
                    <td key={column} className="px-3 py-2.5 text-center align-top">
                      <Answer cell={row.cells[column]} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          ))}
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
        </p>
        <p>
          <FormattedMessage
            defaultMessage="A station or a Bluetooth device is reached from a browser only on the secure site, not on a venue machine's address. Apps for Mac, iPhone and iPad are being prepared."
            description="Compatibility page: footnotes"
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

function Answer({ cell }: { cell: Cell }) {
  const intl = useIntl();
  const [state, note] = typeof cell === "string" ? [cell, undefined] : cell;
  const said =
    state === "yes"
      ? intl.formatMessage({ defaultMessage: "works", description: "Compatibility legend" })
      : state === "no"
        ? intl.formatMessage({ defaultMessage: "does not work", description: "Compatibility legend" })
        : intl.formatMessage({ defaultMessage: "with a condition", description: "Compatibility cell, for a screen reader: works with a condition" });
  return (
    <span className="inline-grid justify-items-center gap-0.5">
      {state === "yes" ? (
        <CheckIcon className="size-4 text-emerald-600" role="img" aria-label={said} />
      ) : state === "no" ? (
        <XIcon className="size-4 text-muted-foreground/60" role="img" aria-label={said} />
      ) : (
        <MinusIcon className="size-4 text-amber-600" role="img" aria-label={said} />
      )}
      {note ? <span className="max-w-36 text-xs leading-tight text-muted-foreground">{intl.formatMessage(note)}</span> : null}
    </span>
  );
}
