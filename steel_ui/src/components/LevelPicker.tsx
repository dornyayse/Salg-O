import { Fragment } from "react";
import { FormattedMessage } from "react-intl";

import { ASKED_ABOVE, isAsked, type SettingsForm } from "@/components/settings/form";
import { LEVELS } from "@/lib/rulebooks";
import { cn } from "@/lib/utils";

// The calendars first; a race in nobody's after them, behind a line.
const REGIONS = ["hungary", "international", "other"] as const;

/**
 * **What level of race it is**: in whose calendar first, then which of the levels there; one in
 * nobody's, a training say, is the last answer and has no second. It is the one question
 * about rules an organiser is asked; the rulebook, the time limit and what is checked follow from it
 * (`rulebooks.ts`, `follow`).
 */
export function LevelPicker({ form, id }: { form: SettingsForm; id: string }) {
  const field = form.schema.config.find((f) => f.key === "level");
  // What it can be besides, at the level chosen.
  const also = form.schema.config.filter((f) => f.key !== "level" && ASKED_ABOVE.has(f.key) && isAsked(f, form));
  const level = form.values.level || "club";
  if (!field) return null;
  const region = LEVELS[level]?.region ?? "other";
  const offered = field.options.filter((o) => LEVELS[o.value]?.region === region);
  const chosen = offered.find((o) => o.value === level);
  return (
    <div className="grid min-w-0 gap-2">
      <span id={id} className="text-sm font-medium">
        <FormattedMessage defaultMessage="What level of race?" description="Label over the levels of race: where, then regional, national, championship and so on" />
      </span>
      <div className="inline-flex justify-self-start rounded-md border p-0.5" role="group" aria-labelledby={id}>
        {REGIONS.map((where) => (
          <Fragment key={where}>
          {where === "other" ? <span className="mx-1 my-1 w-px bg-border" aria-hidden /> : null}
          <button
            type="button"
            disabled={form.disabled}
            aria-pressed={region === where}
            onClick={() => {
              // Each starts at its first: in no ranking where a race may be, a world ranking event abroad.
              if (where !== region) form.set("level", { other: "club", hungary: "unranked", international: "wre" }[where]);
            }}
            className="min-h-8 cursor-pointer rounded px-3 text-sm font-medium aria-pressed:bg-primary aria-pressed:text-primary-foreground disabled:cursor-not-allowed"
          >
            {where === "other" ? (
              <FormattedMessage defaultMessage="Other" description="A race in no federation's ranking: a training, a club or a school race" />
            ) : where === "hungary" ? (
              <FormattedMessage defaultMessage="In Hungary" description="A race of the Hungarian calendar, as against an international one" />
            ) : (
              <FormattedMessage defaultMessage="International" description="A race of the international federation, as against a Hungarian one" />
            )}
          </button>
          </Fragment>
        ))}
      </div>
      {region === "other" ? null : <div className="flex flex-wrap gap-2" role="radiogroup" aria-labelledby={id}>
        {offered.map((option) => (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={level === option.value}
            disabled={form.disabled}
            onClick={() => {
              form.set("level", option.value);
            }}
            className={cn(
              "min-h-9 cursor-pointer rounded-md border bg-card px-3 py-1.5 text-left text-sm transition-colors hover:border-primary/60 disabled:cursor-not-allowed disabled:opacity-60",
              level === option.value && "border-primary bg-primary/5 font-medium ring-1 ring-primary",
            )}
          >
            {form.t(option.label)}
          </button>
        ))}
      </div>}
      {chosen?.description ? <p className="text-xs text-muted-foreground">{form.t(chosen.description)}</p> : null}
      {also.map((field) => (
        <label key={field.key} className="flex w-fit cursor-pointer items-center gap-2 text-sm">
          <input
            type="checkbox"
            className="size-4"
            disabled={form.disabled}
            checked={form.values[field.key] === "true"}
            onChange={(e) => form.set(field.key, String(e.currentTarget.checked))}
          />
          {form.t(field.label)}
        </label>
      ))}
    </div>
  );
}
