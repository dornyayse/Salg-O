import { FormattedMessage } from "react-intl";

import type { RehearsalDraw } from "@/api/inventedReads";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/**
 * **What the invented station asks besides, where a race's stages overlap** (`rounds_overlap`, a
 * mikrosprint): nothing stamps a stage on a read there, a card's first run is the first stage and
 * its second the next. Read once each, a rehearsal would have no finals in it and, without wrong
 * controls in some, no charged time — so those are two shares of their own.
 */
export const OVERLAP_DEFAULTS = {
  /**
   * What share of reads are somebody back for their final.
   *
   * Half, because both rounds want exercising. It is a *preference*, not a quota — at nine
   * in the morning nobody has qualified, so every read is a qualification whatever this says.
   */
  secondRunPercent: 50,
  /**
   * What share of otherwise clean finals punch a post that is on no course here.
   *
   * The course is still completed, so the run is not a mispunch: it finishes with the
   * penalty added to its time. Every other way of going wrong ends as an MP, so without this
   * a rehearsal never produces a single charged time — the number the format exists to
   * compute.
   */
  extraControlPercent: 40,
};

export const overlapDraw = (values: Record<string, number>): RehearsalDraw => ({
  secondRunPercent: values.secondRunPercent ?? OVERLAP_DEFAULTS.secondRunPercent,
  extraControlPercent: values.extraControlPercent ?? OVERLAP_DEFAULTS.extraControlPercent,
});

function Field({
  label,
  hint,
  value,
  onChange,
}: {
  label: React.ReactNode;
  hint: React.ReactNode;
  value: number;
  onChange: (next: number) => void;
}) {
  return (
    <div className="grid gap-1.5">
      <Label className="text-xs">{label}</Label>
      <Input
        type="number"
        min="0"
        max="100"
        className="h-9 w-24"
        value={String(value)}
        onChange={(e) => onChange(Number(e.currentTarget.value) || 0)}
      />
      <p className="text-xs text-muted-foreground">{hint}</p>
    </div>
  );
}

export function OverlapSettings({ values, onChange }: {
  values: Record<string, number>;
  onChange: (change: Record<string, number>) => void;
}) {
  return (
    <>
      <Field
        label={
          <FormattedMessage
            defaultMessage="Second runs (%)"
            description="Label of the invented station's second-run percentage"
          />
        }
        hint={
          <FormattedMessage
            defaultMessage="How often the station reads somebody back for their final rather than starting a new card. Nothing stamps the round — a runner's first run is the qualification and their second is the final — so this is what decides whether the day has any finals in it. Early on nobody has qualified yet, and everything read is a qualification whatever this says."
            description="Hint under the invented station's second-run percentage"
          />
        }
        value={values.secondRunPercent ?? OVERLAP_DEFAULTS.secondRunPercent}
        onChange={(secondRunPercent) => onChange({ secondRunPercent })}
      />
      <Field
        label={
          <FormattedMessage
            defaultMessage="Wrong controls in a final (%)"
            description="Label of the invented station's extra-control percentage"
          />
        }
        hint={
          <FormattedMessage
            defaultMessage="What share of otherwise clean finals punch a post that is on no course here. The course is still completed, so the run is not a mispunch: it finishes with the penalty added to its time, which is the one thing a punishment final is for and the only outcome that produces a charged result to check."
            description="Hint under the invented station's extra-control percentage"
          />
        }
        value={values.extraControlPercent ?? OVERLAP_DEFAULTS.extraControlPercent}
        onChange={(extraControlPercent) => onChange({ extraControlPercent })}
      />
    </>
  );
}
