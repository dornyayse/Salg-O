import type { ConfigField, EventSchemaOption } from "@/api/events";
import { answerText } from "@/api/presets";
import { defaultText, worded } from "@/components/settings/SchemaField";

/**
 * **One draft of a competition's settings**, whoever is editing it — the create screen, its
 * steps, the settings pages. The sentences, the steps and the table (`SettingSentences`,
 * `SettingSteps`, `SettingTable`) all read and write this, so a change made in one is there in
 * the others. What is asked, in which step and in what words is the format's declaration
 * (`steel_formats::ConfigField`, `SettingStep`, `SummaryLine`).
 */
export interface SettingsForm {
  schema: EventSchemaOption;
  /** Translates the format's own words. */
  t: (message: string) => string;
  /** Every answer, as form text. */
  values: Record<string, string>;
  set: (key: string, value: string) => void;
  /** What an answer is unless somebody changes it (`expected`): for the race, or for one round. */
  base?: (field: ConfigField, roundId?: string) => string;
  /** The rounds, in order, and what each answers for itself. */
  rounds: FormRound[];
  /** `null`: the round follows the competition again. */
  setOwn: (roundId: string, key: string, value: string | null) => void;
  /** Whether an answer differs from what is saved, where the form edits something saved. */
  unsaved?: (key: string, roundId?: string) => boolean;
  disabled?: boolean;
}

export interface FormRound {
  id: string;
  name: string;
  own: Record<string, string>;
}

/** Asked before the steps, on every page that has them (`LevelPicker`). */
export const ASKED_ABOVE = new Set(["level", "world_ranking", "county_championship"]);

/** The settings there are, in declared order: not what is asked at creation only. */
export const settingsOf = (schema: EventSchemaOption) => schema.config.filter((f) => !f.creation_only);

/**
 * What a condition's key answers now: a setting, or something about the rounds — `@stages`, how
 * many (`one`, `several`); `@heats`, whether one of them is a qualification run in heats, and what
 * it leads to: `@qualification` for finals made from it, `@knockout` for knock-out rounds;
 * `@time_limit`, whether one of them has a time limit.
 */
export function conditionValue(key: string, form: Pick<SettingsForm, "schema" | "values"> & { rounds?: FormRound[] }): string | undefined {
  if (key === "@time_limit") {
    const said = [form.values.time_limit_minutes, ...(form.rounds ?? []).map((round) => round.own.time_limit_minutes)];
    return String(said.some((minutes) => Number(minutes) > 0));
  }
  if (key === "@stages") return (form.rounds?.length ?? 0) > 1 ? "several" : "one";
  const some = (kind: string) => (form.rounds ?? []).some((round) => round.own.kind === kind);
  if (key === "@knockout") return String(some("knockout"));
  if (key === "@heats") return String(some("qualification"));
  if (key === "@qualification") return String(some("qualification") && !some("knockout"));
  const field = form.schema.config.find((f) => f.key === key);
  return field && (form.values[key] ?? defaultText(field));
}

/** Whether a question is put, given the answers so far — `ConfigField::shown_when`, several as `a|b`. */
export function isAsked(field: ConfigField, form: Pick<SettingsForm, "schema" | "values"> & { rounds?: FormRound[] }): boolean {
  const condition = field.shown_when;
  if (!condition) return true;
  const [key, wanted] = condition;
  const among = String(wanted).split("|");
  if (key.startsWith("@")) return among.includes(conditionValue(key, form) ?? "");
  const on = form.schema.config.find((f) => f.key === key);
  return among.includes(form.values[key] ?? (on ? defaultText(on) : ""));
}

/** The field in the words that fit the answers given (`ConfigField::reworded`). */
export const inWords = (field: ConfigField, form: Pick<SettingsForm, "values">) => worded(field, form.values);

export const valueOf = (field: ConfigField, form: Pick<SettingsForm, "values">) =>
  form.values[field.key] ?? defaultText(field);

/** What the rulebook chosen asks a setting to be, if it says. */
export function ruled(field: ConfigField, schema: EventSchemaOption, values: Record<string, string>): string | undefined {
  const sets = schema.rule_sets;
  const answer = sets?.sets[values[sets.key] ?? ""]?.[field.key];
  return answer === undefined ? undefined : answerText(answer);
}

/**
 * The answers with another rulebook: every setting still as the old one, or the template, had it
 * follows the new; one set by hand stays (and is marked as departing from the rule).
 */
export function withRules(
  schema: EventSchemaOption,
  values: Record<string, string>,
  rules: string,
  template: (field: ConfigField) => string,
): Record<string, string> {
  const sets = schema.rule_sets;
  if (!sets) return values;
  const after = { ...values, [sets.key]: rules };
  const out: Record<string, string> = { ...after };
  for (const field of settingsOf(schema)) {
    if (field.key === sets.key || field.generated) continue;
    const before = ruled(field, schema, values) ?? template(field);
    if ((values[field.key] ?? defaultText(field)) === before) out[field.key] = ruled(field, schema, after) ?? template(field);
  }
  return out;
}

/** A template's answers, with its rulebook's where the template says nothing of its own. */
export function withOwnRules(
  schema: EventSchemaOption,
  answers: Record<string, string>,
  says: (key: string) => boolean,
): Record<string, string> {
  const out = { ...answers };
  for (const field of settingsOf(schema)) {
    const rule = ruled(field, schema, answers);
    if (rule !== undefined && !says(field.key)) out[field.key] = rule;
  }
  return out;
}

/** An answer as its question offers it: a number at nought, where none has words of its own, is none. */
export const said = (field: ConfigField, value: string) =>
  value === "0" && !field.options.some((o) => o.value === "0") && field.options.some((o) => o.value === "") ? "" : value;

/**
 * Whether an answer is another than it would be. What is the competition's own to say is never a
 * difference: its level, and a distance the template left open.
 */
function differs(field: ConfigField, value: string, form: SettingsForm, roundId?: string): boolean {
  if (!form.base || field.generated || ASKED_ABOVE.has(field.key)) return false;
  const base = said(field, form.base(field, roundId));
  if (field.key === "distance" && (base === "" || base === "none")) return false;
  return said(field, value) !== base;
}

/** Set by hand: not what the template has. A generated answer is the competition's own. */
export const byHand = (field: ConfigField, form: SettingsForm) => differs(field, valueOf(field, form), form);

/** The rounds answering a setting for themselves, differently or not. */
export const ownOf = (field: ConfigField, form: SettingsForm) =>
  field.per_stage ? form.rounds.filter((round) => (round.own[field.key] ?? "") !== "") : [];

/** The rounds whose own answer is not as the rules and the template have it. */
export const roundsChanged = (field: ConfigField, form: SettingsForm) =>
  ownOf(field, form).filter((round) => differs(field, round.own[field.key], form, round.id));

/** Not as the rules and the template have it, for the race or for one of its rounds. */
export const isChanged = (field: ConfigField, form: SettingsForm) => byHand(field, form) || roundsChanged(field, form).length > 0;

/** One step with the questions it puts now; a step with none, and no rounds to edit, is left out. */
export interface ShownStep {
  id: string;
  label: string;
  question: string;
  fields: ConfigField[];
}

export function stepsOf(form: SettingsForm, rounds: boolean): ShownStep[] {
  // A format that names no steps asks everything in one.
  const steps = form.schema.steps?.length ? form.schema.steps : [{ id: "all", label: form.schema.name, question: form.schema.name }];
  const last = steps.at(-1)?.id;
  return steps
    .map((step) => ({
      ...step,
      fields: settingsOf(form.schema).filter(
        (f) => (f.step || last) === step.id && !f.on_card && !ASKED_ABOVE.has(f.key) && isAsked(f, form),
      ),
    }))
    .filter((step) => step.fields.length > 0 || (rounds && step.id === "stages"));
}

/** An answer as somebody reads it. */
export function answerLabel(field: ConfigField, value: string, t: (m: string) => string, yesNo: [string, string]): string {
  const option = field.options.find((o) => o.value === value);
  if (option) return field.kind === "registers" ? option.label : t(option.label);
  if (field.kind === "boolean") return value === "true" ? yesNo[0] : yesNo[1];
  return value || "—";
}
