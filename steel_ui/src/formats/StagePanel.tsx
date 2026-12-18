import { FormattedMessage } from "react-intl";

import type { ConfigField } from "@/api/events";
import { changedHighlight } from "@/components/DraftSave";
import { AnswerInput } from "@/components/settings/AnswerInput";
import { inWords, isAsked, type SettingsForm } from "@/components/settings/form";
import { OF_A_STAGE } from "@/components/settings/RoundsEditor";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

/**
 * **One stage's own answers**, a line each: its distance and time limit, what is only ever a stage's, then what it may
 * answer otherwise than the competition, which is named until it does. Part of the settings page's
 * draft.
 */
export function StagePanel({ form, fields, round, onName }: {
  form: SettingsForm;
  /** What a stage can be set to (`Format::round_settings`). */
  fields: ConfigField[];
  round: { id: string; name: string };
  onName: (name: string) => void;
}) {
  const asked = fields.filter((f) => isAsked(f, form));
  const row = "grid min-w-0 gap-1 border-b py-2 last:border-b-0 sm:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] sm:items-center sm:gap-4";
  return (
    <div className="grid min-w-0">
      <div className={row}>
        <label htmlFor="stage-name" className="text-sm font-medium">
          <FormattedMessage defaultMessage="Name" description="Label of a preset's name" />
        </label>
        <Input id="stage-name" value={round.name} disabled={form.disabled} onChange={(e) => onName(e.currentTarget.value)} />
      </div>
      {[...asked.filter((f) => OF_A_STAGE.has(f.key)), ...asked.filter((f) => !f.per_stage), ...asked.filter((f) => f.per_stage && !OF_A_STAGE.has(f.key))].map((field) => (
        <div key={field.key} className={cn(row, changedHighlight(Boolean(form.unsaved?.(field.key, round.id))))}>
          <label htmlFor={`stage-${field.key}`} className="text-sm font-medium">
            {form.t(inWords(field, form).label)}
          </label>
          <AnswerInput field={field} form={form} round={round.id} id={`stage-${field.key}`} />
        </div>
      ))}
    </div>
  );
}
