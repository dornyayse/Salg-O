import * as React from "react";

import { useEvent } from "@/api/events";
import { fullReadoutRow, useAssignReadout, useDecideReadout } from "@/api/readouts";
import { useSlipPrinter } from "@/print/useSlipPrinter";
import { DataGrid, type GridAction, type RowAction } from "@/components/DataGrid/DataGrid";
import { Button } from "@/components/ui/button";

import { useFormatHost } from "./context";
import { useFormatGrid } from "./grid";
import { ReadVerdict } from "./ReadVerdict";
import { MergeCards } from "./MergeCards";
import { StrayAlert } from "./StrayAlert";
import { type Filter, useGridPage } from "@/api/grid";
import { RunDialog } from "./RunDialog";
import { readWord } from "./statusWord";
import { AddReadout } from "./AddReadout";
import { NO_RUNNER, requestAssign } from "./AssignReads";
import { anotherRunEntry, type PersonEntry } from "./anotherRun";
import { UnclaimedReads } from "./UnclaimedReads";

/**
 * A round, while it is being run: the cards coming in, newest first.
 *
 * Not the results — those are under RESULTS, where somebody goes to read them. This is the
 * screen the finish tent is on, and the question it answers is "did that card land", so the
 * newest read heads the list and **everything** is on it, including a card that matches no
 * entry: an unclaimed card is exactly what the desk needs to see, rather than a row quietly
 * missing from a results table.
 *
 * There is no button to work the round out. Cards arrive from a station all afternoon and
 * the results follow from them — a button saying "compute these now" is asking somebody at
 * the finish to remember to press it, and a results screen that is right only when somebody
 * remembered is a results screen nobody trusts. What decides which round a card belongs to
 * is the event's active stage, set in the bar: the finish stamps every read with it — except
 * on a format whose rounds overlap, where the card's own start punch does.
 *
 * **Shared by every format with rounds.** It was the mikrosprint's, and a stage race, having
 * no such screen, had its times typed in instead. Nothing on it was mikrosprint's: a log of
 * cards, the unclaimed one that needs a person, the punches behind a number, a slip, and a
 * run typed in when the card would not read are what a finish tent is, whatever is being run.
 *
 * # Saying whose run it was
 *
 * A card finds its runner by its number, and that is wrong in both directions on any real
 * race day: a hire stick handed out and never written down, a borrowed one, two people who
 * swapped at the start. The desk is the only thing that knows, so it can say — from the
 * row's menu, from the right mouse button, or from the **Assign** button standing exactly
 * where the runner's name would be, which is where somebody looks when it is missing.
 *
 * The dialog itself is not here. It lives above every screen of the event
 * (`AssignReads`), because a card is read whatever page somebody happens to be on.
 *
 * Detaching is deliberately separate from reassigning. "This is not Anna's" and "this is
 * Béla's" are two different things somebody knows, often minutes apart: the card is read,
 * the desk knows it is not whose it says, and who it really was arrives when the runner
 * does.
 */
export function RoundReads({
  round,
  title,
  omitColumns,
  hideByDefault,
  toolbar,
  moreRowActions,
}: {
  /**
   * The round on screen, or **null** for every round at once.
   *
   * Null is the whole event's log, newest first, which is what somebody watching a station
   * wants: "did that card land" has the same answer whichever round it landed in, and on a
   * format whose rounds are documents there can be five of them to walk between. A format
   * that narrows to one passes it, and gets the unclaimed reads with it — see the filter.
   */
  round: string | null;
  title: string;
  /**
   * Columns this round has no business showing.
   *
   * `penalties` is the case: only a punishment final charges for a wrong control, so anywhere
   * else the column could read nothing but zero — and a column of zeroes invites somebody to
   * wonder what would put a number in it.
   */
  omitColumns?: string[];
  /** Columns hidden until somebody turns them on — see the grid's own. */
  hideByDefault?: string[];
  /** Put in the grid's own toolbar — a round picker, where the log is of every round. */
  toolbar?: React.ReactNode;
  /**
   * The format's own things to do with a read that has a runner — a stage race accepting a
   * control the station did not record. After the host's, before detaching.
   */
  moreRowActions?: (row: Record<string, unknown>) => RowAction[];
}) {
  const grid = useFormatGrid();
  const { api, event, t, can } = useFormatHost();
  const assign = useAssignReadout();
  const decide = useDecideReadout();
  // The whole event rather than the format host's four fields: the slip carries the race's
  // date, and which event type it is decides which slip.
  const { data: full } = useEvent(event.id);
  const print = useSlipPrinter({
    schemaId: full.schema?.schema_id,
    // The competition's own slip, which it carries.
    slip: full.print_template,
    // Which format, so the slip can name the round the card was read into.
    pluginId: full.schema?.plugin_id,
    event: {
      id: full.id,
      name: full.name,
      date: full.date,
      // Decides whether the slip carries a code to the runner's own result: a private race
      // has no page to send them to.
      visibility: full.visibility,
      slip_password: full.slip_password,
    },
  });
  // Printing a slip for **every** card read is not here any more. It was a tick box on this
  // page and a listener beside it, which made automatic printing a mikrosprint feature by
  // accident — no other format had one. It is in the event bar now, with the printer itself
  // (`components/PrinterPill`), on every screen of every event. What stays here is the one
  // slip somebody asks for by name, from a row.

  // Stable, so the row actions below can depend on them honestly rather than being
  // declared to depend on nothing. A grid row is memoised: a callback rebuilt every
  // render re-renders every row on every keystroke elsewhere on the page.
  const ask = React.useCallback((row: Record<string, unknown>) => {
    requestAssign({
      id: String(row.id ?? ""),
      card: String(row.card_number ?? ""),
      current: (row.competitor_id as string) || null,
    });
  }, []);

  const detachMutate = assign.mutate;
  const detach = React.useCallback(
    (row: Record<string, unknown>) => {
      detachMutate({
        eventId: event.id,
        readoutId: String(row.id ?? ""),
        competitorId: null,
      });
    },
    [detachMutate, event.id],
  );

  // **One sheet for a read**: opening a row — by a press on a card, the menu, the card number —
  // raises what happened on it (the verdict, the splits, the punches) with everything that can
  // be done about it underneath. The grid's own form was the read's raw fields.
  const [sheet, setSheet] = React.useState<Record<string, unknown> | null>(null);
  const [merging, setMerging] = React.useState<Record<string, unknown> | null>(null);

  const assignAsync = assign.mutateAsync;
  /**
   * **Both count**: this read becomes a run of its own — its runner entered again in the same
   * class as "… #2" (`anotherRun.ts`), the read given to that entry — rather than a second read
   * of their run to choose between.
   */
  const countAsAnotherRun = React.useCallback(
    (row: Record<string, unknown>) => {
      const runner = String(row.competitor_id ?? "");
      if (!runner) return;
      void api.operation(t("Count another run"), async () => {
        const entries = await api.list<PersonEntry>("competitors");
        const entry = entries.find((e) => e.id === runner);
        if (!entry) return;
        const created = await api.create<{ id: string }>("competitors", anotherRunEntry(entry, entries));
        await assignAsync({
          eventId: event.id,
          readoutId: String(row.id ?? ""),
          competitorId: created.id,
          stageId: (row.stage_id as string) || undefined,
        });
      }, "finish.another_run");
    },
    [api, t, assignAsync, event.id],
  );

  const decideMutate = decide.mutate;
  /**
   * Says whether this read is the one its round computes from.
   *
   * Offered on every row rather than only the flagged ones, because the flag is on the read
   * that *lost* and the question is about the pair: somebody looking at the read that won,
   * having just been told the second one is better, wants to ignore this one from here.
   */
  const setInResults = React.useCallback(
    (row: Record<string, unknown>, wanted: boolean | null) => {
      decideMutate({
        eventId: event.id,
        readoutId: String(row.id ?? ""),
        inResults: wanted,
      });
    },
    [decideMutate, event.id],
  );

  const rowActions = React.useCallback(
    (row: Record<string, unknown>): RowAction[] => {
      // Reading a card is not editing anything, so this is offered whatever the role —
      // and it is the one thing on this screen a helper with read access actually needs,
      // because "why is that a mispunch" is asked far more often than it is fixed.
      // The punches are in the read's own sheet now, which opening the row raises.
      if (!can.record) return [];
      const slip: RowAction = {
        key: "print",
        label: t("Print slip"),
        // The slip is made of the splits, which a grid's page leaves out.
        run: (target) => void fullReadoutRow(event.id, target).then(print),
      };
      // **Which of a card's reads is the run**, where a round has been read into twice with
      // different punches. Only then: on a card read once there is nothing to choose between
      // and the two entries would be a question about nothing. `UNDECIDED` is the read
      // waiting, `IGNORED` one somebody set aside, and the read carrying the result is
      // offered the other half of the same decision.
      const contested = ["UNDECIDED", "IGNORED", "SUPERSEDED"].includes(
        String(row.result ?? ""),
      );
      const decisions: RowAction[] =
        row.in_results === false
          ? [
              {
                key: "un-ignore",
                label: t("Stop ignoring this read"),
                run: (target) => setInResults(target, null),
              },
            ]
          : contested
            ? [
                {
                  key: "use",
                  label: t("Use this read for the result"),
                  run: (target) => setInResults(target, true),
                },
                ...(row.competitor_id
                  ? [
                      {
                        key: "another-run",
                        label: t("Both count: make this read a run of its own (#2)"),
                        run: countAsAnotherRun,
                      },
                    ]
                  : []),
                {
                  key: "ignore",
                  label: t("Ignore this read"),
                  destructive: true,
                  run: (target) => setInResults(target, false),
                },
              ]
            : row.in_results === true
              ? [
                  {
                    key: "un-choose",
                    label: t("Let the stage decide again"),
                    run: (target) => setInResults(target, null),
                  },
                ]
              : [];
      return row.competitor
        ? [
            slip,
            ...decisions,
            ...(moreRowActions?.(row) ?? []),
            // Two contactless cards on one arm: the other card's punches belong to this run.
            { key: "merge-cards", label: t("Add a second card's punches…"), run: (target) => setMerging(target) },
            {
              key: "reassign",
              label: t("Assign to another runner…"),
              run: ask,
            },
            {
              key: "detach",
              label: t("This is nobody's run"),
              destructive: true,
              run: detach,
            },
          ]
        : [
            { key: "assign", label: t("Assign to a runner…"), run: ask },
            slip,
            ...decisions,
          ];
    },
    [can.record, t, ask, detach, print, setInResults, countAsAnotherRun, event.id, moreRowActions],
  );

  const renderCell = React.useCallback(
    (column: { field: string }, row: Record<string, unknown>) => {
      // The card number opens what the card recorded. It is put here rather than in a
      // column of its own because a column of buttons is a column of the same word
      // repeated, and here the control is already the thing it acts on: the number the
      // station reported, and behind it what the station read. `punch_count` would have
      // been the other natural home and is `default_hidden` on the server, so a button
      // living there would be a button most people never saw.
      //
      // The row menu carries the same thing by name, which is where a phone finds it:
      // narrow, a row is a card of label/value pairs with no room for a control.
      if (column.field === "card_number" || column.field === "punch_count") {
        const text = String(row[column.field] ?? "");
        return (
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="-mx-2 block h-7 w-full truncate px-2 text-left font-normal tabular-nums underline-offset-4 hover:underline"
            title={t("See the punches")}
            onClick={() => setSheet(row)}
          >
            {text || "—"}
          </Button>
        );
      }
      // A class the punches point to, on a read nobody has been named for yet: blue, so it
      // never reads as somebody's entry.
      if (column.field === "category" && row.category_guessed === true) {
        return (
          <span
            className="text-blue-600 dark:text-blue-400"
            title={t("Guessed from the punches: course {course}", {
              course: String(row.guessed_course ?? ""),
            })}
          >
            {String(row.category ?? "")}
          </span>
        );
      }
      if (column.field !== "competitor" || row.competitor) return undefined;
      // Nothing is going to fill this in on its own — the card number has already been
      // tried and found nobody. So the empty cell offers the only thing that can.
      if (!can.record || !NO_RUNNER.includes(String(row.result ?? "")))
        return undefined;
      return (
        <Button
          type="button"
          size="sm"
          variant="outline"
          // Never wider than its column: a narrow one put the button over the next cell.
          className="h-7 max-w-full justify-start truncate px-2"
          onClick={() => ask(row)}
        >
          {t("Assign")}
        </Button>
      );
    },
    [can.record, t, ask],
  );

  const openSheet = (row: Record<string, unknown>) => {
    setSheet(row);
    return true;
  };
  const word = (status: string) => readWord(status, t);
  const renderValue = React.useCallback(
    (column: { field: string }, row: Record<string, unknown>) => {
      if (column.field !== "result") return undefined;
      const status = String(row.result ?? "");
      return <ReadVerdict status={status} label={readWord(status, t)} missing={row.missing} owedLabel={t("Controls missing")} />;
    },
    [t],
  );

  // Typing a run in by hand. Offered to whoever may record, because it is a recording
  // action and not a managing one — the same argument as assigning a read to a runner: it
  // is what somebody at the finish does with a card that would not read, while the runner
  // is standing there, and sending them to find a manager loses the run.
  const actions: GridAction[] = [];
  if (can.record) {
    actions.push({
      key: "add-readout",
      label: t("Add a read by hand"),
      description: t(
        "For a run whose card never made it to the reader — one that would not read, one cleared too early, a station that lost its cable. What you type here is an ordinary read: the same course walk, the same verdict, the same place in the results.",
      ),
      // The page's own round when it has one. A log of every round has nothing to suggest,
      // and `AddReadout` asks — which it does anyway, since the commonest reason to type a
      // read in at all is a run whose round is not the one being looked at.
      content: (close) => <AddReadout round={round ?? undefined} close={close} />,
      wide: true,
    });
  }
  // On a demo race: a card put together — from a runner or a course, a run of the kind asked
  // for, changed by hand — and read as a card is, with everything a read sets off.
  if (can.record && event.demo) {
    actions.push({
      key: "compose-card",
      label: t("Put a card together"),
      description: t(
        "Start from a runner or a course and a kind of run, change any punch, and read it: it goes through the reader as a real card does, so the dialogs, the results and the slip all follow.",
      ),
      content: (close) => <AddReadout demo round={round ?? undefined} close={close} />,
      wide: true,
      demo: true,
    });
  }

  return (
    <>
      {merging ? <MergeCards read={merging} onClose={() => setMerging(null)} /> : null}
      {sheet ? (
        <RunDialog
          note={
            ["UNDECIDED", "SUPERSEDED", "IGNORED"].includes(String(sheet.result ?? ""))
              ? t(
                  "This card was read into this round more than once, with different punches. One read carries the result: use this one, ignore it, or — where it was a second run — let both count.",
                )
              : undefined
          }
          readoutId={String(sheet.id ?? "")}
          card={String(sheet.card_number ?? "")}
          name={String(sheet.competitor ?? "")}
          code={String(sheet.result ?? "")}
          status={word(String(sheet.result ?? ""))}
          subtitle={[sheet.category, sheet.stage].map((part) => String(part ?? "")).filter(Boolean).join(" · ")}
          actions={rowActions(sheet).map((action) => ({ ...action, run: () => action.run(sheet) }))}
          onClose={() => setSheet(null)}
        />
      ) : null}
      <DataGrid
        {...grid("readouts")}
        title={title}
        openRow={openSheet}
        // Who it was heads a phone's card; the card number is how it was found.
        cardTitle="competitor"
        renderValue={renderValue}
        // Newest first and nothing to arrange: this is a log, not a table somebody sorts,
        // and the grid's recent mode is exactly that.
        mode="recent"
        // This round's cards, **and every card that belongs to no round at all** — or, where
        // the log is of the whole event, no filter at all, since there is nothing to leave out.
        //
        // The second half is not padding, it is the case this screen exists for. A card
        // nobody claims gets no round: the round comes from the run's position among that
        // *competitor's* reads, and a read matching no entry is in nobody's sequence — so
        // `stage_by_run_order` skips it and leaves `stage_id` empty. Filtering on the round
        // alone therefore hid exactly the read that most needs a person: not on the
        // qualification, not on the final, on no screen this format has. A borrowed stick
        // was read, the desk was told, and then the row was nowhere.
        //
        // It shows on both round pages until somebody says whose it is, which is right —
        // the desk is standing at one of them and the card is at the desk. Assigning it
        // gives it a position, and it settles onto the round it belongs to and leaves the
        // other. `in` rather than two filters because the filters deliberately cannot say
        // "or" — see `steel_event::grid_query::FilterOp`, where a missing value reads as
        // the empty string.
        fixedFilters={round === null ? [] : [{ field: "stage_id", op: "in", value: [round, ""] }]}
        omitColumns={omitColumns}
        hideByDefault={hideByDefault}
        selectable={false}
        canAdd={false}
        actions={actions}
        rowActions={rowActions}
        renderCell={renderCell}
        toolbar={
          <>
            <UnclaimedReads round={round} />
            <UndecidedReads round={round} onOpen={setSheet} />
            {toolbar}
          </>
        }
      />
    </>
  );
}

/**
 * **Cards read twice into a round, with different punches** — a second read waiting for
 * somebody to say which counts (`UNDECIDED`). Beside the reads nobody claims, and only when
 * there are some: it was a word in a row, found by whoever happened to scroll past it. A
 * press opens the read's sheet, where the choice is.
 */
function UndecidedReads({ round, onOpen }: { round: string | null; onOpen: (row: Record<string, unknown>) => void }) {
  const { t, event } = useFormatHost();
  const filters: Filter[] = [{ field: "result", op: "in", value: ["UNDECIDED"] }];
  if (round !== null) filters.push({ field: "stage_id", op: "in", value: [round] });
  const page = useGridPage({ kind: "readouts", eventId: event.id }, { page: 0, size: 50, filters }, "online", "recent");
  const rows = page.data?.rows ?? [];
  const total = page.data?.total ?? 0;
  if (total === 0) return null;
  return (
    <StrayAlert
      count={total}
      label={t("Read twice, to decide")}
      title={t("Cards read twice with different punches")}
      description={t(
        "The same card was read into the round again and the punches differ: the earlier read keeps the result until somebody says. Open each and choose — use the new read, ignore it, or let both count as two runs.",
      )}
    >
      {(close) => (
        <ul className="divide-y rounded-md border">
          {rows.map((row) => (
            <li key={String(row.id)} className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm">
              <span className="font-medium">{String(row.competitor ?? "—")}</span>
              <span className="font-mono text-muted-foreground tabular-nums">{String(row.card_number ?? "")}</span>
              <Button
                type="button"
                size="sm"
                variant="outline"
                className="ml-auto h-7"
                onClick={() => {
                  close();
                  onOpen(row);
                }}
              >
                {t("Open")}
              </Button>
            </li>
          ))}
        </ul>
      )}
    </StrayAlert>
  );
}
