import { useIntl } from "react-intl";
import { useMemo } from "react";

import multidayHu from "./multiday/lang/hu.json";

/**
 * A format's message catalogue: source text → translation.
 *
 * Keyed by the **English string itself**, gettext-style, rather than by an opaque id.
 * That is deliberate and different from the application's own catalogues, which use
 * generated content hashes: these strings are also the ones the *server* declares — a
 * column label, a readiness warning, a stage name — and those arrive as text rather than
 * as a message id, so there is nothing else to key them by. A missing key is not an error;
 * it is the original text, which is already correct in its own language.
 *
 * Bundled rather than fetched. It used to be served from the plugin registry because a
 * bundle could be installed without a release; a format ships with the binary now, so its
 * catalogue ships with the app and a language is either in this build or it is not.
 */
export type FormatCatalog = Record<string, string>;

const CATALOGUES: Record<string, Record<string, FormatCatalog>> = {
  multiday: { hu: multidayHu as FormatCatalog },
};

/**
 * Builds the `t` a format's screens use.
 *
 * `{name}`-style placeholders are substituted after lookup, so a translation can move
 * them: Hungarian puts the class name before the verb where English puts it after, and a
 * translator must be able to write that. Nothing else is interpreted — no plurals, no rich
 * text — because a format catalogue is a flat file an organiser can read, and the one
 * thing worse than an untranslated string is a catalogue nobody dares touch.
 */
export function makeTranslator(catalog: FormatCatalog) {
  return function t(message: string, values?: Record<string, unknown>): string {
    const text = catalog[message] ?? message;
    if (!values) return text;
    return text.replace(/\{(\w+)\}/g, (whole, key: string) =>
      key in values ? String(values[key]) : whole,
    );
  };
}

/** The translator for one format, in the reader's language. */
export function useFormatTranslator(formatId: string) {
  const { locale } = useIntl();
  return useMemo(() => {
    const byLocale = CATALOGUES[formatId] ?? {};
    // `hu-HU` finds the `hu` catalogue: a catalogue is per language, and a region nobody
    // ships a separate translation for should not fall all the way back to English.
    const catalog = byLocale[locale] ?? byLocale[locale.split("-")[0] ?? ""] ?? {};
    return makeTranslator(catalog);
  }, [formatId, locale]);
}

/** The catalogue itself, for the places that translate several formats' strings at once. */
export function formatCatalog(formatId: string, locale: string): FormatCatalog {
  const byLocale = CATALOGUES[formatId] ?? {};
  return byLocale[locale] ?? byLocale[locale.split("-")[0] ?? ""] ?? {};
}

/**
 * A translator for strings that came *out* of a format, keyed by format id.
 *
 * The application renders format-authored text in a few places it owns — the readiness
 * warnings on the event overview, the stage names in the rail, the format list in the
 * creation dialog — and each of those strings belongs to a different format's catalogue. So
 * this hands back `t(formatId, message)`, which picks the right one.
 *
 * It used to fetch them, because a bundle could be installed without a release. They are
 * bundled now, so this is a lookup and the argument that named which formats to load is gone.
 */
export function useFormatTranslators() {
  const { locale } = useIntl();
  return useMemo(
    () =>
      function t(formatId: string, message: string, values?: Record<string, unknown>): string {
        return makeTranslator(formatCatalog(formatId, locale))(message, values);
      },
    [locale],
  );
}
