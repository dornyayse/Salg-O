import { useLatest } from "@/lib/useLatest";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import {
  AstroidIcon,
  CheckIcon,
  ChevronDownIcon,
  ClockIcon,
  CreditCardIcon,
  MessageSquareIcon,
  MoreHorizontalIcon,
  RotateCcwIcon,
  SearchIcon,
  SettingsIcon,
  UsersIcon,
  XIcon,
} from "lucide-react";

import { useEvent } from "@/api/events";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { orderedStages } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

import { Field, useCollection } from "../common";
import { classIn, isSplit, splitsOn } from "./stageClasses";
import { lanesOn, rememberedLane, rememberLane, type StartLane } from "./laneClasses";
import { StartLanesDialog } from "./StartLanes";
import { enters } from "./rounds";
import { useFormatHost } from "../context";
import {
  clockSeconds,
  LEAD_KEY,
  rememberedLead,
  roundDateIfNotToday,
  roundMidnight,
  secondsIntoRound,
} from "./startClock";
import { timeOfDay } from "../table";
import { SetToNowButton } from "./setToNow";
import { StrayCards } from "./StrayCards";
import { tickedByCard } from "./startDesk";

interface Stage {
  id?: string;
  name?: string;
  date?: string;
  day?: number;
  zero_time?: string;
}

interface Row {
  id?: string;
  stage_id?: string;
  category_id?: string;
  competitor_id?: string | null;
  start_minute?: number;
}

type Competitor = Record<string, unknown> & {
  id?: string;
  name?: string;
  category_id?: string;
  club?: string;
  si_card?: string | number;
  bib?: string | number;
  vacant?: boolean;
};

interface Category {
  id?: string;
  name?: string;
  sex?: string;
  free_start?: boolean;
  base?: string | null;
  stage_ids?: string[];
}

type Status = "started" | "dns" | "late";

interface Check {
  id?: string;
  stage_id?: string;
  competitor_id?: string;
  status?: Status | "";
  at?: string;
  comment?: string;
  new_card?: string;
  old_card?: string;
  /** The card that ticked them off at the reader, when one did (`startDesk.tickDoc`). */
  by_card?: string;
  /** The minute the start sent a late runner off at — this stage's start time for them. */
  start_minute?: number;
}

/** One runner the start is waiting for. */
interface Due {
  competitor: Competitor;
  /**
   * The minute they are called at: one the start gave them (a late start, a new start time)
   * first, then the drawn one — so a moved runner is listed, called, counted and swept as
   * not started at the minute they will actually go.
   */
  minute: number | null;
  /** The minute they were drawn, for saying so. */
  drawnMinute: number | null;
  className: string;
  /** The class they run this round in, which is what a start lane holds. */
  classId: string;
}

/** The wall clock, to the second: the box works in minutes, but people watch the seconds. */
function useNow(): number {
  const read = () => {
    const d = new Date();
    return d.getHours() * 3600 + d.getMinutes() * 60 + d.getSeconds();
  };
  const [now, setNow] = useState(read);
  useEffect(() => {
    const timer = setInterval(() => setNow(read()), 1000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

/**
 * A clock, on its own: the only thing on the page that changes every second. `shift` moves
 * it ahead — the call clock is the time of day plus the lead, so it reads the start time of
 * whoever is being called this second.
 */
function WallClock({ shift = 0 }: { shift?: number }) {
  return <>{timeOfDay((useNow() + shift) % 86_400)}</>;
}

/**
 * The start of the round's running minute, as seconds after its midnight — `read` quantised
 * to the round's minutes. The page re-renders when that changes, not with every second:
 * everything it decides (who is called, who is overdue, who has folded away) moves by the
 * minute, and a whole start redrawn each second is what made the page lag.
 */
function useRoundMinute(read: () => number, zero: number): number {
  const at = () => {
    const s = read();
    return zero + Math.floor((s - zero) / 60) * 60;
  };
  const latest = useLatest(at);
  // Only a trigger: React skips the render when the minute is the same.
  const [, setMinute] = useState(at);
  useEffect(() => {
    const timer = setInterval(() => setMinute(latest.current()), 1000);
    return () => clearInterval(timer);
  }, [latest]);
  return at();
}

/** When a tick was made, as the clock at the start reads it: `09:09`, never "9:09 AM". */
function tickedAt(at: string): string {
  const d = new Date(at);
  if (Number.isNaN(d.getTime())) return "";
  return timeOfDay(d.getHours() * 3600 + d.getMinutes() * 60).slice(0, 5);
}

const checkId = (stageId: string, competitorId: string) =>
  `${stageId}-${competitorId}`;

/** Where this device remembers whether a passed minute marks its runners DNS. */
const AUTO_DNS_KEY = "steel.startCheck.autoDns";

function rememberedAutoDns(): boolean {
  try {
    return localStorage.getItem(AUTO_DNS_KEY) === "1";
  } catch {
    return false;
  }
}

/**
 * **Calling people up at the start** — the start box's half of what the finish does with
 * "Still out".
 *
 * A runner comes to the start a few minutes before their time; somebody finds them on this
 * list, checks the time and the card in their hand, and ticks them off. Whoever never comes
 * is marked as not starting, which makes that stage's result DNS and takes them off the
 * finish's list of people to go looking for. Somebody marked absent who turns up after all
 * is a late start. The shape is O Checklist's, the app start officials already use: a
 * window of who is due that moves with the clock, three states, a card change.
 *
 * One document per runner per stage (`start_checks`), keyed by both, so two phones at one
 * start write the same document rather than two answers.
 */
export function StartCheck() {
  const { api, can, t, event } = useFormatHost();
  const { data: full } = useEvent(event.id);
  const confirm = useConfirm();
  const stages = useCollection<Stage>("stages");
  const startList = useCollection<Row>("start_list");
  const competitors = useCollection<Competitor>("competitors");
  const categories = useCollection<Category>("categories");
  const checks = useCollection<Check>("start_checks");
  const laneDocs = useCollection<StartLane>("start_lanes");

  const ordered = orderedStages(stages.items);
  const [chosen, setChosen] = useState("");
  // The round the finish is on is the round the start is on, unless somebody says otherwise.
  const stageId =
    chosen ||
    (ordered.some((s) => s.id === full.active_stage)
      ? String(full.active_stage)
      : "") ||
    String(ordered[0]?.id ?? "");
  const stage = ordered.find((s) => s.id === stageId);

  // **The lane this device serves** (`laneClasses`): its classes are the whole of what the
  // screen lists, counts, sweeps and calls. Remembered per device and round; a lane deleted
  // since is every lane again.
  const lanes = lanesOn(laneDocs.items, stageId);
  const [, laneChosen] = useState(0);
  const remembered = rememberedLane(event.id, stageId);
  const lane = lanes.find((l) => l.id === remembered);
  const chooseLane = (id: string) => {
    rememberLane(event.id, stageId, id);
    laneChosen((n) => n + 1);
  };
  const laneClasses = lane ? (lane.category_ids ?? []).join("|") : null;
  const zero =
    clockSeconds(stage?.zero_time) ??
    clockSeconds(String(full.schema?.config?.zero_time ?? "")) ??
    10 * 3600;

  const [lead, setLeadState] = useState(rememberedLead);
  const setLead = (n: number) => {
    setLeadState(n);
    try {
      localStorage.setItem(LEAD_KEY, String(n));
    } catch {
      // Remembered for as long as the page is open, which is the morning.
    }
  };
  // The wall clock, for the big display; and the same moment measured on the round's own date,
  // for everything that decides who is called. A round run on 22 November is not calling
  // anybody on the 5th, whatever the time of day — see `startClock`.
  const midnight = roundMidnight(stage, String(full.schema?.config?.start_date ?? ""));
  const otherDay = roundDateIfNotToday(midnight);
  const now = useRoundMinute(() => secondsIntoRound(midnight), zero);
  // The minute being called up: start times `lead` minutes from now.
  const calling = Math.floor((now + lead * 60 - zero) / 60);

  const [search, setSearch] = useState("");
  // What is on screen: the minute being called and nothing else, or the whole round's list.
  const [view, setView] = useState<"now" | "list">("now");
  // The runner whose sheet is open, by id, so the sheet shows them as they are now.
  const [opened, setOpened] = useState<string | null>(null);
  const [laneOpen, setLaneOpen] = useState(false);
  const [lanesEditing, setLanesEditing] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [autoDns, setAutoDnsState] = useState(rememberedAutoDns);
  const setAutoDns = (on: boolean) => {
    setAutoDnsState(on);
    try {
      if (on) localStorage.setItem(AUTO_DNS_KEY, "1");
      else localStorage.removeItem(AUTO_DNS_KEY);
    } catch {
      // Held for as long as the page is open.
    }
  };
  const [editing, setEditing] = useState<Due | null>(null);
  const [commenting, setCommenting] = useState<Due | null>(null);
  const [late, setLate] = useState<Due | null>(null);
  // A new start time asked for from the row's menu, whatever they have been ticked as.
  const [moving, setMoving] = useState<Due | null>(null);
  const [error, setError] = useState<unknown>(null);
  // What this page has just written, shown before the next reload brings it back.
  const [mine, setMine] = useState<Record<string, Check | null>>({});

  // By id, because the page asks once per runner per second: a search through the list
  // each time is the whole start squared, every tick of the clock.
  const checkById = useMemo(() => {
    const byId = new Map(checks.items.map((c) => [c.id, c]));
    for (const [id, doc] of Object.entries(mine)) {
      if (doc) byId.set(id, doc);
      else byId.delete(id);
    }
    return byId;
  }, [checks.items, mine]);
  const checkOf = (competitorId: string): Check | undefined =>
    checkById.get(checkId(stageId, competitorId));

  const { drawn: allDrawn, free: allFree } = useMemo(() => {
    const people = new Map(
      competitors.items.map((c) => [String(c.id ?? ""), c]),
    );
    const classOf = new Map(
      categories.items.map((c) => [String(c.id ?? ""), c]),
    );
    const name = (id: unknown) => classOf.get(String(id ?? ""))?.name ?? "";
    const movedTo = new Map<string, number>();
    for (const check of checks.items) {
      if (check.stage_id === stageId && typeof check.start_minute === "number")
        movedTo.set(String(check.competitor_id ?? ""), check.start_minute);
    }
    const drawnIds = new Set<string>();
    const drawn: Due[] = [];
    for (const row of startList.items) {
      if (row.stage_id !== stageId || typeof row.start_minute !== "number")
        continue;
      const competitor = people.get(String(row.competitor_id ?? ""));
      // A vacant place has nobody to come to the start; nor has somebody taken off this
      // round since the draw (`enters`).
      if (!competitor || competitor.vacant === true || !enters(competitor, stageId)) continue;
      drawnIds.add(String(competitor.id));
      drawn.push({
        competitor,
        minute: movedTo.get(String(competitor.id)) ?? row.start_minute,
        drawnMinute: row.start_minute,
        className: name(classIn(competitor, stageId)),
        classId: classIn(competitor, stageId),
      });
    }
    // Somebody entered at the start with a card nobody held: no row in the draw, a minute
    // from the start. Listed at it, so the box can see they went.
    for (const [id, minute] of movedTo) {
      const competitor = people.get(id);
      if (!competitor || drawnIds.has(id) || competitor.vacant === true) continue;
      if (classOf.get(classIn(competitor, stageId))?.free_start === true) continue;
      drawnIds.add(id);
      drawn.push({
        competitor,
        minute,
        drawnMinute: null,
        className: name(classIn(competitor, stageId)),
        classId: classIn(competitor, stageId),
      });
    }
    drawn.sort(
      (a, b) =>
        (a.minute ?? 0) - (b.minute ?? 0) ||
        String(a.competitor.name ?? "").localeCompare(
          String(b.competitor.name ?? ""),
        ),
    );
    // A free-start class has no minutes to call: its runners go when they are ready, and
    // are ticked off whenever they come.
    const free: Due[] = competitors.items
      .filter(
        (c) =>
          c.vacant !== true &&
          enters(c, stageId) &&
          !drawnIds.has(String(c.id)) &&
          classOf.get(classIn(c, stageId))?.free_start === true,
      )
      .map((competitor) => ({
        competitor,
        minute: null,
        drawnMinute: null,
        className: name(classIn(competitor, stageId)),
        classId: classIn(competitor, stageId),
      }))
      .sort(
        (a, b) =>
          a.className.localeCompare(b.className) ||
          String(a.competitor.name ?? "").localeCompare(
            String(b.competitor.name ?? ""),
          ),
      );
    return { drawn, free };
  }, [competitors.items, categories.items, startList.items, checks.items, stageId]);

  // This device's share of them.
  const served = laneClasses === null ? null : new Set(laneClasses.split("|"));
  const drawn = served ? allDrawn.filter((d) => served.has(d.classId)) : allDrawn;
  const free = served ? allFree.filter((d) => served.has(d.classId)) : allFree;
  const everyone = allDrawn.concat(allFree);

  // The classes run in this round — a divided class as its heats or finals here — and how
  // many start in each, for arranging the lanes.
  const roundClasses = categories.items.filter((c) =>
    isSplit(c) ? (c.stage_ids ?? []).includes(stageId) : splitsOn(categories.items, String(c.id), stageId).length === 0,
  );
  const runnersIn = new Map<string, number>();
  for (const due of everyone) {
    runnersIn.set(due.classId, (runnersIn.get(due.classId) ?? 0) + 1);
  }

  // Cards somebody holds now — on an entry, or given at the start this round — so the list of
  // strays leaves out a card that has become somebody's since it was held.
  const heldCards = useMemo(() => {
    const held = new Set<string>();
    for (const c of competitors.items) {
      const card = String(c.si_card ?? "").trim();
      if (card) held.add(card);
    }
    for (const check of checks.items) {
      if (check.stage_id === stageId && check.new_card) held.add(String(check.new_card).trim());
    }
    return held;
  }, [competitors.items, checks.items, stageId]);

  const needle = search.trim().toLowerCase();
  const matches = (due: Due) =>
    !needle ||
    [
      due.competitor.name,
      due.competitor.si_card,
      due.competitor.bib,
      due.competitor.club,
      due.className,
    ]
      .map((v) => String(v ?? "").toLowerCase())
      .some((v) => v.includes(needle));

  const minutes = (() => {
    const out = new Map<number, Due[]>();
    for (const due of drawn) {
      const list = out.get(due.minute ?? 0) ?? [];
      list.push(due);
      out.set(due.minute ?? 0, list);
    }
    // Every minute from the first start to the last, the empty ones too: the start box
    // works down the clock, and a gap that is not on the screen reads as a minute skipped.
    const held = [...out.keys()];
    if (held.length === 0) return [];
    const first = Math.min(...held);
    const last = Math.max(...held);
    const all: [number, Due[]][] = [];
    for (let m = first; m <= last; m++) all.push([m, out.get(m) ?? []]);
    return all;
  })();

  const statusOf = (due: Due) =>
    checkOf(String(due.competitor.id))?.status || "";
  const counts = {
    started: drawn
      .concat(free)
      .filter((d) => ["started", "late"].includes(statusOf(d))).length,
    dns: drawn.concat(free).filter((d) => statusOf(d) === "dns").length,
    // Due already — their minute has been called — and nobody has said anything.
    missed: drawn.filter((d) => (d.minute ?? 0) < calling && !statusOf(d))
      .length,
  };

  /**
   * Changes one runner's start record. `status` set is a tick (and its time); `null` clears
   * the tick but keeps a comment or a card change; `undefined` leaves the tick as it is —
   * a comment written on its own does not tick anybody off. A record left saying nothing is
   * removed.
   */
  const write = async (
    due: Due,
    status: Status | null | undefined,
    extra: Partial<Check> = {},
  ) => {
    const competitorId = String(due.competitor.id ?? "");
    const id = checkId(stageId, competitorId);
    const before = checkOf(competitorId);
    const merged: Check = {
      ...before,
      ...extra,
      id,
      stage_id: stageId,
      competitor_id: competitorId,
    };
    if (status !== undefined) {
      merged.status = status ?? "";
      merged.at = status ? new Date().toISOString() : undefined;
      // Said by hand, so no card ticked it.
      delete merged.by_card;
    }
    if (!merged.comment) delete merged.comment;
    const empty =
      !merged.status && !merged.comment && !merged.new_card && typeof merged.start_minute !== "number";
    const doc: Check | null = empty ? null : merged;
    setMine((m) => ({ ...m, [id]: doc }));
    setError(null);
    const settle = () =>
      setMine((m) => {
        const next = { ...m };
        delete next[id];
        return next;
      });
    // Named by what was pressed, for the usage statistics; inside a sweep the sweep's name wins.
    const command =
      status === undefined ? "start_check.edit" : status ? `start_check.mark_${status}` : "start_check.clear";
    try {
      await api.command(command, async () => {
        if (doc) await api.update("start_checks", id, doc);
        else if (before) await api.remove("start_checks", id);
      });
      await checks.reload();
      settle();
    } catch (err) {
      settle();
      setError(err);
    }
  };

  const restDidNotStart = async (minute: number, list: Due[]) => {
    const rest = list.filter((d) => !statusOf(d));
    if (rest.length === 0) return;
    const yes = await confirm({
      title: t("Mark {count} as not started?", { count: rest.length }),
      description: t(
        "Everybody in the {time} minute who has not been ticked off. Their result for this stage becomes DNS unless their card is read at the finish after all.",
        { time: timeOfDay(zero + minute * 60) },
      ),
      confirmLabel: t("Did not start"),
      destructive: true,
    });
    if (!yes) return;
    await api.operation(
      t("Marked the rest of a start minute as not started"),
      async () => {
        for (const due of rest) await write(due, "dns");
      }, "start_check.dns_rest_of_minute",
    );
  };

  // The rows are memoised, so what they are handed must not change every second: the
  // actions read the latest `write` through a ref.
  const writeRef = useLatest(write);
  const [actions] = useState<RunnerActions>(() => ({
    set: (due, status) => void writeRef.current(due, status),
    edit: setEditing,
    comment: setCommenting,
    late: setLate,
    move: setMoving,
    open: (due) => setOpened(String(due.competitor.id)),
  }));

  /**
   * **Not started, by the clock**, when this device is asked to: once a runner's minute has
   * been **called and gone by** with nothing said about them, they are marked DNS — their own
   * minute, or the one a late start gave them. Called, not started: the box works `lead`
   * minutes ahead (the beeps at minus three), and somebody not in the box by the end of their
   * call-up minute is the one the start marks. A card read afterwards still starts them, as it
   * does any DNS.
   *
   * Only on the round's own day and once the start checks have loaded: a round opened a week
   * later, or a list not yet fetched, would otherwise mark everybody in it.
   */
  const callingMinute = calling;
  const sweeping = useRef(false);
  useEffect(() => {
    if (!autoDns || !can.record || otherDay || midnight === null) return;
    if (startList.loading || competitors.loading || checks.loading || sweeping.current) return;
    const gone = drawn.filter((due) => {
      const check = checkOf(String(due.competitor.id));
      if (check?.status) return false;
      const minute = typeof check?.start_minute === "number" ? check.start_minute : (due.minute ?? 0);
      return minute < callingMinute;
    });
    if (gone.length === 0) return;
    sweeping.current = true;
    void api
      .operation(t("Marked runners whose start minute passed as not started"), async () => {
        for (const due of gone) await write(due, "dns");
      }, "start_check.dns_by_clock")
      .catch(setError)
      .finally(() => {
        sweeping.current = false;
      });
    // `write` and `checkOf` are fresh each render; what decides a sweep is listed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoDns, can.record, otherDay, midnight, callingMinute, drawn, checks.items, checks.loading, startList.loading, competitors.loading]);


  const loading = startList.loading || competitors.loading || stages.loading;
  // Nobody is being called before the round's own day has begun (`now` is measured from its
  // midnight, so it is negative until then); after it, every minute is past.
  const firstCalled = now < 0 ? undefined : minutes.find(([m]) => m >= calling)?.[0];

  // The whole list opens on the minute being called.
  const callingRef = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (view === "list") callingRef.current?.scrollIntoView({ block: "start" });
  }, [view, stageId]);

  const everyDue = drawn.concat(free);
  const total = everyDue.length;
  const dealtWith = counts.started + counts.dns;
  const missed = drawn.filter((d) => (d.minute ?? 0) < calling && !statusOf(d));
  const allMissedDidNotStart = async () => {
    const yes = await confirm({
      title: t("Mark {count} as not started?", { count: missed.length }),
      description: t("Everybody whose minute has been called and who has not been ticked off. Their result for this stage becomes DNS unless their card is read at the finish."),
      confirmLabel: t("Did not start"),
      destructive: true,
    });
    if (!yes) return;
    await api.operation(
      t("Marked the runners who missed their start as not started"),
      async () => {
        for (const due of missed) await write(due, "dns");
      },
      "start_check.dns_missed",
    );
  };
  // What "Now" shows: the minute being called, and the two after it that hold somebody.
  const current = minutes.find(([m]) => m === calling)?.[1] ?? [];
  const coming = minutes.filter(([m, list]) => m > calling && list.length > 0).slice(0, 2);
  const firstMinute = minutes[0]?.[0];
  const lastMinute = minutes[minutes.length - 1]?.[0];
  const freeWaiting = free.filter((d) => !statusOf(d));
  const found = needle ? everyDue.filter(matches) : [];
  const openedDue = opened ? everyone.find((d) => String(d.competitor.id) === opened) : undefined;
  const clock = (minute: number) => timeOfDay(zero + minute * 60).slice(0, 5);
  const card = (due: Due) => (
    <RunnerCard
      key={String(due.competitor.id)}
      due={due}
      check={checkOf(String(due.competitor.id))}
      canWrite={can.record}
      actions={actions}
      zero={zero}
    />
  );
  const line = (due: Due, withTime = false) => (
    <RunnerLine
      key={String(due.competitor.id)}
      due={due}
      check={checkOf(String(due.competitor.id))}
      actions={actions}
      time={withTime && due.minute !== null ? clock(due.minute) : undefined}
    />
  );
  // Asked once per device and round, where there are lanes to choose from.
  const mustChoose = lanes.length > 0 && remembered === null && !lanesEditing;

  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-3">
      {/* **What the start works by stays under the bar**: the call clock, whose lane this is,
          how far the lane has got, and the search for whoever walks up. */}
      <div className="sticky top-[calc(var(--bar-offset)+0.25rem)] z-30 grid min-w-0 grid-cols-[minmax(0,1fr)] gap-2 rounded-lg border bg-background/95 p-2 shadow-sm backdrop-blur">
        <div className="flex items-center gap-2">
          <div className="shrink-0">
            <div className="text-[0.7rem] leading-none font-medium tracking-wide text-muted-foreground uppercase">
              {otherDay ? t("The round is on {date}", { date: otherDay }) : t("Calling")}
            </div>
            <div className="font-mono text-3xl leading-tight font-bold tabular-nums">
              <WallClock shift={lead * 60} />
            </div>
          </div>
          <span className="flex-1" aria-hidden />
          <Button
            type="button"
            variant="outline"
            className="h-10 min-w-0 shrink gap-1.5 px-3"
            onClick={() => setLaneOpen(true)}
            aria-label={t("Start lane")}
          >
            <UsersIcon className="size-4 shrink-0" aria-hidden />
            <span className="truncate">{lane ? lane.name : t("Every lane")}</span>
            <ChevronDownIcon className="size-4 shrink-0 opacity-60" aria-hidden />
          </Button>
          <Button
            type="button"
            variant="ghost"
            className="size-10 shrink-0"
            aria-label={t("Start settings")}
            title={t("Start settings")}
            onClick={() => setSettingsOpen(true)}
          >
            <SettingsIcon className="size-5" aria-hidden />
          </Button>
        </div>
        {/* How far the lane has got: everybody dealt with out of everybody due. */}
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
          <div className="h-1.5 min-w-24 flex-1 overflow-hidden rounded-full bg-muted" aria-hidden>
            <div
              className="h-full rounded-full bg-emerald-500 transition-[width]"
              style={{ width: `${total > 0 ? (dealtWith / total) * 100 : 0}%` }}
            />
          </div>
          <span className="tabular-nums">
            {t("{started} started · {dns} absent · {total} in all", { started: counts.started, dns: counts.dns, total })}
          </span>
        </div>
        <div className="flex items-center gap-2">
          <div className="relative min-w-0 flex-1">
            <SearchIcon
              className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
              aria-hidden
            />
            <Input
              type="search"
              value={search}
              onChange={(e) => setSearch(e.currentTarget.value)}
              placeholder={t("Name, card, bib or club")}
              aria-label={t("Name, card, bib or club")}
              className="h-10 pl-9"
            />
          </div>
          <StrayCards stageId={stageId} zero={zero} midnight={midnight} heldCards={heldCards} />
          <div role="tablist" aria-label={t("View")} className="flex shrink-0 rounded-md border p-0.5">
            {(
              [
                ["now", t("Being called")],
                ["list", t("List")],
              ] as const
            ).map(([value, label]) => (
              <button
                key={value}
                type="button"
                role="tab"
                aria-selected={view === value && !needle}
                onClick={() => {
                  setSearch("");
                  setView(value);
                }}
                className={cn(
                  "h-9 cursor-pointer rounded px-3 text-sm font-medium transition-colors",
                  view === value && !needle ? "bg-primary text-primary-foreground" : "text-muted-foreground hover:text-foreground",
                )}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      </div>

      <Dialog open={settingsOpen} onOpenChange={setSettingsOpen}>
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>{t("Start settings")}</DialogTitle>
          </DialogHeader>
          {/* Which round, only when there is a choice. */}
          {ordered.length > 1 ? (
            <Field label={t("Stage")}>
              <Select value={stageId} onValueChange={setChosen}>
                <SelectTrigger className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {ordered.map((s) => (
                    <SelectItem key={s.id} value={String(s.id)}>
                      {s.name || t("Stage")}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </Field>
          ) : null}
          <Field label={t("Call up")}>
            <Select value={String(lead)} onValueChange={(v) => setLead(Number(v))}>
              <SelectTrigger className="w-full">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {[0, 1, 2, 3, 4, 5, 6, 10].map((n) => (
                  <SelectItem key={n} value={String(n)}>
                    {n === 0 ? t("At the start time") : t("{n} min before", { n })}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </Field>
          <div className="grid gap-1">
            <div className="flex items-center gap-2">
              <label htmlFor="start-auto-dns" className="cursor-pointer text-sm font-medium">
                {t("Mark DNS when the minute has passed")}
              </label>
              <Switch
                id="start-auto-dns"
                className="ml-auto"
                checked={autoDns}
                onCheckedChange={setAutoDns}
                disabled={!can.record}
              />
            </div>
            <p className="text-xs text-muted-foreground">
              {t("On this device, once the minute they are called up at has passed. A card read afterwards still starts them.")}
            </p>
          </div>
          {full.demo && can.manage && stage ? (
            <div className="grid gap-2 border-t pt-4">
              <h3 className="flex items-center gap-1.5 text-sm font-medium text-demo">
                <AstroidIcon className="size-4" aria-hidden />
                {t("Demo")}
              </h3>
              <div className="flex items-center gap-2">
                <span className="text-sm">
                  {t("Set the round going now, with the next runner being called now")}
                </span>
                <SetToNowButton
                  stage={stage}
                  lead={lead}
                  className="ml-auto"
                  onDone={async () => {
                    setError(null);
                    await stages.reload();
                    setSettingsOpen(false);
                    setSearch("");
                    setView("now");
                  }}
                  onError={setError}
                />
              </div>
            </div>
          ) : null}
        </DialogContent>
      </Dialog>

      {/* Whose lane this device is. Asked by itself the first time a round with lanes is
          opened here, and behind the lane's name afterwards. */}
      <Dialog open={laneOpen || mustChoose} onOpenChange={(open) => !open && (setLaneOpen(false), mustChoose && chooseLane(""))}>
        <DialogContent className="sm:max-w-sm">
          <DialogHeader>
            <DialogTitle>{t("Which lane is this device?")}</DialogTitle>
            <DialogDescription>
              {t("It lists, counts and calls only its own lane's runners. Remembered on this device for this round.")}
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            {[{ id: "", name: t("Every lane"), category_ids: undefined as string[] | undefined }, ...lanes].map((l) => {
              const on = (lane?.id ?? "") === String(l.id ?? "") && remembered !== null;
              const n = l.category_ids
                ? l.category_ids.reduce((sum, id) => sum + (runnersIn.get(id) ?? 0), 0)
                : everyone.length;
              return (
                <button
                  key={String(l.id)}
                  type="button"
                  aria-pressed={on}
                  onClick={() => {
                    chooseLane(String(l.id ?? ""));
                    setLaneOpen(false);
                  }}
                  className={cn(
                    "flex min-h-14 cursor-pointer items-center gap-3 rounded-lg border px-4 text-left transition-colors",
                    on ? "border-primary bg-primary/10" : "hover:bg-muted",
                  )}
                >
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium">{l.name}</span>
                    {l.category_ids ? (
                      <span className="block truncate text-xs text-muted-foreground">
                        {l.category_ids.map((id) => categories.items.find((c) => c.id === id)?.name ?? "").filter(Boolean).join(", ")}
                      </span>
                    ) : null}
                  </span>
                  <span className="shrink-0 text-sm text-muted-foreground tabular-nums">{n}</span>
                  {on ? <CheckIcon className="size-5 shrink-0 text-primary" aria-hidden /> : null}
                </button>
              );
            })}
          </div>
          {can.record ? (
            <Button
              variant="outline"
              onClick={() => {
                setLaneOpen(false);
                setLanesEditing(true);
              }}
            >
              {lanes.length > 0 ? t("Arrange the lanes…") : t("Set up lanes…")}
            </Button>
          ) : null}
        </DialogContent>
      </Dialog>
      {lanesEditing ? (
        <StartLanesDialog
          stageId={stageId}
          lanes={lanes}
          classes={roundClasses}
          runners={runnersIn}
          close={() => setLanesEditing(false)}
          onSaved={async () => {
            await laneDocs.reload();
            setLaneOpen(true);
          }}
        />
      ) : null}

      <RequestError error={error} />

      {loading ? (
        <p className="text-sm text-muted-foreground">{t("Loading…")}</p>
      ) : everyone.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t("Nobody is drawn into this stage yet. Draw the start list first.")}
        </p>
      ) : total === 0 ? (
        <p className="text-sm text-muted-foreground">{t("Nobody starts in this lane.")}</p>
      ) : needle ? (
        // **Somebody walked up**: found by name, card, bib or club across the whole lane,
        // each with their start time, and one tap from everything the start can do for them.
        <section className="grid gap-2">
          <h2 className="text-sm font-medium text-muted-foreground">
            {t("{n} found", { n: found.length })}
          </h2>
          <ul className="divide-y rounded-lg border">{found.slice(0, 60).map((due) => line(due, true))}</ul>
        </section>
      ) : view === "now" ? (
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-3">
          {/* Called already, and nothing said of them: the start's loose ends, first. */}
          {missed.length > 0 ? (
            <details className="group rounded-lg border border-amber-500/50 bg-amber-500/10">
              <summary className="flex min-h-12 cursor-pointer list-none items-center gap-2 px-3 text-sm font-medium text-amber-800 dark:text-amber-300 [&::-webkit-details-marker]:hidden">
                <ChevronDownIcon className="size-4 shrink-0 transition-transform group-open:rotate-180" aria-hidden />
                <span className="flex-1">{t("{n} missed their minute", { n: missed.length })}</span>
              </summary>
              <ul className="grid gap-2 px-2 pb-2 lg:grid-cols-2">{missed.map(card)}</ul>
              {can.record ? (
                <div className="px-2 pb-2">
                  <Button variant="outline" className="w-full" onClick={() => void allMissedDidNotStart()}>
                    {t("None of them started")}
                  </Button>
                </div>
              ) : null}
            </details>
          ) : null}

          {drawn.length > 0 ? (
            <section className="grid gap-2">
              <h2 className="flex items-baseline gap-2">
                <span className="font-mono text-xl font-bold tabular-nums">
                  {firstMinute !== undefined && lastMinute !== undefined ? clock(Math.min(Math.max(calling, firstMinute), lastMinute)) : ""}
                </span>
                <span className="rounded bg-primary px-1.5 py-0.5 text-xs font-medium text-primary-foreground">
                  {t("Calling now")}
                </span>
              </h2>
              {otherDay || now < 0 ? (
                <p className="rounded-lg border border-dashed p-4 text-sm text-muted-foreground">
                  {t("Nobody is called today: the round is on another day. The list shows everybody.")}
                </p>
              ) : firstMinute !== undefined && calling < firstMinute ? (
                <p className="rounded-lg border border-dashed p-4 text-sm text-muted-foreground">
                  {t("Nobody yet. The first start in this lane is at {time}.", { time: clock(firstMinute) })}
                </p>
              ) : lastMinute !== undefined && calling > lastMinute ? (
                <p className="rounded-lg border border-dashed p-4 text-sm text-muted-foreground">
                  {t("Everybody in this lane has been called.")}
                </p>
              ) : current.length === 0 ? (
                <p className="rounded-lg border border-dashed p-4 text-sm text-muted-foreground">
                  {t("Nobody starts in this minute.")}
                </p>
              ) : (
                <ul className="grid gap-2 lg:grid-cols-2">{current.map(card)}</ul>
              )}
            </section>
          ) : null}

          {/* Who to look for next: to read, not to press. */}
          {!otherDay && now >= 0
            ? coming.map(([minute, list]) => (
                <section key={minute} className="grid gap-1 opacity-70">
                  <h2 className="flex items-baseline gap-2 text-sm text-muted-foreground">
                    <span className="font-mono font-semibold tabular-nums">{clock(minute)}</span>
                    <span>{t("Next")}</span>
                  </h2>
                  <ul className="divide-y rounded-lg border">{list.map((due) => line(due))}</ul>
                </section>
              ))
            : null}

          {/* Called by no clock: whoever of them has not gone yet. */}
          {free.length > 0 ? (
            <details className="group grid gap-2" open={drawn.length === 0}>
              <summary className="flex min-h-10 cursor-pointer list-none items-center gap-2 text-sm font-medium [&::-webkit-details-marker]:hidden">
                <ChevronDownIcon className="size-4 shrink-0 transition-transform group-open:rotate-180" aria-hidden />
                {t("Free start")}
                <span className="text-muted-foreground tabular-nums">
                  {t("{n} still to go", { n: freeWaiting.length })}
                </span>
              </summary>
              <ul className="mt-2 grid gap-2 lg:grid-cols-2">{freeWaiting.map(card)}</ul>
            </details>
          ) : null}
        </div>
      ) : (
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-3">
          {minutes.map(([minute, list]) => {
            const past = minute < calling;
            const called = minute === firstCalled;
            const open = list.filter((d) => !statusOf(d)).length;
            // An empty minute is a line, so a gap reads as a gap and takes no room.
            if (list.length === 0 && !called) {
              return (
                <div key={minute} className="flex items-center gap-2 px-3 text-xs text-muted-foreground/70">
                  <span className="font-mono tabular-nums">{clock(minute)}</span>
                  <span className="h-px flex-1 bg-border" aria-hidden />
                </div>
              );
            }
            return (
              <section
                key={minute}
                ref={called ? callingRef : undefined}
                className={cn(
                  // Clear of the bar and the sticky header under it.
                  "scroll-mt-52 rounded-lg border",
                  called && "border-primary ring-2 ring-primary/30",
                  past && open === 0 && "opacity-60",
                )}
              >
                <header
                  className={cn(
                    "flex flex-wrap items-center gap-2 px-3 py-1.5 text-sm",
                    list.length > 0 && "border-b",
                    called ? "bg-primary/10" : "bg-muted/40",
                  )}
                >
                  <span className="font-mono font-semibold tabular-nums">{clock(minute)}</span>
                  {called ? (
                    <span className="rounded bg-primary px-1.5 py-0.5 text-xs text-primary-foreground">
                      {t("Calling now")}
                    </span>
                  ) : null}
                  <span className="ml-auto text-xs text-muted-foreground tabular-nums">
                    {list.length === 0 ? t("Nobody starts") : `${list.length - open}/${list.length}`}
                  </span>
                  {past && open > 0 && can.record ? (
                    <Button size="sm" variant="outline" className="h-8" onClick={() => void restDidNotStart(minute, list)}>
                      {t("Rest did not start")}
                    </Button>
                  ) : null}
                </header>
                <ul className="divide-y">{list.map((due) => line(due))}</ul>
              </section>
            );
          })}
          {free.length > 0 ? (
            <section className="rounded-lg border">
              <header className="border-b bg-muted/40 px-3 py-1.5 text-sm font-medium">{t("Free start")}</header>
              <ul className="divide-y">{free.map((due) => line(due))}</ul>
            </section>
          ) : null}
        </div>
      )}

      {openedDue ? (
        <RunnerSheet
          due={openedDue}
          check={checkOf(String(openedDue.competitor.id))}
          canWrite={can.record}
          actions={actions}
          zero={zero}
          lane={lanes.find((l) => (l.category_ids ?? []).includes(openedDue.classId))?.name}
          close={() => setOpened(null)}
        />
      ) : null}

      {editing ? (
        <EditAtTheStart
          due={editing}
          close={() => setEditing(null)}
          onSaved={async (card) => {
            const competitor = editing.competitor;
            const oldCard = String(competitor.si_card ?? "");
            // One card, one runner in a round: the finish matches a read by its number, so a
            // card on two entries files the read under whichever it finds first. Whoever else
            // in this round holds it loses it, or nothing is saved.
            const holders =
              card && card !== oldCard
                ? everyone
                    .map((d) => d.competitor)
                    .filter(
                      (c) => c.id !== competitor.id && String(c.si_card ?? "").trim() === card,
                    )
                : [];
            // Ticked off with this very card at the reader: that was whoever held it — the
            // runner being given it now — so their tick goes with the card.
            const misTicked = holders.filter((c) => tickedByCard(checkOf(String(c.id)), card));
            if (holders.length > 0) {
              const names = holders.map((c) => String(c.name ?? c.id)).join(", ");
              const clear = await confirm({
                title: t("Card {card} is already entered", { card }),
                description:
                  misTicked.length > 0
                    ? t(
                        "{names} holds this card in this round, and was ticked off as started with it. Clear it from their entry and undo that tick, or cancel and change nothing.",
                        { names },
                      )
                    : t(
                        "{names} holds this card in this round. Clear it from their entry, or cancel and change nothing.",
                        { names },
                      ),
                confirmLabel:
                  misTicked.length > 0 ? t("Clear their card and tick") : t("Clear their card"),
                destructive: true,
              });
              if (!clear) return;
            }
            const save = async () => {
              for (const holder of holders) {
                await api.update("competitors", String(holder.id), { ...holder, si_card: "" });
              }
              for (const holder of misTicked) {
                const due = everyone.find((d) => d.competitor.id === holder.id);
                if (due) await write(due, null);
              }
              // A new card is the entry's card from now on — the finish reads it against this
              // runner — and the start's document keeps what it was, for the record.
              if (card !== oldCard) {
                await api.update("competitors", String(competitor.id), {
                  ...competitor,
                  si_card: card,
                });
                await competitors.reload();
              }
              const before = checkOf(String(competitor.id));
              await write(
                editing,
                before?.status ? undefined : "started",
                card !== oldCard ? { new_card: card, old_card: oldCard } : {},
              );
            };
            if (holders.length > 0) {
              await api.operation(t("Moved a card to another runner at the start"), save, "start_check.change_card");
            } else {
              await api.command("start_check.change_card", save);
            }
            setEditing(null);
          }}
        />
      ) : null}

      {late ? (
        <LateStart
          due={late}
          check={checkOf(String(late.competitor.id))}
          zero={zero}
          now={secondsIntoRound(midnight)}
          close={() => setLate(null)}
          onSaved={async (minute, comment) => {
            await write(late, "late", {
              start_minute: minute ?? undefined,
              comment,
            });
            setLate(null);
          }}
        />
      ) : null}

      {moving ? (
        <LateStart
          mode="move"
          due={moving}
          check={checkOf(String(moving.competitor.id))}
          zero={zero}
          now={secondsIntoRound(midnight)}
          close={() => setMoving(null)}
          onSaved={async (minute, comment) => {
            // Their tick stays as it is: somebody not yet started waits for the new minute,
            // and the reader calls them by it (`startDesk`); somebody already off is timed from it.
            await write(moving, undefined, { start_minute: minute ?? undefined, comment });
            setMoving(null);
          }}
        />
      ) : null}

      {commenting ? (
        <CommentAtTheStart
          due={commenting}
          check={checkOf(String(commenting.competitor.id))}
          close={() => setCommenting(null)}
          onSaved={async (comment) => {
            await write(commenting, undefined, { comment });
            setCommenting(null);
          }}
        />
      ) : null}
    </div>
  );
}

/** What a row may do, the same object for every row and every render. */
interface RunnerActions {
  set: (due: Due, status: Status | null) => void;
  edit: (due: Due) => void;
  comment: (due: Due) => void;
  late: (due: Due) => void;
  move: (due: Due) => void;
  /** Everything about one runner, and everything the start can do for them. */
  open: (due: Due) => void;
}

/** A status as the start says it. */
function useStatusWord() {
  const { t } = useFormatHost();
  return (status: string) =>
    status === "dns" ? t("Did not start") : status === "late" ? t("Late start") : status === "started" ? t("Started") : "";
}

const STATUS_TONE: Record<string, string> = {
  started: "border-emerald-500/40 bg-emerald-500/10",
  late: "border-orange-500/40 bg-orange-500/10",
  dns: "border-destructive/40 bg-destructive/10",
};

/**
 * **One runner being called**, as large as a thumb: the name and the card are what is checked
 * against the person standing there, and pressing them says they went. Absent is its own,
 * smaller press; everything rarer is behind the dots. Once something is said, the card says
 * it and offers to take it back. Memoised: a row only changes when its runner does.
 */
const RunnerCard = memo(function RunnerCard({
  due,
  check,
  canWrite,
  actions,
  zero,
}: {
  due: Due;
  check: Check | undefined;
  canWrite: boolean;
  actions: RunnerActions;
  /** The stage's zero time, for showing a late runner's new start as a clock time. */
  zero: number;
}) {
  const { t } = useFormatHost();
  const word = useStatusWord();
  const status = check?.status || "";
  const c = due.competitor;
  const who = (
    <>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-lg leading-tight font-semibold">{c.name || t("(no name)")}</span>
        <span className="flex flex-wrap gap-x-2 text-sm text-muted-foreground">
          <span className="font-medium text-foreground/80">{due.className}</span>
          {c.club ? <span className="truncate">{c.club}</span> : null}
          {c.bib ? <span>#{String(c.bib)}</span> : null}
        </span>
        {typeof check?.start_minute === "number" ? (
          <span className="block text-sm font-medium text-orange-700 tabular-nums dark:text-orange-400">
            {t("new start {time}", { time: timeOfDay(zero + check.start_minute * 60).slice(0, 5) })}
          </span>
        ) : null}
        {check?.comment ? (
          <span className="mt-0.5 flex items-start gap-1 text-sm text-foreground/80">
            <MessageSquareIcon className="mt-0.5 size-3.5 shrink-0 text-muted-foreground" aria-hidden />
            <span className="break-words">{check.comment}</span>
          </span>
        ) : null}
      </span>
      <span className="shrink-0 text-right">
        <span className="flex items-center justify-end gap-1 font-mono text-lg leading-tight font-semibold tabular-nums">
          <CreditCardIcon className="size-4 text-muted-foreground" aria-hidden />
          {String(c.si_card ?? "") || "—"}
        </span>
        {check?.new_card ? (
          <span className="block font-mono text-xs text-muted-foreground line-through">{check.old_card}</span>
        ) : null}
        {status ? (
          <span className="block text-sm font-medium">
            {word(status)}
            {check?.at ? <span className="ml-1 font-normal text-muted-foreground tabular-nums">{tickedAt(check.at)}</span> : null}
          </span>
        ) : null}
      </span>
    </>
  );
  return (
    <li className={cn("flex items-stretch overflow-hidden rounded-lg border bg-card", STATUS_TONE[status])}>
      {canWrite && !status ? (
        <button
          type="button"
          onClick={() => actions.set(due, "started")}
          aria-label={t("{name}: started", { name: String(c.name ?? "") })}
          className="flex min-h-16 min-w-0 flex-1 cursor-pointer items-center gap-3 px-3 py-2 text-left transition-colors hover:bg-emerald-500/10 active:bg-emerald-500/20"
        >
          <span className="grid size-9 shrink-0 place-items-center rounded-full border-2 border-emerald-600 text-emerald-600">
            <CheckIcon className="size-5" aria-hidden />
          </span>
          {who}
        </button>
      ) : (
        <div className="flex min-h-16 min-w-0 flex-1 items-center gap-3 px-3 py-2">{who}</div>
      )}
      {canWrite ? (
        <div className="flex shrink-0 flex-col border-l">
          {status ? (
            <button
              type="button"
              onClick={() => actions.set(due, null)}
              aria-label={t("Take it back")}
              title={t("Take it back")}
              className="grid min-w-12 flex-1 cursor-pointer place-items-center text-muted-foreground hover:bg-muted"
            >
              <RotateCcwIcon className="size-4" aria-hidden />
            </button>
          ) : (
            <button
              type="button"
              onClick={() => actions.set(due, "dns")}
              aria-label={t("{name}: did not start", { name: String(c.name ?? "") })}
              title={t("Did not start")}
              className="grid min-w-12 flex-1 cursor-pointer place-items-center text-destructive hover:bg-destructive/10"
            >
              <XIcon className="size-5" aria-hidden />
            </button>
          )}
          <button
            type="button"
            onClick={() => actions.open(due)}
            aria-label={t("More")}
            className="grid min-w-12 flex-1 cursor-pointer place-items-center border-t text-muted-foreground hover:bg-muted"
          >
            <MoreHorizontalIcon className="size-4" aria-hidden />
          </button>
        </div>
      ) : null}
    </li>
  );
});

/**
 * One runner on one line — the whole list, a search, who comes next. The line says who and
 * how they stand; pressing it opens their sheet.
 */
const RunnerLine = memo(function RunnerLine({
  due,
  check,
  actions,
  time,
}: {
  due: Due;
  check: Check | undefined;
  actions: RunnerActions;
  /** Their start as a clock time, where the list around them does not already say it. */
  time?: string;
}) {
  const { t } = useFormatHost();
  const word = useStatusWord();
  const status = check?.status || "";
  const c = due.competitor;
  return (
    <li>
      <button
        type="button"
        onClick={() => actions.open(due)}
        className={cn(
          "flex min-h-11 w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left hover:bg-muted/60",
          status === "started" && "bg-emerald-500/10",
          status === "late" && "bg-orange-500/10",
          status === "dns" && "bg-destructive/10",
        )}
      >
        {time ? <span className="shrink-0 font-mono text-sm font-semibold tabular-nums">{time}</span> : null}
        <span className="min-w-0 flex-1">
          <span className="block truncate font-medium">{c.name || t("(no name)")}</span>
          <span className="block truncate text-xs text-muted-foreground">
            {due.className}
            {c.club ? ` · ${c.club}` : ""}
            {status ? ` · ${word(status)}` : ""}
          </span>
        </span>
        <span className="shrink-0 font-mono text-sm tabular-nums">{String(c.si_card ?? "") || "—"}</span>
        {status === "started" || status === "late" ? (
          <CheckIcon className="size-4 shrink-0 text-emerald-600" aria-hidden />
        ) : status === "dns" ? (
          <XIcon className="size-4 shrink-0 text-destructive" aria-hidden />
        ) : (
          <span className="size-4 shrink-0" aria-hidden />
        )}
      </button>
    </li>
  );
});

/**
 * **Everything about one runner, and everything the start can do for them**, as plain
 * buttons: what was hidden behind a row's menu, and what somebody walking up late needs.
 */
function RunnerSheet({
  due,
  check,
  canWrite,
  actions,
  zero,
  lane,
  close,
}: {
  due: Due;
  check: Check | undefined;
  canWrite: boolean;
  actions: RunnerActions;
  zero: number;
  /** The lane their class is in, when the round has lanes. */
  lane?: string;
  close: () => void;
}) {
  const { t } = useFormatHost();
  const word = useStatusWord();
  const status = check?.status || "";
  const c = due.competitor;
  const minute = typeof check?.start_minute === "number" ? check.start_minute : due.minute;
  const then = (act: () => void) => () => {
    close();
    act();
  };
  const row = "h-12 justify-start gap-3 text-base";
  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogContent className="sm:max-w-sm">
        <DialogHeader>
          <DialogTitle>{c.name || t("(no name)")}</DialogTitle>
          <DialogDescription>
            {[due.className, c.club, c.bib ? `#${String(c.bib)}` : "", lane].filter(Boolean).join(" · ")}
          </DialogDescription>
        </DialogHeader>
        <dl className="grid grid-cols-2 gap-2 text-sm">
          <div className="rounded-md border p-2">
            <dt className="text-xs text-muted-foreground">{t("Start time")}</dt>
            <dd className="font-mono text-lg font-semibold tabular-nums">
              {typeof minute === "number" ? timeOfDay(zero + minute * 60).slice(0, 5) : t("Free start")}
            </dd>
          </div>
          <div className="rounded-md border p-2">
            <dt className="text-xs text-muted-foreground">{t("Card")}</dt>
            <dd className="font-mono text-lg font-semibold tabular-nums">{String(c.si_card ?? "") || "—"}</dd>
          </div>
        </dl>
        {status ? (
          <p className={cn("rounded-md border px-3 py-2 text-sm font-medium", STATUS_TONE[status])}>
            {word(status)}
            {check?.at ? <span className="ml-1 font-normal text-muted-foreground tabular-nums">{tickedAt(check.at)}</span> : null}
          </p>
        ) : null}
        {check?.comment ? <p className="text-sm break-words text-foreground/80">{check.comment}</p> : null}
        {canWrite ? (
          <div className="grid gap-2">
            {status !== "started" && status !== "late" ? (
              <Button className={cn(row, "bg-emerald-600 text-white hover:bg-emerald-700")} onClick={then(() => actions.set(due, "started"))}>
                <CheckIcon className="size-5" aria-hidden />
                {t("Started")}
              </Button>
            ) : null}
            {status === "dns" ? (
              <Button variant="outline" className={cn(row, "border-orange-500/50 text-orange-700 dark:text-orange-400")} onClick={then(() => actions.late(due))}>
                <ClockIcon className="size-5" aria-hidden />
                {t("Late start")}
              </Button>
            ) : null}
            {!status ? (
              <Button variant="outline" className={cn(row, "text-destructive")} onClick={then(() => actions.set(due, "dns"))}>
                <XIcon className="size-5" aria-hidden />
                {t("Did not start")}
              </Button>
            ) : null}
            <Button variant="outline" className={row} onClick={then(() => actions.move(due))}>
              <ClockIcon className="size-5" aria-hidden />
              {t("New start time…")}
            </Button>
            <Button variant="outline" className={row} onClick={then(() => actions.edit(due))}>
              <CreditCardIcon className="size-5" aria-hidden />
              {t("Change card")}
            </Button>
            <Button variant="outline" className={row} onClick={then(() => actions.comment(due))}>
              <MessageSquareIcon className="size-5" aria-hidden />
              {check?.comment ? t("Edit the comment") : t("Add a comment")}
            </Button>
            {status ? (
              <Button variant="ghost" className={row} onClick={then(() => actions.set(due, null))}>
                <RotateCcwIcon className="size-5" aria-hidden />
                {t("Clear the tick")}
              </Button>
            ) : null}
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

/** The card in the runner's hand when it is not the one on the entry. */
function EditAtTheStart({
  due,
  close,
  onSaved,
}: {
  due: Due;
  close: () => void;
  onSaved: (card: string) => Promise<void>;
}) {
  const { t } = useFormatHost();
  const [card, setCard] = useState(String(due.competitor.si_card ?? ""));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await onSaved(card.trim());
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{String(due.competitor.name ?? "")}</DialogTitle>
          <DialogDescription>
            {t(
              "A different card is the entry's card from now on, so the finish reads it against this runner. Saving ticks them off as started if they are not ticked yet.",
            )}
          </DialogDescription>
        </DialogHeader>
        {/* A form, so Enter on a keyboard — or the phone keyboard's own key — saves: the card
            is typed with one hand at the start, and reaching for a button is the second hand. */}
        <form
          className="grid gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (!busy) void save();
          }}
        >
          <div className="grid gap-1.5">
            <Label htmlFor="start-card">{t("SI card")}</Label>
            <Input
              id="start-card"
              inputMode="numeric"
              enterKeyHint="done"
              autoFocus
              value={card}
              onChange={(e) => setCard(e.currentTarget.value)}
            />
          </div>
          <RequestError error={error} />
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" disabled={busy} onClick={close}>
              {t("Cancel")}
            </Button>
            <Button type="submit" disabled={busy}>
              {t("Save")}
            </Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/**
 * A note about one runner at the start — "borrowed card from his club", "came without a
 * compass" — written or changed without touching their tick. Emptied, it is removed.
 */
function CommentAtTheStart({
  due,
  check,
  close,
  onSaved,
}: {
  due: Due;
  check: Check | undefined;
  close: () => void;
  onSaved: (comment: string) => Promise<void>;
}) {
  const { t } = useFormatHost();
  const [comment, setComment] = useState(check?.comment ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await onSaved(comment.trim());
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{String(due.competitor.name ?? "")}</DialogTitle>
          <DialogDescription>
            {t(
              "A note for this stage's start. It does not change whether they started.",
            )}
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-1.5">
          <Label htmlFor="start-comment">{t("Comment")}</Label>
          <textarea
            id="start-comment"
            rows={3}
            autoFocus
            value={comment}
            onChange={(e) => setComment(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void save();
            }}
            className="w-full rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
          />
        </div>
        <RequestError error={error} />
        <div className="flex justify-end gap-2">
          <Button variant="ghost" disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button disabled={busy} onClick={() => void save()}>
            {t("Save")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}

/**
 * Somebody marked as not starting who turns up after all: a late start, and — if the start
 * sends them off at a new time — that time, and a note.
 *
 * The time is this stage's alone, on the start's own record, and is what their run is timed
 * from where the card has no start punch. Both are optional: pressing the button with
 * neither is a plain late start.
 */
function LateStart({
  mode = "late",
  due,
  check,
  zero,
  now,
  close,
  onSaved,
}: {
  /**
   * `late`: somebody marked absent who turned up — the time is optional. `move`: a new start
   * time for anybody, from the row's menu — the time is the point, and taking it away is the
   * other answer.
   */
  mode?: "late" | "move";
  due: Due;
  check: Check | undefined;
  zero: number;
  now: number;
  close: () => void;
  onSaved: (minute: number | null, comment: string) => Promise<void>;
}) {
  const { t } = useFormatHost();
  // The next whole minute from now: the earliest a runner standing here can be sent off.
  const suggested = Math.max(0, Math.ceil((now - zero) / 60), mode === "move" ? (due.drawnMinute ?? 0) : 0);
  const held = check?.start_minute;
  const [moving, setMoving] = useState(mode === "move" || typeof held === "number");
  // **The minute since zero time, not a clock time**: what the start list and the box count
  // in, so "34" is typed where "11:34" had to be worked out. A clock time typed with its colon
  // still reads.
  const [time, setTime] = useState(String(typeof held === "number" ? held : suggested));
  const [comment, setComment] = useState(check?.comment ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const minute = (() => {
    const typed = time.trim();
    if (/^\d+$/.test(typed)) return Number(typed);
    const at = clockSeconds(typed);
    return at === null ? null : Math.round((at - zero) / 60);
  })();
  const valid = !moving || (minute !== null && minute >= 0);
  const drawnAt = due.drawnMinute;

  const save = async () => {
    if (!valid) return;
    setBusy(true);
    setError(null);
    try {
      await onSaved(moving ? minute : null, comment.trim());
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            {mode === "move"
              ? t("{name}: new start time", { name: String(due.competitor.name ?? "") })
              : t("{name}: late start", {
                  name: String(due.competitor.name ?? ""),
                })}
          </DialogTitle>
          <DialogDescription>
            {drawnAt === null
              ? due.minute === null
                ? t("Free start.")
                : null
              : t("Drawn for {time}.", {
                  time: timeOfDay(zero + drawnAt * 60).slice(0, 5),
                })}
          </DialogDescription>
        </DialogHeader>

        <div className="grid gap-2 rounded-md border p-3">
          {mode === "late" ? (
            <label className="flex items-center gap-2 text-sm font-medium">
              <input
                type="checkbox"
                className="size-4 accent-primary"
                checked={moving}
                onChange={(e) => setMoving(e.currentTarget.checked)}
              />
              {t("Give a new start time")}
            </label>
          ) : (
            <Label>{t("New start time")}</Label>
          )}
          {moving ? (
            <div className="flex flex-wrap items-center gap-2">
              <Input
                aria-label={t("New start time")}
                inputMode="numeric"
                enterKeyHint="done"
                autoFocus
                className="w-24 font-mono tabular-nums"
                value={time}
                onChange={(e) => setTime(e.currentTarget.value)}
                // Enter saves, as in the card dialog — the comment below is optional.
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !busy) {
                    e.preventDefault();
                    void save();
                  }
                }}
              />
              {minute !== null && minute >= 0 ? (
                <span className="text-sm text-muted-foreground tabular-nums">
                  {t("minute, at {time}", { time: timeOfDay(zero + minute * 60).slice(0, 5) })}
                </span>
              ) : (
                <span className="text-sm text-destructive">
                  {t("A minute since zero time, like {example}", { example: suggested })}
                </span>
              )}
            </div>
          ) : (
            <p className="text-xs text-muted-foreground">
              {t(
                "Without one, their run is timed from their card's start punch, or the drawn time.",
              )}
            </p>
          )}
        </div>

        <div className="grid gap-1.5">
          <Label htmlFor="late-comment">{t("Comment")}</Label>
          <textarea
            id="late-comment"
            rows={2}
            value={comment}
            onChange={(e) => setComment(e.currentTarget.value)}
            className="w-full rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 dark:bg-input/30"
          />
        </div>

        <RequestError error={error} />
        <div className="flex justify-end gap-2">
          {mode === "move" && typeof held === "number" ? (
            <Button
              variant="outline"
              className="mr-auto"
              disabled={busy}
              onClick={() => {
                setBusy(true);
                void onSaved(null, comment.trim()).catch(setError).finally(() => setBusy(false));
              }}
            >
              {t("Back to the drawn time")}
            </Button>
          ) : null}
          <Button variant="ghost" disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            disabled={busy || !valid}
            className={mode === "late" ? "bg-orange-600 text-white hover:bg-orange-700" : undefined}
            onClick={() => void save()}
          >
            {mode === "move" ? t("Save") : t("Late start")}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
