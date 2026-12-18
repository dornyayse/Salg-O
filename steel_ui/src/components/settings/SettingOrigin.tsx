import { FormattedMessage } from "react-intl";

import type { ConfigField } from "@/api/events";

import { useYesNo } from "./AnswerInput";
import { answerLabel, byHand, ruled, type SettingsForm } from "./form";

/** Where an answer comes from, and the way back to the template's where it was set by hand. */
export function SettingOrigin({ field, form }: { field: ConfigField; form: SettingsForm }) {
  const yesNo = useYesNo();
  if (!form.base || field.generated) return null;
  const sets = form.schema.rule_sets;
  const rule = sets && ruled(field, form.schema, form.values) !== undefined ? form.schema.config.find((f) => f.key === sets.key) : undefined;
  if (!byHand(field, form)) {
    if (rule) {
      return (
        <span className="rounded bg-primary/10 px-1.5 py-0.5 text-xs font-medium text-primary">
          {answerLabel(rule, form.values[rule.key] ?? "", form.t, yesNo)}
        </span>
      );
    }
    return (
      <span className="rounded border px-1.5 py-0.5 text-xs text-muted-foreground">
        <FormattedMessage defaultMessage="template" description="Where a setting's answer comes from: the template the competition was made from" />
      </span>
    );
  }
  return (
    <span className="flex flex-wrap items-center gap-2 text-xs">
      <span className="rounded bg-amber-100 px-1.5 py-0.5 font-medium text-amber-800 dark:bg-amber-950 dark:text-amber-300">
        {rule ? (
          <FormattedMessage defaultMessage="differs from the rules" description="A setting set by hand away from what the chosen rulebook asks" />
        ) : (
          <FormattedMessage defaultMessage="by hand" description="Where a setting's answer comes from: somebody changed it from the template's" />
        )}
      </span>
      {form.disabled || field.kind === "columns" ? null : (
        <button type="button" className="text-left underline" onClick={() => form.set(field.key, form.base!(field))}>
          <FormattedMessage
            defaultMessage="Back to: {value}"
            description="Puts one setting back to its template's answer, which is named"
            values={{ value: answerLabel(field, form.base(field), form.t, yesNo) }}
          />
        </button>
      )}
    </span>
  );
}
