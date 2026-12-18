import { PlusIcon } from "lucide-react";
import type { ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { DatePicker } from "@/components/DatePicker";
import { TimePicker } from "@/components/TimePicker";
import { cn } from "@/lib/utils";

import { Button } from "@/components/ui/button";

import { MISSING, READ, SAID, UNSAVED } from "./SettingSentences";

/** A stage as its sentence needs it. */
export interface StageLine {
  id: string;
  name: string;
  zero_time: string;
}

/**
 * **The stages of a competition, a line each**: the day, the zero time and the distance are words
 * pressed where they stand, like every answer below them (`SettingSentences`).
 */
export function StageSentences<R extends StageLine>({ rounds, dayOf, onDay, onTime, distances, distanceOf, onDistance, distanceNeeded, ruled, onEdit, onAdd, unsaved, disabled = false, more, after }: {
  rounds: R[];
  /** The day a stage is on; empty, not given. */
  dayOf: (round: R) => string;
  onDay: (id: string, date: string) => void;
  onTime: (id: string, time: string) => void;
  distances: { value: string; label: string }[];
  distanceOf: (round: R) => string;
  onDistance: (id: string, distance: string) => void;
  /** Whether the rules of this kind of race depend on it, so that none given is something missing. */
  distanceNeeded: boolean;
  /** Run by a rulebook: a distance its rules do not ask for, and nobody gave, is not mentioned. */
  ruled: boolean;
  /** Opens their editor: names, kinds, one more, one fewer. */
  onEdit: () => void;
  /** One more, by the name suggested. */
  onAdd?: (name: string) => void;
  unsaved?: (round: R, key: "date" | "zero_time" | "distance") => boolean;
  /** Not this reader's to change. */
  disabled?: boolean;
  /** What else a stage says of itself, in its sentence. */
  more?: (round: R) => ReactNode;
  /** What can be done with a stage, after its sentence. */
  after?: (round: R) => ReactNode;
}) {
  const intl = useIntl();
  const noDistance = intl.formatMessage({ defaultMessage: "choose a distance", description: "In the sentence about a stage, where its distance is not given" });
  return (
    <div className="grid gap-1 text-base leading-8">
      <p>
        <button type="button" disabled={disabled} className={disabled ? READ : cn(SAID, "cursor-pointer")} onClick={onEdit}>
          <FormattedMessage
            defaultMessage="{count, plural, one {One stage} other {# stages}}"
            description="How many stages the new competition starts with; opens their editor"
            values={{ count: rounds.length }}
          />
        </button>
        {":"}
      </p>
      <ul className="grid gap-1">
        {rounds.map((round, i) => {
          const label = (what: string) => `${what}: ${round.name || i + 1}`;
          const day = dayOf(round);
          const distance = distanceOf(round);
          const none = distance === "" || distance === "none";
          return (
            <li key={round.id} className="flex items-start gap-1">
              <div className="min-w-0">
                {round.name || i + 1}
                {": "}
                {disabled ? <b className={READ}>{day ? intl.formatDate(`${day}T00:00:00`, { dateStyle: "medium" }) : "—"}</b> : <DatePicker
                  asText
                  required
                  value={day}
                  className={cn(SAID, "cursor-pointer", unsaved?.(round, "date") && UNSAVED, !day && MISSING)}
                  label={label(intl.formatMessage({ defaultMessage: "Day", description: "Label of a stage's day while creating a competition" }))}
                  placeholder={intl.formatMessage({ defaultMessage: "choose a day", description: "In the sentence about a stage, where its day is not given" })}
                  onChange={(date) => date && onDay(round.id, date)}
                />}
                {", "}
                {disabled ? <b className={cn(READ, "tabular-nums")}>{round.zero_time || "—"}</b> : <TimePicker
                  value={round.zero_time}
                  className={cn(SAID, "cursor-pointer tabular-nums", unsaved?.(round, "zero_time") && UNSAVED, !round.zero_time && MISSING)}
                  label={label(intl.formatMessage({ defaultMessage: "Zero time", description: "Label of a stage's zero time while creating a competition" }))}
                  placeholder={intl.formatMessage({ defaultMessage: "choose a time", description: "In the sentence about a stage, where its zero time is not given" })}
                  onChange={(time) => onTime(round.id, time)}
                />}
                {distances.length > 0 && !(none && (disabled || (ruled && !distanceNeeded))) ? (
                  <>
                    {", "}
                    <span className={cn(disabled ? READ : SAID, unsaved?.(round, "distance") && UNSAVED, none && distanceNeeded && MISSING)}>
                      <span aria-hidden>{none ? noDistance : distances.find((d) => d.value === distance)?.label}</span>
                      <select
                        aria-label={label(intl.formatMessage({ defaultMessage: "Distance", description: "Label of a stage's distance while creating a competition" }))}
                        className="absolute inset-0 size-full cursor-pointer opacity-0"
                        disabled={disabled}
                        value={none ? "none" : distance}
                        onChange={(e) => onDistance(round.id, e.currentTarget.value)}
                      >
                        {distances.map((d) => (
                          <option key={d.value} value={d.value}>
                            {d.label}
                          </option>
                        ))}
                      </select>
                    </span>
                  </>
                ) : null}
                {more?.(round)}
                {"."}
              </div>
              {after?.(round)}
            </li>
          );
        })}
      </ul>
      {onAdd ? (
        <Button
          type="button"
          variant="ghost"
          size="sm"
          className="-ml-2 justify-self-start"
          onClick={() => onAdd(intl.formatMessage({ defaultMessage: "Stage {n}", description: "Suggested name of a stage added while creating a competition" }, { n: rounds.length + 1 }))}
        >
          <PlusIcon aria-hidden />
          <FormattedMessage defaultMessage="Add a stage" description="Adds a stage while creating a competition" />
        </Button>
      ) : null}
    </div>
  );
}
