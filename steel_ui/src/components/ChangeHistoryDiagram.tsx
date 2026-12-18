import { useEffect, useState, type ReactNode } from "react";
import { Undo2Icon } from "lucide-react";

import { CloudMark, TentMark } from "@/components/DataFlowCard";
import { FormattedMessage, useIntl } from "react-intl";

import { cn } from "@/lib/utils";

/**
 * The three lanes: the race's writer online, the writer on Zali's laptop while he holds it, and
 * the online copy that follows the laptop in the meantime.
 */
const LANE = { synced: 11, online: 38, host: 70 } as const;
/** Where one lane ends and the next begins: the synced copy's is the narrow one, on the left. */
const BORDERS = [22, 54];
export type Lane = keyof typeof LANE;
/** The writer's line is green wherever the race is; the synced copy's is blue. */
const HOST_LINE = "stroke-emerald-500";
const SYNCED_LINE = "stroke-sky-400";

/** Somebody in the history, with the colour their dot and name are drawn in. */
export type Person = { name: string; dot: string; text: string };

/** The people in the example, each with their colour. */
const PEOPLE: Record<"ati" | "zali" | "xeno", Person> = {
  ati: { name: "Ati", dot: "fill-violet-500", text: "text-violet-600 dark:text-violet-400" },
  zali: { name: "Zali", dot: "fill-rose-500", text: "text-rose-600 dark:text-rose-400" },
  xeno: { name: "Xeno", dot: "fill-amber-500", text: "text-amber-600 dark:text-amber-400" },
};

/** The id behind a row, where it is real: the act's whole id, which the row's short one copies. */
export interface RowIds {
  full: string;
}

/** An id that copies its whole self when pressed — the history shows eight characters of it. */
function CopyId({ short, full }: { short: string; full: string }) {
  const intl = useIntl();
  const [copied, setCopied] = useState(false);
  const title = copied
    ? intl.formatMessage({ defaultMessage: "Copied", description: "History: an id was copied to the clipboard" })
    : intl.formatMessage({ defaultMessage: "Copy the whole id: {id}", description: "History: tooltip of a short id that copies the full one" }, { id: full });
  return (
    <button
      type="button"
      title={title}
      aria-label={title}
      className={cn("cursor-pointer rounded font-mono hover:text-foreground hover:underline", copied && "text-emerald-600 dark:text-emerald-400")}
      onClick={async (event) => {
        event.stopPropagation();
        try {
          await navigator.clipboard?.writeText(full);
          setCopied(true);
          setTimeout(() => setCopied(false), 1500);
        } catch {
          // No clipboard on this surface (plain HTTP at a venue): the tooltip shows the id.
        }
      }}
    >
      {short}
    </button>
  );
}

/** A row's id: pressable where it is real. */
function RowId({ row }: { row: HistoryRow }) {
  if (!("id" in row)) return null;
  const ids = row.kind === "change" ? row.ids : undefined;
  if (!ids) return <>{row.id}</>;
  return <CopyId short={row.id} full={ids.full} />;
}

/** How a marked row stands out: an arrow pressed, and the changes it carried. */
const MARKED = "bg-amber-100/80 dark:bg-amber-400/15";

/** One row of a history graph. `where` is the grey line under who did it. */
export type HistoryRow =
  | { kind: "change"; id: string; at: string; day?: string; who: Person; where: ReactNode; lane: Lane; what: ReactNode; struck?: boolean; undo?: boolean; detail?: string[]; ids?: RowIds; marked?: boolean; actions?: ReactNode; undone?: boolean; iconsInTitle?: boolean }
  /** A machine takes the race: the writer's line moves to its lane, and the synced copy's starts. */
  | { kind: "take"; id: string; at: string; who: Person; where: ReactNode; what: ReactNode }
  /** What travels between the machine and the synced copy. */
  | { kind: "sync"; from: Lane; to: Lane; what: ReactNode; onPick?: () => void; picked?: boolean }
  | { kind: "skip"; what?: ReactNode }
  /** Many acts on one lane, as one row: how many, over what span, and by whom. */
  | { kind: "group"; lane: Lane; span: string; what: ReactNode; people: Person[] }
  /** The race handed back: both lines come home to the online writer's. */
  | { kind: "handback"; id: string; at: string; who: Person; where: ReactNode; what: ReactNode };

/** Each lane's icon: the synced copy a white cloud, the online writer a green one, the laptop a green tent. */
const LANE_ICON: Record<Lane, ReactNode> = {
  synced: <CloudMark white className="h-3.5 w-auto" />,
  online: <CloudMark className="h-3.5 w-auto" />,
  host: <TentMark className="h-4 w-auto" />,
};

const ROW = 56;
const ROW_NARROW = 72;
const THIN = 34;
const GRAPH = 86;

/**
 * **How a race's changes travel and stay undoable**, as an example for the front page — every
 * step of it what steel does (`docs/RACE_DAY_SYNC.md`): a race edited online, taken onto a
 * laptop in the tent, edited in both places while the two stay in sync, a mistake undone by
 * the race host, and the race handed back. Three lanes — the online writer, the laptop while
 * it is the writer, and the online copy synced with it — and rows like a git log: an
 * operation's id (the first eight characters, as a history shows it), when, who and where. The
 * ids and names are made up.
 */
export function ChangeHistoryDiagram() {
  const addedCard = <FormattedMessage defaultMessage="Added an SI card to an entry" description="History diagram: an SI card added to an entry" />;
  const toLaptop = (id: string) => (
    <FormattedMessage defaultMessage="Changes synced with Zali's laptop: {id}" description="History diagram: an online change carried to the venue machine and applied there" values={{ id }} />
  );
  const toOnline = <FormattedMessage defaultMessage="Zali's laptop syncs with the online server" description="History diagram: the venue machine's changes copied to the website" />;
  const atStart = <FormattedMessage defaultMessage="online, at the start" description="History diagram: a change made on the website, by somebody at the start" />;
  const host = <FormattedMessage defaultMessage="race host, in the tent" description="History diagram: a change made by the race host on the laptop" />;
  const tent = <FormattedMessage defaultMessage="in the tent" description="History diagram: a change made on the laptop in the tent" />;
  const { ati, zali, xeno } = PEOPLE;
  const rows: HistoryRow[] = [
    { kind: "change", id: "3fa81c0d", at: "08:40", who: ati, where: atStart, lane: "online", what: addedCard },
    { kind: "take", id: "e8b1305a", at: "09:10", who: zali, where: host, what: <FormattedMessage defaultMessage="Took the race on his laptop" description="History diagram: the race taken onto a laptop at the venue" /> },
    { kind: "change", id: "9b2e47a1", at: "09:25", who: ati, where: atStart, lane: "synced", what: addedCard },
    { kind: "sync", from: "synced", to: "host", what: toLaptop("9b2e47a1") },
    { kind: "change", id: "c51d0e93", at: "09:32", who: xeno, where: tent, lane: "host", what: addedCard },
    { kind: "sync", from: "host", to: "synced", what: toOnline },
    { kind: "change", id: "5d8e1b2c", at: "10:05", who: ati, where: atStart, lane: "synced", struck: true, what: <FormattedMessage defaultMessage="Changed a runner's class" description="History diagram: a mistaken class change made online" /> },
    { kind: "sync", from: "synced", to: "host", what: toLaptop("5d8e1b2c") },
    { kind: "change", id: "a2c97f40", at: "10:07", who: zali, where: host, lane: "host", undo: true, what: <FormattedMessage defaultMessage="Undid 5d8e1b2c" description="History diagram: the host undoes the class change by its id" /> },
    { kind: "change", id: "1f6b3e88", at: "10:48", who: xeno, where: tent, lane: "host", what: <FormattedMessage defaultMessage="Card 2056180 read, slip printed" description="History diagram: a card read at the finish and its slip printed" /> },
    { kind: "sync", from: "host", to: "synced", what: toOnline },
    { kind: "skip" },
    { kind: "handback", id: "0d4a9c57", at: "14:30", who: zali, where: host, what: <FormattedMessage defaultMessage="Handed the race back online" description="History diagram: the race handed back to the cloud" /> },
  ];

  return (
    <div className="mt-4 grid gap-2">
      <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
        <span className="flex items-center gap-1.5">
          {LANE_ICON.synced}
          <FormattedMessage defaultMessage="Online (synced)" description="History diagram legend: the website's copy synced with the laptop" />
        </span>
        <span className="flex items-center gap-1.5">
          {LANE_ICON.online}
          <FormattedMessage defaultMessage="Online (race host)" description="History diagram legend: the website while it holds the race" />
        </span>
        <span className="flex items-center gap-1.5">
          {LANE_ICON.host}
          <FormattedMessage defaultMessage="Zali (race host)" description="History diagram legend: Zali's laptop while it holds the race" />
        </span>
      </div>
      <HistoryGraph rows={rows} />
    </div>
  );
}

/**
 * **A history drawn as a graph** — the lanes on the left, a git log on the right: an act's id,
 * when, what, who and where. The front page's example and a race's own history both draw with
 * it. `continuesAbove` / `continuesBelow` say a page of a longer history is being shown, so the
 * writer's line runs off the edge instead of ending at the first and last dot.
 */
export function HistoryGraph({
  rows,
  continuesAbove = false,
  continuesBelow = false,
}: {
  rows: HistoryRow[];
  continuesAbove?: boolean;
  continuesBelow?: boolean;
}) {
  // **On a phone the rows grow** so a description gets two lines: the lines are drawn row by
  // row at a known height, so the height is chosen here rather than left to the text.
  const [narrow, setNarrow] = useState(false);
  useEffect(() => {
    const query = window.matchMedia("(max-width: 639px)");
    const follow = () => setNarrow(query.matches);
    follow();
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, []);
  // **Where the race is, row by row.** A take-over or a hand-back switches it between the
  // online writer and a machine; every other row is at one or the other. Read top to bottom,
  // so the same rule draws an oldest-first example (take above hand-back) and a newest-first
  // history (hand-back above take), with as many spells away as there were.
  const isSwitch = (r: HistoryRow) => r.kind === "take" || r.kind === "handback";
  const awayOf = (r: HistoryRow): boolean | null =>
    r.kind === "sync" ? true : r.kind === "change" || r.kind === "group" ? r.lane !== "online" : null;
  const firstKnown = rows.findIndex((r) => awayOf(r) !== null);
  const switchesBefore = rows.slice(0, Math.max(0, firstKnown)).filter(isSwitch).length;
  let state = firstKnown < 0 ? false : (awayOf(rows[firstKnown]) as boolean) !== (switchesBefore % 2 === 1);
  // For each row: away above it and below it (they differ only on a switch row).
  const where: { above: boolean; below: boolean }[] = [];
  for (const r of rows) {
    const above = state;
    if (isSwitch(r)) state = !state;
    where.push({ above, below: state });
  }
  const dated = rows.some((r) => r.kind === "change" && r.day);


  return (
      <ol className="overflow-hidden rounded-lg border bg-background/60">
        {/* Each lane's icon at its head. */}
        <li className="flex h-8 items-center gap-2 border-b px-2 sm:gap-3 sm:px-3" aria-hidden>
          <div className="relative h-full shrink-0" style={{ width: GRAPH }}>
            {(Object.keys(LANE) as Lane[]).map((lane) => (
              <span key={lane} className="absolute top-1/2 -translate-x-1/2 -translate-y-1/2" style={{ left: LANE[lane] }}>
                {LANE_ICON[lane]}
              </span>
            ))}
            {[...BORDERS, GRAPH].map((x) => (
              <span key={x} className="absolute inset-y-0 w-px bg-border" style={{ left: x }} />
            ))}
          </div>
        </li>
        {rows.map((row, i) => {
          // A row naming what it changed carries one line more.
          const detail = row.kind === "change" ? (row.detail ?? []) : [];
          const h = row.kind === "sync" || row.kind === "skip" ? THIN : (narrow ? ROW_NARROW : ROW) + detail.length * 15;
          const mid = h / 2;
          const { above, below } = where[i];
          const away = above && below;
          const splits = !above && below;
          const joins = above && !below;
          const dashed = row.kind === "skip" ? "3 4" : undefined;
          const top = i === 0 && !continuesAbove ? mid : 0;
          const bottom = i === rows.length - 1 && !continuesBelow ? mid : h;
          // The lines through this row. The online writer's lane, before the race goes away and
          // after it comes back; the laptop's and the synced copy's, while it is away.
          const lines = (
            <>
              {!above && !below ? <line x1={LANE.online} y1={top} x2={LANE.online} y2={bottom} className={HOST_LINE} strokeWidth={2.5} strokeDasharray={dashed} /> : null}
              {splits ? <line x1={LANE.online} y1={top} x2={LANE.online} y2={mid} className={HOST_LINE} strokeWidth={2.5} /> : null}
              {joins ? <line x1={LANE.online} y1={mid} x2={LANE.online} y2={bottom} className={HOST_LINE} strokeWidth={2.5} /> : null}
              {away ? (
                <>
                  <line x1={LANE.host} y1={0} x2={LANE.host} y2={h} className={HOST_LINE} strokeWidth={2.5} strokeDasharray={dashed} />
                  <line x1={LANE.synced} y1={0} x2={LANE.synced} y2={h} className={SYNCED_LINE} strokeWidth={1.75} strokeDasharray={dashed} />
                </>
              ) : null}
              {splits ? (
                <>
                  <path d={`M ${LANE.online} ${mid} C ${LANE.online} ${h}, ${LANE.synced} ${mid}, ${LANE.synced} ${h}`} className={cn("fill-none", SYNCED_LINE)} strokeWidth={1.75} />
                  <path d={`M ${LANE.online} ${mid} C ${LANE.online} ${h}, ${LANE.host} ${mid}, ${LANE.host} ${h}`} className={cn("fill-none", HOST_LINE)} strokeWidth={2.5} />
                </>
              ) : null}
              {joins ? (
                <>
                  <path d={`M ${LANE.synced} 0 C ${LANE.synced} ${mid}, ${LANE.online} 0, ${LANE.online} ${mid}`} className={cn("fill-none", SYNCED_LINE)} strokeWidth={1.75} />
                  <path d={`M ${LANE.host} 0 C ${LANE.host} ${mid}, ${LANE.online} 0, ${LANE.online} ${mid}`} className={cn("fill-none", HOST_LINE)} strokeWidth={2.5} />
                </>
              ) : null}
            </>
          );
          const graph = (children: ReactNode) => (
            <svg width={GRAPH} height={h} viewBox={`0 0 ${GRAPH} ${h}`} className="shrink-0 overflow-visible" aria-hidden>
              {/* The lanes' borders, the whole way down. */}
              {[...BORDERS, GRAPH].map((x) => (
                <line key={x} x1={x} y1={0} x2={x} y2={h} className="stroke-border" strokeWidth={1} />
              ))}
              {lines}
              {children}
            </svg>
          );
          const dot = (lane: Lane, who: Person, big?: boolean) => (
            <circle cx={LANE[lane]} cy={mid} r={big ? 6.5 : 5} className={cn(who.dot, "stroke-background")} strokeWidth={2} />
          );
          const rowClass = cn("flex items-center gap-2 px-2 sm:gap-3 sm:px-3", i > 0 && "border-t border-border/50");

          if (row.kind === "sync") {
            const [x1, x2] = [LANE[row.from], LANE[row.to]];
            const tip = x2 > x1 ? -1 : 1;
            return (
              <li
                key={i}
                className={cn(rowClass, row.picked ? MARKED : "bg-muted/40", row.onPick && "group/arrow relative hover:bg-muted")}
                style={{ height: h }}
              >
                {graph(
                  <>
                    <line x1={x1} y1={mid} x2={x2 + tip * 4} y2={mid} className="stroke-muted-foreground/70" strokeWidth={1.5} strokeDasharray="2 2" />
                    <path d={`M ${x2} ${mid} l ${tip * 6} -4 v 8 z`} className="fill-muted-foreground/70" />
                  </>,
                )}
                {/* Pressed, it marks the changes it carried — see `EventHistoryGraph`. Stretched
                    over the whole row, so the arrow itself is what is pressed. */}
                {row.onPick ? (
                  <button
                    type="button"
                    aria-pressed={row.picked}
                    onClick={row.onPick}
                    className={cn(
                      "line-clamp-2 min-w-0 cursor-pointer text-left text-xs leading-tight underline-offset-2 after:absolute after:inset-0 group-hover/arrow:text-foreground group-hover/arrow:underline",
                      row.picked ? "font-medium text-foreground" : "text-muted-foreground",
                    )}
                  >
                    {row.what}
                  </button>
                ) : (
                  <span className="line-clamp-2 min-w-0 text-xs leading-tight text-muted-foreground">{row.what}</span>
                )}
              </li>
            );
          }
          if (row.kind === "group") {
            return (
              <li key={i} className={rowClass} style={{ height: h }}>
                {graph(
                  <>
                    {/* A stack of dots: several acts in one. */}
                    <circle cx={LANE[row.lane]} cy={mid + 4} r={5} className="fill-muted-foreground/40 stroke-background" strokeWidth={2} />
                    <circle cx={LANE[row.lane]} cy={mid} r={5} className="fill-muted-foreground/60 stroke-background" strokeWidth={2} />
                    <circle cx={LANE[row.lane]} cy={mid - 4} r={5} className="fill-emerald-500 stroke-background" strokeWidth={2} />
                  </>,
                )}
                <div className="min-w-0 flex-1 leading-tight">
                  <p className="text-[13px] font-medium sm:text-sm">{row.what}</p>
                  <p className="truncate text-xs text-muted-foreground">
                    {row.people.map((who, n) => (
                      <span key={who.name}>
                        {n > 0 ? ", " : null}
                        <span className={cn("font-medium", who.text)}>{who.name}</span>
                      </span>
                    ))}
                    {row.people.length ? " · " : null}
                    {row.span}
                  </p>
                </div>
              </li>
            );
          }
          if (row.kind === "skip") {
            return (
              <li key={i} className={rowClass} style={{ height: h }}>
                {graph(null)}
                <span className="text-xs text-muted-foreground">
                  {row.what ?? <FormattedMessage defaultMessage="… a few hours later" description="History diagram: a skip in time" />}
                </span>
              </li>
            );
          }

          return (
            <li
              key={i}
              className={cn(rowClass, row.kind === "change" && row.marked && MARKED)}
              style={{ height: h }}
              data-act={row.kind === "change" ? row.ids?.full : undefined}
            >
              {graph(
                <>
                  {row.kind === "change" ? dot(row.lane, row.who) : dot("online", row.who, true)}
                  {row.kind === "change" && row.undo ? (
                    <circle cx={LANE[row.lane]} cy={mid} r={9} className="fill-none stroke-rose-400" strokeWidth={1.5} />
                  ) : null}
                  {/* Reversed by a later undo: crossed out. */}
                  {row.kind === "change" && row.undone ? (
                    <path
                      d={`M ${LANE[row.lane] - 7} ${mid - 7} L ${LANE[row.lane] + 7} ${mid + 7} M ${LANE[row.lane] + 7} ${mid - 7} L ${LANE[row.lane] - 7} ${mid + 7}`}
                      className="stroke-rose-400"
                      strokeWidth={2}
                      strokeLinecap="round"
                    />
                  ) : null}
                </>,
              )}
              {/* The id and the time in columns where there is room; on a phone, a line above. */}
              <code className="hidden w-16 shrink-0 font-mono text-xs leading-tight text-muted-foreground sm:block">
                <RowId row={row} />
              </code>
              {/* The day, in a column of its own wherever any row has one, so they line up. */}
              {dated ? (
                <span className="hidden w-14 shrink-0 font-mono text-xs whitespace-nowrap text-muted-foreground sm:block">
                  {row.kind === "change" ? row.day : null}
                </span>
              ) : null}
              <span className="hidden w-10 shrink-0 font-mono text-xs tabular-nums text-muted-foreground sm:block">{row.at}</span>
              <div className="min-w-0 flex-1 leading-tight">
                <p className="font-mono text-[10px] text-muted-foreground sm:hidden">
                  <RowId row={row} />
                  {[row.kind === "change" ? row.day : null, row.at]
                    .filter(Boolean)
                    .map((part, n) => (n === 0 && !("id" in row && row.id) ? part : ` · ${part}`))}
                </p>
                <p className="flex items-center gap-1.5 text-[13px] sm:text-sm">
                  {/* A caller that sets `iconsInTitle` puts them inside `what`, each beside its word. */}
                  {row.kind === "change" && row.undo && !row.iconsInTitle ? <Undo2Icon className="size-3.5 shrink-0 text-rose-500" aria-hidden /> : null}
                  <span className={cn("min-w-0", narrow ? "line-clamp-2" : "truncate", row.kind === "change" && row.struck && "text-muted-foreground line-through")}>
                    {row.what}
                  </span>
                </p>
                {detail.map((line, n) => (
                  <p key={n} className="truncate text-xs leading-[15px] text-foreground/75" title={line}>
                    {line}
                  </p>
                ))}
                <p className="truncate text-xs text-muted-foreground">
                  <span className={cn("font-medium", row.who.text)}>{row.who.name}</span>
                  {row.where ? <> · {row.where}</> : null}
                </p>
              </div>
              {row.kind === "change" && row.actions ? row.actions : null}
            </li>
          );
        })}
      </ol>
  );
}
