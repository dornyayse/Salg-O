import { BotIcon, CircleHelpIcon } from "lucide-react";
import { useId, type ComponentType, type ReactNode, type SVGProps } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import type { EventSummary } from "@/api/events";
import { machineLabel, useEventMaster } from "@/api/master";
import { AndroidLogo, BrowserLogo, WindowsLogo } from "@/components/PlatformLogos";
import { environment } from "@/lib/environment";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { Tooltip } from "@/components/ui/tooltip";

type Client = "windows" | "browser" | "android" | "ai";
type Logo = ComponentType<SVGProps<SVGSVGElement>>;

/** The devices drawn under the cloud or the tent: any of them may be writing. */
const CLIENTS: { id: Client; Logo: Logo }[] = [
  { id: "windows", Logo: WindowsLogo },
  { id: "browser", Logo: BrowserLogo },
  { id: "android", Logo: AndroidLogo },
  { id: "ai", Logo: (props) => <AiLogo {...props} /> },
];

/**
 * An AI assistant, writing through the MCP server like any other client — the front page's
 * robot, in the mark's own colours. Under the tent it can only be local: the mark's navy. Under
 * the cloud it may be either, so it is split on the diagonal as the mark is — navy above for
 * local, orange below for online.
 */
function AiLogo({ localOnly = false, ...props }: SVGProps<SVGSVGElement> & { localOnly?: boolean }) {
  const id = useId();
  const local = "text-slate-800 dark:text-slate-300";
  const online = "text-orange-500 dark:text-orange-400/85";
  if (localOnly) return <BotIcon {...props} className={local} strokeWidth={1.75} aria-hidden />;
  const x = Number(props.x ?? 0);
  const y = Number(props.y ?? 0);
  const w = Number(props.width ?? ICON);
  const h = Number(props.height ?? ICON);
  return (
    <>
      <defs>
        <clipPath id={`${id}-local`}>
          <path d={`M${x} ${y} H${x + w} L${x} ${y + h} Z`} />
        </clipPath>
        <clipPath id={`${id}-online`}>
          <path d={`M${x + w} ${y} V${y + h} H${x} Z`} />
        </clipPath>
      </defs>
      <g clipPath={`url(#${id}-local)`}>
        <BotIcon {...props} className={local} strokeWidth={1.75} aria-hidden />
      </g>
      <g clipPath={`url(#${id}-online)`}>
        <BotIcon {...props} className={online} strokeWidth={1.75} aria-hidden />
      </g>
    </>
  );
}

/** Which of them this page is: the desktop app's window, the APK, or a browser. */
function thisClient(): Client {
  switch (environment()) {
    case "APP":
      return "windows";
    case "APP_MOBILE":
      return "android";
    default:
      return "browser";
  }
}

const ICON = 24;
const PAD = 6;

/** A dashed line whose dashes run from `from` to `to`; still where motion is reduced. */
function Flow({ from, to }: { from: [number, number]; to: [number, number] }) {
  return (
    <path
      d={`M${from[0]} ${from[1]} L${to[0]} ${to[1]}`}
      className="stroke-muted-foreground/60 motion-safe:animate-[data-flow_0.8s_linear_infinite]"
      fill="none"
      strokeWidth="1.5"
      strokeDasharray="4 4"
      strokeLinecap="round"
    />
  );
}

/**
 * The cloud, centred on (`cx`, `cy`); its bottom edge is `cy + 12`. With `outline`, the shapes
 * are drawn twice — stroked underneath, filled on top — so only the outer edge shows.
 */
function Cloud({ cx, cy, className, outline }: { cx: number; cy: number; className: string; outline?: string }) {
  const shapes = (
    <>
      <circle cx={cx - 13} cy={cy} r="12" />
      <circle cx={cx + 3} cy={cy - 8} r="16" />
      <circle cx={cx + 18} cy={cy + 1} r="10" />
      <rect x={cx - 27} y={cy - 2} width="54" height="14" rx="7" />
    </>
  );
  return (
    <>
      {outline ? (
        <g className={outline} strokeWidth="2.5">
          {shapes}
        </g>
      ) : null}
      <g className={className}>{shapes}</g>
    </>
  );
}

/** The drawing's cloud on its own, as an icon: white with its outline, or green. */
export function CloudMark({ white = false, className }: { white?: boolean; className?: string }) {
  return (
    // Its top circle reaches two units above zero, and the white cloud's outline one more.
    <svg viewBox="0 -4 60 42" className={className} aria-hidden>
      {white ? (
        <Cloud cx={30} cy={22} className="fill-white dark:fill-zinc-100" outline="fill-zinc-400 stroke-zinc-400 dark:fill-zinc-500 dark:stroke-zinc-500" />
      ) : (
        <Cloud cx={30} cy={22} className="fill-emerald-500" />
      )}
    </svg>
  );
}

/** The drawing's tent on its own, as an icon. */
export function TentMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 88 76" className={className} aria-hidden>
      <Gazebo x={40} apex={4} eaves={26} base={72} half={36} />
    </svg>
  );
}

/**
 * A part of the drawing that says what it is on hover, focus or a tap; boxed when it is the
 * device this page is open on, with "That's you." under its description.
 */
function Labelled({
  describe,
  you,
  box,
  children,
}: {
  describe: ReactNode;
  you: boolean;
  /** The rectangle that answers the pointer, drawn when `you`. */
  box?: { x: number; y: number; width: number; height: number };
  children: ReactNode;
}) {
  return (
    <Tooltip
      content={
        <>
          {describe}
          {you ? (
            <span className="block font-semibold">
              <FormattedMessage
                defaultMessage="That's you."
                description="Second line of the tooltip of the device this page is open on, in the data-flow drawing"
              />
            </span>
          ) : null}
        </>
      }
    >
      <g className="cursor-help outline-none" tabIndex={0}>
        {box ? (
          <rect
            {...box}
            rx="7"
            className={you ? "fill-foreground/10 stroke-foreground/25" : "fill-transparent stroke-none"}
            strokeWidth="1"
          />
        ) : null}
        {children}
      </g>
    </Tooltip>
  );
}

/**
 * Where this race's data goes, drawn: who writes, and to what.
 *
 * Nobody has taken the race: the cloud in the sky, green because it is the one writer, and the
 * devices under it joined by lines whose dashes run up to it. A machine has taken it: a bigger
 * tent stands beside the cloud a little lower — the machine at the venue, green now, with its
 * platform's logo — and the cloud turns white, a relay rather than the writer. Each has
 * devices of its own under it, those away from the venue and those at it, and a line runs
 * each way between the two.
 * The device this page is open on is boxed, and everything says what it is in a tooltip.
 */
export function DataFlowCard({ event }: { event: EventSummary }) {
  const state = useEventMaster(event.id);
  if (!state.data) return null;
  const master = state.data.master ?? null;
  return (
    <Card className="relative text-center">
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Data flow" description="Heading of the card drawing where a race's data goes" />
        </CardTitle>
      </CardHeader>
      <div className="absolute top-4 right-4">
        <DataFlowHelp />
      </div>
      <CardContent className="grid justify-items-center gap-3">
        <DataFlowDrawing
          machine={
            master
              ? // The machine's name ends in its operating system (`steel_event::machine_name`).
                { name: machineLabel(master), host: /android/i.test(master.instance_name) ? "android" : "windows" }
              : null
          }
          you={{ here: thisClient(), online: environment() === "ONLINE", runningHere: Boolean(state.data.is_master) }}
        />
      </CardContent>
    </Card>
  );
}

/**
 * Who holds the race, as the drawing needs it: a name, and which logo stands under the tent —
 * or `either`, the two taking turns, for the explanation, where it could be either.
 */
export type Holder = { name: string; host: "windows" | "android" | "either" };

/**
 * The drawing itself, for the card and for the explanation of its states. `you` is where this
 * page is, to box the device it is open on; none in the explanation, which is about no page.
 */
export function DataFlowDrawing({
  machine,
  you,
  scale,
}: {
  machine: Holder | null;
  you: { here: Client; online: boolean; runningHere: boolean } | null;
  /** How large to draw it; the card's own size when absent. */
  scale?: number;
}) {
  const intl = useIntl();
  const here = you?.here ?? null;
  const describe: Record<Exclude<Client, "ai">, string> = {
    windows: intl.formatMessage({
      defaultMessage: "The Salg-O app on a Windows computer.",
      description: "Tooltip of the Windows device in the data-flow drawing",
    }),
    browser: intl.formatMessage({
      defaultMessage: "A web browser, on a computer or a phone.",
      description: "Tooltip of the browser in the data-flow drawing",
    }),
    android: intl.formatMessage({
      defaultMessage: "The Salg-O app on an Android phone.",
      description: "Tooltip of the Android device in the data-flow drawing",
    }),
  };
  // **Where an assistant can be depends on where it writes.** Through the cloud it can be one
  // on the internet or one on somebody's own computer; to the tent, with no internet assumed,
  // only one running on the venue's network.
  const describeAi = {
    anywhere: intl.formatMessage({
      defaultMessage: "An AI assistant, online or running locally, working through the MCP server.",
      description: "Tooltip of the AI assistant under the cloud in the data-flow drawing",
    }),
    local: intl.formatMessage({
      defaultMessage: "A local AI assistant only, running on the venue's network and working through the machine's MCP server.",
      description: "Tooltip of the AI assistant under the tent in the data-flow drawing",
    }),
  };
  // The same, written under the icon, because it is the one thing a glance should catch.
  const aiCaption = {
    anywhere: intl.formatMessage({
      defaultMessage: "online/local",
      description: "Tiny caption under the AI assistant under the cloud in the data-flow drawing; keep it very short",
    }),
    local: intl.formatMessage({
      defaultMessage: "local only",
      description: "Tiny caption under the AI assistant under the tent in the data-flow drawing; keep it very short",
    }),
  };

  // A row of devices from `left`, `width` wide, each joined to `target` by a line running up
  // to it. The lines and the icons apart, so whatever they join can be drawn between them.
  // `you` is the one boxed, if this page is one of these; `where` a second tooltip line.
  const devices = (
    key: string,
    left: number,
    width: number,
    top: number,
    target: [number, number],
    you: Client | null,
    where?: ReactNode,
  ) => {
    const step = width / CLIENTS.length;
    const centre = (index: number) => left + step * (index + 0.5);
    return {
      lines: CLIENTS.map((client, index) => (
        <Flow key={`${key}-${client.id}`} from={[centre(index), top - 2]} to={target} />
      )),
      icons: CLIENTS.map(({ id, Logo }, index) => {
        const x = centre(index) - ICON / 2;
        return (
          <Labelled
            key={`${key}-${id}`}
            describe={
              <>
                {id === "ai" ? describeAi[key === "venue" ? "local" : "anywhere"] : describe[id]}
                {where ? <span className="block">{where}</span> : null}
              </>
            }
            you={id === you}
            box={{ x: x - PAD, y: top - PAD, width: ICON + 2 * PAD, height: ICON + 2 * PAD }}
          >
            {id === "ai" ? (
              <AiLogo x={x} y={top} width={ICON} height={ICON} localOnly={key === "venue"} />
            ) : (
              <Logo x={x} y={top} width={ICON} height={ICON} />
            )}
            {id === "ai" ? (
              <text x={x + ICON / 2} y={top + ICON + 9} textAnchor="middle" className="fill-muted-foreground text-[7px]">
                {aiCaption[key === "venue" ? "local" : "anywhere"]}
              </text>
            ) : null}
          </Labelled>
        );
      }),
    };
  };

  if (!machine) {
    const width = 220;
    const top = 84;
    const { lines, icons } = devices("cloud", 0, width, top, [width / 2, 46], here);
    return (
      <Frame
        scale={scale}
        label={intl.formatMessage({
          defaultMessage: "The cloud, with Windows, browsers, Android and AI assistants writing to it",
          description: "Accessible description of the data-flow drawing while the race is in the cloud",
        })}
        width={width}
        height={top + ICON + PAD + 9}
        // On the card only: the explanation says it in its own words above the drawing.
        caption={
          you ? (
            <FormattedMessage
              defaultMessage="Everyone writes straight to the cloud."
              description="Under the data-flow drawing while the race is in the cloud"
            />
          ) : undefined
        }
      >
        {lines}
        <Labelled
          describe={
            <FormattedMessage
              id="ccgQbU" defaultMessage="The cloud: <app>Salg-O</app>'s server on the internet."
              description="Tooltip of the cloud in the data-flow drawing while the race is in the cloud"
            />
          }
          you={false}
        >
          <Cloud cx={width / 2 + 1} cy={32} className="fill-emerald-500" />
        </Labelled>
        {icons}
      </Frame>
    );
  }

  const name = machine.name;
  const width = 346;
  const top = 104;
  // A pop-up gazebo: a peaked roof over a valance, on four legs, the machine under it.
  const tent = { x: 256, apex: 18, eaves: 40, base: 86, half: 36 };
  const cloud = { x: 82, y: 30 };
  // Two crowds now, not one: whoever is away from the venue writes through the cloud, whoever
  // is at it writes to the tent. A browser on the deployment is away; anything a venue
  // machine served, or the app itself, is at the venue — unless it is the tent itself.
  const runningHere = Boolean(you?.runningHere);
  const away = devices("away", 0, 164, top, [cloud.x, cloud.y + 14], here === "browser" && you?.online ? here : null, (
    <FormattedMessage defaultMessage="Away from the venue: writes through the cloud." description="Second line of a device's tooltip, under the cloud, in the data-flow drawing" />
  ));
  const venue = devices("venue", 172, 168, top, [tent.x, tent.base + 2], you && !you.online && !runningHere ? here : null, (
    <FormattedMessage defaultMessage="At the venue: writes to the tent." description="Second line of a device's tooltip, under the tent, in the data-flow drawing" />
  ));
  return (
    <Frame
      scale={scale}
      label={intl.formatMessage(
        {
          defaultMessage:
            "{machine} at the venue, with Windows, browsers, Android and local AI assistants writing to it, sending everything up to the cloud",
          description: "Accessible description of the data-flow drawing while a machine runs the race",
        },
        { machine: name },
      )}
      width={width}
      height={top + ICON + PAD + 9}
    >
      {away.lines}
      {venue.lines}
      {/* Both ways between tent and cloud: the tent sends up what it holds, the cloud passes
          down the changes of anybody away from the venue. */}
      <Flow from={[tent.x - tent.half + 2, tent.eaves - 7]} to={[cloud.x + 30, cloud.y - 2]} />
      <Flow from={[cloud.x + 30, cloud.y + 6]} to={[tent.x - tent.half + 2, tent.eaves]} />
      <Labelled
        describe={
          <FormattedMessage
            id="8Rp59V" defaultMessage="The cloud: <app>Salg-O</app>'s server on the internet. While a machine runs the race it keeps a copy, and passes on the changes of anybody away from the venue."
            description="Tooltip of the cloud in the data-flow drawing while a machine runs the race"
          />
        }
        you={false}
      >
        <Cloud
          cx={cloud.x}
          cy={cloud.y}
          className="fill-white dark:fill-zinc-100"
          outline="fill-zinc-400 stroke-zinc-400 dark:fill-zinc-500 dark:stroke-zinc-500"
        />
      </Labelled>
      <Labelled
        describe={
          <FormattedMessage
            defaultMessage="{machine} runs this race at the venue: every change is made on it."
            description="Tooltip of the tent in the data-flow drawing"
            values={{ machine: name }}
          />
        }
        you={runningHere}
        box={{
          x: tent.x - tent.half - PAD,
          y: tent.apex - PAD,
          width: 2 * tent.half + 8 + 2 * PAD,
          height: tent.base - tent.apex + 2 * PAD,
        }}
      >
        <Gazebo {...tent} />
        {/* The host, boxed like the device this page is open on — the same grey, but a red
            edge, as the one machine everything goes to. */}
        <rect x={tent.x - 14} y={tent.eaves + 14} width="28" height="28" rx="7" className="fill-foreground/10 stroke-red-500" strokeWidth="1.2" />
        {machine.host === "either" ? (
          <>
            <WindowsLogo x={tent.x - 9} y={tent.eaves + 19} width="18" height="18" className="motion-safe:animate-[host-swap_4s_ease-in-out_infinite]" />
            {/* Without motion, Windows alone stands for both. */}
            <AndroidLogo
              x={tent.x - 9}
              y={tent.eaves + 19}
              width="18"
              height="18"
              className="opacity-0 motion-safe:animate-[host-swap_4s_ease-in-out_-2s_infinite]"
            />
          </>
        ) : machine.host === "android" ? (
          <AndroidLogo x={tent.x - 9} y={tent.eaves + 19} width="18" height="18" />
        ) : (
          <WindowsLogo x={tent.x - 9} y={tent.eaves + 19} width="18" height="18" />
        )}
      </Labelled>
      {away.icons}
      {venue.icons}
    </Frame>
  );
}

/**
 * A pop-up gazebo, seen a little from the right: a green peaked roof whose edges sag towards
 * the corners, a valance round it (its right side darker, in shade), and four dark legs — the
 * back two shorter and thinner, being further away.
 */
function Gazebo({ x, apex, eaves, base, half }: { x: number; apex: number; eaves: number; base: number; half: number }) {
  const left = x - half;
  const right = x + half;
  const depth = 8;
  const valance = 7;
  return (
    <g>
      {/* The back legs first, behind everything. */}
      <g className="stroke-zinc-700 dark:stroke-zinc-300" strokeLinecap="round">
        <line x1={left + 12} y1={eaves} x2={left + 12} y2={base - 6} strokeWidth="1.2" />
        <line x1={right + depth} y1={eaves - 2} x2={right + depth} y2={base - 6} strokeWidth="1.2" />
      </g>
      {/* The roof: front and right-hand slopes, sagging between apex and corners. */}
      <path
        d={`M${left} ${eaves} Q${x - half * 0.35} ${eaves - 6} ${x} ${apex} Q${x + half * 0.4} ${eaves - 8} ${right + depth} ${eaves - 4} L${right} ${eaves} Z`}
        className="fill-emerald-600"
      />
      <path d={`M${x} ${apex} Q${x + half * 0.35} ${eaves - 6} ${right} ${eaves}`} className="fill-none stroke-emerald-800/40" strokeWidth="0.8" />
      {/* The valance: the front face, and the right side in shade. */}
      <rect x={left} y={eaves} width={2 * half} height={valance} className="fill-emerald-600" />
      <path
        d={`M${right} ${eaves} L${right + depth} ${eaves - 4} L${right + depth} ${eaves - 4 + valance} L${right} ${eaves + valance} Z`}
        className="fill-emerald-800"
      />
      {/* The front legs. */}
      <g className="stroke-zinc-800 dark:stroke-zinc-200" strokeWidth="1.6" strokeLinecap="round">
        <line x1={left + 1} y1={eaves + valance} x2={left + 1} y2={base} />
        <line x1={right - 1} y1={eaves + valance} x2={right - 1} y2={base} />
      </g>
    </g>
  );
}

/** The card around a drawing, with its caption under it if it has one. */
/** The drawing at its size, with the line under it when there is one. */
function Frame({
  label,
  width,
  height,
  caption,
  scale = 1.1,
  children,
}: {
  label: string;
  width: number;
  height: number;
  caption?: ReactNode;
  /** Drawn this many times its natural size, as far as the room allows. */
  scale?: number;
  children: ReactNode;
}) {
  return (
    <>
      <svg viewBox={`0 0 ${width} ${height}`} style={{ width: `${width * scale}px` }} className="max-w-full" role="img" aria-label={label}>
        {children}
      </svg>
      {caption ? <p className="text-center text-sm text-muted-foreground">{caption}</p> : null}
    </>
  );
}

/**
 * The states the drawing can be in, each drawn and said in a line — behind a question mark on
 * the card, for somebody who sees a tent appear and wonders what changed.
 */
function DataFlowHelp() {
  const intl = useIntl();
  const label = intl.formatMessage({
    defaultMessage: "What the data flow drawing shows",
    description: "Button and heading of the data-flow explanation",
  });
  const states: { title: ReactNode; subtitle: ReactNode; machine: Holder | null }[] = [
    {
      title: <FormattedMessage defaultMessage="In the cloud" description="Data-flow explanation: state with no machine holding the race" />,
      subtitle: (
        <FormattedMessage
          id="9eBsvG" defaultMessage="No machine is running the race now. Every device — the apps and any browser — writes straight to <app>Salg-O</app>'s server on the internet, so there is nothing to set up, but nothing works without the internet either."
          description="Data-flow explanation: what the cloud state means"
        />
      ),
      machine: null,
    },
    {
      title: <FormattedMessage defaultMessage="Run from a machine at the venue" description="Data-flow explanation: state with an app holding the race" />,
      subtitle: (
        <FormattedMessage
          defaultMessage="The <app>Salg-O</app> app on a computer or a phone at the venue has taken the race, and every change is made on it. Devices at the venue write to it over the local network, even with no internet; devices away write through the cloud, which keeps a copy and passes their changes on."
          description="Data-flow explanation: what the machine-at-the-venue state means"
        />
      ),
      machine: {
        name: intl.formatMessage({ defaultMessage: "The machine at the venue", description: "Data-flow explanation: the example machine running a race" }),
        host: "either",
      },
    },
  ];
  return (
    <Dialog>
      <DialogTrigger asChild>
        <Button type="button" size="icon" variant="ghost" className="size-8 rounded-full text-muted-foreground" aria-label={label} title={label}>
          <CircleHelpIcon className="size-4" aria-hidden />
        </Button>
      </DialogTrigger>
      {/* Not onto the first drawing's cloud, which is focusable for its tooltip: opening the
          explanation would open a tooltip over its first paragraph. */}
      <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-xl" onOpenAutoFocus={(e) => e.preventDefault()}>
        <DialogHeader>
          <DialogTitle>{label}</DialogTitle>
        </DialogHeader>
        <ul className="grid gap-6">
          {states.map((state, index) => (
            <li key={index} className="grid justify-items-center gap-3 text-center">
              <div className="grid gap-1">
                <p className="font-medium">{state.title}</p>
                <p className="text-sm text-muted-foreground">{state.subtitle}</p>
              </div>
              <DataFlowDrawing machine={state.machine} you={null} />
            </li>
          ))}
        </ul>
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="On the card, the device this page is open on is boxed, and the machine running the race has a red edge. Every part says what it is when you point at it."
            description="Data-flow explanation: how to read the card's drawing"
          />
        </p>
      </DialogContent>
    </Dialog>
  );
}
