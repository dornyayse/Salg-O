import { PlusIcon, XIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import type { ConfigField } from "@/api/events";

import { cn } from "@/lib/utils";

import { type FormRound, said, type SettingsForm, valueOf } from "./form";
import type { StageLine } from "./StageSentences";

import { DatePicker } from "@/components/DatePicker";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { TimeInput } from "@/formats/common";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

/** A round a new competition is to start with. Its day is counted from the first, so moving the
 * competition moves all of them. */
export interface PlannedRound {
  id: string;
  name: string;
  day: number;
  zero_time: string;
  own: Record<string, string>;
}

const DAY = 86_400_000;

/** `date` moved by `days`; empty while there is no date. */
export function dayOn(date: string, days: number): string {
  const at = Date.parse(`${date}T00:00:00Z`);
  return Number.isNaN(at) ? "" : new Date(at + days * DAY).toISOString().slice(0, 10);
}

const daysBetween = (from: string, to: string) =>
  Math.round((Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / DAY) || 0;

/**
 * One round put on a day. The others stay where they are; while there is no day yet, the one given
 * says when the competition is, and they are as far from it as they were.
 */
export function onDay(rounds: PlannedRound[], first: string, id: string, date: string): { rounds: PlannedRound[]; first: string } {
  const from = first || dayOn(date, -(rounds.find((r) => r.id === id)?.day ?? 0));
  const days = rounds.map((r) => (r.id === id ? daysBetween(from, date) : r.day));
  const earliest = Math.min(...days);
  return { rounds: rounds.map((r, i) => ({ ...r, day: days[i] - earliest })), first: dayOn(from, earliest) };
}

/** What every stage is asked for itself, here, and the steps after it do not ask again. */
export const OF_A_STAGE = new Set(["distance", "time_limit_minutes"]);

/**
 * A competition's rounds: what each is called, its day, its zero time, its distance with the time
 * limit that follows from it, and its kind.
 */
export function RoundsEditor<R extends StageLine & Pick<FormRound, "own">>({ form, rounds, onAnswer, dayOf, onDay, onSet, onAdd, onRemove, disabled = false }: {
  form: SettingsForm;
  rounds: R[];
  /** An answer for one stage, the others keeping theirs. */
  onAnswer: (id: string, key: string, value: string) => void;
  dayOf: (round: R) => string;
  onDay: (id: string, date: string) => void;
  onSet: (id: string, patch: { name?: string; zero_time?: string; own?: Record<string, string> }) => void;
  onAdd: (name: string) => void;
  onRemove: (id: string) => void;
  disabled?: boolean;
}) {
  const intl = useIntl();
  const suggested = intl.formatMessage({ defaultMessage: "Stage {n}", description: "Suggested name of a stage added while creating a competition" }, { n: rounds.length + 1 });
  const distance = form.schema.config.find((f) => f.key === "distance");
  const limit = form.schema.config.find((f) => f.key === "time_limit_minutes");
  const now = (round: R, field: ConfigField) => said(field, round.own[field.key] || valueOf(field, form));
  return (
    <fieldset disabled={disabled} className="@container grid min-w-0 gap-2">
      {rounds.map((round, i) => {
        const label = (what: string) => `${what}: ${round.name || i + 1}`;
        return (
          <div key={round.id} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2 rounded-md border p-2 @5xl:grid-cols-[minmax(0,1fr)_10rem_6rem_9rem_9rem_9rem_auto]">
            <Input
              value={round.name}
              aria-label={label(intl.formatMessage({ defaultMessage: "Name", description: "Label of a preset's name" }))}
              onChange={(e) => onSet(round.id, { name: e.currentTarget.value })}
            />
            <div className="order-3 col-span-2 flex flex-wrap gap-2 @5xl:order-none @5xl:contents">
              <DatePicker
                value={dayOf(round)}
                required
                className="h-9 w-36 min-w-0 @5xl:w-full"
                label={label(intl.formatMessage({ defaultMessage: "Day", description: "Label of a stage's day while creating a competition" }))}
                placeholder={intl.formatMessage({ defaultMessage: "Choose a day", description: "In a date field with no day chosen yet" })}
                onChange={(date) => date && onDay(round.id, date)}
              />
              <TimeInput
                value={round.zero_time}
                className="w-24 @5xl:w-full"
                aria-label={label(intl.formatMessage({ defaultMessage: "Zero time", description: "Label of a stage's zero time while creating a competition" }))}
                onChange={(zero_time) => onSet(round.id, { zero_time })}
              />
              {distance ? (
                <Select disabled={disabled} value={now(round, distance) || "none"} onValueChange={(value) => onAnswer(round.id, distance.key, value)}>
                  <SelectTrigger
                    className={cn("w-40 min-w-0 @5xl:w-full", (now(round, distance) || "none") === "none" && "text-muted-foreground")}
                    aria-label={label(intl.formatMessage({ defaultMessage: "Distance", description: "Label of a stage's distance while creating a competition" }))}
                  >
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {distance.options.map((o) => (
                      <SelectItem key={o.value} value={o.value}>
                        {o.value === "none" ? intl.formatMessage({ defaultMessage: "Distance…", description: "In a stage's distance field, where none is chosen" }) : form.t(o.label)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              ) : null}
              {limit ? (
                <Limit
                  label={label(form.t(limit.label))}
                  usual={said(limit, form.base?.(limit, round.id) ?? "")}
                  value={now(round, limit)}
                  onChange={(value) => onAnswer(round.id, limit.key, value)}
                />
              ) : null}
              <Select disabled={disabled} value={round.own.kind || "normal"} onValueChange={(kind) => onSet(round.id, { own: { ...round.own, kind } })}>
                <SelectTrigger
                  className="w-32 min-w-0 @5xl:w-full"
                  aria-label={label(intl.formatMessage({ defaultMessage: "Kind of stage", description: "Label of what a stage is, while creating a competition" }))}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="normal">
                    <FormattedMessage defaultMessage="Ordinary" description="A stage that is neither a qualification nor a final" />
                  </SelectItem>
                  <SelectItem value="qualification">
                    <FormattedMessage defaultMessage="Qualification" description="A stage that decides who runs which final" />
                  </SelectItem>
                  <SelectItem value="final">
                    <FormattedMessage defaultMessage="Final" description="A stage made from a qualification" />
                  </SelectItem>
                  <SelectItem value="knockout">
                    <FormattedMessage defaultMessage="Knock-out round" description="A stage run in heats of six, made from the round before it" />
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              disabled={rounds.length === 1}
              aria-label={label(intl.formatMessage({ defaultMessage: "Remove this stage", description: "Removes a stage while creating a competition" }))}
              onClick={() => onRemove(round.id)}
            >
              <XIcon aria-hidden />
            </Button>
          </div>
        );
      })}
      <Button type="button" variant="outline" size="sm" className="justify-self-start" onClick={() => onAdd(suggested)}>
        <PlusIcon aria-hidden />
        <FormattedMessage defaultMessage="Add a stage" description="Adds a stage while creating a competition" />
      </Button>
    </fieldset>
  );
}

/**
 * A stage's time limit in minutes. What it would be unless somebody said otherwise, by the rules for
 * its distance, stands in the empty field; emptied, it is that again.
 */
function Limit({ label, usual, value, onChange }: { label: string; usual: string; value: string; onChange: (value: string) => void }) {
  const intl = useIntl();
  const own = value !== usual;
  return (
    <span className="relative w-28 @5xl:w-full">
      <Input
        type="number"
        min={0}
        inputMode="numeric"
        aria-label={label}
        title={label}
        className={cn("h-9 pr-11", own && "border-amber-400 bg-amber-50 font-medium dark:border-amber-600 dark:bg-amber-950/40")}
        value={own ? value || "0" : ""}
        placeholder={usual || intl.formatMessage({ defaultMessage: "no limit", description: "In a stage's empty time limit field, where no rule has one" })}
        onChange={(e) => onChange(e.currentTarget.value || usual)}
      />
      <span className="pointer-events-none absolute inset-y-0 right-3 flex items-center text-xs text-muted-foreground" aria-hidden>
        <FormattedMessage defaultMessage="min" description="Short for minutes, in a time limit field" />
      </span>
    </span>
  );
}
