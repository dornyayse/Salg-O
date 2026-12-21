import * as React from "react";
import { useIntl } from "react-intl";

import {
  type ReadoutPunch,
  type SiReadout,
  readoutRowsForCard,
  useSyncReadouts,
} from "@/api/readouts";
import { requestErrorText } from "@/components/RequestError";
import { ValuePicker } from "@/components/DataGrid/ValuePicker";
import { ChevronDownIcon, ChevronUpIcon, DicesIcon, XIcon } from "lucide-react";

import { type InventedCard, readInventedCard, unmatchedCard } from "@/api/inventedReads";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { cn } from "@/lib/utils";

import { useReadoutRounds } from "@/components/ReadoutRouting";

import { useFormatHost } from "./context";
import { timeOfDay } from "./table";
import { hexId } from "@/lib/randomId";

/**
 * Typing a card in by hand, into the round somebody chooses.
 *
 * Everything else on this screen assumes the punches came off a stick, and the days they did
 * not are the days that matter: a card that would not read, a stick cleared before the desk saw
 * it, a cable out during the final, a run on paper because the reader was in somebody's car.
 * Without this the run is lost — or worse, half the field is typed into the *results* and the
 * splits, penalties and overall are computed from a card list missing them.
 *
 * A read typed here is an ordinary read, stored by the route a station's is (`useSyncReadouts` →
 * `POST /readouts`), so there is no second kind of result to keep in step.
 *
 * **The round is asked here and stamped**, on any format that has more than one. A card read at
 * a station takes its round from somewhere — the desk's choice on a stage race, its position
 * among that runner's runs on a mikrosprint — and a hand-entered read can rely on neither: the
 * reason it is being typed is usually that the *other* run failed, and nothing stamps a
 * document that never went past a reader. So the round is required and sent with the read:
 * `record_readout` keeps a stage a read arrives with, and a stamp beats the position rule
 * downstream.
 *
 * The rounds themselves come from `useReadoutRounds`, the same list the picker in the bar
 * offers, so this cannot end up naming rounds an event does not have. A format with one round
 * is asked nothing and the read is sent unstamped, which is what every single-race format meant
 * before rounds existed.
 *
 * **Two ways in, one document.** The fields are the ordinary case; the JSON box is the same
 * document, because the times often already exist somewhere — another system's export, a
 * spreadsheet, a message from the finish — and re-typing forty controls is how a transcription
 * error gets in. Switching carries the work across, so neither is a dead end.
 */

/** The course picker's "none named": a `Select` has no empty value. */
const OWN_COURSE = "-";

/** The round this dialog will file a read under. Empty is "not yet chosen". */
type Round = string;

/** One control punch, as the form holds it while somebody is still typing. */
interface ControlRow {
  code: string;
  at: string;
}

/**
 * The specials, in the order a card carries them.
 *
 * Mirrors `SiReadout::from_card`, which is not cosmetic: the format walks the punch list in
 * order, so a finish written before the controls is a run that finished before it started.
 * `START` is what `run_started` reads to order a competitor's runs, and `FINISH` is what the
 * round's time is taken to — the other two are recorded because they are on a real card and
 * somebody comparing this read against one will look for them.
 */
const SPECIALS = ["CLEAR", "CHECK", "START", "FINISH"] as const;
type Special = (typeof SPECIALS)[number];

/**
 * A clock reading, in seconds since midnight.
 *
 * Takes `h:mm:ss`, `mm:ss`, and a bare number of seconds, because all three turn up: the
 * first is what a card shows, the second is what somebody writes on a results sheet, and the
 * third is what another system exported. Empty is `null` — a punch that was not made — and
 * so is anything else, which the caller turns into a message rather than into a zero.
 */
export function parseClock(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (/^\d+$/.test(trimmed)) return Number(trimmed);
  const parts = trimmed.split(":");
  if (parts.length < 2 || parts.length > 3) return null;
  if (!parts.every((part) => /^\d{1,3}$/.test(part.trim()))) return null;
  const numbers = parts.map((part) => Number(part.trim()));
  const [h, m, s] = numbers.length === 3 ? numbers : [0, numbers[0], numbers[1]];
  // Minutes and seconds past 59 are a typo, not a longer minute: 12:75 is somebody who
  // meant 12:15 or 13:15 and we cannot tell which, so it is refused rather than guessed.
  if (m > 59 || s > 59) return null;
  return h * 3600 + m * 60 + s;
}

/** What the form currently says, as the document that will be posted. */
interface Draft {
  card: string;
  round: Round;
  runner: string | null;
  specials: Record<Special, string>;
  controls: ControlRow[];
}

const EMPTY_SPECIALS: Record<Special, string> = {
  CLEAR: "",
  CHECK: "",
  START: "",
  FINISH: "",
};

/**
 * The punches a draft describes, in card order — or the first thing wrong with it.
 *
 * A single pass rather than a validity check and then a build, so there is no way for the
 * two to disagree about which times are acceptable.
 */
function punchesOf(
  draft: Draft,
): { punches: ReadoutPunch[] } | { bad: string } | { missing: string } {
  const punches: ReadoutPunch[] = [];
  const add = (control: string, text: string): string | null => {
    if (!text.trim()) return null;
    const timestamp = parseClock(text);
    if (timestamp === null) return text.trim();
    punches.push({ timestamp, control });
    return null;
  };

  for (const special of ["CLEAR", "CHECK", "START"] as const) {
    const bad = add(special, draft.specials[special]);
    if (bad) return { bad };
  }
  for (const control of draft.controls) {
    const code = control.code.trim();
    const at = control.at.trim();
    // A row with neither is one somebody added and did not use, which is not an error.
    if (!code && !at) continue;
    // A punch with no time is not a punch: `ReadoutPunch::timestamp` is a number and
    // nothing else, and `ReadoutPunch::from_si` drops a card's timeless punches for the
    // same reason. Filling one in as zero would put the control at midnight, which is a
    // negative leg and a split that makes the whole card look wrong — so it is refused
    // here instead, where the person who knows the time is sitting.
    if (!code) return { bad: at };
    if (!at) return { missing: code };
    const bad = add(code, at);
    if (bad) return { bad };
  }
  const bad = add("FINISH", draft.specials.FINISH);
  if (bad) return { bad };
  return { punches };
}

/** The draft as the document that goes over the wire, for the JSON box to show. */
function asDocument(draft: Draft, punches: ReadoutPunch[]): Record<string, unknown> {
  return {
    card_number: draft.card.trim() || null,
    stage_id: draft.round || undefined,
    competitor_id: draft.runner ?? undefined,
    punches,
  };
}

/**
 * A pasted document, back as a draft — so switching to the fields does not start again.
 *
 * `rounds` is what this event actually has, so a `stage_id` naming something else is dropped
 * rather than carried into a read nothing will ever look for.
 */
function fromDocument(value: unknown, rounds: string[]): Draft | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const doc = value as Record<string, unknown>;
  const punches = Array.isArray(doc.punches) ? doc.punches : [];
  const specials = { ...EMPTY_SPECIALS };
  const controls: ControlRow[] = [];
  for (const entry of punches) {
    if (!entry || typeof entry !== "object") continue;
    const punch = entry as Record<string, unknown>;
    const control = String(punch.control ?? "").trim();
    const at =
      punch.timestamp === null || punch.timestamp === undefined
        ? ""
        : typeof punch.timestamp === "number"
          ? timeOfDay(punch.timestamp)
          : String(punch.timestamp);
    if ((SPECIALS as readonly string[]).includes(control)) {
      specials[control as Special] = at;
    } else if (control) {
      controls.push({ code: control, at });
    }
  }
  const round = String(doc.stage_id ?? "");
  return {
    card: doc.card_number === null || doc.card_number === undefined ? "" : String(doc.card_number),
    round: rounds.includes(round) ? round : "",
    runner: doc.competitor_id ? String(doc.competitor_id) : null,
    specials,
    controls: controls.length > 0 ? controls : [{ code: "", at: "" }],
  };
}

/** One entry, as the runner picker offers it — the same shape `AssignReads` loads. */
interface Entry {
  id: string;
  name?: string;
  last_name?: string;
  first_name?: string;
  si_card?: string | number | null;
  category_id?: string;
}

/** A course, as far as starting a read from one needs. */
interface CourseDoc {
  id: string;
  stage_id?: string;
  number?: number;
  name?: string;
  course_name?: string;
  category_ids?: string[];
}

/** The runs a demo can put on a card (`multiday::invent`); `slow` is a clean one, far too slow. */
const RUNS = ["clean", "missing_control", "wrong_order", "extra_control", "no_finish", "no_start_punch", "slow", "empty_card"] as const;

/**
 * `demo`: **a card put together to be read** — the same form, started from a runner or a
 * course with a run of the kind chosen, changed by hand at will, and then read as a card is:
 * through the station's decoder, so the round gate, the dialogs a read raises and the slip all
 * happen (`readInventedCard`). Outside a demo the start is the course's controls with the
 * times left to be typed, and the read is stored as typed.
 */
export function AddReadout({ round, close, demo = false }: { round?: Round; close: () => void; demo?: boolean }) {
  const intl = useIntl();
  const { api, event, t } = useFormatHost();
  const sync = useSyncReadouts();
  const { stages: rounds } = useReadoutRounds(event.id);
  // A format with one round has no question to ask, and a read sent without a stage is what
  // every single-race format meant before rounds existed.
  const asked = rounds.length > 1;
  const roundIds = React.useMemo(() => rounds.map((option) => option.id), [rounds]);

  /** What went wrong with a draft, in words, in the reader's language. */
  const complain = (built: { bad: string } | { missing: string }): string =>
    "missing" in built
      ? t("Control {code} has no time on it. Every punch needs one — give it a time or take the row out.", {
          code: built.missing,
        })
      : t("“{time}” is not a time. Write it as 13:04:37, as 4:37, or as seconds.", {
          time: built.bad,
        });

  const [draft, setDraft] = React.useState<Draft>(() => ({
    card: "",
    // The page's own round, because somebody who opened this from the final's screen is
    // entering a final. Still a visible choice: the commonest reason to type a read in at
    // all is a run whose round is not the one being looked at.
    round: round ?? "",
    runner: null,
    specials: { ...EMPTY_SPECIALS },
    controls: [{ code: "", at: "" }],
  }));
  const [mode, setMode] = React.useState<"fields" | "json">("fields");
  const [json, setJson] = React.useState("");
  const [entries, setEntries] = React.useState<Entry[] | null>(null);
  const [classes, setClasses] = React.useState<Record<string, string>>({});
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState<unknown>(null);
  const [problem, setProblem] = React.useState<string | null>(null);
  // Where the read starts from: a course named outright ("" is the runner's own, or any), and
  // in a demo how the run went.
  const [courses, setCourses] = React.useState<CourseDoc[]>([]);
  const [courseId, setCourseId] = React.useState("");
  const [run, setRun] = React.useState<(typeof RUNS)[number]>("clean");
  const [filling, setFilling] = React.useState(false);

  // The same two collections `AssignReads` loads, and loaded here for the same reason: the
  // picker is the only way to say whose run this is, and a card typed by hand very often has
  // no number that would find its owner.
  React.useEffect(() => {
    let cancelled = false;
    void (async () => {
      const [people, categories, laid] = await Promise.all([
        api.list<Entry>("competitors"),
        api.list<{ id: string; name?: string }>("categories"),
        api.list<CourseDoc>("courses").catch(() => [] as CourseDoc[]),
      ]);
      if (cancelled) return;
      setCourses(laid);
      setEntries(people);
      setClasses(Object.fromEntries(categories.map((c) => [c.id, c.name ?? c.id])));
    })();
    return () => {
      cancelled = true;
    };
  }, [api]);

  const options = React.useMemo(
    () =>
      (entries ?? []).map((entry) => ({
        value: entry.id,
        label:
          [entry.last_name, entry.first_name].filter(Boolean).join(" ").trim() ||
          entry.name ||
          entry.id,
        hint: [classes[entry.category_id ?? ""], entry.si_card].filter(Boolean).join(" · "),
      })),
    [entries, classes],
  );

  const patch = (change: Partial<Draft>) => setDraft((current) => ({ ...current, ...change }));

  // The round the read is for, as far as it is known yet: its courses are the ones on offer.
  const roundNow = draft.round || round || (rounds.length === 1 ? rounds[0]?.id : "") || "";
  const coursesHere = courses
    .filter((course) => !roundNow || !course.stage_id || course.stage_id === roundNow)
    .sort((a, b) => (a.number ?? Infinity) - (b.number ?? Infinity));
  const courseLabel = (course: CourseDoc) => {
    const name = course.course_name || course.name || (course.number != null ? String(course.number) : course.id);
    const on = (course.category_ids ?? []).map((id) => classes[id] ?? id).join(", ");
    return on ? `${name} · ${on}` : name;
  };
  const runLabel: Record<(typeof RUNS)[number], string> = {
    clean: t("A clean run"),
    missing_control: t("A control missed"),
    wrong_order: t("Two controls the wrong way round"),
    extra_control: t("An extra control, not on the course"),
    no_finish: t("Retired: no finish punch"),
    no_start_punch: t("No start punch"),
    slow: t("Clean, but far over the time limit"),
    empty_card: t("An empty card"),
  };

  /**
   * Starts the read from the runner or the course chosen: the course's controls in order — and
   * in a demo a whole run of the kind asked for, times and all, on their card. Made by the
   * format, which is what knows the course (`invent_readout`); nothing is stored by asking.
   */
  const fill = async () => {
    setFilling(true);
    setProblem(null);
    setError(null);
    try {
      const who = (entries ?? []).find((entry) => entry.id === draft.runner);
      const typed = draft.card.trim();
      // A card to make the run on: the one typed, theirs, or — nobody's run — one no entry holds.
      const card = typed || String(who?.si_card ?? "").trim() || unmatchedCard((entries ?? []) as never);
      const answer = await api.call<{ readout?: { card_number?: string; punches?: ReadoutPunch[] } }>("invent_readout", {
        outcome: demo && run !== "slow" ? run : "clean",
        ...(demo && run === "slow" ? { pace_percent: 900 } : {}),
        ...(who ? { competitor_id: who.id } : { nobody: true }),
        ...(courseId ? { course_id: courseId } : {}),
        card_number: card,
        seed: Math.floor(Math.random() * 1_000_000),
        ...(roundNow ? { stage_id: roundNow } : {}),
      });
      const punches = answer.readout?.punches ?? [];
      const at = (control: string) => {
        const punch = punches.find((p) => p.control === control);
        return demo && punch ? timeOfDay(punch.timestamp) : "";
      };
      setDraft((current) => ({
        ...current,
        // Outside a demo only a real number goes in: theirs, or the one already typed.
        card: demo ? card : typed || String(who?.si_card ?? "").trim(),
        specials: demo ? { CLEAR: "", CHECK: "", START: at("START"), FINISH: at("FINISH") } : current.specials,
        controls: punches
          .filter((p) => !(SPECIALS as readonly string[]).includes(p.control))
          .map((p) => ({ code: p.control, at: demo ? timeOfDay(p.timestamp) : "" })),
      }));
      setMode("fields");
    } catch (e) {
      setError(e);
    } finally {
      setFilling(false);
    }
  };

  /** A row moved one place: the order is what the card says, so it can be said wrong on purpose. */
  const moveControl = (index: number, by: number) => {
    const to = index + by;
    if (to < 0 || to >= draft.controls.length) return;
    const controls = [...draft.controls];
    [controls[index], controls[to]] = [controls[to], controls[index]];
    patch({ controls });
  };

  /** Moving between the two boxes carries the work across, in whichever direction. */
  const showJson = () => {
    // Built before it is shown, so a half-typed time is reported rather than quietly
    // dropped: a JSON box that silently lost three controls is worse than a refusal,
    // because it looks like the document it is not.
    const built = punchesOf(draft);
    if (!("punches" in built)) {
      setProblem(complain(built));
      return;
    }
    setJson(JSON.stringify(asDocument(draft, built.punches), null, 2));
    setProblem(null);
    setMode("json");
  };
  const showFields = () => {
    if (json.trim()) {
      let parsed: unknown;
      try {
        parsed = JSON.parse(json);
      } catch {
        setProblem(t("That is not valid JSON, so there is nothing to put in the fields."));
        return;
      }
      const back = fromDocument(parsed, roundIds);
      if (!back) {
        setProblem(t("The JSON has to be one readout object, not a list or a bare value."));
        return;
      }
      setDraft(back);
    }
    setProblem(null);
    setMode("fields");
  };

  /**
   * The read as it will be sent, or the reason it cannot be.
   *
   * Both modes end here, so a document pasted as JSON is held to exactly the rules a typed
   * one is — a round, a punch, and somebody or something to attach it to.
   */
  const build = (): SiReadout | string => {
    let current = draft;
    if (mode === "json") {
      let parsed: unknown;
      try {
        parsed = JSON.parse(json);
      } catch {
        return t("That is not valid JSON.");
      }
      const back = fromDocument(parsed, roundIds);
      if (!back) return t("The JSON has to be one readout object, not a list or a bare value.");
      current = back;
    }

    if (asked && !current.round && !demo) return t("Choose which round this run was.");
    const built = punchesOf(current);
    if (!("punches" in built)) return complain(built);
    // An empty card is a thing a finish meets, and a demo may hand one in.
    if (built.punches.length === 0 && !demo) return t("A read with no punches on it records nothing.");
    if (demo && !current.card.trim()) return t("A card has a number: type one, or start from a runner.");
    // One of the two, because a read has to be findable by *something*. The card number is
    // how every other read finds its runner; naming the runner outright is the other way,
    // and it is the one a run typed in from paper usually has.
    if (!current.card.trim() && !current.runner) {
      return t("Give a card number, or say whose run this was — otherwise it belongs to nobody.");
    }

    return {
      // The shape the rest of steel uses for a readout id, made in any context — a venue
      // browser on http://192.168.1.9:1421 is not a secure one (`lib/randomId`).
      id: hexId(),
      card_number: current.card.trim() || null,
      punches: built.punches,
      ...(current.round ? { stage_id: current.round } : {}),
      ...(current.runner ? { competitor_id: current.runner } : {}),
    };
  };

  const submit = async () => {
    const readout = build();
    if (typeof readout === "string") {
      setProblem(readout);
      return;
    }
    setBusy(true);
    setProblem(null);
    setError(null);
    try {
      if (demo) {
        // The card with exactly these punches, and its memory, read as a card on the cable is.
        const card = String(readout.card_number ?? "");
        const answer = await api.call<InventedCard>("invent_readout", {
          exact: { card_number: card, punches: readout.punches },
          ...(readout.stage_id ? { stage_id: readout.stage_id } : {}),
        });
        await readInventedCard(event.id, "online", answer, card, (readouts) => sync.mutateAsync({ eventId: event.id, readouts }));
        close();
        return;
      }
      const sent = await sync.mutateAsync({ eventId: event.id, readouts: [readout] });
      // Queued for the machine running the race: not in any copy this screen reads yet, so
      // the check below would call it a duplicate. The outbox banner follows it from here.
      if (sent.queued) {
        close();
        return;
      }
      // The server files a read under a fingerprint of its card number and every punch, and
      // an identical one is *kept as it was* — nothing stored, no stage stamped, no runner
      // attached. It answers "stored: 1" all the same, so without this the dialog would
      // close on a confident lie. Asked only where there is a number to ask about; a read
      // with none is always new, since the fingerprint includes it.
      if (readout.card_number) {
        const rows = await readoutRowsForCard(event.id, readout.card_number);
        if (!rows.some((row) => String(row.id ?? "") === readout.id)) {
          setProblem(
            t(
              "This card already has a read with exactly these punches on it, so nothing was added. Change a time, or edit the read that is already there.",
            ),
          );
          return;
        }
      }
      close();
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  };

  const roundButton = (value: Round, label: string) => (
    <Button
      key={value}
      type="button"
      size="sm"
      variant={draft.round === value ? "default" : "outline"}
      onClick={() => patch({ round: value })}
    >
      {label}
    </Button>
  );

  const specialField = (special: Special, label: string) => (
    <div className="grid gap-1.5">
      <Label className="text-xs">{label}</Label>
      <Input
        className="h-9 font-mono tabular-nums"
        placeholder="13:04:37"
        value={draft.specials[special]}
        onChange={(e) => patch({ specials: { ...draft.specials, [special]: e.currentTarget.value } })}
      />
    </div>
  );

  return (
    <div className="grid gap-4">
      {mode === "json" ? (
        <div className="grid gap-1.5">
          <textarea
            value={json}
            spellCheck={false}
            onChange={(e) => setJson(e.currentTarget.value)}
            className="h-72 w-full rounded-md border bg-transparent p-3 font-mono text-xs"
            aria-label={t("The read, as JSON")}
          />
          <p className="text-xs text-muted-foreground">
            {t(
              "One readout: a card number, the round, optionally whose run it is, and the punches in the order they were made. A time may be written as 13:04:37 or as seconds since midnight. Switching back to the fields brings this with it.",
            )}
          </p>
        </div>
      ) : (
        <>
          {/* **Where it starts from.** Somebody, a course, or neither — and one press puts the
              course's controls in, so what is typed is the times and what went differently. */}
          <div className={cn("grid gap-3 rounded-md border p-3", demo && "border-demo/40 bg-demo/5")}>
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="grid gap-1.5">
                <Label className="text-xs">{demo ? t("Whose run") : t("Whose run was this?")}</Label>
                {entries === null ? (
                  <p className="text-sm text-muted-foreground">{t("Loading…")}</p>
                ) : (
                  <ValuePicker
                    value={draft.runner}
                    options={options}
                    placeholder={demo ? t("Nobody in particular") : t("Let the card number decide…")}
                    onSelect={(runner) => patch({ runner })}
                  />
                )}
              </div>
              <div className="grid gap-1.5">
                <Label className="text-xs">{t("Course")}</Label>
                <Select value={courseId || OWN_COURSE} onValueChange={(id) => setCourseId(id === OWN_COURSE ? "" : id)}>
                  <SelectTrigger className="h-9 w-full">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value={OWN_COURSE}>{draft.runner ? t("Their own class's") : t("Any course of the round")}</SelectItem>
                    {coursesHere.map((course) => (
                      <SelectItem key={course.id} value={course.id}>
                        {courseLabel(course)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              {demo ? (
                <div className="grid gap-1.5 sm:col-span-2">
                  <Label className="text-xs">{t("How the run went")}</Label>
                  <div className="flex flex-wrap gap-1.5">
                    {RUNS.map((kind) => (
                      <Button key={kind} type="button" size="sm" variant={run === kind ? "default" : "outline"} className="h-7" onClick={() => setRun(kind)}>
                        {runLabel[kind]}
                      </Button>
                    ))}
                  </div>
                </div>
              ) : null}
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Button type="button" size="sm" variant={demo ? "demo" : "outline"} disabled={filling || entries === null} loading={filling} onClick={() => void fill()}>
                {demo ? t("Fill in the card") : t("Put the course's controls in")}
              </Button>
              <span className="text-xs text-muted-foreground">
                {demo
                  ? t("Everything below can be changed before the card is read.")
                  : t("The controls in order; the times are yours to type.")}
              </span>
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
            <div className="col-span-2 grid gap-1.5 sm:col-span-1">
              <Label className="text-xs">{t("Card number")}</Label>
              <div className="flex gap-1.5">
                <Input className="h-9 font-mono tabular-nums" inputMode="numeric" value={draft.card} onChange={(e) => patch({ card: e.currentTarget.value })} />
                {demo ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="h-9 shrink-0"
                    title={t("A card no entry holds")}
                    aria-label={t("A card no entry holds")}
                    onClick={() => patch({ card: unmatchedCard((entries ?? []) as never) })}
                  >
                    <DicesIcon className="size-4" aria-hidden />
                  </Button>
                ) : null}
              </div>
            </div>
            {specialField("START", t("Start"))}
            {specialField("FINISH", t("Finish"))}
          </div>

          <div className="grid gap-2">
            <Label className="text-xs">{t("Controls, in the order they were punched")}</Label>
            {draft.controls.map((control, index) => (
              <div key={index} className="flex items-center gap-1.5">
                <span className="w-5 shrink-0 text-right text-xs text-muted-foreground tabular-nums">{index + 1}</span>
                <Input
                  className="h-9 w-20 font-mono tabular-nums"
                  inputMode="numeric"
                  placeholder={t("Code")}
                  value={control.code}
                  onChange={(e) => {
                    const controls = [...draft.controls];
                    controls[index] = { ...control, code: e.currentTarget.value };
                    patch({ controls });
                  }}
                />
                <Input
                  className="h-9 min-w-0 flex-1 font-mono tabular-nums"
                  placeholder="13:04:37"
                  value={control.at}
                  onChange={(e) => {
                    const controls = [...draft.controls];
                    controls[index] = { ...control, at: e.currentTarget.value };
                    patch({ controls });
                  }}
                />
                <Button type="button" size="sm" variant="ghost" className="h-9 px-2" disabled={index === 0} aria-label={t("Move up")} onClick={() => moveControl(index, -1)}>
                  <ChevronUpIcon className="size-4" aria-hidden />
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  className="h-9 px-2"
                  disabled={index === draft.controls.length - 1}
                  aria-label={t("Move down")}
                  onClick={() => moveControl(index, 1)}
                >
                  <ChevronDownIcon className="size-4" aria-hidden />
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  className="h-9 px-2"
                  aria-label={t("Remove this control")}
                  onClick={() => patch({ controls: draft.controls.filter((_, i) => i !== index) })}
                >
                  <XIcon className="size-4" aria-hidden />
                </Button>
              </div>
            ))}
            <div className="flex flex-wrap items-center gap-2">
              <Button type="button" size="sm" variant="outline" onClick={() => patch({ controls: [...draft.controls, { code: "", at: "" }] })}>
                {t("Add a control")}
              </Button>
              <span className="text-xs text-muted-foreground">{t("Kept in this order, not sorted by time: the order is what is judged.")}</span>
            </div>
          </div>

          <details className="rounded-md border px-3 py-2 text-sm">
            <summary className="cursor-pointer text-muted-foreground">{t("Clear and check")}</summary>
            <div className="mt-2 grid grid-cols-2 gap-3">
              {specialField("CLEAR", t("Clear"))}
              {specialField("CHECK", t("Check"))}
            </div>
            <p className="mt-2 text-xs text-muted-foreground">{t("Only if you have them — nothing is computed from either.")}</p>
          </details>
        </>
      )}

      {asked ? (
        <div className="grid gap-1.5 border-t pt-3">
          <Label className="text-xs">{t("Which round was this?")}</Label>
          <div className="flex flex-wrap gap-2">
            {rounds.map((option) =>
              roundButton(option.id, option.translate ? t(option.label) : option.label),
            )}
          </div>
          <p className="text-xs text-muted-foreground">
            {t(
              "Asked rather than worked out. A card read at a station takes its round from the finish or from its position among that runner's runs, and a run typed in by hand went past neither — so there is nothing to read it off.",
            )}
          </p>
        </div>
      ) : null}

      {problem ? (
        <p role="alert" className="text-sm text-destructive">
          {problem}
        </p>
      ) : null}
      {error ? (
        <p role="alert" className="text-sm text-destructive">
          {requestErrorText(error, intl)}
        </p>
      ) : null}

      <div className="flex flex-wrap items-center justify-end gap-2">
        {/* The same document as text, for times that already exist somewhere else. */}
        <Button type="button" size="sm" variant="ghost" className="mr-auto text-muted-foreground" onClick={mode === "json" ? showFields : showJson}>
          {mode === "json" ? t("Fields") : t("JSON")}
        </Button>
        <Button type="button" variant="ghost" disabled={busy} onClick={close}>
          {t("Cancel")}
        </Button>
        <Button type="button" variant={demo ? "demo" : "default"} disabled={busy} loading={busy} onClick={() => void submit()}>
          {demo ? t("Read the card") : t("Add the read")}
        </Button>
      </div>
    </div>
  );
}
