import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { changedHighlight } from "@/components/DraftSave";
import { cn } from "@/lib/utils";

import { AnswerInput } from "./AnswerInput";
import { inWords, isChanged, type SettingsForm, type ShownStep } from "./form";
import { SettingOrigin } from "./SettingOrigin";

/**
 * **Every setting on one page**: the competition's answer, where it comes from, and each round's
 * own beside it. For somebody who knows what they are looking for, and for seeing at a glance
 * what differs from the template. On a phone each setting is a card.
 */
export function SettingTable({ form, steps }: { form: SettingsForm; steps: ShownStep[] }) {
  const [onlyDifferent, setOnlyDifferent] = useState(false);
  const several = form.rounds.length > 1;
  const groups = steps
    .map((step) => ({
      ...step,
      fields: step.fields.filter(
        (f) => f.kind !== "columns" && (!onlyDifferent || isChanged(f, form)),
      ),
    }))
    .filter((step) => step.fields.length > 0);
  const columns = 3 + (several ? form.rounds.length : 0);
  const cell = "block py-1 md:table-cell md:px-2 md:py-2 md:align-top";
  const name = "mb-1 block text-xs text-muted-foreground md:hidden";
  return (
    <div className="grid min-w-0 gap-3">
      <label className="flex min-h-9 w-fit cursor-pointer items-center gap-2 text-sm font-medium">
        <input
          type="checkbox"
          className="size-4 accent-primary"
          checked={onlyDifferent}
          onChange={(e) => setOnlyDifferent(e.currentTarget.checked)}
        />
        <FormattedMessage defaultMessage="Only what differs" description="Settings table: show only the settings changed from the template or answered by a stage for itself" />
      </label>
      <div className="overflow-x-auto">
        <table className="block w-full text-sm md:table">
          <thead className="hidden md:table-header-group">
            <tr className="border-b text-left text-xs text-muted-foreground">
              <th className="sticky left-0 z-1 bg-background px-2 py-2 font-medium">
                <FormattedMessage defaultMessage="Setting" description="Settings table column: what is set" />
              </th>
              <th className="min-w-44 px-2 py-2 font-medium">
                {several ? (
                  <FormattedMessage defaultMessage="Every stage" description="Settings table column: the competition's answer" />
                ) : (
                  <FormattedMessage defaultMessage="Answer" description="Settings table column: the competition's answer, where there is one stage" />
                )}
              </th>
              <th className="px-2 py-2 font-medium">
                <FormattedMessage defaultMessage="From" description="Settings table column: where the answer comes from" />
              </th>
              {several
                ? form.rounds.map((round) => (
                    <th key={round.id} className="min-w-44 px-2 py-2 font-medium">
                      {round.name}
                    </th>
                  ))
                : null}
            </tr>
          </thead>
          {groups.map((step) => (
            <tbody key={step.id} className="block md:table-row-group">
              <tr className="block md:table-row">
                <th colSpan={columns} className="block pt-4 pb-1 text-left text-xs font-semibold tracking-wide text-muted-foreground uppercase md:table-cell md:px-2">
                  {form.t(step.label)}
                </th>
              </tr>
              {step.fields.map((field) => (
                <tr key={field.key} className="block border-b py-2 md:table-row md:py-0">
                  <th scope="row" className={cn(cell, "text-left font-medium md:sticky md:left-0 md:z-1 md:min-w-40 md:bg-background")}>{form.t(inWords(field, form).label)}</th>
                  <td className={cn(cell, changedHighlight(Boolean(form.unsaved?.(field.key))))}>
                    {several ? (
                      <span className={name}>
                        <FormattedMessage defaultMessage="Every stage" description="Settings table column: the competition's answer" />
                      </span>
                    ) : null}
                    <AnswerInput field={field} form={form} id={`all-${field.key}`} />
                  </td>
                  <td className={cell}>
                    <SettingOrigin field={field} form={form} />
                  </td>
                  {several
                    ? form.rounds.map((round) => (
                        <td key={round.id} className={cn(cell, changedHighlight(Boolean(form.unsaved?.(field.key, round.id))))}>
                          {field.per_stage ? (
                            <>
                              <span className={name}>{round.name}</span>
                              <AnswerInput field={field} form={form} round={round.id} id={`one-${field.key}-${round.id}`} />
                            </>
                          ) : (
                            <span className="hidden text-xs text-muted-foreground md:inline">
                              <FormattedMessage defaultMessage="for the whole competition" description="Settings table: a setting stages cannot answer for themselves" />
                            </span>
                          )}
                        </td>
                      ))
                    : null}
                </tr>
              ))}
            </tbody>
          ))}
        </table>
        {groups.length === 0 ? (
          <p className="py-4 text-sm text-muted-foreground">
            <FormattedMessage defaultMessage="Everything is as the template has it." description="Settings table with only differences shown, and none" />
          </p>
        ) : null}
      </div>
    </div>
  );
}
