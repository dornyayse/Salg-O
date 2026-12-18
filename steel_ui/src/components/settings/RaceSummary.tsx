import { Settings2Icon } from "lucide-react";
import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";

import { EMPTY_PRESET, type Preset } from "@/api/presets";
import { RulebookLine } from "@/components/RulebookLine";
import { Button } from "@/components/ui/button";
import { leftOpen, LEVELS, limitMissing, needsDistance, quietIn, raceForm } from "@/lib/rulebooks";

import type { FormRound, SettingsForm } from "./form";
import { SettingSentences } from "./SettingSentences";
import { OF_A_STAGE } from "./RoundsEditor";
import { type StageLine, StageSentences } from "./StageSentences";

/**
 * **A race in sentences**: its stages, what is left to decide or was changed, and the rulebook it
 * is run by. The same text on the page making a race and on its settings, so the two cannot say
 * different things of one race; whoever wants more opens the settings under it.
 */
export function RaceSummary<R extends StageLine & FormRound>({ form, rounds, preset, dayOf, onDay, onTime, onDistance, onMore, onAdd, unsaved, customising, more, after, children }: {
  form: SettingsForm;
  rounds: R[];
  preset: Preset | undefined;
  dayOf: (round: R) => string;
  onDay: (id: string, date: string) => void;
  onTime: (id: string, time: string) => void;
  onDistance: (id: string, distance: string) => void;
  /** Opens the settings at a step. */
  onMore: (step: string) => void;
  /** One more stage, by the name suggested. */
  onAdd?: (name: string) => void;
  /** Whether what a stage's line says differs from what is saved. */
  unsaved?: (round: R, key: "date" | "zero_time" | "distance") => boolean;
  customising: boolean;
  more?: (round: R) => ReactNode;
  after?: (round: R) => ReactNode;
  /** Said between the stages and the rest. */
  children?: ReactNode;
}) {
  const kind = raceForm(form);
  const book = LEVELS[form.values.level]?.book;
  // With no template nothing is settled for anybody: everything is said.
  const empty = preset?.id === EMPTY_PRESET;
  const open = empty ? undefined : leftOpen(form, Boolean(preset?.championship));
  const distance = form.schema.config.find((f) => f.key === "distance");
  const steps = form.schema.steps ?? [];
  const first = rounds.map(dayOf).filter(Boolean).sort()[0];
  return (
    <>
      <StageSentences
        rounds={rounds}
        dayOf={dayOf}
        onDay={onDay}
        onTime={onTime}
        distances={(distance?.options ?? []).map((o) => ({ value: o.value, label: form.t(o.label) }))}
        distanceOf={(round) => round.own.distance || form.values.distance || ""}
        onDistance={onDistance}
        distanceNeeded={Boolean(kind && book && needsDistance(form, kind, [book]))}
        ruled={Boolean(open)}
        disabled={form.disabled}
        onEdit={() => onMore("stages")}
        onAdd={onAdd}
        unsaved={unsaved}
        more={more}
        after={after}
      />
      {children}
      <SettingSentences
        form={form}
        open={open}
        quiet={quietIn(preset)}
        missing={limitMissing(form) ? "time_limit_minutes" : undefined}
        onMore={(field) => onMore(OF_A_STAGE.has(field.key) ? "stages" : field.step || steps.at(-1)?.id || "")}
      />
      <RulebookLine form={form} day={first} />
      {open ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Every other setting is as the rules and the template have it. One you change is listed here."
            description="Creating a race run by a federation's rules: the summary names only what is left to decide and what was changed"
          />
        </p>
      ) : null}
      {customising || form.disabled ? null : (
        <Button type="button" variant="outline" size="sm" className="justify-self-start" onClick={() => onMore(steps[0]?.id ?? "")}>
          <Settings2Icon aria-hidden />
          <FormattedMessage defaultMessage="Customise" description="Opens the settings of the competition being created, step by step" />
        </Button>
      )}
    </>
  );
}
