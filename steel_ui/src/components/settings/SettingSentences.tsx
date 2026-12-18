import { Fragment, type ReactNode } from "react";
import { FormattedMessage, type IntlShape, useIntl } from "react-intl";

import type { ConfigField } from "@/api/events";
import { changedHighlight } from "@/components/DraftSave";
import { cn } from "@/lib/utils";

import { LEVELS } from "@/lib/rulebooks";

import { answerLabel, ASKED_ABOVE, byHand, conditionValue, isAsked, isChanged, ownOf, roundsChanged, ruled, said, settingsOf, type SettingsForm, valueOf } from "./form";

/** An answer in a sentence: underlined, and pressed to change it. */
export const SAID =
  "relative inline-block max-w-full rounded px-0.5 text-left leading-7 font-semibold underline decoration-primary decoration-2 underline-offset-[6px] [text-decoration-skip-ink:none] hover:bg-primary/10 focus-within:outline-none focus-within:ring-2 focus-within:ring-ring";
/** The same where it cannot be changed: read, and no more. */
export const READ = "inline-block max-w-full px-0.5 text-left leading-7 font-semibold";

/** One that is not the rules' or the template's. */
export const CHANGED = "decoration-amber-500 text-amber-800 dark:text-amber-300";

/** One not saved yet: the same wash as on every page of drafts (`changedHighlight`). */
export const UNSAVED = cn("rounded", changedHighlight(true));

/** One still missing. */
export const MISSING = "decoration-rose-500 bg-rose-50 text-rose-700 dark:decoration-rose-400 dark:bg-rose-950/40 dark:text-rose-300";

/** The choice that is not an answer: open the step the setting is asked in. */
const MORE = "__more__";

/**
 * **What the competition will do, in sentences**, every underlined word an answer that can be
 * changed where it stands. The words wrap like text; a transparent native list lies over them, so
 * a tap opens what the device opens for a list. The sentences are the format's
 * (`EventSchema::summary`), and one that no longer applies is not said.
 */
export function SettingSentences({ form, open, quiet, missing, onMore }: {
  form: SettingsForm;
  /** The settings still to decide (`leftOpen`): a sentence with none of them, and nothing changed, is not said. */
  open?: Set<string>;
  /** Settings whose sentence waits until one of them is changed, or missing. */
  quiet?: Set<string>;
  /** The setting that needs an answer and has none. */
  missing?: string;
  /** Opens the step asking a setting, for an answer that is not among the sentence's. */
  onMore?: (field: ConfigField) => void;
}) {
  const intl = useIntl();
  const lines = (form.schema.summary ?? []).filter((line) =>
    (line.when ?? []).every(([key, wanted]) => {
      const answer = conditionValue(key, form);
      return answer !== undefined && wanted.includes(answer);
    }),
  );
  const fieldOf = (key: string) => form.schema.config.find((f) => f.key === key);
  const isSaid = (sentence: string) => {
    const fields = split(sentence).flatMap((part) => (typeof part === "string" ? [] : (fieldOf(part.key) ?? [])));
    if (fields.some((field) => field.key === missing || isChanged(field, form))) return true;
    if (fields.length > 0 && fields.every((field) => quiet?.has(field.key))) return false;
    return !open || fields.some((field) => open.has(field.key));
  };
  const paragraphs = lines
    .map((line) => ({ key: line.text, text: form.t(line.text).split(/(?<=\.)\s+/).filter(isSaid).join(" ") }))
    .filter((paragraph) => paragraph.text);
  // What was changed and no sentence speaks of. The distance is said with the stages, the rule set under them.
  const spoken = new Set((form.schema.summary ?? []).flatMap((line) => split(line.text).map((part) => (typeof part === "string" ? "" : part.key))));
  const besides = open
    ? settingsOf(form.schema).filter(
        (f) => !spoken.has(f.key) && !ASKED_ABOVE.has(f.key) && f.key !== "distance" && f.key !== form.schema.rule_sets?.key && isAsked(f, form) && isChanged(f, form),
      )
    : [];
  const yesNo: [string, string] = [
    intl.formatMessage({ defaultMessage: "Yes", description: "A setting's answer" }),
    intl.formatMessage({ defaultMessage: "No", description: "A setting's answer" }),
  ];
  if (paragraphs.length === 0 && besides.length === 0) return null;
  return (
    <div className="grid gap-2 text-base leading-8">
      {paragraphs.map(({ key, text }) => (
        <div key={key}>
          <p>
            {split(text).map((part, i, parts) => {
              if (typeof part === "string") return <Fragment key={i}>{i > 0 ? part.replace(STOPS, "") : part}</Fragment>;
              const after = parts[i + 1];
              const stops = typeof after === "string" ? (STOPS.exec(after)?.[0] ?? "") : "";
              return <Answer key={part.key} field={fieldOf(part.key)} form={form} missing={part.key === missing} stops={stops} onMore={onMore} />;
            })}
          </p>
          <Origins fields={split(text).flatMap((part) => (typeof part === "string" ? [] : (fieldOf(part.key) ?? [])))} form={form} yesNo={yesNo} />
        </div>
      ))}
      {besides.map((field) => (
        <div key={field.key}>
          <p>
            {form.t(field.label)}
            {": "}
            <button type="button" className={cn(form.disabled ? READ : cn(SAID, "cursor-pointer text-left"), CHANGED, form.unsaved?.(field.key) && UNSAVED)} disabled={form.disabled} onClick={() => onMore?.(field)}>
              {/* Columns, and an answer only some stages have, are read where they are asked. */}
              {field.kind === "columns" || !byHand(field, form)
                ? intl.formatMessage({ defaultMessage: "changed", description: "In the summary of a new competition, in place of an answer too long to say" })
                : answerLabel(field, valueOf(field, form), form.t, yesNo)}
            </button>
          </p>
          <Origins fields={[field]} form={form} yesNo={yesNo} />
        </div>
      ))}
    </div>
  );
}

/**
 * **What the changed answers of a sentence were**, under it, each with the way back: the template's,
 * or what the rules ask.
 */
function Origins({ fields, form, yesNo }: { fields: ConfigField[]; form: SettingsForm; yesNo: [string, string] }) {
  const intl = useIntl();
  const changes = fields.flatMap((field) => [
    ...(byHand(field, form) ? [{ field, round: undefined }] : []),
    ...roundsChanged(field, form).map((round) => ({ field, round })),
  ]);
  if (!form.base || changes.length === 0) return null;
  const several = new Set(changes.map((c) => c.field.key)).size > 1;
  const words = (field: ConfigField, answer: string) => {
    const value = said(field, answer);
    const phrase = field.options.find((o) => o.value === value)?.phrase;
    return field.kind === "columns" ? "" : phrase ? form.t(phrase) : inMinutes(intl, field, answerLabel(field, value, form.t, yesNo));
  };
  return (
    <ul className="text-xs leading-5 text-muted-foreground">
      {changes.map(({ field, round }) => {
        const base = said(field, form.base!(field, round?.id));
        const value = words(field, base);
        const rule = ruled(field, form.schema, form.values) !== undefined || (field.key === "time_limit_minutes" && LEVELS[form.values.level]?.region === "hungary");
        return (
          <li key={`${field.key} ${round?.id ?? ""}`}>
            {several ? `${form.t(field.label)} – ` : ""}
            {round ? `${round.name}: ${words(field, round.own[field.key])} – ` : ""}
            {rule ? (
              <FormattedMessage defaultMessage="by the rules: {value}" description="Under a changed setting: what the rulebook asks" values={{ value }} />
            ) : (
              <FormattedMessage defaultMessage="template: {value}" description="Under a changed setting: the template's answer" values={{ value }} />
            )}
            {form.disabled || field.kind === "columns" ? null : (
              <>
                {" · "}
                <button
                  type="button"
                  className="cursor-pointer underline underline-offset-2 hover:text-foreground"
                  onClick={() => (round ? form.setOwn(round.id, field.key, base === said(field, valueOf(field, form)) ? null : base) : form.set(field.key, form.base!(field)))}
                >
                  <FormattedMessage defaultMessage="Back to it" description="Beside a changed setting: puts the template's answer back" />
                </button>
              </>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** A time limit nobody has words for, with its unit. */
const inMinutes = (intl: IntlShape, field: ConfigField, value: string) =>
  field.key === "time_limit_minutes" && Number(value) > 0
    ? intl.formatMessage({ defaultMessage: "{count} minutes", description: "A time limit in a sentence, where it is none of the usual ones" }, { count: value })
    : value;

/** What closes an answer: kept on its last line, never alone at the head of the next. */
const STOPS = /^[.,:;]+/;

/** A sentence in its words and the settings named in it. */
function split(text: string): (string | { key: string })[] {
  return text.split(/(\{\w+\})/).filter(Boolean).map((part) => (/^\{\w+\}$/.test(part) ? { key: part.slice(1, -1) } : part));
}

function Answer({ field, form, missing, stops, onMore }: { field: ConfigField | undefined; form: SettingsForm; missing: boolean; stops: string; onMore?: (field: ConfigField) => void }): ReactNode {
  const intl = useIntl();
  if (!field) return null;
  // A number emptied and a number at its default say the same thing.
  const raw = said(field, valueOf(field, form));
  const value = raw === "" && !field.options.some((o) => o.value === "") ? String(field.default ?? "") : raw;
  const phrases = field.options.filter((o) => o.phrase);
  const known = phrases.find((o) => o.value === value);
  const notGiven = intl.formatMessage({ defaultMessage: "is not given", description: "In a sentence about a competition, in place of an answer that is still needed: 'A run is not given'" });
  const shown = missing ? notGiven : known ? form.t(known.phrase!) : inMinutes(intl, field, value);
  const own = ownOf(field, form);
  const apart = own.length;
  const unsaved = form.unsaved?.(field.key) || form.rounds.some((round) => form.unsaved?.(field.key, round.id));
  // Inline blocks take no underline from around them.
  const closing = stops ? <span className="inline-block font-normal text-foreground">{stops}</span> : null;
  const marks = cn(isChanged(field, form) && CHANGED, unsaved && UNSAVED, missing && MISSING);
  // A number the stages answer differently: what each says, in their order. Longer answers are
  // named under the sentence (`Origins`).
  if (onMore && field.kind === "number" && own.some((round) => said(field, round.own[field.key]) !== value) && form.rounds.length <= 6) {
    const each = form.rounds.map((round) => {
      const value = said(field, round.own[field.key] || raw);
      const phrase = phrases.find((o) => o.value === value)?.phrase;
      if (missing && value === "") return notGiven;
      return phrase ? form.t(phrase) : inMinutes(intl, field, value);
    });
    return (
      <button type="button" className={cn(form.disabled ? READ : cn(SAID, "cursor-pointer"), marks)} disabled={form.disabled} aria-label={form.t(field.label)} onClick={() => onMore(field)}>
        {new Set(each).size === 1 ? each[0] : each.join(" / ")}
        {closing}
      </button>
    );
  }
  return (
    <>
      <span
        className={cn(
          form.disabled ? READ : SAID,
          marks,
        )}
      >
        <span aria-hidden>{shown}</span>
        {closing}
        <select
          id={`say-${field.key}`}
          aria-label={form.t(field.label)}
          className="absolute inset-0 size-full cursor-pointer opacity-0 disabled:cursor-default"
          value={known ? value : MORE}
          disabled={form.disabled}
          onChange={(e) => {
            if (e.currentTarget.value === MORE) onMore?.(field);
            else form.set(field.key, e.currentTarget.value);
          }}
        >
          {phrases.map((o) => (
            <option key={o.value} value={o.value}>
              {form.t(o.phrase!)}
            </option>
          ))}
          {onMore || !known ? (
            <option value={MORE}>
              {known ? intl.formatMessage({ defaultMessage: "Something else…", description: "Last choice of a setting in a sentence: opens the step it is asked in" }) : value}
            </option>
          ) : null}
        </select>
      </span>
      {apart > roundsChanged(field, form).length ? (
        <sup
          className="ml-0.5 font-semibold text-amber-700 dark:text-amber-400"
          title={intl.formatMessage(
            { defaultMessage: "{count, plural, one {# stage has} other {# stages have}} an answer of its own", description: "On a setting some stages answer for themselves" },
            { count: apart },
          )}
        >
          +{apart}
        </sup>
      ) : null}
    </>
  );
}
