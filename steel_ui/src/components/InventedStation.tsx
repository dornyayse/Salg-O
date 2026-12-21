import * as React from "react";
import { useLatest } from "@/lib/useLatest";
import {
  AstroidIcon,
  AlarmClockIcon,
  UsersIcon,
  CircleAlertIcon,
  CircleCheckIcon,
  CreditCardIcon,
  FlagIcon,
  PauseIcon,
  PlayIcon,
  RadioIcon,
  RotateCcwIcon,
  SettingsIcon,
  DicesIcon,
  PencilLineIcon,
  PlusIcon,
  XIcon,
} from "lucide-react";
import { useEvent, useSetDemoCards } from "@/api/events";
import { mirroredDocs } from "@/api/eventSync";
import { type Entry, unmatchedCard } from "@/api/inventedReads";
import { useSnackbar } from "notistack";
import { composeCardHeard, requestComposeCard } from "@/formats/composeCard";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type InventedRead,
  type Outcome,
  useInventedReads,
} from "@/api/inventedReads";
import { SportidentLogo } from "@/components/PlatformLogos";
import { InventedHistory } from "@/components/InventedHistory";
import { rememberInvented } from "@/api/inventedHistory";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/menu";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { FAMILY_NAMES, READ_FAMILIES, type ReadFamily, familyFromNumber } from "@/lib/sportident";
import { useReadoutRounds } from "@/components/ReadoutRouting";
import { OVERLAP_DEFAULTS, overlapDraw, OverlapSettings } from "@/components/InventedOverlap";
import { Switch } from "@/components/ui/switch";
import { nativeFormat } from "@/formats";
import { requestErrorText } from "@/components/RequestError";
import { useStationMode } from "@/api/stationMode";
import { type QueuedStarter, useNextStarter, useStartQueue, useStartTicksWithNotice } from "@/api/startTicks";

/**
 * A station that is not there, for an event that is not real.
 *
 * A demo event has no SI station plugged into anything, and the whole chain it exists to
 * rehearse — a card arrives, a time appears, a result moves — is the part somebody
 * practising most needs to see. So on a demo event the station picker offers one more
 * device: an invented one, which produces the reads a real station would have.
 *
 * It is deliberately *chosen* like a device rather than switched on somewhere in settings.
 * The question at the finish tent is always "which station is this screen listening to",
 * and an invented one is an answer to that question, not a different kind of thing.
 *
 * # How a read is produced
 *
 * The plugin builds the punches — it is the only thing that knows the course — and the
 * read is recorded through the ordinary readouts route, exactly as a real station's would
 * be. So what the screens downstream see is not a special case: it is a card arriving.
 */

export interface InventedStationSettings {
  /**
   * How long to wait before the next card, in seconds, as a range.
   *
   * A range rather than a number because a finish is not a metronome: cards arrive in
   * clumps and gaps, and a screen that copes with one every seven seconds exactly has not
   * been shown the case where two land together.
   */
  minSeconds: number;
  maxSeconds: number;
  /** What share of reads are a clean round. The rest went wrong somewhere. */
  correctPercent: number;
  /**
   * What share of reads come in on a card the runner was not issued.
   *
   * Their run, somebody else's stick. The read carries a number no entry holds, so the
   * event cannot match it — which is the point.
   */
  borrowedPercent: number;
  /**
   * The settings for stages that overlap (`InventedOverlap`).
   */
  format: Record<string, number>;
  /**
   * At the start, the share of runners who turn up before being called, after their start
   * minute, and not at all. The rest step in when called. See `InventedStartDock`.
   */
  startEarlyPercent: number;
  startLatePercent: number;
  startAbsentPercent: number;
  /**
   * Of those who come, the share holding a card that is not the one on their entry — a
   * borrowed stick — which the start has to give to them (`CardAtStartDialog`).
   */
  startWrongCardPercent: number;
  /**
   * Read only runners the start ticked off (started, or a late start) and whose start has
   * passed, so the finish never hears a card from somebody still in the start box.
   */
  startedOnly?: boolean;
  /**
   * Where this device kept the cards that go round before they moved onto the event
   * (`EventSummary.demo_cards`). Read once, handed up, and cleared.
   */
  cardPool?: string[];
  /**
   * Invent every card as this family, so each kind of card memory can be put through the
   * reading in turn. Unset: whatever card the draw lands on. See `useInventedReads`.
   */
  cardFamily?: ReadFamily;
  /** A read being somebody already read going again, out of a hundred (`useInventedReads`). */
  againPercent?: number;
  /** Cards not tied: name each read's runner as the desk would (`useInventedReads`). */
  assignAsDesk?: boolean;
}

export interface InventedStationState {
  /** Whether this event's screens are listening to the invented station. */
  selected: boolean;
  /** Whether it is producing reads. Selected and paused is a station standing idle. */
  running: boolean;
  settings: InventedStationSettings;
}

const DEFAULTS: InventedStationState = {
  selected: false,
  running: false,
  settings: {
    minSeconds: 7,
    maxSeconds: 15,
    correctPercent: 95,
    borrowedPercent: 5,
    // Empty here on purpose: the defaults for these are the format's, not the station's.
    format: {},
    startEarlyPercent: 5,
    startLatePercent: 10,
    startAbsentPercent: 5,
    startWrongCardPercent: 3,
    startedOnly: false,
  },
};

/** The card type choice's value for "no particular family" — Radix refuses an empty one. */
const ANY_FAMILY = "any";

const storageKey = (eventId: string) => `steel.invented-station:${eventId}`;

/**
 * The invented station's state for one event, shared by everything that draws it.
 *
 * A module-level store rather than React state: the pill in the bar, the card behind it and
 * the floating controls are in three different places in the tree, and all three have to
 * agree about whether the thing is running. Kept per device, because it is a rehearsal —
 * nobody else's screen should start producing cards because somebody here pressed play.
 */
const listeners = new Set<() => void>();
const cache = new Map<string, InventedStationState>();

function read(eventId: string): InventedStationState {
  const held = cache.get(eventId);
  if (held) return held;
  let value = DEFAULTS;
  try {
    const raw = window.localStorage.getItem(storageKey(eventId));
    if (raw) {
      const parsed = JSON.parse(raw);
      value = {
        selected: Boolean(parsed?.selected),
        running: Boolean(parsed?.running),
        settings: {
          ...DEFAULTS.settings,
          ...(parsed?.settings ?? {}),
          // Its own merge: a spread would replace the format's bag wholesale, and a device
          // that had only ever set one of its fields would lose the rest to `undefined`.
          format: { ...(parsed?.settings?.format ?? {}) },
        },
      };
    }
  } catch {
    // A device with no storage rehearses from the defaults, which is no worse than a
    // device that has never been used for this.
  }
  cache.set(eventId, value);
  return value;
}

function write(eventId: string, next: InventedStationState) {
  cache.set(eventId, next);
  try {
    window.localStorage.setItem(storageKey(eventId), JSON.stringify(next));
  } catch {
    // Not being able to remember it is not a reason to refuse to do it.
  }
  for (const listener of listeners) listener();
}

export function useInventedStation(eventId: string) {
  const state = React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => listeners.delete(onChange);
    },
    () => read(eventId),
    () => DEFAULTS,
  );

  const update = React.useCallback(
    (change: Partial<InventedStationState>) => {
      write(eventId, { ...read(eventId), ...change });
    },
    [eventId],
  );

  return {
    ...state,
    select: (selected: boolean) =>
      // Choosing it shows its toolbar and nothing more: cards start arriving when somebody
      // presses play there, not the moment the station is picked. Letting it go stops it,
      // so nothing is producing cards for an event nobody is looking at.
      update({ selected, running: false }),
    setRunning: (running: boolean) => update({ running }),
    setSettings: (settings: Partial<InventedStationSettings>) =>
      update({ settings: { ...read(eventId).settings, ...settings } }),
    /** One field of the format's own chapter, left alone by everything else here. */
    setFormatSettings: (change: Record<string, number>) => {
      const held = read(eventId).settings;
      update({ settings: { ...held, format: { ...held.format, ...change } } });
    },
  };
}

/** Somewhere between two seconds, which is what makes a finish look like a finish. */
function nextDelayMs(settings: InventedStationSettings): number {
  const min = Math.max(1, Math.min(settings.minSeconds, settings.maxSeconds));
  const max = Math.max(min, settings.maxSeconds);
  return (min + Math.random() * (max - min)) * 1000;
}

/**
 * One of the ways a run goes wrong, drawn.
 *
 * Three, because they fail differently downstream: a control missed is a mispunch, two taken
 * out of order is a mispunch a naive check misses, and a wrong post punched on the way round
 * is **not** a mispunch at all — the course was completed, and what it costs is seconds.
 */
/**
 * A run that is wrong in an ordinary round: a control missed, or two taken the wrong way
 * round. An extra punch is not one of them — it costs nothing unless the round charges for
 * it, and a "went wrong" button that read as a clean run a third of the time looked broken.
 */
function wrongOutcome(): Outcome {
  return Math.random() < 0.55 ? "missing_control" : "wrong_order";
}

/** A clean run, now and then with a stray punch on it, which is still a clean run. */
function cleanOutcome(): Outcome {
  return Math.random() < 0.15 ? "extra_control" : "clean";
}

/** Which way this read goes, from the two percentages the operator set. */
function drawOutcome(settings: InventedStationSettings): {
  outcome: Outcome;
  borrowed: boolean;
} {
  const clean = Math.random() * 100 < settings.correctPercent;
  return {
    outcome: clean ? cleanOutcome() : wrongOutcome(),
    borrowed: Math.random() * 100 < settings.borrowedPercent,
  };
}

/**
 * The controls, floating over whatever screen the operator is on.
 *
 * A station is driven while looking at something else — the finish list, the results — so
 * these do not live on a page: the automation's play and pause, three cards on demand, the
 * last card again, and the settings behind the gear.
 */
export function InventedStationDock({
  eventId,
  pluginId,
  round,
  onOpenStation,
}: {
  eventId: string;
  /** The format, which is what knows how to build a card. */
  pluginId?: string;
  /**
   * The round card reads are being filed under, so an invented one lands in the same one.
   *
   * Ignored where the *card* decides the round rather than the desk — there is no round the
   * finish is on, so there is none to follow, and the run's position on the card is what the
   * results will read back. See `Format::routes_readouts_by_run_order`.
   */
  round?: string | null;
  /** Opens the station's own setup — the dialog behind the bar's station pill. */
  onOpenStation?: () => void;
}) {
  const intl = useIntl();
  const { enqueueSnackbar } = useSnackbar();
  const station = useInventedStation(eventId);
  const canStartedOnly = nativeFormat(pluginId)?.inventsStartedOnly === true;
  // Where the stages overlap the card decides which run is which, so the station gives it its next
  // one; everywhere else the desk says the stage and each card is simply read.
  const { stages: eventRounds, byRunOrder } = useReadoutRounds(eventId);
  const stageIds = eventRounds.map((round) => round.id).join(",");
  const rounds = React.useMemo(() => (byRunOrder && stageIds ? stageIds.split(",") : []), [byRunOrder, stageIds]);
  /** The overlap's settings, as this device has them: the defaults under any answers given. */
  const formatSettings = React.useMemo(() => ({ ...OVERLAP_DEFAULTS, ...station.settings.format }), [station.settings.format]);
  const draw = byRunOrder ? overlapDraw(formatSettings) : undefined;
  const roundLabel = (id: string | null) => (byRunOrder && id ? (eventRounds.find((round) => round.id === id)?.label ?? null) : null);
  // Where cards are not tied to entries the reads are on the cards that go round, which the
  // event lists for every device rehearsing it.
  const { data: eventDoc } = useEvent(eventId);
  const tied = eventDoc.schema?.config?.cards_tied !== false;
  const cardPool = React.useMemo(() => eventDoc.demo_cards ?? [], [eventDoc.demo_cards]);
  const setCardPool = useSetDemoCards(eventId);
  // A list this device kept for itself, from before the event kept one, goes up once — onto
  // an event with none of its own — and is forgotten here either way.
  const heldHere = station.settings.cardPool;
  React.useEffect(() => {
    if (!heldHere?.length) return;
    if (!cardPool.length) setCardPool.mutate(heldHere);
    station.setSettings({ cardPool: undefined });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, for what this device held
  }, [heldHere]);
  const reads = useInventedReads(eventId, pluginId, {
    rounds,
    runsPerCard: rounds.length || eventRounds.length,
    cardPool: tied ? undefined : cardPool,
    cardFamily: station.settings.cardFamily,
    againPercent: station.settings.againPercent,
    assignAsDesk: !tied && station.settings.assignAsDesk === true,
  });
  const [settingsOpen, setSettingsOpen] = React.useState(false);
  const [last, setLast] = React.useState<InventedRead | null>(null);
  const [notice, setNotice] = React.useState<InventedRead | null>(null);
  const [exhausted, setExhausted] = React.useState(false);
  // The error itself, not a string made from it. An axios failure's `message` is "Request
  // failed with status code 400" — which is exactly the sentence that is no use: the server
  // sends the reason in the body, and the format's own refusals ("that category has no
  // course for this round", "this event is not taking card reads at the moment") are the
  // whole of what somebody needs. `requestErrorText` is what recovers them, and this used to
  // throw them away.
  const [error, setError] = React.useState<unknown>(null);
  const [busy, setBusy] = React.useState(false);

  const show = (read: InventedRead | null) => {
    if (!read) {
      // Nobody left to read. Said once and then left alone: the buttons stop doing
      // anything, and a notice that keeps reappearing on every press is nagging.
      setExhausted(true);
      return;
    }
    setExhausted(false);
    setLast(read);
    setNotice(read);
    rememberInvented(eventId, read);
  };

  // Whether there is a card to hand out at all. A card type asked for is one: the station makes
  // a card of it up (`useInventedReads`).
  const noCards = !tied && cardPool.length === 0 && !station.settings.cardFamily;
  const run = async (make: () => Promise<InventedRead | null>) => {
      if (noCards) {
        // A sentence of the station's own, shown as it is (below).
        setError(
          intl.formatMessage({
            defaultMessage: "No cards go round yet. Add some in the invented station's settings, or make up five there.",
            description: "Invented station: refusing to read because no circulating cards are listed",
          }),
        );
        return;
      }
      setBusy(true);
      setError(null);
      try {
        show(await make());
      } catch (e) {
        setError(e);
      } finally {
        setBusy(false);
      }
  };
  // The timer's way in: this render's `run`, without the timer being re-armed when it changes.
  const runFromTimer = React.useEffectEvent(run);

  // The mark over the buttons fades on its own: it is a card going past, not a message
  // waiting to be dealt with.
  React.useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 6000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  // The automation. One timer, re-armed with a fresh delay after every card, so the gaps
  // vary the way a finish's do — rather than one interval that fires on a grid.
  const settings = station.settings;
  const mode = useStationMode();
  const runningRef = useLatest(station.running);
  React.useEffect(() => {
    // At the start the dock plays the start's queue instead — see `InventedStartDock`.
    if (!station.selected || !station.running || !pluginId || mode !== "readout") return;
    let cancelled = false;
    let timer = 0;

    const arm = () => {
      timer = window.setTimeout(async () => {
        if (cancelled || !runningRef.current) return;
        const draw = drawOutcome(settings);
        await runFromTimer(() =>
          reads.invent({
            ...draw,
            round,
            startedOnly: canStartedOnly && settings.startedOnly,
            ...(byRunOrder ? overlapDraw(formatSettings) : {}),
          }),
        );
        if (!cancelled) arm();
      }, nextDelayMs(settings));
    };
    arm();

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // `reads` and `run` are stable for the life of one event; re-arming on every render
    // would reset the delay before it ever elapsed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [station.selected, station.running, pluginId, round, settings.minSeconds, settings.maxSeconds, settings.correctPercent, settings.borrowedPercent, settings.startedOnly, canStartedOnly, byRunOrder, formatSettings, mode]);

  if (!station.selected) return null;
  if (mode === "start") return <InventedStartDock eventId={eventId} station={station} onOpenStation={onOpenStation} />;

  const iconButton = (
    label: string,
    icon: React.ReactNode,
    onClick: () => void,
    variant: "ghost" | "default" | "secondary" = "ghost",
  ) => (
    <Button
      type="button"
      size="sm"
      variant={variant}
      className="size-9 rounded-full"
      disabled={busy}
      onClick={onClick}
      aria-label={label}
      title={label}
    >
      {icon}
    </Button>
  );

  return (
    <>
      <div className="pointer-events-auto flex flex-col items-end gap-2">
        {/* The card that just went past: who it was, how it went, and — when the stick was
            not theirs — whose run it *really* is, which is the one fact the event itself
            cannot work out. */}
        {notice ? (
          <div className="max-w-72 rounded-md border bg-background/95 px-3 py-2 text-xs shadow-lg backdrop-blur">
            <div className="flex items-center gap-2">
              <RadioIcon className="size-3.5 shrink-0 text-emerald-500" aria-hidden />
              <span className="font-medium tabular-nums">{notice.cardNumber}</span>
              {/* Which run of that card this was. The event works it out from the punch
                  times, so seeing it named here is how somebody checks that it agreed. */}
              {roundLabel(notice.round) ? (
                <span className="rounded bg-muted px-1.5 py-0.5">
                  {roundLabel(notice.round)}
                </span>
              ) : null}
              {notice.borrowed ? (
                <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-amber-600 dark:text-amber-400">
                  <FormattedMessage
                    defaultMessage="not their card"
                    description="Badge on an invented read taken on a borrowed card"
                  />
                </span>
              ) : null}
            </div>
            {/* Whose run it was.

                On a borrowed card this needs saying twice over, because the two facts point
                opposite ways and the notice used to show only one of them: the read that
                landed belongs to **nobody** — no entry holds that number, and the finish is
                about to say so — while the run itself was somebody's, which is a thing only
                this station knows and the event cannot work out. Naming the runner with
                nothing around it read as an assignment, and the read looked assigned when it
                is exactly the case built to be unassignable. */}
            {notice.borrowed ? (
              <>
                <p className="mt-0.5">
                  <FormattedMessage
                    defaultMessage="No entry holds this card, so it landed with no runner against it."
                    description="Notice on a borrowed invented read: what the event sees"
                  />
                </p>
                {/* A run on a course by nobody entered (cards not tied, nobody left) has nobody
                    to name: the desk adds whoever it was. */}
                {notice.competitorName ? (
                <p className="text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="It was really {who}, which only this station knows."
                    description="Notice on a borrowed invented read: whose run it actually was"
                    values={{
                      who: [notice.competitorName, notice.categoryName]
                        .filter(Boolean)
                        .join(" · "),
                    }}
                  />
                </p>
                ) : null}
              </>
            ) : (
              <p className="mt-0.5 text-muted-foreground">
                {[notice.competitorName, notice.categoryName].filter(Boolean).join(" · ")}
              </p>
            )}
            <p className="text-muted-foreground">{notice.note}</p>
          </div>
        ) : null}

        {exhausted ? (
          <div className="max-w-72 rounded-md border bg-background/95 px-3 py-2 text-xs text-muted-foreground shadow-lg backdrop-blur">
            <FormattedMessage
              defaultMessage="Everybody entered has handed a card in. Invent more entries to keep going."
              description="Notice when the invented station has nobody left to read"
            />
          </div>
        ) : null}

        {error ? (
          <div className="max-w-72 rounded-md border border-destructive/40 bg-background/95 px-3 py-2 text-xs text-destructive shadow-lg backdrop-blur">
            {typeof error === "string" ? error : requestErrorText(error, intl)}
          </div>
        ) : null}

        <div
          className="flex items-center gap-1 rounded-full border border-dashed border-demo bg-background/95 p-1 shadow-lg backdrop-blur"
          role="group"
          aria-label={intl.formatMessage({
            defaultMessage: "Invented station",
            description: "Label of the floating invented-station controls",
          })}
        >
          <StationMark onOpen={onOpenStation}>
            <AstroidIcon className="size-4 text-demo" aria-hidden />
            <SportidentLogo className="size-4" />
          </StationMark>

          {iconButton(
            intl.formatMessage({
              defaultMessage: "Invented station settings",
              description: "Label of the settings button on the invented-station controls",
            }),
            <SettingsIcon className="size-4" aria-hidden />,
            () => setSettingsOpen(true),
          )}

          <InventedHistory eventId={eventId} roundLabel={roundLabel} />

          {iconButton(
            station.running
              ? intl.formatMessage({
                  defaultMessage: "Pause the invented station",
                  description: "Label of the pause button on the invented-station controls",
                })
              : intl.formatMessage({
                  defaultMessage: "Start the invented station",
                  description: "Label of the start button on the invented-station controls",
                }),
            station.running ? (
              <PauseIcon className="size-4" aria-hidden />
            ) : (
              <PlayIcon className="size-4" aria-hidden />
            ),
            () => station.setRunning(!station.running),
            station.running ? "secondary" : "default",
          )}

          {/* A card put together by hand: whose, which course, how it went, punch by punch
              (`formats/AddReadout`, which the format's screens hold). */}
          {iconButton(
            intl.formatMessage({
              defaultMessage: "Put a card together",
              description: "Label of the compose-a-card button on the invented-station controls",
            }),
            <PencilLineIcon className="size-4" aria-hidden />,
            () => {
              if (composeCardHeard()) requestComposeCard();
              else
                enqueueSnackbar(
                  intl.formatMessage({
                    defaultMessage: "Open one of the race's pages first — the readout list, for instance.",
                    description: "Notice when the card composer is asked for on a page that cannot show it",
                  }),
                  { variant: "info" },
                );
            },
          )}

          {/* One clean round. */}
          {iconButton(
            intl.formatMessage({
              defaultMessage: "Read a clean run",
              description: "Label of the clean-run button on the invented-station controls",
            }),
            <CircleCheckIcon className="size-4" aria-hidden />,
            () =>
              void run(() =>
                // A card by hand is still drawn from both queues, so pressing this on a
                // two-round event reads out finals as well as qualifications.
                reads.invent({
                  startedOnly: canStartedOnly && settings.startedOnly,
                  outcome: "clean",
                  round,
                  // Only the queue this draws from, not the wrong controls: those are for
                  // the automation to sprinkle in, and a button labelled "clean run" that
                  // sometimes produced a charged one would be lying.
                  secondRunPercent: draw?.secondRunPercent,
                }),
              ),
          )}

          {/* One that went wrong: a control missed, two taken out of order, or the wrong post
              punched on the way round — which is the only one of the three that finishes the
              course, and so the only one that can be charged rather than disqualified. */}
          {iconButton(
            intl.formatMessage({
              defaultMessage: "Read a run that went wrong",
              description: "Label of the mispunch button on the invented-station controls",
            }),
            <CircleAlertIcon className="size-4" aria-hidden />,
            () =>
              void run(() =>
                reads.invent({
                  startedOnly: canStartedOnly && settings.startedOnly,
                  // Already a wrong one, drawn here rather than left to the format: which of
                  // the three it is decides what the *results* have to cope with, and that
                  // is what somebody pressing this is looking at.
                  outcome: wrongOutcome(),
                  round,
                  secondRunPercent: draw?.secondRunPercent,
                }),
              ),
          )}

          {/* **The cards a finish meets less often**, one press each from one menu: on a card
              they were never issued, retired, with no start punch, empty, nobody's — and,
              where a card is run more than once, a final that picked up penalties
              (`secondRunPercent: 100` draws from those back for it). Two buttons before, and
              four kinds that only the percentages or nothing at all could produce. */}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                className="size-9 rounded-full"
                disabled={busy}
                aria-label={intl.formatMessage({
                  defaultMessage: "Read another kind of card",
                  description: "Label of the menu of less common cards on the invented-station controls",
                })}
                title={intl.formatMessage({
                  defaultMessage: "Read another kind of card",
                  description: "Label of the menu of less common cards on the invented-station controls",
                })}
              >
                <CreditCardIcon className="size-4" aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" side="top">
              {(
                [
                  // Not where cards are not tied: there every run is on "a different card".
                  ...(tied
                    ? [
                        {
                          key: "borrowed",
                          label: intl.formatMessage({
                            defaultMessage: "Read a run on a different card",
                            description: "Label of the borrowed-card button on the invented-station controls",
                          }),
                          make: { outcome: "clean" as Outcome, borrowed: true },
                        },
                      ]
                    : []),
                  {
                    key: "no_finish",
                    label: intl.formatMessage({ defaultMessage: "Retired: no finish punch", description: "Invented station: a card with no finish punch" }),
                    make: { outcome: "no_finish" as Outcome },
                  },
                  {
                    key: "no_start_punch",
                    label: intl.formatMessage({ defaultMessage: "No start punch on the card", description: "Invented station: a card with no start punch" }),
                    make: { outcome: "no_start_punch" as Outcome },
                  },
                  {
                    key: "empty_card",
                    label: intl.formatMessage({ defaultMessage: "An empty card", description: "Invented station: a card with nothing on it" }),
                    make: { outcome: "empty_card" as Outcome },
                  },
                  {
                    key: "unknown_card",
                    label: intl.formatMessage({ defaultMessage: "A card nobody entered", description: "Invented station: a card no entry holds, with a run nobody made" }),
                    make: { outcome: "unknown_card" as Outcome },
                  },
                  ...(rounds.length > 1
                    ? [
                        {
                          key: "charged",
                          label: intl.formatMessage({
                            defaultMessage: "Read a final that picked up penalties",
                            description: "Label of the charged-final button on the invented-station controls",
                          }),
                          make: { outcome: "extra_control" as Outcome, secondRunPercent: 100 },
                        },
                      ]
                    : []),
                ] as { key: string; label: string; make: { outcome: Outcome; borrowed?: boolean; secondRunPercent?: number } }[]
              ).map((kind) => (
                <DropdownMenuItem
                  key={kind.key}
                  onSelect={() =>
                    void run(() => reads.invent({ startedOnly: canStartedOnly && settings.startedOnly, round, ...kind.make }))
                  }
                >
                  {kind.label}
                </DropdownMenuItem>
              ))}
            </DropdownMenuContent>
          </DropdownMenu>

          {/* The same stick, twice — what happens when somebody reads a card again. */}
          {iconButton(
            intl.formatMessage({
              defaultMessage: "Read the last card again",
              description: "Label of the repeat button on the invented-station controls",
            }),
            <RotateCcwIcon className="size-4" aria-hidden />,
            () => {
              if (last) void run(() => reads.repeat(last));
            },
          )}
        </div>
      </div>

      <Dialog open={settingsOpen} onOpenChange={setSettingsOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              <FormattedMessage
                defaultMessage="Invented station"
                description="Heading of the invented-station settings dialog"
              />
            </DialogTitle>
            <DialogDescription>
              <FormattedMessage
                defaultMessage="A station that is not there, producing the card reads a real one would. Only on a demo event, and only on this device."
                description="Explanation in the invented-station settings dialog"
              />
            </DialogDescription>
          </DialogHeader>

          <InventedStationSettings eventId={eventId} pluginId={pluginId} />

        </DialogContent>
      </Dialog>
    </>
  );
}

/**
 * The invented station at the start: the cards a start would hear, in the order runners are
 * due — the next one drawn and not yet ticked off, a card nobody holds, or the start played
 * against the clock. Each goes through the same tick a real card at the start does
 * (`api/startTicks`), so the Start check screen fills in exactly as it would on the day.
 *
 * **Played, it follows the clock.** Each runner is given a fate once, a few minutes before
 * being called: most step in when called, some come early (and are sent back, or let in,
 * in the dialog a real early card brings up), some after their minute, and some never come
 * — so the end of a start always has somebody to mark absent.
 */
/** How far ahead of a runner's call their fate is drawn: as far as an early one can be early. */
const EARLY_UP_TO = 5 * 60;
/** How often the played start looks at the clock. */
const START_TICK_MS = 1000;

/** When somebody arrives, in seconds after the round's midnight, or `null` for never. */
/** A card number no entry holds: what a borrowed or hired stick reads as. */
const strangeCard = () => String(900000 + Math.floor(Math.random() * 99999));

/** Never fewer than this share stay away: a played start always leaves somebody to mark DNS. */
const MIN_ABSENT_PERCENT = 1;

/**
 * The invented station's settings: the pace and the share of clean runs, what overlapping stages
 * ask, and the cards that go round. The dock's gear opens them in a dialog; the
 * station card's Demo panel shows them in place.
 */
export function InventedStationSettings({ eventId, pluginId }: { eventId: string; pluginId?: string }) {
  const station = useInventedStation(eventId);
  const settings = station.settings;
  const { byRunOrder } = useReadoutRounds(eventId);
  const canStartedOnly = nativeFormat(pluginId)?.inventsStartedOnly === true;
  const formatSettings = React.useMemo(() => ({ ...OVERLAP_DEFAULTS, ...station.settings.format }), [station.settings.format]);
  const { data: eventDoc } = useEvent(eventId);
  const tied = eventDoc.schema?.config?.cards_tied !== false;
  const cardPool = React.useMemo(() => eventDoc.demo_cards ?? [], [eventDoc.demo_cards]);
  const setCardPool = useSetDemoCards(eventId);
  return (
    <div className="grid gap-4">
      <div className="grid gap-1.5">
        <Label className="text-xs">
          <FormattedMessage
            defaultMessage="Seconds between cards"
            description="Label of the invented station's interval range"
          />
        </Label>
        <div className="flex items-center gap-2">
          <Input
            type="number"
            min="1"
            max="600"
            className="h-9 w-24"
            value={String(settings.minSeconds)}
            onChange={(e) =>
              station.setSettings({ minSeconds: Number(e.currentTarget.value) || 1 })
            }
          />
          <span className="text-sm text-muted-foreground">–</span>
          <Input
            type="number"
            min="1"
            max="600"
            className="h-9 w-24"
            value={String(settings.maxSeconds)}
            onChange={(e) =>
              station.setSettings({ maxSeconds: Number(e.currentTarget.value) || 1 })
            }
          />
        </div>
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Drawn from this range each time, so cards clump and thin out as at a finish."
            description="Hint under the invented station's interval range"
          />
        </p>
      </div>

      <div className="grid gap-1.5">
        <Label className="text-xs">
          <FormattedMessage
            defaultMessage="Clean runs (%)"
            description="Label of the invented station's correct percentage"
          />
        </Label>
        <Input
          type="number"
          min="0"
          max="100"
          className="h-9 w-24"
          value={String(settings.correctPercent)}
          onChange={(e) =>
            station.setSettings({ correctPercent: Number(e.currentTarget.value) || 0 })
          }
        />
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="The rest miss a control, swap two, or punch one that is on no course."
            description="Hint under the invented station's correct percentage"
          />
        </p>
      </div>

      {byRunOrder ? <OverlapSettings values={formatSettings} onChange={station.setFormatSettings} /> : null}

      {/* What a rehearsal seldom changes: one line until asked for. */}
      <details className="rounded-md border px-3 py-2">
        <summary className="cursor-pointer text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="Card type, borrowed cards, second runs" description="Invented station settings: the fold holding the less common settings" />
        </summary>
        <div className="mt-3 grid gap-4">
      <div className="grid gap-1.5">
        <Label htmlFor="invented-card-family" className="text-xs">
          <FormattedMessage
            defaultMessage="Card type"
            description="Label of the invented station's choice of SI card family"
          />
        </Label>
        <Select
          value={settings.cardFamily ?? ANY_FAMILY}
          onValueChange={(value) =>
            station.setSettings({ cardFamily: value === ANY_FAMILY ? undefined : (value as ReadFamily) })
          }
        >
          <SelectTrigger id="invented-card-family" size="sm" className="w-48">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ANY_FAMILY}>
              <FormattedMessage
                defaultMessage="Whatever card is drawn"
                description="Invented station card type: no particular SI card family"
              />
            </SelectItem>
            {READ_FAMILIES.map((family) => (
              <SelectItem key={family} value={family}>
                {FAMILY_NAMES[family]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Every card is made as this type and read from its own memory layout."
            description="Hint under the invented station's card type choice"
          />
        </p>
      </div>

      {/* Where cards are not tied to entries every card is one nobody registered. */}
      {tied ? (
      <div className="grid gap-1.5">
        <Label className="text-xs">
          <FormattedMessage
            defaultMessage="Ran with a different card than registered (%)"
            description="Label of the invented station's borrowed-card percentage"
          />
        </Label>
        <Input
          type="number"
          min="0"
          max="100"
          className="h-9 w-24"
          value={String(settings.borrowedPercent)}
          onChange={(e) =>
            station.setSettings({ borrowedPercent: Number(e.currentTarget.value) || 0 })
          }
        />
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Their run on a card no entry holds: the finish has to ask whose it was."
            description="Hint under the invented station's borrowed-card percentage"
          />
        </p>
      </div>
      ) : null}

      <div className="grid gap-1.5">
        <Label className="text-xs">
          <FormattedMessage
            defaultMessage="Runners going again (%)"
            description="Label of the invented station's share of reads that are somebody already read running again"
          />
        </Label>
        <Input
          type="number"
          min="0"
          max="100"
          className="h-9 w-24"
          value={String(settings.againPercent ?? 0)}
          onChange={(e) =>
            station.setSettings({ againPercent: Number(e.currentTarget.value) || 0 })
          }
        />
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Somebody already read runs again; which run counts is the round's rule."
            description="Hint under the invented station's going-again percentage"
          />
        </p>
      </div>
        </div>
      </details>

      {tied ? null : (
        <div className="flex items-center gap-2">
          <Switch
            id="invented-assign-as-desk"
            checked={settings.assignAsDesk === true}
            onCheckedChange={(on) => station.setSettings({ assignAsDesk: on })}
          />
          <Label htmlFor="invented-assign-as-desk" className="text-xs">
            <FormattedMessage
              defaultMessage="Name each read's runner, as the desk would"
              description="Label of the invented station's switch assigning every invented read to the runner who ran it, where cards are not tied to entries"
            />
          </Label>
        </div>
      )}

      {tied ? null : (
        <CardPoolSettings
          eventId={eventId}
          pool={cardPool}
          onChange={(next) => setCardPool.mutate(next)}
          error={setCardPool.error}
        />
      )}

      {canStartedOnly ? (
        <div className="grid gap-1.5">
          <div className="flex items-center gap-2">
            <Switch
              id="invented-started-only"
              checked={settings.startedOnly === true}
              onCheckedChange={(on) => station.setSettings({ startedOnly: on })}
            />
            <Label htmlFor="invented-started-only" className="text-xs">
              <FormattedMessage
                defaultMessage="Only runners who have started"
                description="Label of the invented station's switch reading only runners the start ticked off"
              />
            </Label>
          </div>
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Cards only from runners ticked off as started on the Start check screen, once their start time has passed — and each finishes before now."
              description="Hint under the invented station's started-only switch"
            />
          </p>
        </div>
      ) : null}
    </div>
  );
}

/**
 * When somebody arrives, in seconds after the round's midnight, or `null` for never.
 * `absent` is decided by the caller, evenly rather than by the dice — see the dock.
 */
function drawArrival(
  runner: QueuedStarter,
  settings: InventedStationSettings,
  now: number,
  absent: boolean,
): number | null {
  if (absent) return null;
  const roll = Math.random() * 100;
  const early = settings.startEarlyPercent;
  const late = early + settings.startLatePercent;
  let at: number;
  if (roll < early) at = runner.calledAt - 60 - Math.random() * (EARLY_UP_TO - 60);
  else if (roll < late) at = runner.startsAt + 20 + Math.random() * 220;
  // Stepping in: the card goes to the box two to ten seconds after the call, as it does.
  else at = runner.calledAt + 2 + Math.random() * 8;
  // Already behind when the start was opened: they come now, a few seconds apart, rather
  // than all at once or not at all.
  return at < now ? now + 2 + Math.random() * 8 : at;
}

interface Fate {
  /** When they hold the card to the box next; `null` once they have, or if they never will. */
  at: number | null;
  /** Whether they were drawn as never coming — the absent the start check is left with. */
  absent: boolean;
}

/**
 * The dock's own marks — the demo's, and the device's — as the button that opens the station's
 * setup, so the toolbar leads to the real thing it stands in for.
 */
function StationMark({ onOpen, children }: { onOpen?: () => void; children: React.ReactNode }) {
  const intl = useIntl();
  if (!onOpen) {
    return (
      <span className="flex items-center gap-1 pr-1 pl-2" aria-hidden>
        {children}
      </span>
    );
  }
  const label = intl.formatMessage({ defaultMessage: "Timing station", description: "Heading of the station card" });
  return (
    <Button
      type="button"
      size="sm"
      variant="ghost"
      className="h-9 gap-1 rounded-full px-2.5"
      onClick={onOpen}
      aria-label={label}
      title={label}
    >
      {children}
    </Button>
  );
}

function InventedStartDock({
  eventId,
  station,
  onOpenStation,
}: {
  eventId: string;
  station: ReturnType<typeof useInventedStation>;
  onOpenStation?: () => void;
}) {
  const intl = useIntl();
  const { enqueueSnackbar } = useSnackbar();
  const tick = useStartTicksWithNotice(eventId);
  const nextStarter = useNextStarter(eventId);
  const queue = useStartQueue(eventId);
  const [busy, setBusy] = React.useState(false);
  const [settingsOpen, setSettingsOpen] = React.useState(false);

  /** The next runner due, or — `early` — one who has not been called yet. */
  const next = React.useCallback(
    async (early = false) => {
      const found = await nextStarter({ early });
      if (found.card) await tick(found.card);
      return found;
    },
    [nextStarter, tick],
  );

  const stranger = () => tick(strangeCard());

  const press = async (work: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await work();
    } finally {
      setBusy(false);
    }
  };

  /** Each runner's fate, by round and runner: drawn once, kept across a pause. */
  const fates = React.useRef(new Map<string, Fate>());
  /** The absent share owed so far, in percent of a runner; starts anywhere, so it is not always the n-th. */
  const absentCredit = React.useRef<number | null>(null);
  const runningRef = useLatest(station.running);
  const settings = station.settings;
  const settingsRef = useLatest(settings);
  React.useEffect(() => {
    if (!station.running) return;
    let cancelled = false;
    let working = false;
    const step = async () => {
      if (cancelled || working || !runningRef.current) return;
      working = true;
      try {
        const { stageId, now, waiting } = await queue();
        if (!stageId) return;
        let pending = 0;
        const due: { runner: QueuedStarter; fate: Fate }[] = [];
        for (const runner of waiting) {
          const key = `${stageId}:${runner.competitorId}`;
          let fate = fates.current.get(key);
          if (!fate && runner.calledAt - EARLY_UP_TO <= now) {
            // **Absent by quota, not by the dice**: the share accumulates runner by runner
            // and every time it passes a whole one, that runner stays away. Dice can draw
            // nobody absent in a short start, and a start with no absentee never shows what
            // the start check does with one.
            const credit =
              (absentCredit.current ?? Math.random() * 100) +
              Math.max(MIN_ABSENT_PERCENT, settingsRef.current.startAbsentPercent);
            const absent = credit >= 100;
            absentCredit.current = absent ? credit - 100 : credit;
            const at = drawArrival(runner, settingsRef.current, now, absent);
            fate = { at, absent: at === null };
            fates.current.set(key, fate);
          }
          if (!fate) pending += 1;
          else if (fate.at !== null) {
            pending += 1;
            if (fate.at <= now) due.push({ runner, fate });
          }
        }
        due.sort((a, b) => (a.fate.at ?? 0) - (b.fate.at ?? 0));
        for (const { runner, fate } of due) {
          if (cancelled || !runningRef.current) break;
          // A borrowed stick: their run, a number nobody's entry holds. The start is asked
          // whose it is, and they are theirs to find — the automation does not come back.
          const borrowed = Math.random() * 100 < settingsRef.current.startWrongCardPercent;
          const result = await tick(borrowed ? strangeCard() : runner.card);
          // Sent back for being early, they come again when they are called.
          fate.at =
            result?.kind === "early" ? Math.max(now, runner.calledAt) + Math.random() * 30 : null;
        }
        // Everybody who is coming has come: the start is over, and so is the automation.
        // Those drawn absent are left for the start check to mark.
        if (pending === 0 && due.length === 0) station.setRunning(false);
      } catch {
        // A failed look at the clock is retried on the next one.
      } finally {
        working = false;
      }
    };
    void step();
    const timer = window.setInterval(() => void step(), START_TICK_MS);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
    // `queue`, `tick` and `station` are stable enough for one run; re-arming on every render
    // would look at the clock far more often than it changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [station.running, eventId]);

  const percent = (
    key: "startEarlyPercent" | "startLatePercent" | "startAbsentPercent" | "startWrongCardPercent",
    label: React.ReactNode,
    min = 0,
  ) => (
    <div className="grid gap-1.5">
      <Label className="text-xs">{label}</Label>
      <Input
        type="number"
        min={String(min)}
        max="100"
        className="h-9 w-24"
        value={String(Math.max(min, settings[key]))}
        onChange={(e) =>
          station.setSettings({ [key]: Math.max(min, Math.min(100, Number(e.currentTarget.value) || 0)) })
        }
      />
    </div>
  );
  const onTime = Math.max(
    0,
    100 -
      settings.startEarlyPercent -
      settings.startLatePercent -
      Math.max(MIN_ABSENT_PERCENT, settings.startAbsentPercent),
  );

  const button = (label: string, icon: React.ReactNode, onClick: () => void, variant: "ghost" | "default" | "secondary" = "ghost") => (
    <Button
      type="button"
      size="sm"
      variant={variant}
      className="size-9 rounded-full"
      disabled={busy}
      onClick={onClick}
      aria-label={label}
      title={label}
    >
      {icon}
    </Button>
  );

  return (
    <div className="pointer-events-auto flex flex-col items-end gap-2">
      <div
        className="flex items-center gap-1 rounded-full border border-dashed border-demo bg-background/95 p-1 shadow-lg backdrop-blur"
        role="group"
        aria-label={intl.formatMessage({
          defaultMessage: "Invented station at the start",
          description: "Label of the floating invented-station controls in start check mode",
        })}
      >
        <StationMark onOpen={onOpenStation}>
          <AstroidIcon className="size-4 text-demo" aria-hidden />
          <FlagIcon className="size-4 text-demo" aria-hidden />
        </StationMark>
        {button(
          station.running
            ? intl.formatMessage({
                defaultMessage: "Pause the invented station",
                description: "Label of the pause button on the invented-station controls",
              })
            : intl.formatMessage({
                defaultMessage: "Start the invented station",
                description: "Label of the start button on the invented-station controls",
              }),
          station.running ? <PauseIcon className="size-4" aria-hidden /> : <PlayIcon className="size-4" aria-hidden />,
          () => station.setRunning(!station.running),
          station.running ? "secondary" : "default",
        )}
        {button(
          intl.formatMessage({
            defaultMessage: "The next runner due arrives at the start",
            description: "Label of the button ticking off the next runner due at the start",
          }),
          <CircleCheckIcon className="size-4" aria-hidden />,
          () =>
            void press(async () => {
              const found = await next();
              if (!found.card)
                enqueueSnackbar(
                  found.left === 0
                    ? intl.formatMessage({
                        defaultMessage: "Everybody in this round has been through the start",
                        description: "Notice: the invented start has nobody left",
                      })
                    : intl.formatMessage({
                        defaultMessage: "Nobody has been called yet",
                        description: "Notice: the invented start has nobody due at this minute",
                      }),
                  { variant: "info" },
                );
            }),
        )}
        {button(
          intl.formatMessage({
            defaultMessage: "A runner arrives before being called",
            description: "Label of the button bringing a runner to the start too early",
          }),
          <AlarmClockIcon className="size-4" aria-hidden />,
          () =>
            void press(async () => {
              const found = await next(true);
              if (!found.card)
                enqueueSnackbar(
                  intl.formatMessage({
                    defaultMessage: "Nobody starts late enough to arrive early",
                    description: "Notice: the invented start has nobody who could arrive early",
                  }),
                  { variant: "info" },
                );
            }),
        )}
        {button(
          intl.formatMessage({
            defaultMessage: "A runner of another lane arrives",
            description: "Label of the button bringing a runner to a start lane their class is not in",
          }),
          <UsersIcon className="size-4" aria-hidden />,
          () =>
            void press(async () => {
              const found = await nextStarter({ otherLane: true });
              if (found.card) await tick(found.card);
              else
                enqueueSnackbar(
                  intl.formatMessage({
                    defaultMessage: "Choose a start lane on the Start check screen first, with somebody of another lane still to start",
                    description: "Notice: the invented start has nobody of another start lane to bring",
                  }),
                  { variant: "info" },
                );
            }),
        )}
        {button(
          intl.formatMessage({
            defaultMessage: "A card nobody holds at the start",
            description: "Label of the button bringing an unknown card to the start",
          }),
          <CreditCardIcon className="size-4" aria-hidden />,
          () => void press(stranger),
        )}
        {button(
          intl.formatMessage({
            defaultMessage: "Settings of the invented start",
            description: "Label of the settings button on the invented start controls",
          }),
          <SettingsIcon className="size-4" aria-hidden />,
          () => setSettingsOpen(true),
        )}
      </div>

      <Dialog open={settingsOpen} onOpenChange={setSettingsOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              <FormattedMessage
                defaultMessage="Invented start"
                description="Heading of the invented start settings dialog"
              />
            </DialogTitle>
            <DialogDescription>
              <FormattedMessage
                defaultMessage="Played, runners come to the start by the clock: most hold their card to the box two to ten seconds after being called, the rest as set here. Those who never come are left for you, or for the automatic DNS, to mark."
                description="Explanation in the invented start settings dialog"
              />
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-4">
            {percent(
              "startEarlyPercent",
              <FormattedMessage
                defaultMessage="Arrive before being called (%)"
                description="Label of the invented start's early percentage"
              />,
            )}
            {percent(
              "startLatePercent",
              <FormattedMessage
                defaultMessage="Arrive after their start minute (%)"
                description="Label of the invented start's late percentage"
              />,
            )}
            {percent(
              "startAbsentPercent",
              <FormattedMessage
                defaultMessage="Never come (%)"
                description="Label of the invented start's absent percentage"
              />,
              MIN_ABSENT_PERCENT,
            )}
            {percent(
              "startWrongCardPercent",
              <FormattedMessage
                defaultMessage="Come with a card that is not theirs (%)"
                description="Label of the invented start's share of runners holding a borrowed card"
              />,
            )}
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Step in when called: {percent}%"
                description="The share of invented runners arriving on time, what the other three leave"
                values={{ percent: onTime }}
              />
            </p>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}

/**
 * The cards that go round, on an event whose cards are not tied to entries: added by number,
 * removed, or five made up at once — numbers no entry holds and the list does not have yet.
 */
function CardPoolSettings({
  eventId,
  pool,
  onChange,
  error,
}: {
  eventId: string;
  pool: string[];
  onChange: (next: string[]) => void;
  error: unknown;
}) {
  const intl = useIntl();
  const [typed, setTyped] = React.useState("");
  const add = () => {
    const card = typed.trim();
    if (!/^\d+$/.test(card) || pool.includes(card)) return;
    onChange([...pool, card]);
    setTyped("");
  };
  const makeUp = () => {
    const entries = mirroredDocs<Entry>(eventId, "competitors") ?? [];
    const next = [...pool];
    // `unmatchedCard` keeps clear of every entry's card; the list as it grows is passed as
    // entries too, so it keeps clear of itself.
    for (let i = 0; i < 5; i += 1)
      next.push(
        unmatchedCard([
          ...entries,
          ...next.map((si_card) => ({ id: "", si_card })),
        ]),
      );
    onChange(next);
  };
  return (
    <div className="grid gap-1.5">
      <Label className="text-xs">
        <FormattedMessage
          defaultMessage="Cards that go round"
          description="Label of the invented station's list of circulating SI cards"
        />
      </Label>
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="Cards here belong to no entry. Every run is read on one of them, drawn at random, and the desk says whose it was. The list is the event's: every device rehearsing it uses the same cards."
          description="Hint under the invented station's list of circulating SI cards"
        />
      </p>
      {error ? (
        <p className="text-xs text-destructive" role="alert">
          {requestErrorText(error, intl)}
        </p>
      ) : null}
      {pool.length ? (
        <ul className="flex flex-wrap gap-1.5">
          {pool.map((card) => (
            <li
              key={card}
              className="flex items-center gap-1 rounded-md border px-2 py-0.5 font-mono text-xs"
            >
              <span className="text-muted-foreground">{FAMILY_NAMES[familyFromNumber(Number(card))] ?? "?"}</span>
              {card}
              <button
                type="button"
                className="cursor-pointer text-muted-foreground hover:text-foreground"
                aria-label={intl.formatMessage(
                  {
                    defaultMessage: "Remove card {card}",
                    description:
                      "Removes one circulating SI card from the invented station's list",
                  },
                  { card },
                )}
                onClick={() => onChange(pool.filter((c) => c !== card))}
              >
                <XIcon className="size-3" aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <Input
          inputMode="numeric"
          className="h-9 w-32"
          value={typed}
          placeholder={intl.formatMessage({
            defaultMessage: "Card number",
            description:
              "Placeholder of the invented station's field for adding a circulating SI card",
          })}
          onChange={(e) => setTyped(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") add();
          }}
        />
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={add}
          disabled={!/^\d+$/.test(typed.trim())}
        >
          <PlusIcon className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Add"
            description="Adds a circulating SI card to the invented station's list"
          />
        </Button>
        <Button type="button" size="sm" variant="outline" onClick={makeUp}>
          <DicesIcon className="size-4" aria-hidden />
          <FormattedMessage
            defaultMessage="Make up 5 cards"
            description="Adds five made-up SI card numbers to the invented station's list of circulating cards"
          />
        </Button>
      </div>
    </div>
  );
}
