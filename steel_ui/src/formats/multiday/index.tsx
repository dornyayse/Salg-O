import { type ComponentType, lazy } from "react";
import { useQuery } from "@tanstack/react-query";

import { RefreshControls } from "@/components/RefreshControls";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import { useFormatHost } from "../context";
import { orderedStages } from "@/lib/stageOrder";

import { useCollection } from "../common";
import { ALL_STAGES, useDay } from "../day";
import type { FormatDefinition } from "../index";
import { ComposeCardHost } from "../ComposeCardHost";
import { AssignReads } from "../AssignReads";
import type { PublicStage } from "../ResultsBoard";
import { ScreenSuspense, lazyScreen } from "../lazy";
import { PRINTABLE_SHEETS } from "./sheets";
import { STAGE_ICONS } from "../stageIcons";

/**
 * Multi-day — the screens for a competition run as a series of stages.
 *
 * A stage race is operated one day at a time: the times being entered, the standings being
 * checked and the chase being drawn all belong to *a* day, while the entry list and the class
 * programme belong to the series. So one day picker sits above the screens for which a day is
 * a real question, and it lives in the URL — three pickers that could disagree is three
 * chances to enter Tuesday's times into Monday.
 */

/** The two things a series publishes: today's times, and where that leaves everybody. */
const PUBLIC_STAGES: PublicStage[] = [
  { id: "overall", label: (t) => t("Overall") },
  { id: "stage_results", label: (t) => t("Stage times") },
  // Who goes when, round by round — what a runner looks up the night before.
  { id: "start_list", label: (t) => t("Start list") },
];

/**
 * **A competition run once has no standings to speak of**: its overall is its one round
 * again. So it publishes that round twice — as a results list and as a split-time table — and
 * names them for what they are rather than "Overall" and "Stage times".
 */
const ONE_ROUND: PublicStage[] = [
  { id: "results", stage: "stage_results", layout: "results", label: (t) => t("Results") },
  {
    id: "splits",
    stage: "stage_results",
    layout: "splits",
    label: (t) => t("Results with split times"),
  },
  { id: "start_list", label: (t) => t("Start list") },
];

/**
 * The public page: the series' two boards, or the one round's two, once the server has said
 * how many rounds there are. The rounds are documents and a signed-out visitor reads no
 * collections, so it asks (`public_view` with `stage: "rounds"`, which computes nothing).
 */
const ResultsBoard = lazy(async () => ({ default: (await import("../ResultsBoard")).ResultsBoard }));

function PublicView() {
  const { api, event, stage } = useFormatHost();
  const rounds = useQuery({
    queryKey: ["public-rounds", event.id],
    queryFn: () => api.call<{ rounds?: unknown[] }>("public_view", { stage: "rounds" }),
    staleTime: 60_000,
  });
  if (rounds.isPending) return null;
  // Not knowing is the series' tabs, which show every round there is.
  const one = !rounds.isError && (rounds.data?.rounds?.length ?? 0) <= 1;
  const tabs = one ? ONE_ROUND : PUBLIC_STAGES;
  // An old link to `?stage=overall` on a race run once lands on its results.
  const active = tabs.find((s) => s.id === stage) ?? tabs[0];
  return (
    <ScreenSuspense>
      <ResultsBoard stages={tabs} stageId={active.id} withStages />
    </ScreenSuspense>
  );
}

const SCREENS: Record<string, ComponentType> = {
  // Kezdőlap: what is next. The host draws the race's cards and the countdown around it.
  home: lazyScreen(() => import("./Tasks"), (m) => m.Tasks),
  categories: lazyScreen(() => import("./Categories"), (m) => m.Categories),
  courses: lazyScreen(() => import("./Courses"), (m) => m.Courses),
  finals: lazyScreen(() => import("./Finals"), (m) => m.Finals),
  start_rows: lazyScreen(() => import("./StartRows"), (m) => m.StartRows),
  maps: lazyScreen(() => import("./Maps"), (m) => m.Maps),
  settings: lazyScreen(() => import("../EventSettings"), (m) => m.EventSettings),
  // One stage's corrections, at `stage/stages/{stage}/settings`.
  "stages/settings": lazyScreen(() => import("./Corrections"), (m) => m.Corrections),
  teams: lazyScreen(() => import("./Teams"), (m) => m.Teams),
  competitors: lazyScreen(() => import("./Categories"), (m) => m.Entries),
  start_list: lazyScreen(() => import("./StartList"), (m) => m.StartList),
  start_check: lazyScreen(() => import("./StartCheck"), (m) => m.StartCheck),
  readouts: lazyScreen(() => import("./Readouts"), (m) => m.Readouts),
  results: lazyScreen(() => import("./Results"), (m) => m.Results),
  chase_starts: lazyScreen(() => import("./Chase"), (m) => m.Chase),
  exchange: lazyScreen(() => import("./Exchange"), (m) => m.Exchange),
};

/**
 * The screens the day picker is a real question for.
 *
 * Not the readout log: which round a card is *filed under* is chosen in the bar, and that
 * screen carries its own picker for which round to look at. Two pickers on one page, one of
 * them meaning something else, is the way to file an afternoon of cards into the morning.
 *
 * Not the results board either, which has the same picker for the same reason — and a wider
 * one, since "the standings" is one of its choices and is not a day at all.
 */
// **Not the start list any more**: it carries the same picker the results board does, in the
// same place, and two of them on one page — one of which also offers "all stages" — is two
// answers to one question.
const PER_DAY = new Set(["chase_starts"]);

const FIRST = "home";

/** Which day of the series is on screen, above the screens it scopes. */
function DayPicker() {
  const { t } = useFormatHost();
  const stages = useCollection<{
    id?: string;
    name?: string;
    day?: number;
    zero_time?: string;
  }>("stages");
  const [day, setDay] = useDay();

  // Only worth drawing once there is more than one day: a one-stage series has nothing to
  // choose between.
  if (stages.items.length <= 1) return null;

  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="text-sm text-muted-foreground">{t("Showing")}</span>
      <Select value={day || ALL} onValueChange={(v) => setDay(v === ALL ? ALL_STAGES : v)}>
        <SelectTrigger size="sm" className="w-56">
          <SelectValue placeholder={t("All stages")} />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={ALL}>{t("All stages")}</SelectItem>
          {orderedStages(stages.items).map((stage) => (
            <SelectItem key={stage.id} value={String(stage.id)}>
              {stage.name ?? stage.id}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      {day === ALL_STAGES ? null : (
        <span className="text-xs text-muted-foreground">
          {t("Times, standings and the chase are for this stage.")}
        </span>
      )}
    </div>
  );
}

/** Radix refuses an empty option value, so "every day" needs a name in the picker. */
const ALL = "__all";

function operating(stageId: string | null): ComponentType {
  const id = stageId && SCREENS[stageId] ? stageId : FIRST;
  const Screen = SCREENS[id];
  return function MultidayScreen() {
    return (
      // Around every screen, because a card is read whatever page somebody is on — see
      // `AssignReads`. It draws nothing until there is a card to ask about.
      <AssignReads>
        <div className="grid gap-4">
          <ComposeCardHost />
          {PER_DAY.has(id) ? <DayPicker /> : null}
          {id === "home" ? null : (
            <div className="flex justify-end">
              <RefreshControls />
            </div>
          )}
          <ScreenSuspense>
            <Screen />
          </ScreenSuspense>
        </div>
      </AssignReads>
    );
  };
}

export const MULTIDAY: FormatDefinition = {
  id: "multiday",
  // A round's times are the "Stage times" board, its start list the "Start list" one, each with
  // that round chosen in the day picker; the race's results are its standings.
  publicLinks: {
    results: (round): Record<string, string> =>
      round ? { stage: "stage_results", round: round.slug || round.id } : {},
    startList: (round): Record<string, string> =>
      round ? { stage: "start_list", round: round.slug || round.id } : { stage: "start_list" },
    startListStage: "start_list",
  },
  stageIcons: STAGE_ICONS,
  // **Beállítások, at `/settings`**, the stages among the rest: the old Stages page lands there.
  stageRoutes: { settings: "/events/$eventId/settings", stages: "/events/$eventId/settings" },
  correctable: {
    // The desk's four, written out: `DESK_ENTRY_FIELDS` lives in the module that imports this one.
    competitors: [
      { field: "last_name", label: "Last name" },
      { field: "first_name", label: "First name" },
      { field: "club", label: "Club" },
      { field: "si_card", label: "SI card" },
      { field: "category_id", label: "Class", pick: "categories" },
    ],
    categories: [{ field: "name", label: "Name" }],
  },
  screen: operating,
  publicScreen: PublicView,
  inventsStartedOnly: true,
  hiredCards: { collection: "competitors", returnedField: "hire_returned" },
  aboutCounts: ["categories", "courses", "teams", "competitors"],
  tvResults: "stage_results",
  printableSheets: PRINTABLE_SHEETS,
};
