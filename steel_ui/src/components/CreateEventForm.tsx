import { onAMachine } from "@/lib/environment";
import { useNavigate } from "@tanstack/react-router";
import { useRef, useState } from "react";

import { FormattedMessage, type IntlShape, useIntl } from "react-intl";

import { useCloudChoice } from "@/api/cloudChoice";
import {
  type EventSchemaOption,
  useCreateEvent,
  useEventSchemas,
  useJoinEvent,
} from "@/api/events";
import { useActingOrgId } from "@/api/acting";
import { useOrgs } from "@/api/orgs";
import { answerText, baseValue, EMPTY_PRESET, type Preset, presetBase, presetsFor, presetStages, usePresets } from "@/api/presets";
import { PresetCards } from "@/components/PresetCards";
import { LevelPicker } from "@/components/LevelPicker";
import { type Asked, expected, fitsLevel, follow, OWN_RULES, spread } from "@/lib/rulebooks";
import { RequestError } from "@/components/RequestError";
import { XIcon } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useFormatTranslators } from "@/formats/catalog";
import { OrganisersPicker } from "@/components/OrganisersPicker";
import { ASKED_ABOVE, type SettingsForm, stepsOf, withOwnRules, withRules } from "@/components/settings/form";
import { dayOn, onDay, type PlannedRound, RoundsEditor } from "@/components/settings/RoundsEditor";
import { RaceSummary } from "@/components/settings/RaceSummary";
import { SettingSteps } from "@/components/settings/SettingSteps";
import { SettingTable } from "@/components/settings/SettingTable";
import { ViewSwitch } from "@/components/settings/ViewSwitch";
import { useSaveBarOffset } from "@/components/DraftSave";
import { useLeaveGuard } from "@/components/useLeaveGuard";

/** The stages with a name that only counts them counting again, so taking the second of four leaves no "1., 3., 4.". */
function renumbered(rounds: PlannedRound[]): PlannedRound[] {
  return rounds.map((round, at) => ({
    ...round,
    name: round.name.replace(/^\d+(\. (?:nap|forduló))$/, `${at + 1}$1`).replace(/^(Stage|Day) \d+$/, `$1 ${at + 1}`),
  }));
}

/** The level a new race opens at: the Hungarian calendar's first, in no ranking. */
const OPENS_AT = "unranked";

/** The template of a race of several stages, whose number is asked beside them. */
const SEVERAL_STAGES = "individual_multi_day";

/** The preset a new race starts on, where its format offers it (`steel_event::presets`). */
const DEFAULT_PRESET = "individual_one_round";

/** The rounds a template starts with; one, where it says nothing of them. */
function roundsOf(intl: IntlShape, preset: Preset | undefined, unnamed: string): PlannedRound[] {
  const stages = preset?.stages?.length ? presetStages(intl, preset) : [{ name: unnamed, day: 0, zero_time: "10:00", settings: {} }];
  return stages.map((stage, i) => ({
    id: `new-${i + 1}`,
    name: stage.name,
    day: stage.day,
    zero_time: stage.zero_time ?? "",
    own: Object.fromEntries(Object.entries(stage.settings ?? {}).map(([key, value]) => [key, answerText(value)])),
  }));
}

/**
 * **Its name, its day and what kind of race** — and what that makes, in sentences to read and
 * change (`SettingSentences`). Whoever wants more opens the settings as steps or as a table; the
 * Create button works from anywhere. `docs/COMPETITION_SETUP.md`.
 *
 * **There is one format to offer**, the individual competition, so nobody chooses one: the
 * form takes the first the server offers and can pick. Team competitions are to become part of
 * it rather than a second choice beside it. Every field below the name is still declared by
 * that schema, not by this file.
 */
export function CreateEventForm({
  template,
  onTemplate,
}: {
  /** The template to start on (`?template=`); one that is not offered is passed over. */
  template?: string;
  onTemplate: (id: string) => void;
}) {
  const intl = useIntl();
  const navigate = useNavigate();
  const [name, setName] = useState("");
  // From whichever server this event is being made on: a machine with nobody signed in
  // can answer for itself and cannot answer for the cloud.
  const schemas = useEventSchemas("online");
  // Organisations come from the deployment whichever server this event is being made on:
  // there is only one directory of clubs, and a machine does not keep a copy. On a machine
  // with no cloud this is empty, which is the truth — an event made there belongs to that
  // machine and to nobody's club.
  const orgs = useOrgs();
  // Where the event is made, which is only a question inside the desktop app: it has a
  // database of its own, so an event can be created there and stay there. A browser
  // pointed at the cloud has one answer and is not asked.
  const canKeepLocal = onAMachine();
  // A machine with no deployment configured — or switched off the network — has nowhere
  // else to put an event, so there is no choice to offer. Asked only where the switch is
  // drawn and is not already forced: on a deployment there is no machine to ask.
  const cloud = useCloudChoice(canKeepLocal);
  const forcedLocal = Boolean(cloud.data) && !cloud.data?.configured;
  const [keepLocal, setKeepLocal] = useState(false);
  const localOnly = forcedLocal || keepLocal;
  // The request goes where the event will live, which inside the app means an absolute
  // address for the cloud (see `useCreateEvent`).
  const create = useCreateEvent(localOnly ? "local" : "online");
  // An event made in the cloud from inside the app is not on this machine, and every event
  // screen reads this machine. See the submit handler.
  const join = useJoinEvent();

  // What the form lists: a hidden format still runs its existing events, it is only not
  // offered for new ones.
  const options = schemas.data.filter((option) => option.offer !== "hidden");
  // Format names, descriptions and every field label below come out of a plugin
  // manifest, so they are translated against that plugin's catalogue rather than the
  // app's — the app has never seen these strings.
  const t = useFormatTranslators();
  const selectable = options.filter((option) => !unfinished(option));
  const [selected] = useState(() => schemaKey(selectable[0]));
  const schema = selectable.find((option) => schemaKey(option) === selected) ?? selectable[0];

  // Answers are kept per schema key, so switching format and switching back does not
  // silently discard what was typed.
  // Radix cannot hold an empty string as a Select value, so "no club" needs a sentinel
  // rather than "". Defaults to the only club when there is exactly one: someone in a
  // single club is organising on behalf of it, and making them say so every time is
  // ceremony. Somebody in several starts with the one they act as (`docs/ACTING_AS.md`).
  const acting = useActingOrgId();
  const [orgIds, setOrgIds] = useState<string[]>(() =>
    acting && orgs.data.some((o) => o.id === acting) ? [acting] : orgs.data.length === 1 ? [orgs.data[0].id] : [],
  );

  // A preset fills in the settings, which can still be changed here; the event remembers it.
  const presets = usePresets(localOnly ? "local" : "online");
  const [presetId, setPresetId] = useState("");
  const [opened, setOpened] = useState(false);
  const unnamed = intl.formatMessage({ defaultMessage: "Race", description: "Name of the one stage of a new competition whose template names none" });
  // The settings and the rounds as one: what follows from a change may be in either (`follow`).
  const [draft, setDraft] = useState<Asked<PlannedRound>>(() => ({ values: {}, rounds: roundsOf(intl, undefined, unnamed) }));
  const { values, rounds } = draft;
  // The settings opened for changing: as steps, as a table, or not at all.
  const [view, setView] = useState<"closed" | "steps" | "table">("closed");
  const [step, setStep] = useState("");
  /** A template, at the level asked: what is offered fits it, so it changes no answer about it. */
  const choose = (id: string, of: Preset | undefined, level: string) => {
    setPresetId(id);
    const fresh = roundsOf(intl, id === EMPTY_PRESET ? undefined : of, unnamed);
    setDraft((now) => {
      if (!schema) return { ...now, rounds: fresh };
      const own = withOwnRules(schema, presetBase(of, schema), (key) => of?.config?.[key] !== undefined);
      // The rules follow from the level, whatever the template was saved with.
      if (of?.config?.level !== undefined && schema.rule_sets) own[schema.rule_sets.key] = OWN_RULES;
      // What was ticked beside the level is said of the race, not of its template.
      for (const key of ASKED_ABOVE) if (of?.config?.[key] === undefined && now.values[key] !== undefined) own[key] = now.values[key];
      const at = (which: string): Asked<PlannedRound> => ({ values: { ...now.values, ...own, level: which }, rounds: fresh });
      return follow(schema, at("club"), at(level), (field) => baseValue(of, field));
    });
  };
  // **Starts on the template its address names**, else on the plain race, in the Hungarian calendar
  // where the template may be run there (`OPENS_AT`): it is what a club here runs. Once, as a click would — a template somebody picked is never replaced.
  // During render, once the templates are in: the first frame with them already has it chosen.
  if (!opened && schema && presets.data) {
    setOpened(true);
    const there = presetsFor(presets.data, schema);
    const start = there.find((p) => p.id === template) ?? there.find((p) => p.id === DEFAULT_PRESET);
    // The one place a template says the level: an address opening on a championship's.
    if (start) choose(start.id, start, String(start.config?.level ?? (fitsLevel(schema, start, OPENS_AT) ? OPENS_AT : "club")));
  }
  // Something to practise on rather than run. Decided here because it cannot be changed
  // afterwards — an event that could be switched out of demo would be a way to launder
  // invented competitors into a real race's results.
  const [demo, setDemo] = useState(false);
  // The categories usually run beside a championship: made with it unless somebody unticks them.
  const [beside, setBeside] = useState(true);
  // Anything answered beyond the choice of template, which one press brings back.
  const [touched, setTouched] = useState(false);
  const created = useRef(false);
  useLeaveGuard(touched || Boolean(name.trim()), () => created.current);
  const barHeight = useSaveBarOffset();

  if (!schema) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="No event formats are installed. A super admin has to install a plugin before events can be created."
          description="Shown when no plugin offers an event schema"
        />
      </p>
    );
  }

  const offered = presetsFor(presets.data, schema);
  const preset = offered.find((p) => p.id === presetId);
  const dateField = schema.config.find((f) => f.creation_only && f.kind === "date");
  const first = dateField ? (values[dateField.key] ?? "") : "";
  /** A change, with what follows from it. */
  const change = (next: (now: Asked<PlannedRound>) => Asked<PlannedRound>) => {
    setTouched(true);
    setDraft((now) => follow(schema, now, next(now), (field) => baseValue(preset, field)));
  };
  const setValue = (key: string, value: string) => change((now) => ({ ...now, values: { ...now.values, [key]: value } }));
  const changeRounds = (next: PlannedRound[] | ((now: PlannedRound[]) => PlannedRound[])) =>
    change((now) => ({ ...now, rounds: typeof next === "function" ? next(now.rounds) : next }));
  /** Whether a level is of championships: which of them it is has to be said, none is the plain one. */
  const titles = (level: string) => offered.some((p) => p.championship && (p.series || level === "championship") && fitsLevel(schema, p, level));
  const plainAt = (level: string) => (titles(level) ? undefined : offered.find((p) => p.id === DEFAULT_PRESET && fitsLevel(schema, p, level)));
  const form: SettingsForm = {
    schema,
    t: (message) => t(schema.plugin_id, message),
    values,
    set: (key, value) => {
      // A template that cannot be run at the new level gives way to the plain race.
      if (key === "level" && preset && preset.id !== EMPTY_PRESET && (!fitsLevel(schema, preset, value) || (titles(value) && !titles(values.level)))) {
        const plain = plainAt(value);
        setTouched(true);
        choose(plain?.id ?? "", plain, value);
        return onTemplate(plain?.id ?? "");
      }
      if (key === "level" && !preset) {
        const plain = plainAt(value);
        if (plain) {
          choose(plain.id, plain, value);
          return onTemplate(plain.id);
        }
      }
      if (key !== schema.rule_sets?.key) return setValue(key, value);
      // Chosen for itself: what follows from the level is not put back over it.
      setTouched(true);
      setDraft((now) => ({
        ...now,
        values: withRules(schema, { ...presetBase(preset, schema), ...now.values }, value, (field) => baseValue(preset, field)),
      }));
    },
    base: expected({ schema, ...draft }, preset),
    rounds,
    setOwn: (roundId, key, value) =>
      changeRounds((now) =>
        now.map((round) => {
          if (round.id !== roundId) return round;
          const { [key]: _was, ...own } = round.own;
          return { ...round, own: value === null ? own : { ...own, [key]: value } };
        }),
      ),
  };
  const steps = stepsOf(form, true);
  const several = preset?.id === SEVERAL_STAGES || preset?.id === EMPTY_PRESET;
  /** An answer for one stage: the competition's where all of them come to agree, else each its own. */
  const setAnswer = (roundId: string, key: string, value: string) => {
    const field = schema.config.find((f) => f.key === key);
    if (!field) return;
    change((now) =>
      spread(now, key, now.rounds.map((round) => (round.id === roundId ? value : round.own[key] || now.values[key] || "")), baseValue(preset, field)),
    );
  };
  const dayOf = (round: PlannedRound) => dayOn(first, round.day);
  /** A stage put before the first day, or given a day while there was none, moves that day. */
  const setDay = (id: string, date: string) =>
    change((now) => {
      const was = dateField ? (now.values[dateField.key] ?? "") : "";
      const moved = onDay(now.rounds, was, id, date);
      return { rounds: moved.rounds, values: dateField && moved.first !== was ? { ...now.values, [dateField.key]: moved.first } : now.values };
    });
  const setRound = (id: string, patch: Partial<PlannedRound>) =>
    changeRounds((now) => now.map((round) => (round.id === id ? { ...round, ...patch } : round)));
  const addRound = (called: string) =>
    changeRounds((now) => [
      ...now,
      {
        id: `new-${Math.max(0, ...now.map((r) => Number(r.id.replace(/\D/g, "")) || 0)) + 1}`,
        name: called,
        day: (now.at(-1)?.day ?? -1) + 1,
        zero_time: now.at(-1)?.zero_time ?? "10:00",
        own: {},
      },
    ]);
  const openAt = (id: string) => {
    setStep(id);
    setView("steps");
    // They open under the questions, which may be off the screen the press was on.
    requestAnimationFrame(() => document.getElementById("event-customise")?.scrollIntoView({ block: "start", behavior: "smooth" }));
  };
  /** The rounds as their documents: what each answers for itself in the kind its field is. */
  const stageDocs = () =>
    rounds.map((round) => ({
      ...Object.fromEntries(
        Object.entries(round.own).filter(([, value]) => value !== "").map(([key, value]) => {
          const kind = schema.config.find((f) => f.key === key)?.kind;
          // A round's own answers (whether it counts) are no setting of the competition's.
          const yesNo = kind === "boolean" || value === "true" || value === "false";
          return [key, yesNo ? value === "true" : kind === "number" ? Number(value) : value];
        }),
      ),
      name: round.name.trim() || unnamed,
      date: dayOn(first, round.day),
      zero_time: round.zero_time,
    }));
  const ready = Boolean(name.trim()) && Boolean(preset) && (!dateField || Boolean(first));
  const missing = [
    name.trim() ? "" : intl.formatMessage({ defaultMessage: "the name", description: "What a new competition still needs, in a list" }),
    preset ? "" : intl.formatMessage({ defaultMessage: "which championship it is", description: "What a new competition still needs, in a list" }),
    !dateField || first ? "" : intl.formatMessage({ defaultMessage: "the day", description: "What a new competition still needs, in a list" }),
  ].filter(Boolean);
  const needed =
    missing.length > 0 ? (
      <p className="text-center text-xs font-medium text-rose-700 dark:text-rose-300">
        <FormattedMessage
          defaultMessage="Still needed: {what}"
          description="Above the button creating a competition, while it cannot be pressed"
          values={{ what: missing.join(", ") }}
        />
      </p>
    ) : null;
  const createButton = (
    <Button type="submit" disabled={create.isPending || !ready} loading={create.isPending}>
      <FormattedMessage defaultMessage="Create" description="Button submitting the new event" />
    </Button>
  );

  return (
    <form
      className="grid min-w-0 grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(24rem,30rem)] lg:gap-8"
      onSubmit={(event) => {
        event.preventDefault();
        create.mutate(
          {
            name: name.trim(),
            schema: { plugin_id: schema.plugin_id, schema_id: schema.id, config: values },
            stages: stageDocs(),
            organisationIds: orgIds,
            demo,
            localOnly,
            presetId,
            sideCategories: preset?.side_categories?.length ? beside : undefined,
          },
          {
            // Straight into the new event: creating one is always the start of setting
            // it up, and the list has nothing more to say about it.
            onSuccess: async (event) => {
              created.current = true;
              // One thing has to happen first when the event was made in the cloud from
              // inside the app: the machine has never heard of it, and every event screen
              // reads the machine. So bring it here before opening it — the same `join`
              // the event list does for a row it does not hold. If that fails, the event
              // exists and this machine cannot show it yet, so the list is the honest
              // destination: the row is there with its own button to fetch it.
              if (!localOnly && onAMachine()) {
                try {
                  await join.mutateAsync(event.id);
                } catch {
                  navigate({ to: "/events" });
                  return;
                }
              }
              navigate({ to: "/events/$eventId", params: { eventId: event.id } });
            },
          },
        );
      }}
    >
      <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4">
        <div className="grid min-w-0 gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-end">
          <div className="grid min-w-0 content-start gap-2">
            <Label htmlFor="event-name">
              <FormattedMessage defaultMessage="Event name" description="Label of the event name field" />
            </Label>
            <Input
              id="event-name"
              value={name}
              required
              autoFocus
              placeholder={intl.formatMessage({
                defaultMessage: "Spring Cup 2026",
                description: "Placeholder for the event name field",
              })}
              onChange={(event) => setName(event.currentTarget.value)}
            />
          </div>
          <label className="flex cursor-pointer items-center min-h-9 gap-3 rounded-md border px-3 py-1.5">
            <input
              type="checkbox"
              className="cursor-pointer"
              checked={demo}
              onChange={(change) => setDemo(change.currentTarget.checked)}
            />
            <span className="grid gap-1">
              <span className="text-sm font-medium">
                <FormattedMessage
                  defaultMessage="Demo event — something to practise on"
                  description="Label of the demo-mode switch when creating an event"
                />
              </span>
            </span>
          </label>
        </div>

        <div className="grid gap-2">
          <Label htmlFor="event-organisers">
            <FormattedMessage
              defaultMessage="Organisers"
              description="Label of the organisers picker in the create-event form"
            />
          </Label>
          <OrganisersPicker id="event-organisers" value={orgIds} onChange={setOrgIds} />
        </div>

        <LevelPicker form={form} id="event-level-label" />

        <div className="grid min-w-0 gap-2">
          <Label id="event-preset-label">
            {titles(values.level) ? (
              <FormattedMessage defaultMessage="Which championship?" description="Label of the template cards in the create-event form, among the national championships" />
            ) : (
              <FormattedMessage defaultMessage="What kind of race?" description="Label of the template cards in the create-event form" />
            )}
          </Label>
          <PresetCards
            presets={offered}
            schema={schema}
            level={values.level}
            value={presetId}
            labelledBy="event-preset-label"
            onChange={(id) => {
              choose(id, offered.find((p) => p.id === id), values.level || "club");
              onTemplate(id);
            }}
          />
        </div>

        {view === "closed" ? null : (
          <section className="grid min-w-0 gap-3 rounded-lg border p-3 sm:p-4" aria-labelledby="event-customise">
            <div className="flex flex-wrap items-center gap-2">
              <h3 id="event-customise" className="mr-auto scroll-mt-20 text-sm font-semibold">
                <FormattedMessage defaultMessage="Customise" description="Opens the settings of the competition being created, step by step" />
              </h3>
              <ViewSwitch view={view} onChange={setView} />
              <Button type="button" variant="ghost" size="sm" onClick={() => setView("closed")}>
                <FormattedMessage defaultMessage="Close" description="Closes the settings opened while creating a competition, keeping what was changed" />
              </Button>
            </div>
            {view === "steps" ? (
              <SettingSteps
                form={form}
                steps={steps}
                step={step}
                onStep={setStep}
                rounds={
                  <RoundsEditor
                    form={form}
                    rounds={rounds}
                    onAnswer={setAnswer}
                    dayOf={dayOf}
                    onDay={setDay}
                    onSet={setRound}
                    onAdd={addRound}
                    onRemove={(id) => changeRounds((now) => now.filter((round) => round.id !== id))}
                  />
                }
              />
            ) : (
              <SettingTable form={form} steps={steps} />
            )}
          </section>
        )}

        {/* Only in the app, which is the only place with a second answer. A club night, a
            training event, an afternoon in a wood with no signal: none of it needs to exist
            on the internet, and an event that never leaves this machine is one fewer thing
            to explain to a committee. */}
        {canKeepLocal ? (
          <label className="flex cursor-pointer items-center gap-3 rounded-md border p-3">
            <input
              type="checkbox"
              className="cursor-pointer"
              checked={localOnly}
              // Not a choice when there is no deployment to be the alternative. Left as a ticked, disabled switch rather than hidden, because
              // the sentence under it is what somebody needs to read either way.
              disabled={forcedLocal}
              onChange={(change) => setKeepLocal(change.currentTarget.checked)}
            />
            <span className="grid gap-1">
              <span className="text-sm font-medium">
                <FormattedMessage
                  defaultMessage="Keep it on this machine"
                  description="Label of the switch making a new event local to the app"
                />
              </span>
            </span>
          </label>
        ) : null}
      </div>

      {/* What it makes, beside the questions from `lg` up and after them below it; there the
          button stays at the foot of the screen. */}
      <div className="grid min-w-0 gap-4 lg:sticky lg:top-20 lg:flex lg:max-h-[calc(100svh-11.5rem)] lg:flex-col">
        <section className="grid min-h-0 min-w-0 gap-2 overflow-y-auto rounded-lg border p-3 sm:p-4" aria-labelledby="event-summary">
          <h3 id="event-summary" className="text-sm font-semibold">
            <FormattedMessage defaultMessage="What this makes" description="Heading over the sentences saying what the new competition will do" />
          </h3>
          <RaceSummary
            form={form}
            rounds={rounds}
            preset={preset}
            dayOf={dayOf}
            onDay={setDay}
            onTime={(id, zero_time) => setRound(id, { zero_time })}
            onDistance={(id, distance) => setAnswer(id, "distance", distance)}
            onMore={openAt}
            customising={view !== "closed"}
            // How many stages there are is the race's own to say where its template is of several.
            onAdd={several ? addRound : undefined}
            after={(round) =>
              several && rounds.length > 1 ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="size-8 shrink-0 text-muted-foreground"
                  aria-label={`${intl.formatMessage({ defaultMessage: "Remove this stage", description: "Removes a stage while creating a competition" })}: ${round.name}`}
                  onClick={() => changeRounds((now) => renumbered(now.filter((one) => one.id !== round.id)))}
                >
                  <XIcon aria-hidden />
                </Button>
              ) : null
            }
          >
            {preset?.categories?.length ? (
              <p className="text-sm">
                <FormattedMessage
                  defaultMessage="{count, plural, one {One category} other {# categories}} to start with: {names}."
                  description="Creating a championship: the categories the competition will have from the beginning"
                  values={{ count: preset.categories.length, names: preset.categories.join(", ") }}
                />
              </p>
            ) : null}
            {preset?.side_categories?.length ? (
              <label className="flex cursor-pointer items-start gap-2 text-sm">
                <input type="checkbox" className="mt-0.5 size-4 shrink-0 cursor-pointer" checked={beside} onChange={(e) => setBeside(e.currentTarget.checked)} />
                <span>
                  <FormattedMessage
                    defaultMessage="And the categories usually run beside it, which are no part of the championship: {names}."
                    description="Creating a championship: a tick, on at first, for the side categories made with it"
                    values={{ names: preset.side_categories.join(", ") }}
                  />
                </span>
              </label>
            ) : null}
          </RaceSummary>
        </section>
        {create.isError ? <RequestError error={create.error} /> : null}
        <div className="hidden gap-2 lg:grid">
          {needed}
          {createButton}
        </div>
      </div>
      <div ref={barHeight} className="safe-bottom sticky bottom-0 z-10 -mx-4 border-t bg-background px-4 sm:-mx-6 sm:px-6 lg:hidden">
        <div className="grid gap-2 py-3">
          {needed}
          {createButton}
        </div>
      </div>
    </form>
  );
}

function unfinished(option: EventSchemaOption) {
  return option.offer === "work_in_progress";
}

/** Schema ids are unique per plugin, so the pair is what identifies a format. */
function schemaKey(option: EventSchemaOption | undefined) {
  return option ? `${option.plugin_id}:${option.id}` : "";
}
