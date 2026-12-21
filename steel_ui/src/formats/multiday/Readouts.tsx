import { useCallback, useState } from "react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

import { useOnRefresh } from "@/lib/autoRefresh";
import { cn } from "@/lib/utils";

import type { RowAction } from "@/components/DataGrid/DataGrid";
import { useFormatHost } from "../context";
import { orderedStages } from "@/lib/stageOrder";

import { useEvent } from "@/api/events";
import { ErrorLine, Strip, useCollection } from "../common";
import { RoundReads } from "../RoundReads";
import { useAcceptControls } from "./AcceptControls";
import { type AskedDecision, StageDecisionDialog, useStageDecisions } from "./StageDecision";
import { NotEnteredReads, OtherCourseReads, useEnterForRound, useMoveToLikelyRound, WrongRoundReads } from "./NotEnteredReads";
import { ClassMoveDialog, type MoveRequest } from "./ClassMove";
import { timeOfDay } from "../table";
import { CollectControls, useControlPlan, useSecondsOfDay } from "./CollectControls";
import { TeamsMissing } from "./TeamsMissing";

interface Stage {
  id?: string;
  name?: string;
  day?: number;
  zero_time?: string;
  penalty_seconds?: number | null;
}

interface Waiting {
  competitor_id?: string;
  name?: string;
  category_id?: string;
  club?: string;
  si_card?: string;
  start_minute?: number | null;
  start_seconds?: number | null;
}

/** How many of the still-out list are asked for and shown, longest out first; the heading carries the rest as a count. */
const STILL_OUT_SHOWN = 40;

/** The sentinel for every round at once, because a Select cannot hold an empty value. */
const ALL = "__all";

/**
 * Who was drawn into this round and has not been read.
 *
 * The list somebody needs before the courses can close, and the reason the round's times call
 * an unread competitor *still out* rather than a non-starter. Deliberately not filtered by the
 * clock here either — the row carries the time they set off and the reader does the subtraction
 * that only they can, standing in the tent with a watch.
 */
function StillOut({ stageId }: { stageId: string }) {
  const { api, t, event, can } = useFormatHost();
  const [asked, setAsked] = useState<AskedDecision | null>(null);
  const categories = useCollection<{ id?: string; name?: string }>("categories");
  // **On the shared refresh clock**, not once when the round is picked. This is a list of
  // who has not come back, on a screen somebody leaves open at the finish, and it was read
  // once and then trusted for the rest of the round: nineteen still out, ten minutes after
  // eight of them had been read. A list that is only right when somebody reloads is a list
  // that says the wrong number at exactly the moment it is used, which is when the courses
  // are about to close.
  //
  // And in the query cache under `readouts`, so a read assigned at the desk, a card read or
  // a start ticked takes the runner off at once (`invalidateEventData`) rather than on the
  // next tick of that clock.
  const query = useQuery({
    queryKey: ["readouts", "still-out", event.id, stageId],
    queryFn: () =>
      api.call<{ total?: number; rows?: Waiting[] }>("still_out", {
        stage_id: stageId,
        limit: STILL_OUT_SHOWN,
      }),
    enabled: Boolean(stageId),
    // A failure leaves the last answer on screen, which is better than blanking the list
    // because one request lost.
    placeholderData: keepPreviousData,
  });
  const refetch = query.refetch;
  useOnRefresh(useCallback(() => void refetch(), [refetch]), event.id, true);
  const rows = stageId && Array.isArray(query.data?.rows) ? query.data.rows : [];
  const total = !stageId ? 0 : typeof query.data?.total === "number" ? query.data.total : rows.length;
  const error = query.error;

  const className = (id?: string) => categories.items.find((c) => c.id === id)?.name ?? "";
  const now = useSecondsOfDay();
  const limit = useControlPlan(stageId).data?.limit_seconds ?? null;

  return (
    <Strip title={t("Still out")} count={total} tone={total > 0 ? "warn" : undefined}>
      {rows.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("Everybody drawn has been read.")}</p>
      ) : (
        // Capped on a phone, where forty chips are one a line and the log of reads — the
        // thing the desk is watching — started two screens down.
        <ul className="flex max-h-44 flex-wrap gap-1 overflow-y-auto sm:max-h-none sm:overflow-visible">
          {rows.map((row) => (
            <li key={row.competitor_id}>
              <StillOutChip row={row} className={className(row.category_id)} now={now} limit={limit}
                onDecide={can.record ? () => setAsked({ stageId, competitorId: String(row.competitor_id), name: row.name ?? "" }) : undefined}
              />
            </li>
          ))}
          {total > rows.length && (
            <li>
              <Badge variant="secondary" className="font-medium">
                {t("+{count} more", { count: total - rows.length })}
              </Badge>
            </li>
          )}
        </ul>
      )}
      <ErrorLine error={error} />
      {asked ? <StageDecisionDialog asked={asked} close={() => setAsked(null)} /> : null}
    </Strip>
  );
}

/**
 * One competitor still out: how long ago they set off, with the rest of the entry — club,
 * start time, card — behind a hover or a tap.
 */
function StillOutChip({ row, className, now, limit, onDecide }: {
  row: Waiting;
  className: string;
  now: number;
  limit: number | null;
  /** Says what became of them in this stage; absent for who may not. */
  onDecide?: () => void;
}) {
  const { t } = useFormatHost();
  const [open, setOpen] = useState(false);
  const elapsed = row.start_seconds != null ? now - row.start_seconds : null;
  const over = limit !== null && elapsed !== null && elapsed > limit;
  const minutes = elapsed != null ? Math.floor(elapsed / 60) : null;
  const ago =
    minutes == null
      ? ""
      : minutes < 0
        ? t("not started")
        : minutes < 60
          ? t("{minutes} min", { minutes })
          : t("{hours} h {minutes} min", { hours: Math.floor(minutes / 60), minutes: minutes % 60 });

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className="rounded-md focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
          onMouseEnter={() => setOpen(true)}
          onMouseLeave={() => setOpen(false)}
        >
          <Badge variant="outline" className={cn("cursor-pointer gap-1.5 font-normal", over && "border-rose-500 bg-rose-50 text-rose-800 dark:bg-rose-950/40 dark:text-rose-200")}>
            <span>{row.name}</span>
            <span className="text-muted-foreground">{className}</span>
            <span className="tabular-nums text-muted-foreground">{ago}</span>
          </Badge>
        </button>
      </PopoverTrigger>
      <PopoverContent
        className="w-64 p-3 text-sm"
        // Opened by hovering, so it must not take the focus from wherever it was.
        onOpenAutoFocus={(e) => e.preventDefault()}
      >
        <p className="font-medium">{row.name}</p>
        <dl className="mt-2 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
          <dt className="text-muted-foreground">{t("Class")}</dt>
          <dd>{className || "—"}</dd>
          <dt className="text-muted-foreground">{t("Club")}</dt>
          <dd>{row.club || "—"}</dd>
          <dt className="text-muted-foreground">{t("Start")}</dt>
          <dd className="tabular-nums">{row.start_seconds != null ? timeOfDay(row.start_seconds) : "—"}</dd>
          <dt className="text-muted-foreground">{t("Out for")}</dt>
          <dd className={cn("tabular-nums", over && "font-medium text-rose-700 dark:text-rose-300")}>
            {ago || "—"}
            {over ? ` · ${t("over the time limit")}` : ""}
          </dd>
          <dt className="text-muted-foreground">{t("SI card")}</dt>
          <dd className="tabular-nums">{row.si_card || "—"}</dd>
        </dl>
        {onDecide ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            className="mt-3"
            onClick={() => {
              setOpen(false);
              onDecide();
            }}
          >
            {t("Decision for this stage…")}
          </Button>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}

/**
 * The cards, as they are read — every round of the competition in one log.
 *
 * A series had no such screen at all: its times were typed into a box one competitor at a
 * time, so a card held to the reader had nowhere to land and nothing to say it had not. The
 * log itself is [`RoundReads`], which every format with rounds shares.
 *
 * **Every round at once, by default.** It was one page per round, which is right for a
 * mikrosprint's two and wrong for a series' five: the question this screen answers is "did
 * that card land", and the answer is the same whichever round it landed in — so a desk
 * watching a station had to guess which page the read would appear on, and a read the desk
 * had not stamped appeared on none of them. Narrowing to one round is the picker in the
 * toolbar, for the two things that really are per round: the list of who is still out, and
 * a log somebody wants to read down after the round has closed.
 *
 * Which round is on screen is **not** the same question as which round a card is *filed
 * under*. Filing is chosen in the bar and stamped as each read is recorded; this only
 * changes what is shown, and the two are different answers often enough — somebody checking
 * this morning's reads while this afternoon's are still arriving — that conflating them
 * would be how an afternoon of cards ends up in the morning.
 */
/**
 * **A read from somebody not entered for its round** (`NOT_ENTERED`): in for Saturday alone,
 * and here on Sunday with their card. The run is real and the runner is at the desk, so the
 * fix is offered where the read is — entering them for this round, after which the read
 * counts like anybody's. Whoever may record reads may do it, as they may change a card.
 */
function useEnterForRoundActions(countIn: (row: Record<string, unknown>) => void): (row: Record<string, unknown>) => RowAction[] {
  const { t, can } = useFormatHost();
  const enter = useEnterForRound();
  const move = useMoveToLikelyRound();
  return useCallback(
    (row: Record<string, unknown>) => {
      if (!can.record || !row.competitor_id) return [];
      const out: RowAction[] = [];
      if (row.result === "NOT_ENTERED" && row.stage_id) {
        out.push({
          key: "enter-for-round",
          label: t("Enter {name} for this round", { name: String(row.competitor ?? "") }),
          run: enter,
        });
      }
      // Its start puts it in another round of the day (`WrongRoundReads`).
      if (row.likely_stage) {
        out.push({
          key: "move-to-likely-round",
          label: t("Move to {round}", { round: String(row.likely_stage_name ?? "") }),
          run: move,
        });
      }
      // A clean run of another class's course (`OtherCourseReads`).
      if (row.likely_class && can.manage) {
        out.push({
          key: "count-in-likely-class",
          label: t("Count this round in {class}…", { class: String(row.likely_class_name ?? "") }),
          run: countIn,
        });
      }
      return out;
    },
    [t, can.record, can.manage, enter, move, countIn],
  );
}

export function Readouts() {
  const { t, event } = useFormatHost();
  const teamForm = useEvent(event.id).data.schema?.config?.use_teams;
  const stages = useCollection<Stage>("stages");
  const ordered = orderedStages(stages.items);
  // One round is not a choice, so it is simply the one on screen — and its Still out list
  // is the whole point of the page on a club Sunday, which would otherwise never appear.
  const only = ordered.length === 1 ? String(ordered[0]?.id ?? "") : "";
  const [chosen, setChosen] = useState(ALL);
  const round = only || (chosen === ALL ? null : chosen);
  const accept = useAcceptControls();
  // Somebody whose run fits another class's course: the rounds' dialog, on this round.
  const [moving, setMoving] = useState<MoveRequest | null>(null);
  const countIn = (row: Record<string, unknown>) =>
    setMoving({
      entry: { id: String(row.competitor_id ?? ""), name: String(row.competitor ?? "") },
      to: String(row.likely_class ?? "") || undefined,
      rounds: row.stage_id ? [String(row.stage_id)] : undefined,
    });
  const enter = useEnterForRoundActions(countIn);
  const decide = useStageDecisions();
  const decideActions = decide.rowActions;
  const acceptActions = accept.rowActions;
  const moreRowActions = useCallback(
    (row: Record<string, unknown>) => [...enter(row), ...acceptActions(row), ...decideActions(row)],
    [enter, acceptActions, decideActions],
  );

  // **The penalties column, where a round charges for a wrong control.** Nowhere else, since
  // it could only ever read zero — and a column of zeroes invites somebody to wonder what
  // would put a number in it. Asked of every round rather than the one on screen: this log is
  // of all of them at once, so a Friday that charges puts the column on the page.
  const charges = stages.items.some((stage) => (stage.penalty_seconds ?? 0) > 0);

  const picker =
    ordered.length > 1 ? (
      <Select value={chosen} onValueChange={setChosen}>
        <SelectTrigger size="sm" className="w-44">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={ALL}>{t("All stages")}</SelectItem>
          {ordered.map((stage) => (
            <SelectItem key={stage.id} value={String(stage.id)}>
              {stage.name || t("Stage")}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    ) : null;

  return (
    <div className="grid gap-3">
      {/* Above the log rather than below it: the log is long by the middle of a round, and a
          list of who has not come back is the thing somebody walks to this screen to read.
          Only for one round — "still out" across a whole series is everybody who has not run
          tomorrow yet, which is not a question anybody is asking. */}
      {moving ? <ClassMoveDialog request={moving} onClose={() => setMoving(null)} /> : null}
      {round ? <StillOut stageId={round} /> : null}
      {round ? <CollectControls stageId={round} /> : null}
      {round && teamForm === "collect" ? <TeamsMissing stageId={round} /> : null}

      {/* `stage_id`: a series' rounds are documents, so the host's own Stage column shows a
          thirty-two character id — the format carries the round's *name* instead, which is
          the column that earns its place in a log of every round at once. */}
      <RoundReads
        round={round}
        title={t("Cards read")}
        omitColumns={charges ? ["stage_id"] : ["penalties", "stage_id"]}
        // One round is every read's round: a column saying so on every row says nothing.
        hideByDefault={ordered.length > 1 ? undefined : ["stage"]}
        toolbar={
          <>
            <NotEnteredReads round={round} />
            <WrongRoundReads round={round} />
            <OtherCourseReads round={round} onCount={countIn} />
            {picker}
          </>
        }
        moreRowActions={moreRowActions}
      />
      {accept.dialog}
      {decide.dialog}
    </div>
  );
}
