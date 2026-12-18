import { useEffect, useMemo, useState } from "react";
import { flushSync } from "react-dom";
import {
  createFileRoute,
  Link,
  useNavigate,
  useParams,
  useSearch,
} from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import { useEvent } from "@/api/events";
import { SignedInOnly } from "@/auth/signedIn";
import { usePageTitle } from "@/lib/windowTitle";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import { arrangeColumns, ColumnChooser } from "@/components/DataGrid/ColumnChooser";
import { Button } from "@/components/ui/button";
import { createPluginDataApi } from "@/formats/api";
import { useFormatTranslator } from "@/formats/catalog";
import { sheetsFor } from "@/formats";
import { sheetKey } from "@/formats/sheets";
import { download, exportFileName } from "@/formats/table";
import {
  PrintableSheet,
  paperWidth,
  printableColumns,
  sheetCss,
  type Orientation,
  type PaperSize,
  type SheetClass,
  type SheetLabels,
} from "@/formats/PrintableSheet";

/** Seconds past midnight as a clock time — a starter's sheet is headed by the minute. */
const clockOf = (seconds: number): string => {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(Math.floor(seconds / 3600))}:${pad(Math.floor(seconds / 60) % 60)}:${pad(seconds % 60)}`;
};

import { type PublicRowData } from "@/formats/ResultsBoard";
import { isTeamRace, type PublicTeam, teamsAsRows } from "@/formats/teamRows";

/**
 * One stage of a race, every class of it, laid out for paper.
 *
 * # Why it is a page of its own rather than a print stylesheet on the results board
 *
 * The board is one class at a time, follows the finish, and is read on a phone. A printout
 * is every class at once, frozen, and read pinned to a wall. A stylesheet can hide a class
 * picker; it cannot turn a page showing one class into a page showing nine. See
 * `PrintableSheet` for the layout itself and why it is always white.
 *
 * # Why it escapes the shell
 *
 * The `events_` prefix takes it out from under the event layout — no section rail, no tab
 * bar, no outbox banner — and `wantsTheShell` in `__root.tsx` takes the site header and
 * footer off it too. What is left on screen is the sheet and a strip of controls that the
 * sheet's own stylesheet hides when printing, so what comes out of the printer is what is
 * on the page and nothing else. That matters more than it sounds: a browser prints what it
 * is given, and every band of chrome left on costs a strip of somebody's paper.
 *
 * # It does not follow the race
 *
 * Loaded once, on purpose. Everything else in steel refreshes, because a screen at a finish
 * should. A printout is a claim about a moment — it says at the top which moment — and a
 * page that quietly changed the times between somebody pressing print and the paper coming
 * out would be worse than a page a minute old. `useOnRefresh` is deliberately not wired up
 * here.
 */
export const Route = createFileRoute("/events_/$eventId/print")({
  validateSearch: (
    search: Record<string, unknown>,
  ): {
    stage?: string;
    stage_id?: string;
    splits?: boolean;
    orientation?: Orientation;
    paper?: PaperSize;
    group?: "club" | "start";
    fields?: string;
  } => {
    const out: {
      stage?: string;
      stage_id?: string;
      splits?: boolean;
      orientation?: Orientation;
      paper?: PaperSize;
      group?: "club" | "start";
      fields?: string;
    } = {};
    const stage = search.stage;
    if (typeof stage === "string" && stage.length > 0 && stage.length <= 64) out.stage = stage;
    // Which *round*, where a format's rounds are documents rather than declared stages. A
    // series' day sheet is `stage_results` whichever day it is, so the day cannot be the stage
    // and has to travel beside it; without one the format prints the last round that counts.
    const round = search.stage_id;
    if (typeof round === "string" && round.length > 0 && round.length <= 64) out.stage_id = round;
    // `?splits=1` as well as `?splits=true`, because both are what a hand-written link
    // looks like and neither should be a blank page.
    const splits = search.splits;
    if (splits === true || splits === "1" || splits === "true") out.splits = true;
    // Absent means "whatever this sheet should be", which is not the same as either value —
    // see `orientation` below. Only a deliberate choice is written down, so a link with no
    // orientation on it still opens a split sheet sideways.
    const paper = search.orientation;
    if (paper === "portrait" || paper === "landscape") out.orientation = paper;
    const size = search.paper;
    if (size === "a3" || size === "a4" || size === "a5") out.paper = size;
    // A start list by club rather than by class. Absent is by class, so only the choice that
    // differs from the default is ever in an address.
    if (search.group === "club" || search.group === "start") out.group = search.group;
    // The sheet's columns in order, as a comma list, a hidden one marked "-". Which exist
    // depends on the sheet and its rows, so they are checked against it there
    // (`arrangeColumns` drops a name it does not offer); here only the shape, so an address
    // cannot carry an essay.
    if (typeof search.fields === "string" && search.fields.length <= 512) {
      out.fields = search.fields
        .split(",")
        .filter((f) => f.length > 0 && f.length <= 64)
        .join(",");
    }
    return out;
  },
  // A placeholder only. The real one is set from the event and the stage once they are
  // known (`usePageTitle` below) — this is what the tab says for the half-second before
  // that, and what a route with no event at all is left with.
  head: () => ({ meta: [{ title: "Print · steel" }] }),
  component: PrintPage,
});

function PrintPage() {
  // Outside the "/events" layout, so outside its sign-in check: this page does its own.
  return (
    <SignedInOnly>
      <Boundary fallback={<DelayedFallback className="py-16" />}>
        <Sheet />
      </Boundary>
    </SignedInOnly>
  );
}

/** What `public_view` answers with — the same shape the results board reads. */
interface PublicView {
  classes?: { id?: string; name?: string }[];
  rows?: PublicRowData[];
  teams?: PublicTeam[];
  team_form?: string;
  /**
   * What the format calls the round this is of, where the round is a document.
   *
   * The heading of the sheet, and the only place the name exists: the page holds an opaque
   * id and no way to look it up, since it is not inside a `FormatMount` and reads no
   * collections. Absent on every format whose stages are declared — see `useStageLabel`.
   */
  stage_name?: string;
  /** The rounds there are to choose between, where a format's rounds are documents. */
  rounds?: unknown[];
}

function Sheet() {
  const { eventId } = useParams({ from: "/events_/$eventId/print" });
  const {
    stage = "",
    stage_id: round = "",
    splits = false,
    orientation: chosen,
    paper = "a4",
    group,
    fields: picked,
  } = useSearch({ from: "/events_/$eventId/print" });
  // Only a start list groups by club: a results sheet's order is its ranking, which means
  // nothing across the classes a club's runners are in.
  const byClub = group === "club" && stage === "start_list" && !splits;
  // The starter's sheet: one group per start minute, for the start box.
  const byStart = group === "start" && stage === "start_list" && !splits;
  const isStartList = stage === "start_list" && !splits;
  const navigate = useNavigate();
  /**
   * Which way round the paper goes.
   *
   * Portrait by default, because a results list is a narrow thing and portrait is what
   * comes out of an office printer without anybody touching a setting. **Splits default to
   * landscape**: they are wide by nature — see `BAND` — and turning the paper is what buys
   * the extra legs across, so the sheet that needs it asks for it rather than making
   * somebody notice.
   *
   * A choice, once made, goes in the address. It is then what a bookmark keeps, what a
   * reload comes back to, and what a link to a colleague carries — the same reasoning as
   * the class on the results board.
   */
  const orientation: Orientation = chosen ?? (splits ? "landscape" : "portrait");

  /**
   * Writes a paper choice into the address.
   *
   * `replace`, because turning the page over twice is one decision and not three entries
   * for the back button to walk out of.
   */
  const choose = (change: {
    paper?: PaperSize;
    orientation?: Orientation;
    group?: "club" | "start" | undefined;
    fields?: string | undefined;
  }) =>
    void navigate({
      to: ".",
      replace: true,
      search: ((prev: Record<string, unknown>) => ({ ...prev, ...change })) as never,
    });
  const intl = useIntl();
  const { data: event } = useEvent(eventId);
  const pluginId = event.schema?.plugin_id ?? "";
  // This page is not inside a `FormatMount`, so it builds the format's translator itself —
  // the same one the screens use, for the same catalogue.
  const t = useFormatTranslator(pluginId);
  // What this event's format hands out. Empty for a format that prints nothing, and then
  // there is no picker rather than somebody else's.
  const sheets = sheetsFor(pluginId);

  const [view, setView] = useState<PublicView | null>(null);
  const [failed, setFailed] = useState("");

  // Built here rather than taken from the format host: this page is not inside a
  // `FormatMount` — it has no rail, no stage, no writes — and `public_view` is the one
  // thing it needs. See `createPluginDataApi`, which takes the two ids and nothing else.
  const api = useMemo(
    () => (pluginId ? createPluginDataApi(eventId, pluginId) : null),
    [eventId, pluginId],
  );

  useEffect(() => {
    if (!api || !stage) return;
    let cancelled = false;
    void (async () => {
      try {
        const answer = await api.call<PublicView>("public_view", {
          stage,
          // Omitted rather than sent empty: absent is what "whichever round the format would
          // pick" means, and every format that has no rounds to pick from ignores it.
          ...(round ? { stage_id: round } : {}),
          // A split sheet needs every runner's legs, which a day's board leaves off unless
          // asked (`splits_on_request`).
          ...(splits ? { splits: true } : {}),
        });
        // A race between teams prints the teams; a split sheet is of runners all the same.
        if (!cancelled) setView(splits || stage === "start_list" ? answer : teamsAsRows(answer));
      } catch (e) {
        if (!cancelled) setFailed(String((e as { message?: string })?.message ?? e));
      }
    })();
    return () => {
      cancelled = true;
    };
    // `stage`, the round and the ids only: this loads once and stays put — see the header.
  }, [api, stage, round, splits]);

  // Classes in the order the format returned them, each with its own rows. A class the
  // format lists but nobody has run yet keeps its heading and says so, because a printed
  // sheet with a class missing reads as though the class does not exist.
  const classes: SheetClass[] = useMemo(() => {
    // **Nobody who is still out on the course.**
    //
    // A board on a screen shows them on purpose: it is being watched *while* the race runs,
    // and "out there" is the most useful thing it can say about somebody. Paper is the
    // opposite — it is a statement of what happened, read after the fact, and a column of
    // names against the word RUNNING is a list of people the sheet has nothing to say about.
    // They will be on the next print, with a time.
    //
    // Only RUNNING. A mispunch is a result and belongs on the wall, which is where the
    // runner will come looking for it.
    const rows = (view?.rows ?? []).filter((row) => row.status !== "RUNNING");
    const listed = (view?.classes ?? []).map((c) => ({
      id: String(c.id ?? ""),
      name: c.name ?? String(c.id ?? ""),
      rows: rows.filter((row) => String(row.class_id) === String(c.id)),
    }));
    // Anything whose class the format did not list — a read belonging to nobody, most
    // often — still belongs on the paper rather than being dropped silently.
    const known = new Set(listed.map((c) => c.id));
    const orphans = rows.filter((row) => !known.has(String(row.class_id)));
    return orphans.length > 0
      ? [...listed, { id: "", name: intl.formatMessage({
          defaultMessage: "No class",
          description: "Heading on a printed sheet for rows whose class is unknown",
        }), rows: orphans }]
      : listed;
  }, [view, intl]);

  /**
   * The start list again, one group per club, for handing to the clubs.
   *
   * Runners without a club are one group of their own, last. **Vacant places are left out**:
   * the class sheet keeps them because the start box calls against it, and a club has no use
   * for a place nobody holds. Names in order within a club, since a club's list is read for
   * its own people rather than by the minute.
   */
  const clubs: SheetClass[] = useMemo(() => {
    if (!byClub) return [];
    const collator = new Intl.Collator(intl.locale);
    const groups = new Map<string, PublicRowData[]>();
    for (const row of view?.rows ?? []) {
      if (row.vacant || !(row.name ?? "").trim()) continue;
      const club = (row.club ?? "").trim();
      groups.set(club, [...(groups.get(club) ?? []), row]);
    }
    const none = intl.formatMessage({
      defaultMessage: "No club",
      description: "Heading on a start list printed by club, over the runners without one",
    });
    return [...groups.entries()]
      .sort(([a], [b]) => (a ? (b ? collator.compare(a, b) : -1) : 1))
      .map(([club, rows]) => ({
        id: club,
        name: club || none,
        rows: [...rows].sort((a, b) => collator.compare(a.name ?? "", b.name ?? "")),
      }));
  }, [byClub, view, intl]);
  /**
   * The start list for the start box ("Rajtoltató"): one group per start time, in time order,
   * names in order within a minute. A free-start class has no minute and is one group of its
   * own, first and on a page by itself, since it is called from a different table. Vacant places are left out — the starter calls people, and nobody answers to
   * a place.
   */
  const minutes: SheetClass[] = useMemo(() => {
    if (!byStart) return [];
    const collator = new Intl.Collator(intl.locale);
    // Before every minute, so the free start sorts first.
    const FREE = Number.MIN_SAFE_INTEGER;
    const groups = new Map<number, PublicRowData[]>();
    for (const row of view?.rows ?? []) {
      if (row.vacant || !(row.name ?? "").trim()) continue;
      const at = row.free_start || row.start_time == null ? FREE : row.start_time;
      groups.set(at, [...(groups.get(at) ?? []), row]);
    }
    const free = intl.formatMessage({
      defaultMessage: "Free start",
      description: "Printed start list, in the start column of a runner whose class starts when ready",
    });
    return [...groups.entries()]
      .sort(([a], [b]) => a - b)
      .map(([at, rows]) => ({
        id: String(at),
        name: at === FREE ? free : clockOf(at),
        rows: [...rows].sort((a, b) => collator.compare(a.name ?? "", b.name ?? "")),
        pageAfter: at === FREE && groups.size > 1,
      }));
  }, [byStart, view, intl]);
  const classNames = useMemo(
    () =>
      byClub || byStart
        ? new Map((view?.classes ?? []).map((c) => [String(c.id ?? ""), c.name ?? String(c.id ?? "")]))
        : undefined,
    [byClub, byStart, view],
  );

  const labels: SheetLabels = {
    place: intl.formatMessage({ defaultMessage: "Place", description: "Printed sheet column: finishing position" }),
    name: intl.formatMessage({ defaultMessage: "Name", description: "Printed sheet column: the runner" }),
    club:
      isTeamRace(view?.team_form) && !splits && stage !== "start_list"
        ? intl.formatMessage({ defaultMessage: "Runners", description: "Printed sheet column on a race between teams: the team's runners" })
        : intl.formatMessage({ defaultMessage: "Club", description: "Printed sheet column: the runner's club" }),
    klass: intl.formatMessage({ defaultMessage: "Class", description: "Printed sheet column: the runner's class, on a start list grouped by club" }),
    start: intl.formatMessage({ defaultMessage: "Start", description: "Printed sheet column: start time of day" }),
    vacant: intl.formatMessage({ defaultMessage: "Vacant", description: "Printed start list, in the name column of a place held for nobody yet" }),
    bib: intl.formatMessage({ defaultMessage: "Bib", description: "Printed start list column: the runner's bib number" }),
    card: intl.formatMessage({ defaultMessage: "SI card", description: "Printed start list column: the runner's SI card number" }),
    hire: intl.formatMessage({ defaultMessage: "Hired", description: "Printed start list column: whether the SI card is a hired one" }),
    freeStart: intl.formatMessage({ defaultMessage: "Free start", description: "Printed start list, in the start column of a runner whose class starts when ready" }),
    outOfCompetition: intl.formatMessage({ defaultMessage: "OOC", description: "Printed results, in the place column of a run out of competition (Hungarian: VK, versenyen kívül)" }),
    time: intl.formatMessage({ defaultMessage: "Time", description: "Printed sheet column: the result" }),
    behind: intl.formatMessage({ defaultMessage: "Behind", description: "Printed sheet column: time behind the winner" }),
    nobody:
      stage === "start_list"
        ? intl.formatMessage({
            defaultMessage: "Nobody is drawn into this class.",
            description: "Printed start list, a class with nobody in it",
          })
        : intl.formatMessage({
            defaultMessage: "Nobody has finished in this class yet.",
            description: "Printed sheet, a class with no results",
          }),
    noSplits: intl.formatMessage({ defaultMessage: "No splits recorded in this class yet.", description: "Printed sheet, a class with no splits" }),
    total: intl.formatMessage({ defaultMessage: "Total", description: "Printed sheet column: a total made of several rounds" }),
    legs: intl.formatMessage({ defaultMessage: "Splits", description: "Printed sheet heading over the block of legs" }),
    penalty: intl.formatMessage({ defaultMessage: "Penalty", description: "Printed sheet column: what the wrong controls cost in seconds" }),
    finishLeg: intl.formatMessage({ defaultMessage: "Finish", description: "Printed sheet: the leg from the last control to the line" }),
    // The parts are named by the *format* — "Qualification", "Final", a stage race's days —
    // and translated against its catalogue, which is keyed by the English source text. The
    // application's own catalogue has never seen these words.
    part: (name: string) => t(name),
  };

  const groups = byClub ? clubs : byStart ? minutes : classes;
  /**
   * Which columns this sheet can print, and which it does.
   *
   * The sheet offers what its rows have (`printableColumns`), less what the grouping already
   * says in its headings — the club over a club's table, the minute over a starter's. The
   * reader ticks and orders them with the data grid's own chooser, and the choice goes in the
   * address as the printed columns in order, like the paper does. Absent, each grouping has
   * its defaults: a start list prints when, who, where from (the class, by club), the card and
   * whether it is hired; the starter's list who, which class and club, and the card the start
   * box checks against.
   */
  const offered = useMemo(
    () =>
      splits
        ? []
        : printableColumns(
            groups.flatMap((g) => g.rows),
            labels,
            { classNames, startList: isStartList },
          ).filter((c) => !(byClub && c.field === "club") && !(byStart && c.field === "start")),
    // `labels` is rebuilt every render; its words change only with the language.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [splits, groups, classNames, isStartList, byClub, byStart, intl.locale],
  );
  // Every column in the reader's order, the hidden ones marked "-": where a hidden column
  // sits is part of the arrangement, or moving one past it would do nothing anybody sees.
  // One the address does not name — the sheet offers it, the link predates it — keeps its
  // place and its default.
  const tokens = (picked ?? "").split(",").filter(Boolean);
  // A start list by class or by club leads with the minute, then who and where from, then
  // the card and whether it is hired; the starter's list keeps the plugin's order.
  const defaultOrder =
    isStartList && !byStart
      ? ["start", "name", byClub ? "class" : "club", "card", "hire"]
      : [];
  const columnOrder = tokens.length
    ? tokens.map((f) => f.replace(/^-/, ""))
    : defaultOrder;
  const byDefault = isStartList ? ["bib", ...(byStart ? ["hire"] : [])] : [];
  const columnsHidden = [
    ...tokens.filter((f) => f.startsWith("-")).map((f) => f.slice(1)),
    ...byDefault.filter((f) => !columnOrder.includes(f)),
  ];
  const columns = arrangeColumns(offered, columnOrder, columnsHidden);

  // The format's own name for the round wins, because on a series it is the only one there
  // is — `stage` reads `stage_results` for every day of the week.
  const declared = useStageLabel(stage);
  const stageLabel = view?.stage_name || declared;

  // What this sheet is, in one phrase — the heading on the paper and the name of the tab,
  // built once so the two cannot disagree. A row of printable tabs open at once is the
  // ordinary way this gets used, and "Print · steel" nine times over is a row nobody can
  // pick from; it is also what the desktop window calls itself, via `useNativeWindowTitle`.
  // **The round is named only where there is more than one.** A one-day race's round is the
  // race, and heading its sheet "Day 1 — start list" — or, where the round has no name,
  // "start_list" — says nothing the event's name above it does not. A format whose sheets
  // are not rounds (a mikrosprint's qualification and final) has no `rounds` and keeps them.
  const named = !Array.isArray(view?.rounds) || view.rounds.length > 1;
  const startListName = named
    ? intl.formatMessage(
        {
          defaultMessage: "{stage} — start list",
          description: "Printed sheet heading for a start-list sheet",
        },
        { stage: stageLabel },
      )
    : intl.formatMessage({
        defaultMessage: "Start list",
        description: "Printed sheet heading for the start list of an event with one round",
      });
  const sheetName = splits
    ? named
      ? intl.formatMessage(
          {
            defaultMessage: "{stage} — splits",
            description: "Printed sheet heading for a split-times sheet",
          },
          { stage: stageLabel },
        )
      : intl.formatMessage({
          defaultMessage: "Split times",
          description: "Printed sheet heading for a split-times sheet of an event with one round",
        })
    : // A start list and a results sheet of the same round are both headed with the round's
      // name, and on paper there is nothing else to tell them apart — the one has a Start
      // column and the other a Time column, which is not what somebody reads first. So the
      // start list says what it is, and how it is grouped.
      byStart
      ? named
        ? intl.formatMessage(
            {
              defaultMessage: "{stage} — starter's list",
              description: "Printed sheet heading for the start list grouped by start time, for the start box (Hungarian: rajtoltató)",
            },
            { stage: stageLabel },
          )
        : intl.formatMessage({
            defaultMessage: "Starter's list",
            description: "Printed sheet heading for the start list grouped by start time, of an event with one round (Hungarian: Rajtoltató)",
          })
      : stage === "start_list"
      ? byClub
        ? intl.formatMessage(
            {
              defaultMessage: "{list} by club",
              description: "Printed sheet heading: a start list grouped by club (Hungarian: egyesületenként)",
            },
            { list: startListName },
          )
        : intl.formatMessage(
            {
              defaultMessage: "{list} by class",
              description: "Printed sheet heading: a start list grouped by class (Hungarian: kategóriánként)",
            },
            { list: startListName },
          )
      : named
      ? stageLabel
      : intl.formatMessage({
          defaultMessage: "Results",
          description: "Printed sheet heading for the results of an event with one round",
        });
  usePageTitle([`${event.name} — ${sheetName}`]);

  // When the paper came out, for its footer. Taken again as the browser starts printing —
  // the page may have sat open since the morning — and flushed, because the browser lays
  // the pages out straight after the event and an update React has merely scheduled misses it.
  const [printedAt, setPrintedAt] = useState(() => new Date());
  useEffect(() => {
    const stamp = () => flushSync(() => setPrintedAt(new Date()));
    window.addEventListener("beforeprint", stamp);
    return () => window.removeEventListener("beforeprint", stamp);
  }, []);
  const footer = {
    printed: intl.formatMessage(
      {
        defaultMessage: "Printed {when}",
        description: "Foot of every printed page: the date and time it was printed",
      },
      { when: intl.formatDate(printedAt, { dateStyle: "medium", timeStyle: "short" }) },
    ),
  };

  return (
    <>
      {/* The sheet's stylesheet, rendered with the sheet. See `SHEET_CSS`. */}
      <style dangerouslySetInnerHTML={{ __html: sheetCss(paper, orientation, footer) + TOOLBAR_CSS }} />

      {/* Over exactly the width of the paper below it, so the controls line up with the
          sheet rather than with the window. */}
      <div className="toolbar" style={{ maxWidth: paperWidth(paper, orientation) }}>
        <Link to="/events/$eventId" params={{ eventId }} className="text-sm underline">
          <FormattedMessage defaultMessage="Back to the event" description="Link off the printable sheet" />
        </Link>
        {/* Which sheet, from the sheet — so moving from a round to its legs is one press
            rather than a trip back to the event and in again. **This event's format's** list,
            not a hard-wired one: it used to be the mikrosprint's, so every other format's
            picker offered the qualification of a race it was not running. See
            `formats/sheets.ts`. */}
        {sheets.length > 0 ? (
        <select
          className="picker"
          value={sheetKey({ stage, splits })}
          aria-label={intl.formatMessage({
            defaultMessage: "Which sheet",
            description: "Label of the sheet picker on the printable page",
          })}
          onChange={(e) => {
            const picked = sheets.find((sheet) => sheetKey(sheet) === e.currentTarget.value);
            if (!picked) return;
            void navigate({
              to: ".",
              replace: true,
              search: ((prev: Record<string, unknown>) => ({
                ...prev,
                stage: picked.stage,
                // Absent rather than false: `splits` is a flag, and a `?splits=false` in
                // somebody's address is a thing to explain.
                splits: picked.splits ? true : undefined,
                // The round travels between sheets that are of one, and is dropped moving to
                // one that is not: an overall carrying a round id is an address that says
                // something the paper does not.
                stage_id: picked.perRound ? round || undefined : undefined,
                // Another sheet has other columns: it starts from its own.
                fields: undefined,
                // The orientation goes too, so picking the legs gets the landscape they
                // default to instead of keeping the portrait of the sheet left behind.
                orientation: undefined,
              })) as never,
            });
          }}
        >
          {sheets.map((sheet) => (
            <option key={sheetKey(sheet)} value={sheetKey(sheet)}>
              {t(sheet.label)}
            </option>
          ))}
        </select>
        ) : null}
        {stage === "start_list" && !splits ? (
          <select
            className="picker"
            value={byClub ? "club" : byStart ? "start" : "class"}
            aria-label={intl.formatMessage({
              defaultMessage: "Group by",
              description: "Label of the grouping picker on a printable start list",
            })}
            onChange={(e) =>
              choose({
                group:
                  e.currentTarget.value === "club" || e.currentTarget.value === "start"
                    ? e.currentTarget.value
                    : undefined,
                // Each grouping has its own columns and its own defaults.
                fields: undefined,
              })
            }
          >
            <option value="class">
              {intl.formatMessage({
                defaultMessage: "By class",
                description: "Printable start list grouping: one table per class",
              })}
            </option>
            <option value="club">
              {intl.formatMessage({
                defaultMessage: "By club",
                description: "Printable start list grouping: one table per club",
              })}
            </option>
            <option value="start">
              {intl.formatMessage({
                defaultMessage: "Starter's list",
                description: "Printable start list grouping: one table per start time, for the start box (Hungarian: Rajtoltató)",
              })}
            </option>
          </select>
        ) : null}
        {offered.length > 1 ? (
          <ColumnChooser
            columns={offered}
            order={columnOrder}
            hidden={columnsHidden}
            changed={picked !== undefined}
            onChange={(next) =>
              choose({
                fields: arrangeColumns(offered, next.order, [])
                  .map((c) => (next.hidden.includes(c.field) ? `-${c.field}` : c.field))
                  .join(","),
              })
            }
            onReset={() => choose({ fields: undefined })}
          />
        ) : null}
        <span className="grow" />
        {(["a3", "a4", "a5"] as const).map((size) => (
          <Button
            key={size}
            type="button"
            size="sm"
            variant={paper === size ? "default" : "outline"}
            onClick={() => choose({ paper: size })}
          >
            {size.toUpperCase()}
          </Button>
        ))}
        {(["portrait", "landscape"] as const).map((paper) => (
          <Button
            key={paper}
            type="button"
            size="sm"
            variant={orientation === paper ? "default" : "outline"}
            onClick={() => choose({ orientation: paper })}
          >
            {paper === "portrait" ? (
              <FormattedMessage defaultMessage="Portrait" description="Paper orientation on the printable sheet" />
            ) : (
              <FormattedMessage defaultMessage="Landscape" description="Paper orientation on the printable sheet" />
            )}
          </Button>
        ))}
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() =>
            saveAsHtml(`${event.name} — ${sheetName}`, sheetCss(paper, orientation), intl.locale, [
              event.name,
              sheetName,
            ])
          }
        >
          <FormattedMessage
            defaultMessage="Save as HTML"
            description="Button on the printable sheet: download the sheet as a web page"
          />
        </Button>
        <Button type="button" size="sm" onClick={() => window.print()}>
          <FormattedMessage defaultMessage="Print" description="Button on the printable sheet" />
        </Button>
      </div>

      {failed ? (
        <p className="toolbar text-sm text-destructive" role="alert">
          {failed}
        </p>
      ) : null}

      <PrintableSheet
        heading={{
          event: event.name,
          stage: sheetName,
          date: event.date ?? undefined,
        }}
        classes={groups}
        columns={columns}
        splits={splits}
        labels={labels}
        paper={paper}
        orientation={orientation}
      />
    </>
  );
}

/**
 * The words for the stages that can be printed.
 *
 * Three literal `formatMessage` calls rather than a table keyed by stage id, because the
 * extractor reads the *source*: a descriptor held in a `Record` and passed by variable is
 * invisible to it, so the message never reaches the catalogue, and at runtime an id the
 * catalogue does not have falls back to its `defaultMessage`. The sheet was therefore
 * headed "Qualification" in every language, which no check caught — `check:message-ids`
 * compares the catalogue against the bundle, and a message that was never extracted is in
 * neither.
 *
 * A stage this does not know is shown by its own id: wrong-looking, and better than blank.
 */
function useStageLabel(stage: string): string {
  const intl = useIntl();
  const overall = intl.formatMessage({
    defaultMessage: "Overall",
    description: "Printed sheet heading for the overall standings",
  });
  return stage === "overall" ? overall : stage;
}

/**
 * The strip of controls above the sheet — on screen only.
 *
 * `display: none` under `@media print` rather than a class somebody has to remember: this
 * page exists to be printed, and a Print button printed onto the paper is the mistake it
 * would make every time.
 */
/**
 * The sheet on screen, saved as a page of its own: its markup as rendered — the columns,
 * grouping and paper chosen — and the stylesheet it is drawn with, which needs nothing of the
 * application's (`SHEET_BASE_CSS` is written for a bare document). Opened anywhere, it looks as
 * the printout does, and prints the same.
 */
function saveAsHtml(title: string, css: string, lang: string, name: string[]) {
  const sheet = document.querySelector(".sheet");
  if (!sheet) return;
  const escape = (text: string) =>
    text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  const page = `<!doctype html>
<html lang="${escape(lang)}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(title)}</title>
<style>
html, body { margin: 0; background: #fff; }
${css}
</style>
</head>
<body>
${sheet.outerHTML}
</body>
</html>
`;
  download(`${exportFileName(name, "")}.html`, page, "text/html");
}

const TOOLBAR_CSS = `
.toolbar {
  display: flex; align-items: center; flex-wrap: wrap; gap: 0.5rem;
  margin: 0 auto;
  /* The gap under it is the point: the controls used to sit flush on the top edge of the
     paper, which read as though they were printed on it. */
  padding: 0.75rem 12mm 0.75rem;
}
.toolbar .grow { flex: 1; }
.toolbar .picker {
  font: inherit; font-size: 0.875rem; padding: 0.25rem 0.5rem;
  border: 1px solid currentColor; border-radius: 0.375rem; background: transparent;
}
@media print { .toolbar { display: none !important; } }
`;
