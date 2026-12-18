import { useState } from "react";
import { defineMessage, FormattedMessage, type MessageDescriptor, useIntl } from "react-intl";

import { EMPTY_PRESET, type Preset, presetAbout, presetName } from "@/api/presets";
import type { EventSchemaOption } from "@/api/events";
import { OptionCards } from "@/components/OptionCards";
import { optionIcon } from "@/components/optionIcons";
import { BOOKS, fitsLevel, formKnown, LEVELS, templateAnswers } from "@/lib/rulebooks";

const SERIES: Record<string, MessageDescriptor> = {
  eoc: defineMessage({ defaultMessage: "European Championships (EOC)", description: "Choice of championships, over their templates" }),
  eyoc: defineMessage({ defaultMessage: "Youth (EYOC)", description: "Choice of championships, over their templates: the European youth ones" }),
  woc: defineMessage({ defaultMessage: "World Championships (WOC)", description: "Choice of championships, over their templates" }),
  wmoc: defineMessage({ defaultMessage: "World Masters (WMOC)", description: "Choice of championships, over their templates" }),
  jwoc: defineMessage({ defaultMessage: "Junior (JWOC)", description: "Choice of championships, over their templates: the junior world ones" }),
};
const OTHERS = "";

/** The presets an event can have, as cards to pick one of. */
export function PresetCards({
  presets: all,
  schema,
  level = "",
  value,
  onChange,
  disabled = false,
  labelledBy,
}: {
  presets: Preset[];
  /** The schema they are of, which says what their answers mean to the rulebooks. */
  schema: EventSchemaOption;
  /** The level of race asked for: only what can be run at it is offered, beside the one chosen. */
  level?: string;
  value: string;
  onChange: (id: string) => void;
  disabled?: boolean;
  /** The id of the label naming the group. */
  labelledBy?: string;
}) {
  const intl = useIntl();
  // Whose result the race is, which is the first thing to know of one: with teams among them, the
  // templates come in two groups.
  const isTeams = (preset: Preset) => ["sum", "collect", "relay"].includes(String(preset.config?.use_teams));
  const fitting = all.filter((p) => p.id === value || fitsLevel(schema, p, level));
  const left = all.length - fitting.length;
  // **Which championships**, where the level has several: their races are shown one's at a time.
  const there = new Set(fitting.map((p) => p.series).filter((s): s is string => Boolean(s)));
  const series = [...Object.keys(SERIES).filter((one) => there.has(one)), ...[...there].filter((one) => !SERIES[one])];
  const [looked, setLooked] = useState<string | null>(null);
  const chosen = all.find((p) => p.id === value);
  const others = fitting.some((p) => !p.series && p.id !== EMPTY_PRESET);
  const held = [...series, ...(others ? [OTHERS] : [])];
  const at = looked !== null && held.includes(looked) ? looked : (chosen ? (chosen.series ?? OTHERS) : (series[0] ?? OTHERS));
  const presets = series.length > 0 ? fitting.filter((p) => (p.series ?? OTHERS) === at || p.id === value) : fitting;
  const unknownTo = (preset: Preset) => {
    const answers = templateAnswers(schema, preset);
    const book = LEVELS[level]?.book;
    if (!book || formKnown({ ...answers, values: { ...answers.values, level } })) return null;
    return (
      <span className="mt-1 block text-amber-700 dark:text-amber-300">
        <FormattedMessage
          defaultMessage="Salg-O knows no {book} rules for it"
          description="On a template's card: the rulebook of the chosen level of race says nothing of this kind of race"
          values={{ book: BOOKS[book].label }}
        />
      </span>
    );
  };
  const ours = presets.filter((p) => p.org);
  const theirs = presets.filter((p) => !p.org);
  const groups = ours.length > 0 || presets.some(isTeams)
    ? [
        { key: "org", label: <FormattedMessage defaultMessage="Your organisations' templates" description="Heading over the templates made by the user's own organisations" />, of: ours },
        { key: "own", label: <FormattedMessage defaultMessage="Individual" description="Heading over the templates of individual races" />, of: theirs.filter((p) => !isTeams(p)) },
        { key: "team", label: <FormattedMessage defaultMessage="Team" description="Heading over the templates of team races and relays" />, of: theirs.filter(isTeams) },
      ].filter((group) => group.of.length > 0)
    : [{ key: "own", label: null, of: presets }];
  return (
    <div className="grid gap-3">
      {held.length > 1 && series.length > 0 ? (
        <div className="flex flex-wrap gap-2" role="group" aria-labelledby={labelledBy}>
          {held.map((one) => (
            <button
              key={one}
              type="button"
              disabled={disabled}
              aria-pressed={one === at}
              onClick={() => setLooked(one)}
              className="min-h-9 cursor-pointer rounded-full border px-3 text-sm font-medium hover:border-primary/60 aria-pressed:border-primary aria-pressed:bg-primary aria-pressed:text-primary-foreground disabled:cursor-not-allowed"
            >
              {one === OTHERS ? (
                level === "world" ? (
                  <FormattedMessage defaultMessage="World Cup and others" description="Choice of championships, over their templates: none of those named" />
                ) : (
                  <FormattedMessage defaultMessage="Others" description="Choice of championships, over their templates: none of those named" />
                )
              ) : SERIES[one] ? (
                intl.formatMessage(SERIES[one])
              ) : (
                one.toUpperCase()
              )}
            </button>
          ))}
        </div>
      ) : null}
      {groups.map((group) => (
        <div key={group.key} className="grid gap-2">
          {group.label ? (
            <p id={`preset-group-${group.key}`} className="text-xs font-medium text-muted-foreground">
              {group.label}
            </p>
          ) : null}
          <OptionCards
            idPrefix="preset-card"
            labelledBy={group.label ? `preset-group-${group.key}` : labelledBy}
            disabled={disabled}
            value={value}
            onChange={onChange}
            options={group.of.map((preset) => ({
              value: preset.id,
              title: presetName(intl, preset),
              icon: optionIcon("preset", preset.id),
              description:
                preset.id === EMPTY_PRESET ? (
                  <FormattedMessage
                    defaultMessage="No preset: the format's own defaults."
                    description="Description of the empty preset's card"
                  />
                ) : (
                  <>
                    {presetAbout(intl, preset)}
                    {unknownTo(preset)}
                  </>
                ),
            }))}
          />
        </div>
      ))}
      {left > 0 ? (
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="There are other templates at the other levels of race."
            description="Under the template cards: some are not offered at the level of race chosen"
          />
        </p>
      ) : null}
    </div>
  );
}
