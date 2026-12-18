import { useHydrated } from "@/lib/useHydrated";
import { useEffect, useState } from "react";
import type { MessageFormatElement } from "react-intl";

// Compiled (AST) message catalogs, keyed by the same generated ids the
// `@formatjs/unplugin` Vite transform stamps onto every message. Regenerate with
// `npm run i18n` after adding or changing messages. Add a locale by compiling another
// `lang/<locale>.json` into `src/compiled-lang/<locale>.json` and registering it here.

/**
 * The language somebody gets when they have not chosen one.
 *
 * Hungarian, because this is a Hungarian club's software and nearly everybody opening it —
 * organisers at a desk, helpers at a finish, families looking for a result — reads
 * Hungarian. Anybody else changes it once in the footer and that choice is remembered; see
 * [`preferredLocale`], which is the only thing this competes with.
 */
export const DEFAULT_LOCALE = "hu";

/**
 * The language the `defaultMessage` in every component is written in.
 *
 * **Not the same as [`DEFAULT_LOCALE`], and the two must not be merged.** This one is a
 * fact about the source code — every `defaultMessage` in the tree is English — and it is
 * what `IntlProvider` needs as its `defaultLocale` so a message with no translation yet
 * falls back to something readable instead of to its generated id. Setting it to Hungarian
 * because Hungarian is what we now show would be telling react-intl that the English
 * strings in the source are Hungarian.
 */
export const SOURCE_LOCALE = "en";

/**
 * The languages on offer, each named in itself.
 *
 * "Magyar" rather than "Hungarian" on purpose: the person who needs this control is by
 * definition not reading the current language comfortably, so the option they want has
 * to be recognisable without understanding the one they are looking at.
 */
export const LOCALES = [
  { code: "en", label: "English" },
  { code: "hu", label: "Magyar" },
] as const;

export type Locale = (typeof LOCALES)[number]["code"];

type Catalog = Record<string, MessageFormatElement[]>;

/**
 * Each language's catalogue is its own chunk, fetched when that language is first shown —
 * about a hundred kilobytes each, and a visitor reads one. The default is awaited by the root
 * route's loader, so the first render (and the prerendered shell) has it; another is fetched
 * when chosen, the page staying in the default for the moment that takes.
 */
const LOADERS: Record<string, () => Promise<{ default: unknown }>> = {
  en: () => import("./compiled-lang/en.json"),
  hu: () => import("./compiled-lang/hu.json"),
};

const held = new Map<string, Catalog>();
const loading = new Map<string, Promise<Catalog>>();

/** Fetches a language's catalogue, once. */
export function loadCatalog(locale: string): Promise<Catalog> {
  const code = LOADERS[locale] ? locale : DEFAULT_LOCALE;
  let promise = loading.get(code);
  if (!promise) {
    promise = LOADERS[code]().then((m) => {
      const catalog = m.default as Catalog;
      held.set(code, catalog);
      return catalog;
    });
    loading.set(code, promise);
  }
  return promise;
}

/** A language's catalogue if it has arrived, else the default's (which the root loader awaited). */
export function messagesForLocale(locale: string): Catalog {
  return held.get(locale) ?? held.get(DEFAULT_LOCALE) ?? {};
}

/** The catalogue for `locale`, re-rendering when it arrives. */
export function useCatalog(locale: string): Catalog {
  const [, arrived] = useState(0);
  useEffect(() => {
    if (held.has(locale)) return;
    let live = true;
    void loadCatalog(locale).then(() => live && arrived((n) => n + 1));
    return () => {
      live = false;
    };
  }, [locale]);
  return messagesForLocale(locale);
}

/** Where a chosen language is remembered between visits. */
export const LOCALE_STORAGE_KEY = "steel-locale";

function isLocale(value: string | null | undefined): value is Locale {
  return LOCALES.some((l) => l.code === value);
}

/**
 * The language this visitor gets: what they chose last, else Hungarian.
 *
 * **The browser is deliberately not asked.** It used to be, between the stored choice and
 * the default, and that is the reason "default to Hungarian" would not have worked on its
 * own: an organiser whose Chrome is set to English is not asking for an English results
 * desk, they are running a machine somebody else set up. Reading the browser turned a
 * setting nobody chose into a language everybody had to correct.
 *
 * What it costs is a visitor from elsewhere landing on a public results page in Hungarian.
 * That is a language switcher away, and the switcher names each language *in itself*
 * (`LOCALES`) precisely so somebody who cannot read the current one can still find theirs.
 */
export function preferredLocale(): Locale {
  if (typeof window === "undefined") return DEFAULT_LOCALE;

  const stored = window.localStorage?.getItem(LOCALE_STORAGE_KEY);
  return isLocale(stored) ? stored : DEFAULT_LOCALE;
}

/**
 * The active language, and a setter that remembers the choice.
 *
 * Deliberately starts at the default and moves to the preference in an effect rather
 * than reading storage during the first render. Unlike the theme, a language cannot be
 * applied by a pre-paint script — the strings are rendered by React — so reading it
 * during the first client render would produce markup the server never emitted and
 * break hydration. The cost is one frame of the default language on load; now that the
 * default is Hungarian, that frame is right for almost everybody instead of wrong.
 */
export function useLocale(): [Locale, (next: Locale) => void] {
  // The default until the page is live, then the stored or browser choice; one picked here
  // wins from then on.
  const hydrated = useHydrated();
  const [chosen, setLocale] = useState<Locale | null>(null);
  const locale = chosen ?? (hydrated ? preferredLocale() : DEFAULT_LOCALE);

  const choose = (next: Locale) => {
    setLocale(next);
    try {
      window.localStorage?.setItem(LOCALE_STORAGE_KEY, next);
    } catch {
      // Private browsing, or storage turned off. The choice still applies to this
      // session; only remembering it fails, which is not worth an error to the user.
    }
  };

  return [locale, choose];
}
