import { lazy, Suspense, type ReactNode } from "react";
import { AstroidIcon, BotIcon, CopyIcon, PrinterIcon, SparklesIcon, UsersIcon, XIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { ConnectionMark, PrinterPlatforms, StationPlatforms } from "@/components/DeviceCards";
import { DemoBadge } from "@/components/EventRoles";
import { SportidentLogo } from "@/components/PlatformLogos";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

/**
 * **What plugs in and what connects**, for the front page: the SPORTident stations steel has
 * been tried with, the slip printer that prints by itself, and the assistants that can drive
 * it, and the demo tools to practise all of it on. The first two carry the same platform marks as a race's own cards (`DeviceCards`), so
 * the front page and the race say the same thing about where each works.
 *
 * The stations are drawings, not photographs: SPORTident's product photos are theirs. The
 * detailed Reader BT in `SiDevices` is a different drawing, for other places.
 */
export function FeatureCards() {
  return (
    <ul className="mt-6 grid gap-4 md:grid-cols-2">
      <Feature
        icon={<SportidentLogo className="size-4" />}
        title={<FormattedMessage defaultMessage="SPORTident stations" description="Front page feature card: card readers" />}
      >
        {/* Two columns: the USB stations, and the Reader BT, each with the cards it reads. Their
            rows (picture, sentence, cards) line up across, so neither sentence floats; side by side
            only when the card itself is wide enough, stacked otherwise. */}
        <div className="@container">
        <div className="grid gap-x-6 gap-y-4 @lg:grid-cols-[3fr_2fr] @lg:grid-rows-[auto_1fr_auto_auto]">
          <div className="grid gap-2 @lg:row-span-4 @lg:grid-rows-subgrid">
            {/* How the USB stations connect, then where they work. */}
            <div className="flex items-center justify-end gap-1.5">
              <Connection>
                <ConnectionMark kind="usb" />
              </Connection>
              <StationPlatforms />
            </div>
            <div className="flex items-end justify-center gap-10 py-2">
              <Pictured label="BSM7-USB">
                <Bsm7 />
              </Pictured>
              {/* SPORTident's own product name, in every language. */}
              <Pictured label="BSM8-USB Mini Reader">
                <Bsm8 />
              </Pictured>
            </div>
            <p>
              <FormattedMessage
                defaultMessage="Tried and tested with the BSM7-USB and BSM8-USB stations. Supported SI cards:"
                description="Front page feature card: the stations, before the list of card types"
              />
            </p>
            {/* The families `steel_si` has a memory layout for (`card/parse.rs`); tCard and fCard
                have none, so they are not listed. The ComCards are read as the SI-Card 8 they
                share a layout with (`CardFamily::from_number`). */}
            <CardList cards={["SI-Card 5", "SI-Card 6", "SI-Card 8", "SI-Card 9", "SI-Card 10", "SI-Card 11", "SIAC", "pCard", "ComCard Up", "ComCard Pro"]} />
          </div>
          <div className="grid gap-2 @lg:row-span-4 @lg:grid-rows-subgrid @lg:border-l @lg:pl-6">
            {/* Where the Reader BT works: a placeholder until it has been tried on hardware. */}
            <div className="flex items-center justify-end gap-1.5">
              <Connection>
                <ConnectionMark kind="bluetooth" />
              </Connection>
              <Tooltip
                content={
                  <FormattedMessage
                    defaultMessage="Not fully tested yet: where the Reader BT works will be shown here."
                    description="Front page station card: tooltip of the empty platform marks beside the Reader BT"
                  />
                }
              >
                <span
                  className="inline-flex h-4 w-14 cursor-help rounded-sm border border-dashed border-muted-foreground/50 outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  tabIndex={0}
                />
              </Tooltip>
            </div>
            <div className="flex items-end justify-center py-2">
              <Pictured label="Reader BT">
                <ReaderBt />
              </Pictured>
            </div>
            <p>
              <FormattedMessage
                defaultMessage="Over Bluetooth, with the Reader BT. Supported SI cards:"
                description="Front page feature card: the Reader BT, before the list of card types it reads"
              />
            </p>
            {/* The families the Reader BT reports (`steel_si/src/reader_bt/message.rs`): no
                SI-Card 5 or 6, shown crossed out; the ComCards as SI-Card 8. */}
            <CardList
              cards={["SI-Card 8", "SI-Card 9", "SI-Card 10", "SI-Card 11", "SIAC", "pCard", "ComCard Up", "ComCard Pro"]}
              unsupported={["SI-Card 5", "SI-Card 6"]}
            />
          </div>
        </div>
        </div>
      </Feature>
      <Feature
        icon={<PrinterIcon className="size-4" aria-hidden />}
        title={<FormattedMessage defaultMessage="Automatic split-time slip printing" description="Front page feature card: automatic slip printing" />}
        platforms={<PrinterPlatforms />}
      >
        <div className="flex justify-center py-2">
          <Slip />
        </div>
        <p>
          <FormattedMessage
            defaultMessage="Every card read prints its slip on a thermal receipt printer (ESC/POS, 58 or 80 mm — tested on an Epson TM-T20): the time, the place, the splits, and a QR code to the runner's own result. The layout is yours to change."
            description="Front page feature card: what automatic printing does"
          />
        </p>
      </Feature>
      <Feature
        icon={<SparklesIcon className="size-4 text-amber-500 dark:text-amber-400" aria-hidden />}
        title={<FormattedMessage defaultMessage="AI assistants" description="Front page feature card: MCP and API" />}
      >
        <div className="flex items-center justify-center gap-3 py-6 text-muted-foreground">
          <BotIcon className="size-10" aria-hidden />
          <span className="font-mono text-sm">/api/mcp</span>
        </div>
        <p>
          <FormattedMessage
            defaultMessage="An MCP server and an OpenAPI description, so Claude or another assistant can read and edit a race for you: entries from a spreadsheet, a start list, a correction. It acts with an API key you make, limited to one race and the role you choose."
            description="Front page feature card: what the AI integration does"
          />
        </p>
      </Feature>
      <Feature
        icon={<AstroidIcon className="size-4 text-demo" aria-hidden />}
        title={<FormattedMessage defaultMessage="Practise before the race" description="Front page feature card: demo events and invented data" />}
      >
        <div className="flex items-center justify-center gap-4 py-6 text-muted-foreground">
          <DemoBadge demo />
          <UsersIcon className="size-7" aria-hidden />
          <SportidentLogo className="size-7" />
          <PrinterIcon className="size-7" aria-hidden />
          <CopyIcon className="size-7" aria-hidden />
        </div>
        <p>
          <FormattedMessage
            defaultMessage="A demo event, marked as one wherever it appears, with invented entries, an invented station that reads cards as if runners were finishing, and a demo printer showing every slip on screen. Or duplicate a real race as a demo copy and rehearse on its own courses and entries."
            description="Front page feature card: what the demo tools do"
          />
        </p>
      </Feature>
    </ul>
  );
}

function Feature({ icon, title, platforms, children }: { icon: ReactNode; title: ReactNode; platforms?: ReactNode; children: ReactNode }) {
  return (
    <li className="flex flex-col gap-3 rounded-xl border bg-card p-5">
      <div className="flex items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 font-semibold">
          {icon}
          {title}
        </h3>
        {platforms ? <div className="flex items-center gap-1.5">{platforms}</div> : null}
      </div>
      {/* The picture (the first child) takes whatever height the row leaves and sits in the
          middle of it, so the text lines up at the foot of every card in the row. */}
      <div className="flex flex-1 flex-col gap-2 text-sm text-muted-foreground [&>:first-child]:flex-1 [&>:first-child]:items-center">
        {children}
      </div>
    </li>
  );
}

/** How a station connects, first in its row of marks and set off from the platforms after it. */
function Connection({ children }: { children: ReactNode }) {
  return <span className="mr-1 inline-flex border-r pr-2">{children}</span>;
}

/** The card drawings, fetched the first time a chip's tooltip opens. */
const CardPicture = lazy(() => import("@/components/CardPicture"));

/**
 * Card numbers by family — `CardFamily::from_number` in `steel_si/src/card/mod.rs`. The
 * ComCards sit at the top of SI-Card 8's range, which leaves SI-Card 8 the rest of it.
 */
const CARD_RANGES: Record<string, [number, number][]> = {
  // Four blocks really (1–65 000, then 200 001–265 000 and so on); one range reads better.
  "SI-Card 5": [[1, 499_999]],
  "SI-Card 6": [[500_000, 999_999]],
  "SI-Card 8": [[2_000_000, 2_799_999]],
  "SI-Card 9": [[1_000_000, 1_999_999]],
  "SI-Card 10": [[7_000_000, 7_999_999]],
  "SI-Card 11": [[9_000_000, 9_999_999]],
  SIAC: [[8_000_000, 8_999_999]],
  pCard: [[4_000_000, 4_999_999]],
  "ComCard Up": [[2_800_000, 2_999_999]],
  "ComCard Pro": [[2_800_000, 2_999_999]],
};

/**
 * SI card families as chips, product names in every language. Each opens a tooltip with the
 * family's drawing and its number range. `unsupported` ones follow, faded and crossed out, their
 * tooltip saying so first.
 */
function CardList({ cards, unsupported = [] }: { cards: string[]; unsupported?: string[] }) {
  return (
    <ul className="flex flex-wrap content-start items-start gap-1.5">
      {[...cards.map((card) => ({ card, ok: true })), ...unsupported.map((card) => ({ card, ok: false }))].map(({ card, ok }) => (
        <li key={card}>
          <Tooltip content={<CardTip card={card} unsupported={!ok} />} className="max-w-none">
            <span
              className={cn(
                "inline-flex cursor-help items-center gap-1 rounded-md border bg-muted/50 px-2 py-0.5 font-mono text-xs text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring",
                !ok && "border-dashed opacity-50",
              )}
              tabIndex={0}
            >
              {ok ? null : <XIcon className="size-3 text-destructive" aria-hidden />}
              <span className={ok ? undefined : "line-through"}>{card}</span>
            </span>
          </Tooltip>
        </li>
      ))}
    </ul>
  );
}

function CardTip({ card, unsupported }: { card: string; unsupported?: boolean }) {
  const intl = useIntl();
  return (
    <div className="grid justify-items-center gap-1.5 py-1">
      {unsupported ? (
        <p className="font-medium">
          <FormattedMessage
            defaultMessage="Not supported by the Reader BT"
            description="Front page station card: tooltip of a crossed-out card type under the Reader BT"
          />
        </p>
      ) : null}
      <Suspense fallback={<div className="h-14 w-36" />}>
        <CardPicture card={card} />
      </Suspense>
      <ul className="font-mono tabular-nums">
        {(CARD_RANGES[card] ?? []).map(([from, to]) => (
          <li key={from}>
            {intl.formatNumber(from)} – {intl.formatNumber(to)}
          </li>
        ))}
      </ul>
    </div>
  );
}

function Pictured({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <figure className="grid justify-items-center gap-1">
      {children}
      <figcaption className="text-xs font-medium text-foreground">{label}</figcaption>
    </figure>
  );
}

/**
 * A BSM7-USB seen from above: the red box with its blue band, in a clear grey frame of the same
 * shape a little bigger, and the ringed hole a card goes into at the top.
 */
function Bsm7() {
  return (
    <svg viewBox="0 0 64 96" className="h-24 w-auto" aria-hidden>
      <rect x="7" y="1" width="50" height="94" rx="8" className="fill-zinc-200/60 stroke-zinc-400/70 dark:fill-zinc-500/30" strokeWidth="1" />
      <rect x="11" y="5" width="42" height="86" rx="5" className="fill-red-600 stroke-red-800/40" strokeWidth="1" />
      <circle cx="32" cy="16" r="8" className="fill-sky-600" />
      <circle cx="32" cy="16" r="5.5" className="fill-zinc-300" />
      <circle cx="32" cy="16" r="3.5" className="fill-zinc-600" />
      <circle cx="18" cy="11" r="1.6" className="fill-emerald-500" />
      <circle cx="46" cy="11" r="1.6" className="fill-emerald-500" />
      <rect x="11" y="50" width="42" height="9" className="fill-blue-600" />
      <rect x="25" y="66" width="10" height="10" rx="2.5" className="fill-none stroke-white" strokeWidth="1.2" />
      <circle cx="32" cy="82" r="1.8" className="fill-zinc-300" />
    </svg>
  );
}

/**
 * A BSM8-USB Mini Reader seen from above: see-through blue, wider at the foot than the head,
 * with the circuit board inside and the white ring a card goes into at the top.
 */
function Bsm8() {
  return (
    <svg viewBox="0 0 48 96" className="h-24 w-auto" aria-hidden>
      <path d="M20.5 3 H27.5 A16 16 0 0 1 43.5 19 L45 80 A12 12 0 0 1 33 92 H15 A12 12 0 0 1 3 80 L4.5 19 A16 16 0 0 1 20.5 3 Z" className="fill-sky-500/80 stroke-sky-700/50" strokeWidth="1.2" />
      <rect x="10" y="32" width="28" height="36" rx="3" className="fill-emerald-700/45" />
      <rect x="18" y="42" width="12" height="12" rx="1" className="fill-zinc-800/80" />
      <path d="M13 35 H21 M28 63 H35 M13 64 V58" className="stroke-amber-200/70" strokeWidth="0.8" />
      <circle cx="24" cy="18" r="9" className="fill-zinc-100" />
      <circle cx="24" cy="18" r="5" className="fill-sky-700" />
      <circle cx="24" cy="18" r="2.6" className="fill-sky-900" />
      <rect x="11" y="78" width="26" height="3" rx="1.5" className="fill-white/80" />
    </svg>
  );
}

/**
 * A Reader BT drawn flat, in the BSM7's and BSM8's manner, in blacks and greys: the holder with
 * its holes and nuts, the teardrop station inside it, the ring a card goes into, two studs, the
 * grey display and a grey panel where the label is.
 */
function ReaderBt() {
  return (
    <svg viewBox="0 0 52 104" className="h-24 w-auto" aria-hidden>
      <path
        d="M14 1.6 H38 C44 2.6 47.4 9 48.6 16 C49.7 23 50.3 32 50.5 42 L51.5 91 C51.5 99 48.5 103 43 103 H9 C3.5 103 0.5 99 0.5 91 L1.5 42 C1.7 32 2.3 23 3.4 16 C4.6 9 8 2.6 14 1.6 Z"
        className="fill-zinc-900 stroke-zinc-500/70 dark:fill-zinc-800"
        strokeWidth="1"
      />
      <ellipse cx="13.4" cy="8.4" rx="3.6" ry="2.2" transform="rotate(-38 13.4 8.4)" className="fill-card" />
      <ellipse cx="38.6" cy="8.4" rx="3.6" ry="2.2" transform="rotate(38 38.6 8.4)" className="fill-card" />
      <path d="M6.2 94.6 V99.4 H11.4 Z" className="fill-card stroke-card" strokeWidth="2" strokeLinejoin="round" />
      <path d="M45.8 94.6 V99.4 H40.6 Z" className="fill-card stroke-card" strokeWidth="2" strokeLinejoin="round" />
      <path
        d="M26 4 C19 5 12.4 12.4 8.4 21 C5 28.4 3.3 36 2.8 44 C2 56 2 70 2.6 78 C3.2 92 11 101 21 101 H31 C41 101 48.8 92 49.4 78 C50 70 50 56 49.2 44 C48.7 36 47 28.4 43.6 21 C39.6 12.4 33 5 26 4 Z"
        className="fill-zinc-950"
      />
      <circle cx="26" cy="21.3" r="9.6" className="fill-zinc-300" />
      <circle cx="26" cy="21.3" r="6.4" className="fill-zinc-700" />
      <circle cx="26" cy="21.3" r="3.6" className="fill-zinc-950" />
      <circle cx="16.4" cy="31" r="1.6" className="fill-zinc-600" />
      <circle cx="35.6" cy="31" r="1.6" className="fill-zinc-600" />
      <rect x="11" y="37" width="30" height="10" rx="1.5" className="fill-zinc-500 stroke-zinc-700" strokeWidth="0.8" />
      <rect x="11" y="51" width="30" height="32" rx="2" className="fill-zinc-700" />
      <rect x="22" y="88" width="8" height="8" rx="2" className="fill-none stroke-zinc-400" strokeWidth="1.2" />
      <circle cx="6.6" cy="16.4" r="1.8" className="fill-zinc-400" />
      <circle cx="45.4" cy="16.4" r="1.8" className="fill-zinc-400" />
      <circle cx="3.6" cy="87.2" r="1.8" className="fill-zinc-400" />
      <circle cx="48.4" cy="87.2" r="1.8" className="fill-zinc-400" />
    </svg>
  );
}

/** A receipt slip, with a time on it and a code at the foot. */
function Slip() {
  return (
    <svg viewBox="0 0 64 86" className="h-20 w-auto" aria-hidden>
      <path d="M6 2 H58 V78 l-4 4 -4 -4 -4 4 -4 -4 -4 4 -4 -4 -4 4 -4 -4 -4 4 -4 -4 -4 4 -4 -4 -4 4 Z" className="fill-white stroke-zinc-300 dark:fill-zinc-100" strokeWidth="1" />
      <rect x="14" y="10" width="36" height="4" rx="2" className="fill-zinc-400" />
      <rect x="18" y="20" width="28" height="9" rx="2" className="fill-zinc-800" />
      <rect x="12" y="35" width="40" height="2.5" rx="1" className="fill-zinc-300" />
      <rect x="12" y="41" width="34" height="2.5" rx="1" className="fill-zinc-300" />
      <rect x="12" y="47" width="38" height="2.5" rx="1" className="fill-zinc-300" />
      <g className="fill-zinc-800">
        <rect x="24" y="56" width="16" height="16" rx="1" className="fill-none stroke-zinc-800" strokeWidth="1.5" />
        <rect x="27" y="59" width="4" height="4" />
        <rect x="33" y="59" width="4" height="4" />
        <rect x="27" y="65" width="4" height="4" />
        <rect x="33" y="66" width="3" height="3" />
      </g>
    </svg>
  );
}
