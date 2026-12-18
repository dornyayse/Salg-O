/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** Base URL of steel_app's embedded HTTP server (default http://127.0.0.1:1421). */
  readonly VITE_LOCAL_API_BASE_URL?: string;
  /** Base URL of the steel_online server (default http://127.0.0.1:8080). */
  readonly VITE_ONLINE_API_BASE_URL?: string;
  /** Google Analytics 4 measurement id (`G-…`), loaded only with consent; unset, none. */
  readonly VITE_GA_MEASUREMENT_ID?: string;
  /** A Maps Embed API key (browser key, restricted to that API and our domains) — `RacePageSections`. */
  readonly VITE_GOOGLE_MAPS_EMBED_KEY?: string;
  /** Microsoft Clarity project id, loaded only with consent; unset, none. */
  readonly VITE_CLARITY_PROJECT_ID?: string;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
}

/**
 * The version of this build, from package.json, substituted by Vite at build time.
 *
 * A constant rather than a request: the footer that shows it is on every page, and a
 * venue machine with no network still has to be able to say what it is running.
 */
declare const __APP_VERSION__: string;

/**
 * Which of the three environments this bundle was built for, substituted by Vite.
 *
 * A constant so the bundler can fold it: a feature gated to one environment is not
 * shipped to the other two. See `lib/environment.ts` for what each means and for the one
 * case the build cannot settle on its own.
 */
declare const __STEEL_ENV__: "ONLINE" | "APP" | "APP_HTTP";
