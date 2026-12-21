import * as React from "react";
import { useStateFrom } from "@/lib/useStateFrom";
import { AstroidIcon } from "lucide-react";
import { useIntl } from "react-intl";

import { useEvent } from "@/api/events";
import { useArrivedReads } from "@/api/readoutArrivals";
import { fullReadoutRow, readoutRowsForCard, rowForRead, useAssignReadout } from "@/api/readouts";
import { requestErrorText } from "@/components/RequestError";
import { ValuePicker } from "@/components/DataGrid/ValuePicker";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

import { useReadoutRounds } from "@/components/ReadoutRouting";

import { anotherRunEntry, anotherRunName, NOT_COPIED, samePerson } from "./anotherRun";
import { useReadouts } from "./common";
import { useFormatHost } from "./context";
import { HalfDayButtons, HandPunches, PunchTable, punchesOf } from "./Punches";
import { asDuration } from "./duration";
import { DESK_ENTRY_FIELDS, type EntryField, nativeFormat } from "./index";
import { enterable } from "./multiday/stageClasses";

/** One entry, as the picker offers it. */
interface Entry {
  id: string;
  name?: string;
  last_name?: string;
  first_name?: string;
  si_card?: string | number | null;
  category_id?: string;
  /** A spare map, not a runner: nobody's run can be one. */
  vacant?: boolean | string;
  club?: string;
  person_id?: string;
  register_id?: string;
  birth_year?: string | number;
  [field: string]: unknown;
}


/** What the format's `result` column says when a read has no runner against it. */
export const NO_RUNNER = ["UNCLAIMED", "UNASSIGNED", "UNCHOSEN"];

/** The course a card's punches point to, and the classes on it. */
interface CourseGuess {
  name: string;
  categoryIds: string[];
}

/** A read waiting to be given a runner. */
interface Request {
  id: string;
  card: string;
  current: string | null;
  /** Opened by a card landing rather than by somebody asking for it. */
  prompted?: boolean;
}

type Listener = (request: Request) => void;
const listeners = new Set<Listener>();

/**
 * Asks for a read to be given a runner, from anywhere on the event.
 *
 * A module-level nudge rather than a prop or a context, because the two things that raise
 * it are nowhere near each other: a row's menu, deep inside a grid, and a card landing,
 * which is not part of any screen at all. Both mean the same thing — *somebody has to say
 * whose run this is* — and both should reach the one dialog.
 */
export function requestAssign(request: Request) {
  for (const listener of listeners) listener(request);
}

/**
 * The round a read is filed under, as this dialog offers it.
 *
 * Empty is "do not say", which means two different things and both are the right default for
 * the format they belong to: on a format whose rounds overlap it means *let the card decide*,
 * and on one whose desk chooses the round it means *leave it where the finish filed it*.
 * Either way, absent leaves the stamp alone — see the server's `AssignRequest`.
 */
type Round = string;

/** The fields a new entry is made from, keyed by document field. */
type Draft = Record<string, string>;

/**
 * The dialog that answers "whose run was that, and which one", wherever somebody is on the
 * event.
 *
 * Mounted around every screen the format draws, not on the finish page alone: a card is read
 * while somebody is correcting an entry as often as while they are watching the finish list,
 * and a prompt that only appeared on one screen would be a prompt that mostly did not appear.
 *
 * Why it asks at all, why the round is offered here, why an entry can be created from it, and
 * what "not saying" means on each kind of format: `docs/READING_A_CARD.md`.
 *
 * Which fields the entry is made from is the format's, through `FormatDefinition.entryFields`.
 * It used to be the mikrosprint's five wherever this was mounted, so a stage race would have
 * been given a birth year it has no column for.
 */
export function AssignReads({ children }: { children: React.ReactNode }) {
  const intl = useIntl();
  const { api, event, formatId, t, can } = useFormatHost();
  const assign = useAssignReadout();
  // The same rounds the picker in the bar offers, so "which run was this" and "where are
  // card reads going" cannot disagree about what the rounds of this event are — including
  // on a stage race, where they are rows somebody added this morning.
  const { stages: rounds, byRunOrder } = useReadoutRounds(event.id);
  const entryFields: EntryField[] = nativeFormat(formatId)?.entryFields ?? DESK_ENTRY_FIELDS;
  // Where cards are not tied to runners — the event's setting, not the request, so a read
  // opened from its row's menu asks the same way as one a card raised.
  const { data: eventDoc } = useEvent(event.id);
  const untied = eventDoc.schema?.config?.cards_tied === false;
  // Whether one person may run several classes in a round: then a run is given a class as well
  // as a runner, and another class than their entry's enters them again in it.
  const several = eventDoc.schema?.config?.several_categories === true;

  const [request, setRequest] = React.useState<Request | null>(null);
  const [entries, setEntries] = React.useState<Entry[] | null>(null);
  const [classes, setClasses] = React.useState<{ id: string; name: string }[]>([]);
  const [round, setRound] = React.useState<Round>("");
  const [runner, setRunnerState] = React.useState<string | null>(null);
  // The class this run is in, where somebody chose one; null is the default (`runClassFor`).
  const [runClass, setRunClass] = React.useState<string | null>(null);
  const setRunner = (next: string | null) => {
    setRunnerState(next);
    setRunClass(null);
  };
  const [draft, setDraft] = React.useState<Draft | null>(null);
  // The course the card's punches look like, for a runner entered here.
  const [guess, setGuess] = React.useState<CourseGuess | null>(null);
  // The round this read is in, for "already ran here" (`priorRuns`).
  const [readStage, setReadStage] = React.useState<string>("");
  // What the card recorded, shown beside the form: whose run it was is often settled by it.
  const [punches, setPunches] = React.useState<ReturnType<typeof punchesOf> | null>(null);
  const [busy, setBusy] = React.useState(false);
  // **Both runs count**: this read goes to a new entry of the same person, "… #2", rather than
  // being a second read of their run to choose between (`anotherRun.ts`).
  const [asAnotherRun, setAsAnotherRun] = React.useState(false);
  // The error itself: an axios failure stringifies to "Request failed with status code
  // 400", and the sentence worth reading is in the body — see `requestErrorText`.
  const [error, setError] = React.useState<unknown>(null);

  React.useEffect(() => {
    const listener: Listener = (next) =>
      // Never over the top of a card somebody is part-way through naming: the second
      // dialog would replace the first, and the answer they were about to give is lost.
      setRequest((current) => {
        if (current) return current;
        setRound("");
        setRunner(next.current);
        setDraft(null);
        setGuess(null);
        setPunches(null);
        setReadStage("");
        setError(null);
        setAsAnotherRun(false);
        return next;
      });
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, []);

  /**
   * A card this page has just stored, which no entry claims.
   *
   * Only reads *this page* stored — see `api/readoutArrivals.ts`. The read is looked up
   * rather than guessed at: whether a card matches an entry is the format's judgement, made
   * against the whole entry list, and the code that posted a card number knows nothing
   * about who holds it.
   *
   * That covers the invented station and a real one alike: a card held to the machine's
   * reader is posted by this page too (`api/stationReads.ts`), and since the station's
   * reads now arrive by stream rather than on a two-second poll, this fires while the
   * runner is still at the desk.
   */
  useArrivedReads(
    // Both handles: the announcer uses whatever the URL carries, which is the slug on a
    // link somebody was sent and the id on one built from a document.
    [event.id, event.slug],
    (read) => {
      // An assignment is not a question. It is announced for the printer’s sake, and
      // re-asking whose card it is a moment after somebody said would be the dialog arguing.
      if (read.reason === "assigned") return;
      if (!can.record || !read.cardNumber) return;
      void (async () => {
        // The row it *became*, which is not always the row with the id this page generated —
        // see `rowForRead`. A card read a second time collapses into the read already
        // stored, and looking it up by id found nothing, so the question was never asked.
        const row = await rowForRead(event.id, read);
        if (!row || !NO_RUNNER.includes(String(row.result ?? ""))) return;
        requestAssign({
          // The stored read's own id, for the same reason: assigning the one this page
          // invented would name a readout that is not there.
          id: String(row.id ?? read.id),
          card: read.cardNumber ?? "",
          current: null,
          prompted: true,
        });
      })();
    },
    // Heard late rather than not at all. This dialog lives inside the format's screens, so a
    // card read while somebody is on the overview — or in the seconds after the application
    // opens, which is exactly when a station is being tested — was announced to nobody and
    // the read sat unclaimed with the question never asked.
    { replay: true },
  );

  // Loaded when the dialog is first needed rather than with the screen: an event's pages
  // are open all afternoon and most of that time nobody is assigning anything, and this is
  // three and a half thousand documents.
  React.useEffect(() => {
    if (!request || entries) return;
    let cancelled = false;
    void (async () => {
      const [people, categories] = await Promise.all([
        api.list<Entry>("competitors"),
        api.list<{ id: string; name?: string }>("categories"),
      ]);
      if (cancelled) return;
      setEntries(people);
      setClasses(enterable(categories).map((c) => ({ id: c.id, name: c.name ?? c.id })));
    })();
    return () => {
      cancelled = true;
    };
  }, [request, entries, api]);

  // The read itself, for its punches beside the form and — where cards are not tied — the
  // class the format guessed from them (`multiday::reads::guess_course`, on the row).
  React.useEffect(() => {
    if (!request) return;
    let cancelled = false;
    void (async () => {
      try {
        const row = await fullReadoutRow(event.id, { id: request.id, card_number: request.card });
        if (cancelled) return;
        setPunches(punchesOf(row));
        setReadStage(String(row.stage_id ?? ""));
        const ids = row.guessed_category_ids;
        if (untied && row.category_guessed === true && Array.isArray(ids))
          setGuess({ name: String(row.guessed_course ?? ""), categoryIds: ids.map(String) });
      } catch {
        // No punches and no guess is the form as it was.
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per request
  }, [request?.id]);

  // The guess into a form nobody has touched the class of yet, once both have arrived — once
  // per guess and list of classes, during render rather than after it.
  const guessedClass = guess?.categoryIds.find((id) => classes.some((c) => c.id === id));
  const [guessApplied, setGuessApplied] = React.useState<unknown>(null);
  if (guessedClass && guessApplied !== `${guessedClass}|${classes[0]?.id ?? ""}`) {
    setGuessApplied(`${guessedClass}|${classes[0]?.id ?? ""}`);
    setDraft((held) =>
      held && held.category_id === (classes[0]?.id ?? "") ? { ...held, category_id: guessedClass } : held,
    );
  }

  // Every club already on an entry, for the new runner's club — what the entry list offers.
  const clubs = React.useMemo(
    () =>
      [...new Set((entries ?? []).map((e) => String(e.club ?? "").trim()).filter(Boolean))].sort((a, b) =>
        a.localeCompare(b, "hu"),
      ),
    [entries],
  );

  const classNames = React.useMemo(
    () => Object.fromEntries(classes.map((c) => [c.id, c.name])),
    [classes],
  );

  const options = React.useMemo(
    () =>
      (entries ?? [])
        .filter((entry) => entry.vacant !== true && entry.vacant !== "true")
        .map((entry) => ({
        value: entry.id,
        label:
          [entry.last_name, entry.first_name]
            .filter(Boolean)
            .join(" ")
            .trim() ||
          entry.name ||
          entry.id,
        // The class and the card, because two people share a name more often than a race
        // has a runner nobody can tell apart — and the card number is what the desk is
        // holding while it decides.
        hint: [classNames[entry.category_id ?? ""], entry.si_card]
          .filter(Boolean)
          .join(" · "),
      })),
    [entries, classNames],
  );

  // A blank entry with the card that was read, in the format's fields.
  const blankDraft = (card: string): Draft => ({
    ...Object.fromEntries(entryFields.map((spec) => [spec.field, ""])),
    // The number that was just read. An unknown card means nobody holds it, so the entry
    // being made is the one that should.
    si_card: card,
    category_id:
      guess?.categoryIds.find((id) => classes.some((c) => c.id === id)) ?? classes[0]?.id ?? "",
  });

  // Where cards are not tied to runners, the list and a new runner are one form: such an
  // event often has nobody entered, so asking for a second step to enter them is the common
  // case behind a button. Opened blank for every card, once the classes are known.
  // Once per request, when the entries are in — during render, so the first frame has it.
  const blankKey = untied && entries !== null ? `request:${request?.id ?? ""}` : null;
  const [blankFor, setBlankFor] = React.useState<string | null>(null);
  if (blankKey !== null && blankKey !== blankFor) {
    setBlankFor(blankKey);
    if (!draft) setDraft(blankDraft(request?.card ?? ""));
  }

  const close = () => {
    setRequest(null);
    setDraft(null);
    setError(null);
  };

  /**
   * Writes both answers, in the order that keeps a half-finished one harmless.
   *
   * The entry is created first where there is one to create, because a read assigned to an
   * id that was never written is a read pointing at nothing. Both go through the one assign
   * call, which the server takes as one operation — so the history reads as one act and
   * undoes as one.
   */
  // A demo event's runner nobody entered, made up the way "Invent entries" makes a field — one
  // person, in the class the form has — into the form, for the desk to look at and save. The
  // card the read came on and the class stay; nothing is written until somebody presses assign.
  const [inventing, setInventing] = React.useState(false);
  const inventRunner = async () => {
    if (!draft) return;
    setInventing(true);
    setError(null);
    try {
      const made = await api.call<{ competitors?: Record<string, unknown>[] }>("invent_entries", {
        count: 1,
        category_ids: draft.category_id ? [draft.category_id] : undefined,
        seed: Date.now() % 1_000_000,
        year: new Date().getFullYear(),
      });
      const person = made.competitors?.[0];
      if (!person) return;
      const next: Draft = { ...draft };
      for (const spec of entryFields)
        if (spec.field !== "si_card" && person[spec.field] != null) next[spec.field] = String(person[spec.field]);
      setDraft(next);
      setRunner(null);
    } catch (e) {
      setError(e);
    } finally {
      setInventing(false);
    }
  };

  const chosenEntry = runner ? (entries ?? []).find((e) => e.id === runner) : undefined;
  /** Their entry's class, unless the punches point to a course it is not on. */
  const defaultClass = (() => {
    const own = chosenEntry?.category_id ?? "";
    const guessed = guess?.categoryIds.find((id) => classes.some((c) => c.id === id));
    return guessed && !guess?.categoryIds.includes(own) ? guessed : own;
  })();
  const classOfRun = runClass ?? defaultClass;

  /**
   * Where the run is in another class than the chosen entry's: the same person's entry in that
   * class if there is one, else the document entering them again in it — the person, not the
   * entry: no number, no start, no hire, none of the old entry's import id.
   */
  const secondEntry = (): { existing?: string; doc: Record<string, unknown> } | null => {
    if (!chosenEntry || !classOfRun || classOfRun === chosenEntry.category_id) return null;
    const twin = (entries ?? []).find(
      (e) => e.id !== chosenEntry.id && e.category_id === classOfRun && samePerson(e, chosenEntry),
    );
    if (twin) return { existing: twin.id, doc: {} };
    const doc: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(chosenEntry))
      if (!NOT_COPIED.has(key) && !key.startsWith("start")) doc[key] = value;
    doc.category_id = classOfRun;
    return { doc };
  };

  const confirm = async () => {
    if (!request) return;
    const entering = making ? draft : null;
    setBusy(true);
    setError(null);
    try {
      let competitorId = runner;
      const again = several && !entering ? secondEntry() : null;
      if (again?.existing) competitorId = again.existing;
      else if (again) {
        const created = await api.operation(t("Enter a runner in another class"), () =>
          api.create<{ id: string }>("competitors", again.doc), "finish.enter_again",
        );
        competitorId = created.id;
      }
      // Counted as a run of its own: the person entered again in the same class, numbered.
      const target = (entries ?? []).find((e) => e.id === competitorId);
      if (asAnotherRun && !entering && target) {
        const doc = anotherRunEntry(target, entries ?? []);
        const created = await api.operation(t("Count another run"), () =>
          api.create<{ id: string }>("competitors", doc), "finish.another_run",
        );
        competitorId = created.id;
      }
      if (entering) {
        const doc: Record<string, unknown> = { category_id: entering.category_id ?? "" };
        for (const spec of entryFields) {
          const written = (entering[spec.field] ?? "").trim();
          // `null` rather than an empty string on a number nobody was asked for, which is the
          // ordinary case at a finish: the same thing the grid writes when the cell is
          // cleared, so an entry made here and one made in the list are the same document.
          doc[spec.field] = spec.numeric ? (written ? Number(written) : null) : written;
        }
        const created = await api.operation(t("Enter a runner at the finish"), () =>
          api.create<{ id: string }>("competitors", doc), "finish.enter_runner",
        );
        competitorId = created.id;
      }
      if (!competitorId) return;
      const assignTo = (readoutId: string) =>
        assign.mutateAsync({
          eventId: event.id,
          readoutId,
          competitorId,
          // Absent leaves the stamp alone, which is what "let the card decide" means on a
          // read that never had one — see the server's `AssignRequest`.
          stageId: round || undefined,
        });
      try {
        await assignTo(request.id);
      } catch (e) {
        // **A read the server never stored**: an identical re-read of a card it already holds
        // is kept once (`SiReadoutStore::create_if_new`), so the id this page made up for it
        // names nothing. The run is the card's stored read — the newest — and that is what
        // gets assigned, rather than "not found" at every press.
        const status = (e as { response?: { status?: number } }).response?.status;
        if (status !== 404 || !request.card) throw e;
        const stored = (await readoutRowsForCard(event.id, request.card))
          .filter((row) => String(row.id ?? "") !== request.id)
          .sort((a, b) => String(a.read_at ?? "").localeCompare(String(b.read_at ?? "")))
          .at(-1);
        if (!stored?.id) throw e;
        await assignTo(String(stored.id));
      }
      close();
      // The entry list this dialog holds is now a card behind, and the next unknown card
      // would offer a list without the person just entered on it.
      setEntries(null);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };

  // A class, and something to call them. Which of the name fields carries it is the format's
  // business — a format naming only `name` is as complete as one naming two halves — so this
  // asks whether *any* non-card field was filled rather than naming one.
  const named = entryFields.some(
    (spec) => spec.field !== "si_card" && (draft?.[spec.field] ?? "").trim(),
  );
  // Making an entry: always once the separate form is open; on the one form, once somebody
  // has started typing a name rather than choosing one from the list.
  const making = Boolean(draft) && (!untied || named);
  const ready = Boolean(making ? draft?.category_id && named : runner);

  // **Whether this person has already run here.** The entry the read would go to — the chosen
  // one, or their entry in the class picked for this run — and every other read already given
  // to it in this read's round. Assigning one more makes two reads of one run to choose between,
  // which is worth knowing before rather than finding on the finish list.
  const allReads = useReadouts<Record<string, unknown>>();
  const targetId =
    !runner || making
      ? null
      : several && chosenEntry && classOfRun !== chosenEntry.category_id
        ? (secondEntry()?.existing ?? null)
        : runner;
  const targetEntry = targetId ? (entries ?? []).find((e) => e.id === targetId) : undefined;
  const priorReads = (() => {
    if (!targetId || !request) return [];
    const card = String(targetEntry?.si_card ?? "");
    return allReads.filter((r) => {
      if (String(r.id) === request.id || r.in_results === false) return false;
      const mine =
        String(r.competitor_id ?? "") === targetId ||
        (!untied && !r.competitor_id && card !== "" && String(r.card_number ?? "") === card);
      if (!mine) return false;
      const stage = String(r.stage_id ?? "");
      return rounds.length <= 1 || !readStage || !stage || stage === readStage;
    });
  })();
  // Their verdicts, as the finish list has them — none while the ones for another set of reads
  // are still being asked for.
  const priorKey = priorReads.map((r) => String(r.id)).join(",");
  const [priorRows, setPriorRows] = useStateFrom<Record<string, unknown>[]>([], priorKey);
  React.useEffect(() => {
    let cancelled = false;
    if (!priorKey) return;
    void Promise.all(
      priorReads.slice(0, 3).map((r) =>
        fullReadoutRow(event.id, { id: String(r.id), card_number: r.card_number }).catch(() => r),
      ),
    ).then((rows) => {
      if (!cancelled) setPriorRows(rows);
    });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- by the reads' ids
  }, [priorKey, event.id]);


  const roundButton = (value: Round, label: string) => (
    <Button
      key={value}
      type="button"
      size="sm"
      variant={round === value ? "default" : "outline"}
      onClick={() => setRound(value)}
    >
      {label}
    </Button>
  );

  return (
    <>
      {children}

      <Dialog open={Boolean(request)} onOpenChange={(next) => !next && close()}>
        <DialogContent
          className={`max-h-[85vh] overflow-y-auto ${punches?.length ? "sm:max-w-4xl" : ""}`}
        >
          <DialogHeader>
            <DialogTitle>
              {t("Whose run is card {card}?", { card: request?.card || "—" })}
            </DialogTitle>
          </DialogHeader>
          {/* The form, and what the card recorded beside it — smaller, because the form is
              what is being answered and the punches are what it is answered from. */}
          <div
            className={
              punches?.length ? "grid gap-4 sm:grid-cols-[minmax(0,1fr)_16rem]" : "grid"
            }
          >
            <div className="grid min-w-0 gap-4">
            <p className="text-sm text-muted-foreground">
              {request?.prompted && untied
                ? t(
                    "This card has just been read. Cards are not tied to runners in this competition, so say whose run it was now, while they are still standing here — or skip, and it waits on the finish list.",
                  )
                : request?.prompted
                ? t(
                    "This card has just been read and no entry holds its number. Say whose run it was now, while they are still standing here — or skip, and it waits on the finish list.",
                  )
                : untied
                ? t(
                    "Cards are not tied to runners in this competition, so the number says nothing about whose run this was. Choose them, or enter them.",
                  )
                : t(
                    "The number on a card says whose it is, and it is wrong whenever somebody ran with a stick that is not theirs. What you choose here beats the number.",
                  )}
            </p>

            {entries === null ? (
              <p className="text-sm text-muted-foreground">{t("Loading…")}</p>
            ) : untied ? (
              <div className="grid gap-3">
                <ValuePicker
                  value={runner}
                  options={options}
                  placeholder={t("Choose a runner…")}
                  onSelect={(competitorId) => {
                    setRunner(competitorId);
                    // One answer at a time: choosing somebody drops a name half typed below.
                    if (competitorId) setDraft(blankDraft(draft?.si_card ?? request?.card ?? ""));
                  }}
                />
                {draft ? (
                  <NewEntry
                    draft={draft}
                    fields={entryFields}
                    classes={classes}
                    guess={guess}
                    onInvent={event.demo && can.record ? () => void inventRunner() : undefined}
                    inventing={inventing}
                    clubs={clubs}
                    onChange={(next) => {
                      setDraft(next);
                      setRunner(null);
                    }}
                    t={t}
                  />
                ) : null}
              </div>
            ) : draft ? (
              <NewEntry
                draft={draft}
                fields={entryFields}
                classes={classes}
                guess={guess}
                onInvent={event.demo && can.record ? () => void inventRunner() : undefined}
                inventing={inventing}
                clubs={clubs}
                onChange={setDraft}
                onCancel={() => setDraft(null)}
                t={t}
              />
            ) : (
              <div className="grid gap-2">
                <ValuePicker
                  value={runner}
                  options={options}
                  placeholder={t("Choose a runner…")}
                  autoFocus
                  onSelect={(competitorId) => setRunner(competitorId)}
                />
                <div>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    onClick={() => setDraft(blankDraft(request?.card ?? ""))}
                  >
                    {t("Nobody here — enter a new runner")}
                  </Button>
                </div>
              </div>
            )}

            {several && runner && chosenEntry && !making ? (
              <div className="grid gap-1.5 border-t pt-3">
                <Label className="text-xs">{t("Class of this run")}</Label>
                <ClassPicker
                  classes={classes}
                  guess={guess}
                  value={classOfRun}
                  onChange={setRunClass}
                  t={t}
                />
                {classOfRun !== chosenEntry.category_id ? (
                  <p className="text-xs text-blue-600 dark:text-blue-400">
                    {secondEntry()?.existing
                      ? t("Assigned to their entry in {class}.", { class: classNames[classOfRun] ?? classOfRun })
                      : t("Entered in {from}; assigning enters them again in {to}, with this run.", {
                          from: classNames[chosenEntry.category_id ?? ""] ?? "—",
                          to: classNames[classOfRun] ?? classOfRun,
                        })}
                  </p>
                ) : null}
              </div>
            ) : null}

            {priorReads.length && targetEntry ? (
              <div className="grid gap-1 rounded-md border border-amber-300 bg-amber-50 p-2.5 text-xs dark:border-amber-700 dark:bg-amber-950/40">
                <p className="font-medium">
                  {t("{name} has already run {class} in this round:", {
                    name: String(targetEntry.name ?? ""),
                    class: classNames[targetEntry.category_id ?? ""] ?? "—",
                  })}
                </p>
                <ul className="grid gap-0.5">
                  {(priorRows.length ? priorRows : priorReads).map((r) => (
                    <li key={String(r.id)} className="tabular-nums">
                      {[
                        resultLabel(String(r.result ?? ""), t),
                        typeof r.result_seconds === "number" ? asDuration(r.result_seconds) : null,
                        t("Card {card}", { card: String(r.card_number ?? "—") }),
                        typeof r.read_at === "string"
                          ? new Date(r.read_at).toLocaleTimeString(intl.locale, { hour: "2-digit", minute: "2-digit" })
                          : null,
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                    </li>
                  ))}
                </ul>
                <p className="text-muted-foreground">
                  {asAnotherRun
                    ? t("This read becomes a run of its own, {name}, with its own result.", {
                        name: anotherRunName(targetEntry, entries ?? []),
                      })
                    : t("Assigning this read too adds another read of the same run, to decide between on the finish list.")}
                </p>
                <label className="flex items-center gap-2 font-medium">
                  <input
                    type="checkbox"
                    className="size-4 accent-primary"
                    checked={asAnotherRun}
                    onChange={(e) => setAsAnotherRun(e.target.checked)}
                  />
                  {t("Both count: make this {name}", { name: anotherRunName(targetEntry, entries ?? []) })}
                </label>
              </div>
            ) : null}

            {/* Nothing to say on a format with one round, which is most of them. */}
            {rounds.length > 1 ? (
              <div className="grid gap-1.5 border-t pt-3">
                <Label className="text-xs">{t("Which run was this?")}</Label>
                <div className="flex flex-wrap gap-2">
                  {roundButton(
                    "",
                    byRunOrder ? t("Let the card decide") : t("Leave it where it landed"),
                  )}
                  {rounds.map((option) =>
                    roundButton(
                      option.id,
                      option.translate ? t(option.label) : option.label,
                    ),
                  )}
                </div>
                <p className="text-xs text-muted-foreground">
                  {round !== ""
                    ? t(
                        "Filed under this round whatever else says otherwise. Use it for a run whose other half was never read.",
                      )
                    : byRunOrder
                      ? t(
                          "A runner's first run is the qualification and their second is the final, worked out from the card's own start punch. Leave it here unless you know better.",
                        )
                      : t(
                          "Keeps the round the finish was on when this card was read. Leave it here unless the card came in late, or out of a backup.",
                        )}
                </p>
              </div>
            ) : null}

            {error ? (
              <p role="alert" className="text-sm text-destructive">
                {requestErrorText(error, intl)}
              </p>
            ) : null}

            </div>
            {punches?.length ? (
              <aside className="min-w-0 border-t pt-3 sm:col-start-2 sm:row-span-2 sm:row-start-1 sm:border-t-0 sm:border-l sm:pt-0 sm:pl-4">
                <p className="mb-1 text-xs font-medium text-muted-foreground">
                  {t("The punches on card {card}", { card: request?.card || "—" })}
                </p>
                <div className="max-h-[60vh] overflow-y-auto [&_table]:text-[13px] [&_td]:py-1 [&_td]:pr-3 [&_th]:pr-3">
                  <PunchTable punches={punches} compact />
                </div>
                {request ? (
                  <div className="mt-2">
                    <HalfDayButtons readoutId={request.id} card={request.card} onMoved={(moved) => setPunches(moved)} />
                    {/* Seldom needed, and two rows of fields each time: folded. */}
                    <details className="mt-2 text-sm">
                      <summary className="cursor-pointer text-muted-foreground">{t("A start or finish time given by hand")}</summary>
                      <div className="mt-2">
                        <HandPunches readoutId={request.id} />
                      </div>
                    </details>
                  </div>
                ) : null}
              </aside>
            ) : null}
            {/* Its own cell: under the form beside the punches on a wide screen, and after the
                punches on a phone, where the two columns stack. */}
            <div className="flex items-start justify-end gap-2 sm:col-start-1">
              {request?.prompted ? (
                <Button type="button" variant="ghost" disabled={busy} onClick={close}>
                  {t("Skip")}
                </Button>
              ) : null}
              <Button type="button" disabled={!ready || busy} loading={busy} onClick={() => void confirm()}>
                {making || (several && chosenEntry && classOfRun !== chosenEntry.category_id && !secondEntry()?.existing)
                ? t("Enter and assign")
                : t("Assign")}
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>
    </>
  );
}

/**
 * The entry being made, in the fields this format's competitors have.
 *
 * Declared by the format (`FormatDefinition.entryFields`), in the order somebody says them
 * out loud at a desk: family name first, which is how a Hungarian start list reads. The card
 * is the one just read, shown and not editable: it is the one thing on the form already known.
 */
function NewEntry({
  draft,
  fields,
  classes,
  guess,
  onChange,
  onCancel,
  onInvent,
  inventing = false,
  clubs = [],
  t,
}: {
  draft: Draft;
  fields: EntryField[];
  classes: { id: string; name: string }[];
  /** The course the card looks like; its classes are offered first. */
  guess: CourseGuess | null;
  onChange: (next: Draft) => void;
  /** Back to the list; absent where the list and this are one form, and nothing is focused. */
  onCancel?: () => void;
  /** A demo event's "make one up" — a name and club invented for the class chosen. */
  onInvent?: () => void;
  /** Whether a made-up runner is on its way. */
  inventing?: boolean;
  /** The clubs already on entries, offered for the club the way the entry list offers them. */
  clubs?: string[];
  t: (message: string, values?: Record<string, unknown>) => string;
}) {
  const intl = useIntl();
  return (
    <div className="grid gap-3 rounded-md border border-dashed p-3">
      <div className="flex items-center justify-between gap-2">
        <span className="flex flex-wrap items-center gap-2 text-sm font-medium">
          {onCancel ? t("A runner who is not entered") : t("Or a runner who is not entered")}
          {onInvent ? (
            <Button type="button" size="sm" variant="demo" className="h-7" disabled={inventing} onClick={onInvent}>
              <AstroidIcon className="size-3.5" aria-hidden />
              {t("Make one up")}
            </Button>
          ) : null}
        </span>
        {onCancel ? (
          <Button type="button" size="sm" variant="ghost" onClick={onCancel}>
            {t("Back to the list")}
          </Button>
        ) : null}
      </div>
      <div className="grid gap-3 sm:grid-cols-2">
        {fields.map((spec, index) => (
          <div key={spec.field} className="grid gap-1">
            <Label className="text-xs" htmlFor={`new-${spec.field}`}>
              {t(spec.label)}
            </Label>
            {spec.field === "club" ? (
              <ValuePicker
                id={`new-${spec.field}`}
                value={draft.club || null}
                options={clubs.map((club) => ({ value: club, label: club }))}
                onSelect={(club) => onChange({ ...draft, club: club ?? "" })}
                createLabel={(typed) =>
                  intl.formatMessage(
                    {
                      defaultMessage: "Use “{name}”",
                      description: "Picker row taking a value that is not in the list yet",
                    },
                    { name: typed },
                  )
                }
                onCreate={(typed) => onChange({ ...draft, club: typed })}
              />
            ) : (
            <Input
              id={`new-${spec.field}`}
              autoFocus={Boolean(onCancel) && index === 0}
              // The card is the one that was just read: shown, not asked.
              readOnly={spec.field === "si_card"}
              tabIndex={spec.field === "si_card" ? -1 : undefined}
              className={spec.field === "si_card" ? "h-9 bg-muted text-muted-foreground" : "h-9"}
              value={draft[spec.field] ?? ""}
              onChange={(e) => onChange({ ...draft, [spec.field]: e.currentTarget.value })}
            />
            )}
          </div>
        ))}
      </div>
      <div className="grid gap-1">
        <Label className="text-xs">{t("Class")}</Label>
        <ClassPicker
          classes={classes}
          guess={guess}
          value={draft.category_id ?? ""}
          onChange={(category_id) => onChange({ ...draft, category_id })}
          t={t}
        />
      </div>
    </div>
  );
}

/** A class, with the ones on the course the card's punches match first, and which course. */
function ClassPicker({
  classes,
  guess,
  value,
  onChange,
  t,
}: {
  classes: { id: string; name: string }[];
  guess: CourseGuess | null;
  value: string;
  onChange: (categoryId: string) => void;
  t: (message: string, values?: Record<string, unknown>) => string;
}) {
  const onCourse = classes.filter((c) => guess?.categoryIds.includes(c.id));
  const rest = classes.filter((c) => !guess?.categoryIds.includes(c.id));
  return (
    <>
      {/* A searchable picker once there are enough classes to scroll past. A mikrosprint
          has four and a plain list of four is a search box nobody needs; a club programme
          is forty, and a native select of forty is a scroll somebody misses their class in
          with a queue behind them. */}
      {classes.length > 12 ? (
        <ValuePicker
          value={value || null}
          options={[...onCourse, ...rest].map((option) => ({ value: option.id, label: option.name }))}
          placeholder={t("Choose a class…")}
          onSelect={(category_id) => onChange(category_id ?? "")}
        />
      ) : (
        <select
          aria-label={t("Class")}
          className="h-9 rounded-md border bg-background px-2 text-sm"
          value={value}
          onChange={(e) => onChange(e.currentTarget.value)}
        >
          {onCourse.length ? (
            <>
              <optgroup label={t("On course {course}", { course: guess?.name ?? "" })}>
                {onCourse.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.name}
                  </option>
                ))}
              </optgroup>
              <optgroup label={t("Other classes")}>
                {rest.map((option) => (
                  <option key={option.id} value={option.id}>
                    {option.name}
                  </option>
                ))}
              </optgroup>
    </>
        ) : (
          classes.map((option) => (
            <option key={option.id} value={option.id}>
              {option.name}
            </option>
          ))
        )}
      </select>
    )}
    {onCourse.length ? (
      <p className="text-xs text-muted-foreground">
        {onCourse.length === 1
          ? t("The card's punches match course {course}, which only this class runs.", {
              course: guess?.name ?? "",
            })
          : t("The card's punches match course {course}, which {count} classes run: choose which.", {
              course: guess?.name ?? "",
              count: onCourse.length,
            })}
      </p>
    ) : null}
    </>
  );
}

/** A read's verdict in words, as the finish list's Result column says it. */
function resultLabel(code: string, t: (message: string) => string): string | null {
  const words: Record<string, string> = {
    OK: "OK",
    MP: "Mispunch",
    DNF: "Retired",
    DSQ: "Disqualified",
    DNS: "Did not start",
    UNDECIDED: "Another read — decide which",
    SUPERSEDED: "OK, but there is a better result",
  };
  return words[code] ? t(words[code]) : null;
}
