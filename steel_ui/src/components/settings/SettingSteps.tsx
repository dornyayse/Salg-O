import { type ReactNode, useState } from "react";
import { FormattedMessage } from "react-intl";

import type { ConfigField } from "@/api/events";
import { changedHighlight } from "@/components/DraftSave";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

import { AnswerInput } from "./AnswerInput";
import { inWords, ownOf, type SettingsForm, type ShownStep, valueOf } from "./form";
import { OF_A_STAGE } from "./RoundsEditor";
import { SchemaField } from "./SchemaField";
import { SettingOrigin } from "./SettingOrigin";

/**
 * **The settings a step at a time**, only the steps and questions that apply. Every step can be
 * opened straight away and left at any point: nothing here has to be gone through.
 */
export function SettingSteps({ form, steps, step, onStep, rounds, cardFooter }: {
  form: SettingsForm;
  steps: ShownStep[];
  step: string;
  onStep: (step: string) => void;
  /** What the step about the rounds themselves shows: their editor, or the way to their page. */
  rounds?: ReactNode;
  cardFooter?: (field: ConfigField) => (option: string) => ReactNode;
}) {
  const at = Math.max(0, steps.findIndex((s) => s.id === step));
  const shown = steps[at];
  if (!shown) return null;
  // Asked of each stage, in the editor of the first step.
  const fields = rounds ? shown.fields.filter((field) => !OF_A_STAGE.has(field.key)) : shown.fields;
  return (
    <div className="grid min-w-0 gap-4">
      <ol className="flex flex-wrap gap-2 border-b pb-3">
        {steps.map((s, i) => (
          <li key={s.id}>
            <button
              type="button"
              aria-current={i === at ? "step" : undefined}
              onClick={() => onStep(s.id)}
              className={cn(
                "min-h-9 rounded-full border px-3 text-sm font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                i === at ? "border-primary bg-primary text-primary-foreground" : "bg-card hover:border-primary/60",
              )}
            >
              {i + 1}. {form.t(s.label)}
            </button>
          </li>
        ))}
      </ol>
      <h3 className="text-base font-semibold">{form.t(shown.question)}</h3>
      {shown.id === "stages" ? rounds : null}
      {fields.length > 0 ? (
        <div className="grid min-w-0 gap-x-6 gap-y-4 sm:grid-cols-2">
          {fields.map((field) => (
            <StepField key={field.key} field={field} form={form} cardFooter={cardFooter?.(field)} />
          ))}
        </div>
      ) : null}
      <div className="flex flex-wrap gap-2">
        {at > 0 ? (
          <Button type="button" variant="outline" onClick={() => onStep(steps[at - 1]!.id)}>
            <FormattedMessage defaultMessage="Back" description="Goes to the step before in the settings' steps" />
          </Button>
        ) : null}
        {at < steps.length - 1 ? (
          <Button type="button" variant="outline" onClick={() => onStep(steps[at + 1]!.id)}>
            <FormattedMessage defaultMessage="Next" description="Goes to the next of the settings' steps" />
          </Button>
        ) : null}
      </div>
    </div>
  );
}

/** One question of a step, where its answer comes from, and the rounds answering for themselves. */
function StepField({ field, form, cardFooter }: {
  field: ConfigField;
  form: SettingsForm;
  cardFooter?: (option: string) => ReactNode;
}) {
  const own = ownOf(field, form);
  const [open, setOpen] = useState(false);
  const apart = own.length > 0 || open;
  const wide = field.kind === "registers" || field.kind === "columns" || (field.kind === "boolean" && field.options.some((o) => o.description));
  const unsaved = form.unsaved?.(field.key) || form.rounds.some((r) => form.unsaved?.(field.key, r.id));
  return (
    <div className={cn("-mx-2 grid min-w-0 content-start gap-2 rounded-md p-2", wide && "sm:col-span-2", changedHighlight(Boolean(unsaved)))}>
      <fieldset disabled={form.disabled} className="grid min-w-0">
        <SchemaField
          field={inWords(field, form)}
          value={valueOf(field, form)}
          onChange={(value) => form.set(field.key, value)}
          t={form.t}
          base={form.base?.(field)}
          cardFooter={cardFooter}
        />
      </fieldset>
      <div className="flex flex-wrap items-center gap-2">
        <SettingOrigin field={field} form={form} />
        {field.per_stage && form.rounds.length > 1 && own.length === 0 ? (
          <button
            type="button"
            aria-pressed={open}
            disabled={form.disabled}
            onClick={() => setOpen(!open)}
            className={cn("rounded-full border px-2.5 py-1 text-xs font-medium", open && "border-amber-400 bg-amber-50 dark:border-amber-600 dark:bg-amber-950/40")}
          >
            <FormattedMessage defaultMessage="Differs by stage" description="Opens one answer per stage under a setting" />
          </button>
        ) : null}
      </div>
      {field.per_stage && apart && form.rounds.length > 1 ? (
        <div className="grid gap-2 rounded-md border border-dashed p-3 sm:grid-cols-2">
          {form.rounds.map((round) => (
            <div key={round.id} className="grid min-w-0 gap-1">
              <Label htmlFor={`own-${field.key}-${round.id}`} className="text-xs">
                {round.name}
              </Label>
              <AnswerInput field={field} form={form} round={round.id} id={`own-${field.key}-${round.id}`} />
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}
