import { Link } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import type { SettingsForm } from "@/components/settings/form";
import { BOOKS, departures, distanceMissing, editionOf, formKnown, FORMS, LEVELS, raceForm } from "@/lib/rulebooks";

/**
 * **The rulebook the race is run by**, which its level says, under the sentences: what in the
 * settings is not as it has it, and a newer edition where there is one. Nothing of a race run by
 * the organiser's own rules.
 */
export function RulebookLine({ form, day }: { form: SettingsForm; day?: string }) {
  const settings = { ...form, day };
  const intl = useIntl();
  const book = LEVELS[form.values.level]?.book;
  if (!book) return null;
  const race = raceForm(settings);
  const edition = editionOf(settings, book);
  const name = `${BOOKS[book].label} ${edition.year}`;
  if (!race || !formKnown(settings)) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="Salg-O knows no {book} rules for this kind of race: what they ask is yours to keep."
          description="Competition settings: the rulebook of the race's level says nothing Salg-O follows of its form, a mikrosprint say"
          values={{ book: BOOKS[book].label }}
        />
      </p>
    );
  }
  const key = form.schema.rule_sets?.key ?? "";
  const rules = form.values[key];
  const differing = new Set(departures(settings, race, book));
  const labels = form.schema.config.filter((f) => differing.has(f.key)).map((f) => form.t(f.label));
  // The set it follows, in each edition there is of it.
  const which = (Object.keys(edition.sets) as (keyof typeof edition.sets)[]).find((of) => edition.sets[of] === rules);
  const editions = which ? BOOKS[book].editions.filter((e) => e.sets[which]) : [];
  return (
    <div className="grid gap-2 text-sm text-muted-foreground">
      <p className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <span>
          <FormattedMessage
            defaultMessage="{form}, by the rules of {book}."
            description="Competition settings: the kind of race and the rulebook it is run by"
            values={{ form: intl.formatMessage(FORMS.find((f) => f.id === race)!.name), book: name }}
          />
        </span>
        <Link to="/rules" hash={race} target="_blank" className="underline underline-offset-4 hover:text-foreground">
          <FormattedMessage defaultMessage="What the rules ask" description="Link from a competition's settings to the rules page, at its kind of race" />
        </Link>
      </p>
      {editions.length > 1 ? (
        <div className="flex flex-wrap items-center gap-2">
          <span id="rulebook-edition">
            <FormattedMessage defaultMessage="Edition" description="Label of the choice between two years' editions of a rulebook" />
          </span>
          <div className="inline-flex rounded-md border p-0.5" role="group" aria-labelledby="rulebook-edition">
            {editions.map((e) => (
              <button
                key={e.year}
                type="button"
                disabled={form.disabled}
                aria-pressed={e === edition}
                onClick={() => form.set(key, e.sets[which!]!)}
                className="min-h-7 cursor-pointer rounded px-2.5 font-medium text-foreground tabular-nums aria-pressed:bg-primary aria-pressed:text-primary-foreground disabled:cursor-not-allowed"
              >
                {e.year}
              </button>
            ))}
          </div>
        </div>
      ) : null}
      {labels.length > 0 ? (
        <p>
          <FormattedMessage
            defaultMessage="Differs from {books}: {settings}."
            description="Competition settings: the settings that are not as the rulebooks named have them"
            values={{ books: name, settings: labels.join(", ") }}
          />
        </p>
      ) : null}
      {distanceMissing(settings, race, [book]) ? (
        <p className="font-medium text-amber-700 dark:text-amber-300">
          {book === "mtfsz" ? (
            <FormattedMessage
              defaultMessage="The distance is missing: the start intervals and the time limit come from it."
              description="Competition settings: what the Hungarian rules make of the race's distance, which is not chosen"
            />
          ) : (
            <FormattedMessage
              defaultMessage="The distance is missing: without it, start intervals are not checked."
              description="Competition settings: the rules' shortest start intervals depend on the race's distance, which is not chosen"
            />
          )}
        </p>
      ) : null}
    </div>
  );
}
