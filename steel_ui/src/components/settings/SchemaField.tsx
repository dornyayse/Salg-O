import type { ReactNode } from "react";
import { DatePicker } from "@/components/DatePicker";
import { useIntl } from "react-intl";

import type { ConfigField } from "@/api/events";
import { ColumnsEditor } from "@/components/ColumnsEditor";
import { OptionCards } from "@/components/OptionCards";
import { optionIcon } from "@/components/optionIcons";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

/** A card's value cannot be empty: the stand-in for "no register". */
const NONE = "__none__";

/** A declared default as form text; empty when the schema states none. */
export function defaultText(field: ConfigField) {
  if (field.default === null || field.default === undefined) {
    return field.kind === "boolean" ? "false" : "";
  }
  return String(field.default);
}

/**
 * One declared config field.
 *
 * Everything is submitted as text and coerced server-side against the declared kind —
 * the server has to validate it anyway, so parsing here as well would only create two
 * places for the rules to disagree.
 */
export function SchemaField({
  field,
  value,
  onChange,
  t,
  base,
  saved,
  cardFooter,
}: {
  field: ConfigField;
  value: string;
  onChange: (value: string) => void;
  /** Drawn inside the card of one answer, for a question asked as cards — its settings. */
  cardFooter?: (option: string) => ReactNode;
  /** Translates against the declaring plugin's catalogue; these strings are its own. */
  t: (message: string) => string;
  /** The preset's answer, for a question that marks its own differences (columns). */
  base?: string;
  /** The saved answer, where the page edits a draft (columns mark what is not saved yet). */
  saved?: string;
}) {
  const id = `config-${field.key}`;
  const intl = useIntl();

  // A question whose answers explain themselves: cards rather than a tick box or a list.
  if ((field.kind === "boolean" || field.kind === "select") && field.options.some((o) => o.description)) {
    return (
      <div className="grid min-w-0 gap-2 sm:col-span-2">
        <Label id={`${id}-label`}>{t(field.label)}</Label>
        <OptionCards
          idPrefix={id}
          labelledBy={`${id}-label`}
          value={field.kind === "select" ? value : value === "false" ? "false" : "true"}
          onChange={onChange}
          options={field.options.map((option) => ({
            value: option.value,
            title: t(option.label),
            icon: optionIcon(field.key, option.value),
            description: option.description ? t(option.description) : undefined,
            footer: cardFooter?.(option.value),
          }))}
        />
      </div>
    );
  }

  if (field.kind === "boolean") {
    return (
      <div
        className="flex min-w-0 items-center gap-2 sm:col-span-2"
      >
        <input
          id={id}
          type="checkbox"
          className="size-4 cursor-pointer accent-primary"
          checked={value === "true"}
          onChange={(event) => onChange(String(event.currentTarget.checked))}
        />
        <div className="grid min-w-0 gap-1">
          <Label htmlFor={id} className="cursor-pointer">
            {t(field.label)}
          </Label>
          {field.help ? <p className="text-xs text-muted-foreground">{t(field.help)}</p> : null}
        </div>
      </div>
    );
  }

  if (field.kind === "columns") {
    return <ColumnsEditor field={field} value={value} onChange={onChange} t={t} base={base} saved={saved} />;
  }

  // **One register, or none**, as cards: the register says what it brings, "None" what is
  // left. Stored as a list of names, to allow several later.
  if (field.kind === "registers") {
    const chosen = value.split(",").map((v) => v.trim()).filter(Boolean)[0] ?? "";
    return (
      <div className="grid min-w-0 gap-2 sm:col-span-2">
        <Label id={`${id}-label`}>{t(field.label)}</Label>
        <OptionCards
          idPrefix={id}
          labelledBy={`${id}-label`}
          value={chosen || NONE}
          onChange={(next) => onChange(next === NONE ? "" : next)}
          options={[
            {
              value: NONE,
              title: intl.formatMessage({ defaultMessage: "None", description: "No competitor register" }),
              icon: optionIcon("registers", ""),
              description: intl.formatMessage({
                defaultMessage: "No register: entries are typed or imported as they are, and exports name clubs as the entries do.",
                description: "What choosing no competitor register means",
              }),
            },
            ...field.options.map((option) => ({
              value: option.value,
              title: option.label,
              icon: optionIcon("registers", option.value),
              description: option.description ? t(option.description) : undefined,
            })),
          ]}
        />
      </div>
    );
  }

  return (
    <div className="grid min-w-0 gap-2">
      <Label htmlFor={id}>{t(field.label)}</Label>
      {field.kind === "select" ? (
        <Select value={value} onValueChange={onChange}>
          {/* `min-w-0` on both, or the value cannot clamp: the trigger is a flex row and a
              flex child will not shrink below its content, so a long option ran straight out
              of the box the line-clamp was meant to keep it in. */}
          <SelectTrigger
            id={id}
            className="w-full min-w-0 *:data-[slot=select-value]:min-w-0"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {field.options.map((option) => (
              <SelectItem key={option.value} value={option.value}>
                {t(option.label)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      ) : field.kind === "date" ? (
        <DatePicker
          id={id}
          value={value}
          required={field.required}
          className="h-9"
          placeholder={intl.formatMessage({ defaultMessage: "Choose a day", description: "In a date field with no day chosen yet" })}
          onChange={(date) => onChange(date ?? "")}
        />
      ) : (
        <Input
          id={id}
          type={inputType(field.kind)}
          value={value}
          required={field.required}
          placeholder={
            field.generated
              ? intl.formatMessage({
                  defaultMessage: "Random",
                  description:
                    "Placeholder in an event config box the server fills with a random number when left empty",
                })
              : undefined
          }
          onChange={(event) => onChange(event.currentTarget.value)}
        />
      )}
      {field.help ? <p className="text-xs text-muted-foreground">{t(field.help)}</p> : null}
    </div>
  );
}

/**
 * The field in the words that fit this event: its `reworded` label and cards when the event's
 * config gives the answer they are for, the field as declared otherwise.
 */
export function worded(field: ConfigField, config: Record<string, unknown> | undefined): ConfigField {
  const other = field.reworded;
  if (!other || config === undefined) return field;
  const held = config[other.key];
  if (held === undefined || held === null || String(held) !== other.value) return field;
  return { ...field, label: other.label, options: other.options };
}

function inputType(kind: ConfigField["kind"]) {
  switch (kind) {
    case "number":
      return "number";
    case "time":
      return "time";
    default:
      return "text";
  }
}
