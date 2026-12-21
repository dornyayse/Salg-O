import { Fragment, useCallback, useEffect, useRef, useState } from "react";

import { useNavigate, useSearch } from "@tanstack/react-router";

import { RefreshControls } from "@/components/RefreshControls";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { useOnRefresh } from "@/lib/autoRefresh";
import { useTimeFormat } from "@/lib/timeFormat";

import { runnerMatches } from "@/lib/runnerLink";
import { useLatest } from "@/lib/useLatest";
import { isSynced } from "@/api/eventSync";
import { cn } from "@/lib/utils";

import { ClassChips } from "./ClassChips";
import { useFormatHost } from "./context";
import { asDuration } from "./duration";
import { statusWord } from "./statusWord";
import { SplitTimes } from "./SplitTimes";
import { isTeamRace, type PublicTeam } from "./teamRows";
import { TeamTable } from "./TeamTable";

/**
 * One published stage, as the strip of buttons names it.
 *
 * The label is a function so it is translated when it is drawn rather than when the format
 * is defined — the reader can change language without the module being rebuilt.
 */
export interface PublicStage {
  id: string;
  label: (t: (message: string) => string) => string;
  /** The stage `public_view` is asked for, where it is not `id` — two tabs of one board. */
  stage?: string;
  /**
   * The board laid out one way for good, where the tab says which: a race run once offers its
   * results and its split times as two tabs rather than one tab with two chips under it.
   */
  layout?: "results" | "splits";
}

/** How long an answer just received stands in for asking again, as a board is drawn. */
const JUST_ASKED_MS = 1_500;
/** The last table asked for, per race and question, for every board on the page. */
const tables = new Map<string, { answer: Promise<{ view: PublicView } | { failed: string }>; at: number; flying: boolean }>();

/** One row of the board, as every format's `public_view` returns it. */
export interface PublicRowData {
  /** Opaque, and only so one runner's own result can be linked to. */
  competitor_id?: string;
  class_id?: string;
  place?: number | null;
  name?: string;
  club?: string;
  status?: string;
  time_seconds?: number | null;
  diff_seconds?: number | null;
  /** Where each round's time is a percentage of its winner's and those are added up. */
  percent?: number | null;
  diff_percent?: number | null;
  /** Seconds past midnight, on a start list. */
  start_time?: number | null;
  /** On a start list, for a signed-in organiser's printout only — never published. */
  bib?: string | null;
  si_card?: string | null;
  hire_card?: boolean;
  /** A place on a start list held for nobody yet: no name, and the sheet says so. */
  vacant?: boolean;
  /** In a class that starts when its runners are ready: no time, and the sheet says so. */
  free_start?: boolean;
  /**
   * What this row's wrong controls cost, in seconds.
   *
   * Null on a round that does not charge for them — a mikrosprint's qualification, where a
   * wrong control ends the run instead — which is what keeps the column off a sheet that
   * could only ever print zeroes into it.
   */
  penalty_seconds?: number | null;
  /** Which heat, leg or final this row was run in, when the format has them. */
  heat?: string | null;
  splits?: PublicSplit[];
}

export interface PublicSplit {
  control?: string;
  /**
   * The control's place in the course — 1, 2, 3 — or **null** for a punch that answered
   * nothing owed: a neighbouring control taken by mistake, or a second visit to one
   * already counted.
   *
   * Absent rather than null on the formats whose splits are legs or days instead of
   * controls, which is why the extras below are found with `=== null` and not `== null`:
   * a relay leg has no course order and must not be mistaken for a wrong punch.
   */
  order?: number | null;
  /**
   * The run-in: the last control to the line.
   *
   * A leg like any other and numbered one past the course, so it ranks and sorts with the
   * rest — this only marks it, so a sheet can call it what it is instead of showing
   * `FINISH` where a control code goes.
   */
  finish?: boolean;
  /** A relay or stage race names the leg rather than a control. */
  stage_name?: string;
  /**
   * Where this *part* placed the runner, when the part is a race of its own.
   *
   * A mikrosprint's overall is made of two rounds that were each placed, and a printed
   * overall is read as "how did they do in each half" — which a time alone only half
   * answers. Absent on a leg of a course, which is not a race and has no places to give;
   * the split table works its own out from the field it is holding.
   */
  place?: number | null;
  leg?: number | null;
  runner?: string | null;
  seconds?: number | null;
  split_seconds?: number | null;
  /** A round of a series run in another class than this row's: no time here, and its name. */
  class_name?: string;
}

interface PublicView {
  stage?: string;
  /**
   * A large board comes a class at a time (`steel_formats::board`): the class these rows
   * are of. Absent on a board that came whole.
   */
  only_class?: string;
  /** The answer's fingerprint, handed back as `known` so an unchanged board is one line. */
  tag?: string;
  /** In place of everything else: the board held (`known`) is still the board. */
  unchanged?: boolean;
  /**
   * A day's legs come on request (`splits_for` one runner, `splits: true` everybody) rather
   * than with the board — walking every card leg by leg was most of what a board cost.
   */
  splits_on_request?: boolean;
  /** `slug` is the class's name in a link (`?class=A`) — absent from formats that do not make one. */
  classes?: { id?: string; name?: string; slug?: string }[];
  rows?: PublicRowData[];
  /**
   * The rounds this board can be asked for, where the format has rounds it made up itself.
   *
   * Empty or absent almost everywhere: a format whose stages are declared names its rounds
   * in the strip above, and the standings of a series have nothing to choose between. It is
   * a series' **day** board that needs this — it is one published stage whichever day it is,
   * and the rounds are documents, so nothing on this page could name them and the board sat
   * on whichever round the server picked.
   */
  rounds?: { id?: string; name?: string; slug?: string }[];
  /**
   * What the round on screen is called, when the board is of one.
   *
   * The chips read it to light the right one before anybody has picked: the round shown by
   * default is the server's choice, and the page has no way to work out which that was.
   */
  stage_name?: string;
  /** The round's day, `YYYY-MM-DD`: what a waiting runner's `start_time` is a time of. */
  stage_date?: string;
  /**
   * The team table, where the competition is run in teams — each team's best N times added
   * up and ranked (`multiday::public::public_teams`). Empty otherwise.
   */
  teams?: PublicTeam[];
  /** What a team's result is made of: `sum`, `collect`, `relay`; anything else is a table beside the runners'. */
  team_form?: string;
}

/** The chip, and the `?class=` value, that shows the team table rather than a class. */
const TEAMS = "teams";
/**
 * "All classes" in the address, where the board has teams: there the board opens on the team
 * table, so an empty `?class=` is that, and every class needs a value of its own.
 */
const ALL_CLASSES = "all";

/** What a row is placed by: its time, or its percentages added up. */
export function resultOf(row: Pick<PublicRowData, "time_seconds" | "percent">): string {
  return row.percent == null ? asDuration(row.time_seconds) : `${decimal(row.percent)} %`;
}

/** How far behind the leader, in what the row is placed by; nothing for the leader. */
export function behindOf(row: Pick<PublicRowData, "diff_seconds" | "percent" | "diff_percent">): string {
  if (row.percent != null) return row.diff_percent ? `+${decimal(row.diff_percent)}` : "";
  return row.diff_seconds && row.diff_seconds > 0 ? `+${asDuration(row.diff_seconds)}` : "";
}

const decimal = (n: number) => n.toFixed(2).replace(".", ",");




/** A start, seconds after midnight, as `11:12` — the seconds only where there are some. */
function startClock(seconds: number | null | undefined): string {
  if (seconds == null) return "";
  const whole = ((Math.round(seconds) % 86_400) + 86_400) % 86_400;
  const hm = `${String(Math.floor(whole / 3600)).padStart(2, "0")}:${String(Math.floor((whole % 3600) / 60)).padStart(2, "0")}`;
  return whole % 60 ? `${hm}:${String(whole % 60).padStart(2, "0")}` : hm;
}

/** Seconds to go as `h:mm:ss`, or `m:ss` inside the hour — a countdown, not a result. */
function countdown(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds));
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const ss = String(whole % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

/** `Date.now()`, every second while `ticking`. */
function useNowWhile(ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}

/** Which optional columns this table has, decided by what the rows actually carry. */
interface Columns {
  /** A place column — not on a start list, where nobody has one yet. */
  place: boolean;
  startTime: boolean;
  heat: boolean;
  time: boolean;
  /**
   * The named parts a total is made of, in the order the rows carry them — a mikrosprint's
   * qualification and final, a stage race's days.
   *
   * A split with a `stage_name` is one of these; a split with a `control` or an `order` is
   * a leg of a course and belongs in the split table instead. That is the whole of the
   * distinction, and it is a property of the row rather than of the format — which is what
   * keeps the words "round" and "day" out of a component five formats share.
   */
  parts: string[];
}

/** Whether a split names a part of the total rather than a leg of a course. */
export function isPart(split: PublicSplit): boolean {
  return Boolean(split.stage_name);
}

/**
 * The named parts these rows are made of, in the order they appear.
 *
 * Gathered from every row rather than the first, for the reason the split table gathers its
 * controls that way: the leader may be the one who is missing a day.
 */
export function partsOf(rows: PublicRowData[]): string[] {
  const seen: string[] = [];
  for (const row of rows) {
    for (const split of row.splits ?? []) {
      if (split.stage_name && !seen.includes(split.stage_name)) seen.push(split.stage_name);
    }
  }
  return seen;
}

function PublicRow({
  row,
  columns,
  partClass,
  t,
  clock,
  startsIn,
  mine = false,
  legsOf,
}: {
  row: PublicRowData;
  /** Where the board's legs come on request: this row's, fetched when it is opened. */
  legsOf?: (competitorId: string) => Promise<PublicSplit[]>;
  columns: Columns;
  /** The runner the page was opened for (a slip's QR code): marked, and scrolled to. */
  mine?: boolean;
  /**
   * Seconds until this runner's start, where they have not been read and their start is
   * still ahead: then the row is somebody who has not started yet, not somebody on the course.
   */
  startsIn?: number | null;
  /** Hides the parts on a phone when there are too many to fit. */
  partClass?: string;
  t: (m: string) => string;
  clock: (seconds: number | null | undefined) => string;
}) {
  const [open, setOpen] = useState(false);
  const [fetched, setFetched] = useState<PublicSplit[] | null>(null);
  const waiting = startsIn != null && startsIn > 0;
  // Started and not read yet. Not past a day — a card nobody read by then is not a runner
  // still out there, and a clock reading thirty hours says nothing useful.
  const out = startsIn != null && startsIn <= 0 && startsIn > -86_400;
  // Only the legs of a course. The named parts of the total are columns of their own, and
  // offering them a second time behind a press would be the same two numbers twice.
  const splits = (fetched ?? row.splits ?? []).filter((split) => !isPart(split));
  // A run read off a card has legs to show, whether or not they came with the board.
  const read = ["OK", "MP", "OT", "DNF", "OOC", "NOTIME"].includes(String(row.status ?? ""));
  const canAsk = Boolean(legsOf && row.competitor_id && read);
  const toggle = () => {
    if (!open && fetched === null && legsOf && row.competitor_id && splits.length === 0) {
      void legsOf(String(row.competitor_id)).then(setFetched, () => setFetched([]));
    }
    setOpen(!open);
  };
  const parts = new Map(
    (row.splits ?? []).filter(isPart).map((split) => [split.stage_name, split]),
  );
  const width =
    (columns.place ? 4 : 3) +
    (columns.startTime ? 1 : 0) +
    (columns.heat ? 1 : 0) +
    columns.parts.length +
    (columns.time ? 2 : 0);

  return (
    <Fragment>
      <tr
        className={cn("border-b", mine && "bg-primary/10 font-semibold [&>td:first-child]:border-l-4 [&>td:first-child]:border-l-primary")}
        data-me={mine ? "true" : undefined}
      >
        {columns.place ? (
          <td className="w-12 py-1.5 pr-3 text-right tabular-nums">
            {/* Out of competition says so where the place would be — "VK" on a Hungarian
                list — and the time beside it stands. */}
            {row.place ?? (row.status === "OOC" ? t("OOC") : "")}
          </td>
        ) : null}
        <td className={cn("py-1.5 pr-3 font-medium", !columns.place && "pl-2")}>
          {row.name}
          {row.club ? (
            <span className="block text-xs font-normal text-muted-foreground sm:hidden">
              {row.club}
            </span>
          ) : null}
          {/* The legs, behind a press. Shown inline rather than on a page of its own so a
              phone at the finish stays on the table it was reading. */}
          {splits.length || canAsk ? (
            <button
              type="button"
              onClick={toggle}
              className="ml-2 text-xs font-normal text-muted-foreground underline"
            >
              {open ? t("hide splits") : t("splits")}
            </button>
          ) : null}
        </td>
        {/* The club is context, not the answer. On a phone it is the first thing worth
            losing — but losing it entirely would take away how you tell two runners with one
            name apart, so it moves under the name instead of disappearing. */}
        <td className="hidden py-1.5 pr-3 text-muted-foreground sm:table-cell">
          {row.club || ""}
        </td>
        {columns.startTime ? (
          <td className="py-1.5 pr-3 tabular-nums">
            {row.free_start ? t("Free start") : clock(row.start_time)}
          </td>
        ) : null}
        {columns.heat ? (
          <td className="py-1.5 pr-3">{row.heat || ""}</td>
        ) : null}
        {/* The parts, before the total they add up to — which is the order a results board
            has always put them in, and the order somebody reads them in: what each round
            cost, and then what it came to. */}
        {columns.parts.map((name) => (
          <td
            key={name}
            className={cn("py-1.5 pr-3 text-right tabular-nums text-muted-foreground", partClass)}
          >
            {parts.get(name)?.class_name ? (
              // Run, in another class: said where the time would be, so the gap is not a card to find.
              <span className="rounded border px-1 text-xs font-normal" title={t("Run in another class")}>
                {parts.get(name)?.class_name}
              </span>
            ) : (
              asDuration(parts.get(name)?.split_seconds)
            )}
          </td>
        ))}
        {columns.time && waiting ? (
          <Fragment>
            {/* When they go, where the time will be: thinner and greyed, so it reads as a
                time of day rather than a result. */}
            <td
              className="py-1.5 pr-3 text-right font-light tabular-nums text-muted-foreground"
              title={t("Start time")}
            >
              {startClock(row.start_time)}
            </td>
            {/* How long until then, within the day — further off, a countdown is noise. */}
            <td className="py-1.5 pr-3 text-right text-xs tabular-nums text-emerald-600/70 dark:text-emerald-400/70">
              {startsIn != null && startsIn < 86_400
                ? t("in {time}").replace("{time}", countdown(startsIn))
                : ""}
            </td>
          </Fragment>
        ) : columns.time && out ? (
          <Fragment>
            {/* On the course: how long since their start, ticking — in italics so it does not
                read as a result, and brighter than a start time still to come. */}
            <td
              className="py-1.5 pr-3 text-right italic tabular-nums text-foreground/80"
              title={t("Running time since the start")}
            >
              {countdown(-(startsIn ?? 0))}
            </td>
            <td className="py-1.5 pr-3" />
          </Fragment>
        ) : columns.time ? (
          <Fragment>
            <td className="py-1.5 pr-3 text-right tabular-nums">
              {row.status === "OK" || row.status === "OOC" ? resultOf(row) : ""}
            </td>
            <td className="py-1.5 pr-3 text-right tabular-nums text-muted-foreground">
              {row.status === "OK" ? behindOf(row) : ""}
            </td>
          </Fragment>
        ) : null}
        <td className="py-1.5 pr-2">
          {/* A name with no time is either somebody still out on the course or somebody who
              was disqualified, and at a finish tent those are not the same news to be given. */}
          {/* Except "incomplete": in the standings that is everybody until the last round
              is in, a badge on every row saying only that the series is not over. */}
          {waiting ? (
            <Badge variant="outline" className="font-normal text-muted-foreground">
              {t("Not started yet")}
            </Badge>
          ) : row.status === "RUNNING" && row.start_time == null ? null : row.status &&
            row.status !== "OK" &&
            row.status !== "OOC" &&
            row.status !== "INCOMPLETE" ? (
            // Somebody not read yet without a start time, a free starter or before the draw, may
            // not have gone at all: nothing is said until there is something to say.
            <Badge variant="secondary">{statusWord(row.status, t)}</Badge>
          ) : null}
        </td>
      </tr>
      {open ? (
        <tr className="border-b bg-muted/40">
          <td colSpan={width} className="px-2 py-2">
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs">
              {/* Asked for as the row opened, and on its way. */}
              {splits.length === 0 && canAsk && fetched === null ? (
                <span className="text-muted-foreground">…</span>
              ) : null}
              {splits.map((leg, i) => (
                <span key={i} className="tabular-nums">
                  {/* A punch on no course. It is in the list now rather than dropped, so it
                      has to be told apart from the controls around it — otherwise the board
                      just grows a control the course never had. */}
                  {leg.order === null ? (
                    <span className="text-muted-foreground" title={t("not on the course")}>
                      +
                    </span>
                  ) : null}
                  <span className="text-muted-foreground">
                    {`${leg.control ?? leg.stage_name ?? (leg.leg != null ? t("Leg {n}").replace("{n}", String(leg.leg)) : i + 1)} `}
                  </span>
                  {leg.runner ? (
                    <span className="text-muted-foreground">{`${leg.runner} `}</span>
                  ) : null}
                  {leg.class_name ? leg.class_name : asDuration(leg.split_seconds)}
                  {leg.seconds == null ? null : (
                    <span className="text-muted-foreground">{` (${asDuration(leg.seconds)})`}</span>
                  )}
                </span>
              ))}
            </div>
          </td>
        </tr>
      ) : null}
    </Fragment>
  );
}

/**
 * The results, as the race hands them out.
 *
 * **One board, two places.** The public page and the operating screen under RESULTS show the
 * same thing because they *are* the same thing — a spectator refreshing on a phone and an
 * organiser at the desk are reading one list, and two renderings of it drift until they
 * disagree in front of somebody. It reads `public_view`, so what an organiser sees here is
 * exactly what is published, including what is left out of it.
 *
 * **One board, five formats.** Every format publishes the same shape: classes, and rows with
 * a place, a name, a club, a status and a time. Which optional columns appear is decided by
 * what the rows carry rather than by which format this is — a start list has start times, a
 * relay has legs, a qualification has heats — so a format that grows one gets the column
 * without a line here.
 *
 * `withStages` draws the strip of published stages: the public page has no rail of its own,
 * while a screen under RESULTS is already somewhere in one.
 */
export function ResultsBoard({
  stages,
  stageId,
  withStages = false,
  params,
}: {
  /** What this format publishes, in the order a spectator should meet them. */
  stages: PublicStage[];
  /** Which of them this board is showing. */
  stageId: string;
  withStages?: boolean;
  /**
   * Anything else the format's `public_view` needs to know, sent with the stage.
   *
   * A series' day board is `stage_results` whichever day it is, so *which* round has to
   * travel separately — the rounds are documents and there is no stage id to name them
   * with. Every other format sends nothing and this is undefined.
   */
  params?: Record<string, string>;
}) {
  const { api, t, openStage, event, organises } = useFormatHost();
  const navigate = useNavigate();
  const timeFormat = useTimeFormat();
  // The class lives in the URL, not here: `?class=M60` is what somebody sends to a club, what
  // a phone comes back to, and what the back button steps through.
  const search = useSearch({ strict: false }) as {
    class?: string;
    competitor?: string;
    day?: string;
    round?: string;
  };
  const picked = typeof search.class === "string" ? search.class : "";
  /**
   * The runner a printed slip's QR code is about — the whole id, or its head as the short link
   * carries it (`lib/qr.ts`).
   *
   * **Their class, with them in it**, rather than their line on its own: where they came is
   * the question, and the answer is the people round them. Their row is marked and scrolled
   * to; a class chosen by hand afterwards wins, and the mark goes with them.
   *
   * From the address like everything else here, so the link on the paper is the whole of
   * the state.
   */
  const competitor = typeof search.competitor === "string" ? search.competitor : "";

  /**
   * Which round the board is showing, when the format offers a choice.
   *
   * In the address as `round`, by its name for links (`?round=kozeptav`), like the class and
   * for the same reasons: it is what a link to a club carries, what a phone comes back to, and
   * what the back button steps through. `day` with the round's id — the key the operating
   * screens scope themselves by (`formats/day.ts`) — still finds it, so a link off one of
   * those, or sent before rounds had names, opens the same round.
   *
   * **Only when the caller is not steering.** The operating results screen has its own
   * picker — it also chooses the standings, which is not a round at all — so a board given
   * `params` leaves the round alone and shows what it was told to. Two pickers on one page,
   * one of them a subset of the other, is a page nobody can predict.
   */
  const steered = params !== undefined;
  // `?round=kozeptav`, the round's name for links; `?day=` with its id is what links said
  // before there were names, and what the operating screens still carry, so it still works.
  const round = typeof search.round === "string" ? search.round : typeof search.day === "string" ? search.day : "";

  const [view, setView] = useState<PublicView | null>(null);
  const tab = stages.find((s) => s.id === stageId);
  // What the server is asked for: the tab's own stage where two tabs share one.
  const asked = tab?.stage ?? stageId;
  // Which of the two the reader is looking at. The same field either way — see `SplitTimes`.
  const [chosenLayout, setLayout] = useState<"results" | "runners" | "splits">("results");
  const layout = tab?.layout ?? chosenLayout;
  const [failed, setFailed] = useState("");
  const [loading, setLoading] = useState(true);

  // Compared by value, not by identity: a caller building `{ stage_id }` inline hands a new
  // object every render, and a `load` that changed every render is a results board asking the
  // server for the same table for ever.
  // **Which class, as part of the question — for a board that comes a class at a time.** A
  // small one comes whole whatever is asked, and choosing a class of it must not ask again:
  // so what is sent stays as it first was, until an answer says the board is of one class.
  const [first] = useState(() => ({ class: picked, competitor }));
  const scope = view && !view.only_class ? first : { class: picked, competitor };
  const extra = JSON.stringify({
    ...(params ?? (round ? { stage_id: round } : {})),
    // Always said, empty too: it is what tells the server this is a board read a class at a
    // time, and not a sheet of everybody (`steel_formats::board`).
    class: scope.class,
    ...(scope.competitor ? { competitor: scope.competitor } : {}),
  });
  // Asked of the server, the board held is named, and an unchanged one comes back as a line.
  // Worked out in the page (an organiser's copy), there is nothing to save by it.
  const known = view?.tag && !isSynced(event.id) ? view.tag : "";
  const knownRef = useLatest(known);
  // The split table wants every runner's legs; the results table wants none until a row is
  // opened (`legsOf`). A format that sends legs anyway ignores the question.
  const wantLegs = layout === "splits";
  // **One request for one table at a time.** The board asks when it opens, when what it asks
  // for changes, and when the race says it moved; two of those in the same moment — the page
  // opening as its host settles — were the same seventy kilobytes twice.
  const ask = useCallback(
    (): Promise<{ view: PublicView } | { failed: string }> =>
      api
        .call<PublicView>("public_view", {
          stage: asked,
          ...(JSON.parse(extra) as Record<string, string>),
          ...(wantLegs ? { splits: true } : {}),
          ...(knownRef.current ? { known: knownRef.current } : {}),
        })
        .then(
          (view) => ({ view }) as const,
          (e: unknown) => ({ failed: String((e as { message?: string })?.message ?? e) }) as const,
        ),
    [api, asked, extra, wantLegs, knownRef],
  );
  const fetchView = useCallback(
    (moved = false) => {
      const key = `${event.id}|${asked}|${extra}|${wantLegs}`;
      const held = tables.get(key);
      // Opening takes a request under way, or an answer a moment old — the board is drawn
      // more than once as its page settles. A race that *moved* cannot: that answer may have
      // been worked out before the change, so it asks again once the one under way is back.
      if (held && !moved && (held.flying || Date.now() - held.at < JUST_ASKED_MS)) return held.answer;
      const answer = held?.flying && moved ? held.answer.then(ask) : ask();
      const mine = { answer, at: Date.now(), flying: true };
      tables.set(key, mine);
      void answer.finally(() => {
        mine.flying = false;
        mine.at = Date.now();
      });
      return answer;
    },
    [ask, asked, extra, wantLegs, event.id],
  );
  const show = (answer: Awaited<ReturnType<typeof fetchView>>) => {
    if ("view" in answer) {
      // Still the board on screen: nothing to draw again.
      if (!answer.view.unchanged) setView(answer.view);
      setFailed("");
    } else {
      // The last answer stays on screen: blanking a results board because one request lost is
      // worse than showing a table a few seconds old.
      setFailed(answer.failed);
    }
    setLoading(false);
  };
  const load = async () => show(await fetchView(true));

  /** One runner's legs, asked for when their row is opened (`splits_on_request`). */
  const legsOf = useCallback(
    async (competitorId: string): Promise<PublicSplit[]> => {
      const answer = await api.call<PublicView>("public_view", {
        stage: asked,
        ...(JSON.parse(extra) as Record<string, string>),
        splits_for: competitorId,
      });
      return answer.rows?.[0]?.splits ?? [];
    },
    [api, asked, extra],
  );

  // Asked again whenever what it asks for changes; an answer that comes back after it changed
  // again is dropped.
  useEffect(() => {
    let current = true;
    void fetchView().then((answer) => current && show(answer));
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `show` only sets state
  }, [fetchView]);
  useOnRefresh(load, event.id, true);

  const setClass = (value: string) => {
    // A class picked by hand is a place somebody chose to be, so it goes in the history
    // rather than replacing it — the back button steps back through the classes they
    // looked at. Everything else on this page uses `replace`, which is why this says so.
    void navigate({
      to: ".",
      // `replace`, so choosing a class four times does not put four entries in the history
      // for the back button to walk out of one at a time.
      replace: true,
      search: ((prev: Record<string, unknown>) => ({
        ...prev,
        class: value || undefined,
      })) as never,
    });
  };

  const rounds = steered ? [] : (view?.rounds ?? []);
  const setRound = (value: string) =>
    void navigate({
      to: ".",
      // `replace`, so walking through five days does not put five entries in the history.
      replace: true,
      search: ((prev: Record<string, unknown>) => ({
        ...prev,
        round: value || undefined,
        day: undefined,
      })) as never,
    });

  // The classes there is something of: where the places of a team have classes of their own, the
  // teams are in the one and the runners in the others.
  const classes = (view?.classes ?? []).filter((c) =>
    !isTeamRace(view?.team_form) || asked === "start_list"
      ? true
      : layout === "results"
        ? (view?.teams ?? []).some((team) => team.class_id === c.id)
        : (view?.rows ?? []).some((row) => row.class_id === c.id),
  );
  const teams = view?.teams ?? [];
  const hasTeams = teams.length > 0;
  // **A class in the address is its name for links** (`?class=A`), and its id still finds it,
  // so a link sent before the names existed keeps working. Without case: somebody types it.
  const linkName = (c: { id?: string; slug?: string }) => String(c.slug || c.id);
  const classFor = (value: string) =>
    value
      ? classes.find((c) => String(c.id) === value || linkName(c).toLowerCase() === value.toLowerCase())
      : undefined;
  const isMe = (row: PublicRowData) =>
    competitor.length > 0 && runnerMatches(`${row.competitor_id ?? ""}`, competitor);
  const me = competitor ? (view?.rows ?? []).find(isMe) : undefined;
  // **The team table first**, where there is one and nothing else was asked for: in a team
  // competition the teams are the result. A slip's link still opens on the runner's class.
  // In a race between teams the board is the teams', a class of it narrows them, and the runners
  // are a layout of their own.
  const teamRace = isTeamRace(view?.team_form) && asked !== "start_list";
  const teamBoard = teamRace && layout === "results";
  const onTeams = !teamRace && hasTeams && (picked === TEAMS || (picked === "" && !me));
  // A board that came as one class is of that class, whatever the address says meanwhile.
  const chosen = onTeams
    ? ""
    : String(view?.only_class ?? classFor(picked)?.id ?? (picked === "" && me?.class_id ? me.class_id : ""));

  const rows = (view?.rows ?? []).filter((row) => !chosen || `${row.class_id}` === chosen);
  // Their row into view once, when it first appears — not on every refresh, which would pull
  // the page back to it while somebody is reading the rest of the class.
  const scrolledTo = useRef(false);
  useEffect(() => {
    if (!me || scrolledTo.current) return;
    scrolledTo.current = true;
    requestAnimationFrame(() =>
      document.querySelector("[data-me=\"true\"]")?.scrollIntoView({ block: "center", behavior: "smooth" }),
    );
  }, [me]);
  // Ticks while anybody on the board is still to start, so the countdowns move.
  const now = useNowWhile(rows.some((r) => r.status === "RUNNING" && r.start_time != null));
  const dayStart = (() => {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(view?.stage_date ?? "");
    return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime() : null;
  })();
  /** Seconds until a runner not read yet goes, on this device's clock; null for anybody else. */
  const startsIn = (row: PublicRowData): number | null =>
    row.status === "RUNNING" && row.start_time != null && dayStart !== null
      ? Math.round((dayStart + row.start_time * 1000 - now) / 1000)
      : null;
  const columns: Columns = {
    place: asked !== "start_list",
    // On a results board a start time belongs to somebody not read yet, and stands in their
    // time column instead of opening a start column.
    startTime: rows.some(
      (r) =>
        (r.start_time != null || r.free_start) && !(asked !== "start_list" && r.status === "RUNNING"),
    ),
    heat: rows.some((r) => r.heat),
    // A start list is a list of who is going out and when; it has no times to show.
    // Nor have standings that are places alone, as a knock-out's are.
    time: asked !== "start_list" && (rows.length === 0 || rows.some((r) => r.time_seconds != null || r.status !== "OK")),
    // Only beside a total: on a start list there is nothing for them to be parts of. And
    // only when there are two or more — a single part is the total said twice.
    parts: asked === "start_list" ? [] : partsOf(rows).length > 1 ? partsOf(rows) : [],
  };
  // Past two rounds the parts do not fit beside a name on a phone; the total and the gap do.
  const partClass = columns.parts.length > 2 ? "hidden sm:table-cell" : undefined;

  // Whether there is a split table to offer at all: a start list has rows and no legs, and
  // a board whose only splits are the named parts has them in columns already — offering a
  // split table there produced a chip that led to "no splits yet" for ever.
  const hasSplits =
    Boolean(view?.splits_on_request) || rows.some((row) => (row.splits ?? []).some((split) => !isPart(split)));

  // Each with the class its column carries, so a column hidden on a phone takes its heading
  // with it. "#" for the place on a phone, where the word was wider than any place.
  const headings: { label: React.ReactNode; className?: string }[] = [
    ...(columns.place
      ? [
          {
            label: (
              <>
                <span className="sm:hidden">#</span>
                <span className="hidden sm:inline">{t("Place")}</span>
              </>
            ),
          },
        ]
      : []),
    { label: t("Name") },
    { label: t("Club"), className: "hidden sm:table-cell" },
  ];
  if (columns.startTime) headings.push({ label: t("Start") });
  if (columns.heat) headings.push({ label: t("Heat") });
  // Translated like every other string a format authors: the catalogue is keyed by the
  // English source and hands back what it was given when it has no entry, so a stage a
  // person named themselves — "1. nap" — comes through untouched.
  for (const name of columns.parts) headings.push({ label: t(name), className: partClass });
  if (columns.time) headings.push({ label: t("Time") }, { label: t("Behind") });
  headings.push({ label: "" });

  return (
    <div className="grid gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        {/* The stages this format publishes, as a strip. One press each, because a spectator
            is on a phone deciding between the results and the start list. */}
        {withStages ? (
          <div className="flex flex-wrap gap-1" role="tablist">
            {stages.map((section) => (
              <button
                key={section.id}
                type="button"
                role="tab"
                aria-selected={stageId === section.id}
                onClick={() => openStage(section.id)}
                className={[
                  "cursor-pointer rounded-md px-3 py-1.5 text-sm font-medium transition-colors",
                  stageId === section.id
                    ? "bg-primary text-primary-foreground"
                    : "text-muted-foreground hover:bg-accent hover:text-foreground",
                ].join(" ")}
              >
                {section.label(t)}
              </button>
            ))}
          </div>
        ) : (
          <div />
        )}
        {/* The public page has no shell of its own to carry the clock; inside one, the screen
            already has it and two countdowns on a page disagree about which is next. */}
        {withStages ? <RefreshControls results={{ mayChoose: organises }} /> : null}
      </div>

      {/* The rounds, when the format made some up. Chips rather than a dropdown, the same
          argument as the classes below: one tap instead of two, and it answers "how many days
          are there" without touching anything.

          One round is not a choice, so a single race gets nothing. Which round the board is
          on when nobody has picked is the server's answer — the last one that counts — so the
          chips start with none of them lit rather than lighting the wrong one. */}
      {rounds.length > 1 ? (
        <div role="radiogroup" aria-label={t("Stage")} className="flex flex-wrap gap-1">
          {rounds.map((option) => {
            const id = String(option.id ?? "");
            const slug = String(option.slug || id);
            const active = round
              ? round === id || round.toLowerCase() === slug.toLowerCase()
              : view?.stage_name === option.name;
            return (
              <button
                key={id}
                type="button"
                role="radio"
                aria-checked={active}
                onClick={() => setRound(slug)}
                className={[
                  "cursor-pointer rounded-full border px-3 py-1.5 text-sm font-medium",
                  "transition-all outline-none select-none",
                  "focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50",
                  "active:translate-y-px",
                  active
                    ? "border-primary bg-primary text-primary-foreground shadow-sm"
                    : "border-border bg-card text-foreground shadow-xs hover:border-primary/50 hover:bg-accent hover:text-accent-foreground",
                ].join(" ")}
              >
                {option.name ?? id}
              </button>
            );
          })}
        </div>
      ) : null}

      {/* The classes, as chips rather than a dropdown.

          A results board is read standing up, often on a phone, by somebody who wants their
          own class and then the one their club-mate ran. A dropdown is two taps and hides
          every option behind the first of them; chips are one tap and show what there is to
          choose from — which also answers "is my class even here yet" without touching
          anything.

          One at a time, always: this is a radio group and not a set of toggles, because two
          classes shown together is a table of people who were not racing each other. Where
          the board allows it, "All classes" is one of the chips rather than a special
          control beside them — it is the same choice. */}
      <ClassChips
        classes={classes.map((c) => ({ id: linkName(c), name: c.name }))}
        value={
          onTeams
            ? TEAMS
            : chosen
              ? linkName(classes.find((c) => String(c.id) === chosen) ?? { id: chosen })
              : hasTeams && !teamRace
                ? ALL_CLASSES
                : ""
        }
        onChange={setClass}
        // A board that comes a class at a time has no "all": that is what it is too large for.
        all={!view?.only_class}
        allId={hasTeams && !teamRace ? ALL_CLASSES : ""}
        before={hasTeams && !teamRace ? [{ id: TEAMS, name: t("Teams") }] : []}
      />

      {/* Results or splits, as two chips rather than a link away.
          A split table is not a different page — it is the same field, laid out to answer the
          question a results list raises. Somebody who has just read that they were fourth is
          one tap from seeing where it went, and one tap back. Offered only when there are
          legs to show, which is most formats but not a start list. */}
      {(hasSplits || teamRace) && !tab?.layout && !onTeams ? (
        <div className="flex flex-wrap items-center gap-1">
          {((teamRace ? ["results", "runners", "splits"] : ["results", "splits"]) as ("results" | "runners" | "splits")[]).map((which) => (
            <button
              key={which}
              type="button"
              onClick={() => setLayout(which)}
              className={[
                "cursor-pointer rounded-full border px-3 py-1 text-sm transition-colors",
                layout === which
                  ? "border-primary bg-primary text-primary-foreground"
                  : "border-border bg-card text-foreground shadow-xs hover:border-primary/50 hover:bg-accent",
              ].join(" ")}
            >
              {which === "splits" ? t("Split times") : which === "runners" ? t("Runners") : teamRace ? t("Teams") : t("Results")}
            </button>
          ))}
        </div>
      ) : null}

      {failed ? (
        <p role="alert" className="text-sm text-destructive">
          {failed}
        </p>
      ) : null}

      {loading ? (
        <p className="text-sm text-muted-foreground">{t("Loading…")}</p>
      ) : onTeams || (teamBoard && hasTeams) ? (
        <TeamTable
          teams={teamBoard && chosen ? teams.filter((team) => team.class_id === chosen) : teams}
          classes={view?.classes ?? []}
          form={view?.team_form}
          t={t}
        />
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t(
            "Nothing here yet. This page follows the race, so it will fill in as it happens.",
          )}
        </p>
      ) : layout === "splits" && !hasSplits ? (
        <p className="text-sm text-muted-foreground">
          {t("No split times yet. They appear as the cards are read at the finish.")}
        </p>
      ) : layout === "splits" ? (
        // Grouped the same way the results are: one table per class when every class is
        // showing, because a split table across three classes is comparing legs that were
        // never run against each other.
        <div className="grid gap-6">
          {chosen ? (
            <SplitTimes rows={rows} t={t} />
          ) : (
            classes.flatMap((c) => {
              const mine = rows.filter((r) => `${r.class_id}` === `${c.id}`);
              // A class nobody in has been read yet is left out of every class's tables,
              // rather than a heading and "no split times yet" for each of them.
              if (!mine.some((r) => (r.splits ?? []).some((split) => !isPart(split)))) return [];
              return [
                <section key={c.id} className="grid gap-2">
                  <h3 className="font-semibold">{c.name}</h3>
                  <SplitTimes rows={mine} t={t} />
                </section>,
              ];
            })
          )}
        </div>
      ) : (
        <Card className="overflow-x-auto p-0">
          {/* No `min-w` any more. It forced a sideways scroll on every phone for the sake of
              a club column that is now under the name — and a results table you have to drag
              is one a spectator reads the left half of and gives up on. */}
          <table className="w-full text-sm">
            <thead>
              <tr className="border-b text-left text-xs uppercase text-muted-foreground">
                {headings.map((heading, i) => (
                  <th
                    key={i}
                    // A heading goes with its column, or the header and the body stop
                    // lining up on a phone.
                    className={cn("px-2 py-2 font-medium", heading.className)}
                  >
                    {heading.label}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="px-2">
              {/* Grouped by class when every class is showing, so a long list reads as several
                  results rather than one very long one. */}
              {chosen
                ? rows.map((row, i) => (
                    <PublicRow
                      key={i}
                      row={row}
                      columns={columns}
                      partClass={partClass}
                      t={t}
                      clock={timeFormat.clockSeconds}
                      startsIn={startsIn(row)}
                      mine={isMe(row)}
                      legsOf={view?.splits_on_request ? legsOf : undefined}
                    />
                  ))
                : classes.flatMap((c) => {
                    const mine = rows.filter(
                      (r) => `${r.class_id}` === `${c.id}`,
                    );
                    if (mine.length === 0) return [];
                    return [
                      <tr key={`h-${c.id}`} className="border-b bg-muted/60">
                        <th
                          colSpan={headings.length}
                          className="px-2 py-1.5 text-left font-semibold"
                        >
                          {c.name}
                        </th>
                      </tr>,
                      ...mine.map((row, i) => (
                        <PublicRow
                          key={`${c.id}-${i}`}
                          row={row}
                          columns={columns}
                          partClass={partClass}
                          t={t}
                          clock={timeFormat.clockSeconds}
                          startsIn={startsIn(row)}
                          mine={isMe(row)}
                          legsOf={view?.splits_on_request ? legsOf : undefined}
                        />
                      )),
                    ];
                  })}
            </tbody>
          </table>
        </Card>
      )}
    </div>
  );
}
