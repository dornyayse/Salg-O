import { useIntl } from "react-intl";

import type { ConfigField } from "@/api/events";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { cn } from "@/lib/utils";

import { answerLabel, inWords, type SettingsForm, valueOf } from "./form";
import { defaultText } from "./SchemaField";

/** Radix holds no empty value: the stand-in for "as the competition". */
const FOLLOWS = "__follows__";

/** Yes and no, for a tick box whose answers have no words of their own. */
export function useYesNo(): [string, string] {
  const intl = useIntl();
  return [
    intl.formatMessage({ defaultMessage: "yes", description: "A setting that is on" }),
    intl.formatMessage({ defaultMessage: "no", description: "A setting that is off" }),
  ];
}

/**
 * One answer in one line — a cell of the table, or one round's own under a setting. With a
 * `round`, blank is an answer: the round follows the competition.
 */
export function AnswerInput({ field: declared, form, round, id }: {
  field: ConfigField;
  form: SettingsForm;
  /** The round answering for itself; without one, the competition. */
  round?: string;
  id: string;
}) {
  const intl = useIntl();
  const yesNo = useYesNo();
  const field = inWords(declared, form);
  const own = round === undefined ? undefined : form.rounds.find((r) => r.id === round)?.own[field.key];
  // What is a stage's alone has nothing of the competition's to follow.
  const alone = round !== undefined && !field.per_stage;
  const value = round === undefined ? valueOf(field, form) : (own ?? (alone ? defaultText(field) : ""));
  const change = (next: string) =>
    round === undefined ? form.set(field.key, next) : form.setOwn(round, field.key, next === "" ? null : next);
  const follows = intl.formatMessage(
    { defaultMessage: "as the competition: {value}", description: "One stage's settings: the stage follows the competition's answer, which is named" },
    { value: answerLabel(field, valueOf(field, form), form.t, yesNo) },
  );
  const { disabled } = form;
  const mark = cn(
    "w-full min-w-0",
    round !== undefined && !alone && value !== "" && "border-amber-400 bg-amber-50 font-medium dark:border-amber-600 dark:bg-amber-950/40",
  );

  if (field.kind === "boolean" || field.kind === "select") {
    const options =
      field.kind === "select" || field.options.length > 0
        ? field.options.map((o) => ({ value: o.value, label: form.t(o.label) }))
        : [{ value: "true", label: yesNo[0] }, { value: "false", label: yesNo[1] }];
    return (
      <Select value={value || (round === undefined ? "" : FOLLOWS)} onValueChange={(v) => change(v === FOLLOWS ? "" : v)} disabled={disabled}>
        <SelectTrigger id={id} className={cn(mark, "*:data-[slot=select-value]:min-w-0")} aria-label={form.t(field.label)}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {round === undefined || alone ? null : <SelectItem value={FOLLOWS}>{follows}</SelectItem>}
          {options.map((o) => (
            <SelectItem key={o.value} value={o.value}>
              {o.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  }
  if (field.kind === "registers" || field.kind === "columns") {
    return <span className="text-sm">{field.kind === "registers" ? answerLabel(field, value, form.t, yesNo) : "—"}</span>;
  }
  return (
    <Input
      id={id}
      className={mark}
      type={field.kind === "number" ? "number" : field.kind === "time" ? "time" : field.kind === "date" ? "date" : "text"}
      value={value}
      disabled={disabled}
      aria-label={form.t(field.label)}
      placeholder={round === undefined || alone ? undefined : follows}
      onChange={(e) => change(e.currentTarget.value)}
    />
  );
}
