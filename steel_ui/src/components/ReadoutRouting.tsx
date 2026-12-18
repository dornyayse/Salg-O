import { useEffect, useRef } from "react";
import { FormattedMessage } from "react-intl";

import { canManage, useEvent, useSetReadoutRouting } from "@/api/events";
import { usePluginCollection, useEventPlugins } from "@/api/plugins";
import { useFormatTranslators } from "@/formats/catalog";
import { Button } from "@/components/ui/button";
import { orderedStages } from "@/lib/stageOrder";
import { cn } from "@/lib/utils";

/**
 * One round a card read could be filed under.
 *
 * `translate` is the whole reason this is not just a `StageSpec`. A declared round's label
 * is one of the format's own strings and is rendered through the format's catalogue; a
 * round that is a **row** is called whatever somebody typed into the stages grid this
 * morning, and putting a person's text through a translator either finds nothing and looks
 * broken or finds something and renames their race.
 */
export interface Round {
  id: string;
  label: string;
  translate: boolean;
  /** The day it runs, where the round is a row that says (a stage race's days). */
  date?: string;
}

/**
 * The rounds a card read could be filed under, and the format that declared them.
 *
 * Shared with the gate that holds reads back when none has been chosen
 * (`ChooseRoundOnCardRead`), because "is there a question to answer here" must be one
 * answer: a gate that blocked on a format the picker offers nothing for would be a modal
 * with no way out of it.
 *
 * **A round is not always a declaration.** A stage race's rounds are its days, which are
 * documents rather than anything the format could name in its source, so a stage may point
 * at the collection they live in (`rounds_from`) and the rows become the rounds. Everything
 * downstream is unchanged: a round has an id, that id is what `active_stage` holds, and it
 * is what each card read is stamped with.
 */
export function useReadoutRounds(eventId: string) {
  const { data: event } = useEvent(eventId);
  const plugins = useEventPlugins(eventId);
  const format = event.schema
    ? (plugins.data ?? []).find((plugin) => plugin.id === event.schema?.plugin_id)
    : undefined;
  const declared = format?.manifest.stages ?? [];
  // Only the rounds. A card read belongs to the qualification or the final; it does not
  // belong to the class setup, and offering "where card reads go: classes" was a question
  // nobody meant to ask. A format that names no rounds is treated as it was before the
  // flag existed, so an older bundle keeps the picker it had.
  const rounds = declared.filter((stage) => stage.receives_readouts);
  const chosen = rounds.length > 0 ? rounds : declared;

  // At most one stage sources its rounds from a collection — a format with two would be two
  // sets of rounds on one event, which is not a thing a race is.
  const fromRows = rounds.find((stage) => stage.rounds_from)?.rounds_from ?? undefined;
  const rows = usePluginCollection<{
    id?: string;
    name?: string;
    day?: number;
    date?: string;
    zero_time?: string;
  }>(eventId, format?.id, fromRows);

  const stages: Round[] = fromRows
    ? // The rounds' own order, so the picker reads down the way the day runs — and, more to
      // the point, **matches what the results are computed by**: a card read carrying no
      // round is filed by its position in this same list. This sorted on the day alone, which
      // two rounds of one afternoon share, so it offered them in whatever order the store
      // held them and the desk picked the wrong one from a list that looked right.
      orderedStages(rows.data ?? [])
        .filter((row): row is { id: string; name?: string; date?: string } => typeof row.id === "string")
        .map((row) => ({ id: row.id, label: row.name?.trim() || row.id, translate: false, date: row.date?.trim() || undefined }))
    : chosen.map((stage) => ({ id: stage.id, label: stage.label, translate: true }));
  // Some formats' rounds overlap, and then there is no round the finish is *on*: one runner
  // is reading out a qualification while the next reads out a final, so any answer would be
  // wrong for one of the two queues. Those file a read by its position on the card instead,
  // and asking the desk to choose would be asking a question with no true answer — see
  // `Format::routes_readouts_by_run_order`.
  const byRunOrder = format?.manifest.routes_readouts_by_run_order === true;
  return {
    event,
    format,
    stages,
    byRunOrder,
    /**
     * Whether this event has a round to choose at all.
     *
     * A series with one stage has nothing to choose, exactly as a single-race format has
     * nothing to choose — which is the same test, now asked of the rounds rather than of the
     * declarations. While the rows are still loading there are none, so nothing is offered
     * and nothing is blocked; the answer arrives a moment later.
     */
    choosable: stages.length > 1 && Boolean(format) && !byRunOrder,
  };
}

/**
 * Where card reads are landing, in the bar, next to the station.
 *
 * The two belong together: one says whether the reader is listening, the other says which
 * round what it hears will be filed under. Both are the state of the finish *now* rather
 * than settings, which is why they are in the bar on every screen instead of on a page
 * somebody would have to go and find.
 *
 * # Why an organiser says it rather than the software working it out
 *
 * A two-round event runs both rounds on one card and a stage race runs five days on one.
 * Which run a card belongs to could be guessed from the punch times, and guessing is what
 * this replaces: somebody at the desk knows, says it once — "we are on the final now" —
 * and every card read afterwards is stamped with it as it is recorded. A card in the wrong
 * round is found hours later, by which time the runner has gone home.
 *
 * Shown only where it means something, which is now the whole rule: a format with one stage
 * has nothing to choose between, and a format that reads the round off the card
 * (`routes_readouts_by_run_order` — the mikrosprint) has nothing to choose either. Both get
 * no control at all.
 *
 * The second used to be an exception, kept because this dialog also carries "stop taking
 * card reads". On such a format that left a control which said *Taking card reads* for the
 * whole of a race — the only state it can be in — so it read as a thing to attend to and was
 * not one. Closing the finish went with it, deliberately: the case that switch exists for is
 * the gap between rounds, and a format whose rounds overlap has no gap.
 */
/**
 * The round half of the station pill: whether there is a round to choose here, and the words
 * and colour the pill shows for it. `null` where there is nothing to choose — one round, a
 * format that reads the round off the card, or somebody who cannot choose.
 */
export function useReadoutRouting(eventId: string) {
  const { event, format, stages, choosable } = useReadoutRounds(eventId);
  const t = useFormatTranslators();
  const setRouting = useSetReadoutRouting();
  const manages = choosable && canManage(event.role) && Boolean(format);
  const accepting = event.accepting_readouts !== false;
  const active = stages.find((stage) => stage.id === event.active_stage);

  // **Always a round.** A read filed under no round has to be asked about at the desk, one card
  // at a time; so where none is set, a manager's screen sets one, once: today's round, else the
  // next to come, else the first. Changing it is one press in the dialog.
  const asked = useRef<string | null>(null);
  const fallback = manages && !active ? defaultRound(stages) : undefined;
  useEffect(() => {
    if (!fallback || asked.current === eventId) return;
    asked.current = eventId;
    setRouting.mutate({ id: eventId, activeStage: fallback.id, acceptingReadouts: accepting });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per event, when it has none
  }, [fallback?.id, eventId]);

  if (!manages || !format) return null;
  const shown = active ?? fallback;
  return {
    accepting,
    label: !accepting ? (
      <FormattedMessage defaultMessage="Finish closed" description="Bar label when card reads are not being accepted" />
    ) : shown ? (
      shown.translate ? t(format.id, shown.label) : shown.label
    ) : null,
  };
}

/** Today's round, else the next one to come, else the first. */
function defaultRound(stages: Round[]): Round | undefined {
  const now = new Date();
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  return stages.find((s) => s.date === today) ?? stages.find((s) => s.date && s.date > today) ?? stages[0];
}

/** The round's name, inside the station pill — written out at every width. */
export function ReadoutRoutingLabel({ routing }: { routing: NonNullable<ReturnType<typeof useReadoutRouting>> }) {
  if (!routing.label) return null;
  return (
    // A second line from `lg` up (see `StationPill`), after a divider below that.
    <span
      className={cn(
        "max-w-32 truncate border-l pl-2 text-xs lg:border-l-0 lg:pl-0",
        routing.accepting ? "text-foreground" : "text-destructive",
      )}
    >
      {routing.label}
    </span>
  );
}

/** Which round card reads are filed under: the top of the station dialog. */
export function ReadoutRoutingPanel({ eventId }: { eventId: string }) {
  const { event, format, stages } = useReadoutRounds(eventId);
  const setRouting = useSetReadoutRouting();
  const t = useFormatTranslators();
  if (!format) return null;
  const accepting = event.accepting_readouts !== false;
  const choose = (stageId: string | null, acceptingReadouts: boolean) =>
    setRouting.mutate({ id: eventId, activeStage: stageId, acceptingReadouts });

  return (
    <section className="grid gap-3 border-b pb-4">
      {/* Every card read from now on is filed under the round picked here. One is always
          picked (`useReadoutRouting`), so there is no "none". */}
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="mr-1 text-sm font-medium">
          <FormattedMessage defaultMessage="Round" description="Label before the rounds card reads can be filed under, in the station dialog" />
        </span>
        {stages.map((stage) => (
          <Button
            key={stage.id}
            size="sm"
            variant={event.active_stage === stage.id ? "default" : "outline"}
            disabled={setRouting.isPending}
            onClick={() => choose(stage.id, accepting)}
          >
            {stage.translate ? t(format.id, stage.label) : stage.label}
          </Button>
        ))}
      </div>
      {/* **No "stop taking card reads" any more.** A card held to the station between rounds is
          filed under the round picked, which is the next one as soon as somebody picks it;
          refusing it helped nobody. A finish closed before then — or over the API — still gets
          the one press that opens it. */}
      {accepting ? null : (
        <Button
          size="sm"
          variant="destructive"
          className="w-fit"
          disabled={setRouting.isPending}
          onClick={() => choose(event.active_stage ?? null, true)}
        >
          <FormattedMessage defaultMessage="Take card reads again" description="Button reopening the finish to card reads" />
        </Button>
      )}
    </section>
  );
}
