/**
 * Google Analytics 4 and Microsoft Clarity, both gated on consent — ported from mikrosprint.hu,
 * which runs the same two the same way.
 *
 * Nothing here runs until the visitor opts in. No script tag, no cookie, no network
 * request — which is what makes the banner an actual choice rather than a notice.
 *
 * IDs come from build-time env vars. When either is unset that tool is skipped entirely,
 * so the site works unconfigured and local development never reports traffic:
 *
 *   VITE_GA_MEASUREMENT_ID=G-XXXXXXXXXX
 *   VITE_CLARITY_PROJECT_ID=xxxxxxxxxx
 */

const GA_ID = import.meta.env.VITE_GA_MEASUREMENT_ID;
const CLARITY_ID = import.meta.env.VITE_CLARITY_PROJECT_ID;

type GtagArgs = [command: string, ...rest: unknown[]];

declare global {
  interface Window {
    dataLayer?: unknown[];
    gtag?: (...args: GtagArgs) => void;
    clarity?: ((...args: unknown[]) => void) & { q?: unknown[] };
  }
}

let gaScriptLoaded = false;
let clarityScriptLoaded = false;

function loadScript(src: string, id: string): void {
  if (document.getElementById(id)) return;

  const script = document.createElement("script");
  script.id = id;
  script.async = true;
  script.src = src;
  document.head.append(script);
}

/**
 * Must push the `arguments` object, not a real array.
 *
 * gtag.js inspects each dataLayer entry and only processes ones shaped like `arguments`;
 * a plain Array is silently ignored. The obvious modern spelling —
 * `(...args) => dataLayer.push(args)` — therefore breaks GA completely: the script loads,
 * the network tab looks healthy, and not a single measurement hit is ever sent.
 *
 * Hence a classic function with no declared parameters, which is what Google's own
 * snippet does. Do not "modernise" this.
 */
function gtagStub() {
  // oxlint-disable-next-line prefer-rest-params
  window.dataLayer?.push(arguments);
}

function ensureGtagStub(): void {
  if (window.gtag) return;

  window.dataLayer = window.dataLayer ?? [];
  window.gtag = gtagStub as unknown as NonNullable<Window["gtag"]>;
}

/**
 * Google Consent Mode v2 defaults, denied across the board.
 *
 * Called before any Google tag exists, so the denial is queued and applies from the very
 * first hit rather than being retro-fitted after cookies have already been written.
 */
export function initialiseConsentMode(): void {
  if (!GA_ID) return;

  ensureGtagStub();

  window.gtag?.("consent", "default", {
    ad_storage: "denied",
    ad_user_data: "denied",
    ad_personalization: "denied",
    analytics_storage: "denied",
    functionality_storage: "granted",
    security_storage: "granted",
    wait_for_update: 500,
  });
}

function enableGoogleAnalytics(): void {
  if (!GA_ID) return;

  ensureGtagStub();
  window.gtag?.("consent", "update", { analytics_storage: "granted" });

  if (gaScriptLoaded) return;
  gaScriptLoaded = true;

  loadScript(`https://www.googletagmanager.com/gtag/js?id=${GA_ID}`, "ga-script");

  window.gtag?.("js", new Date());
  window.gtag?.("config", GA_ID, {
    // The visitor opted in to measurement, not to advertising.
    allow_google_signals: false,
    allow_ad_personalization_signals: false,
  });
}

function enableClarity(): void {
  if (!CLARITY_ID) return;

  if (!window.clarity) {
    // Clarity's own snippet installs a queueing stub so calls made before the script
    // lands are replayed. Same shape here, minus the minified indirection.
    const queue: unknown[] = [];
    const stub = ((...args: unknown[]) => {
      queue.push(args);
    }) as NonNullable<Window["clarity"]>;
    stub.q = queue;
    window.clarity = stub;
  }

  if (!clarityScriptLoaded) {
    clarityScriptLoaded = true;
    loadScript(`https://www.clarity.ms/tag/${CLARITY_ID}`, "clarity-script");
  }

  window.clarity?.("consent", true);
}

/**
 * Best-effort removal of analytics cookies after a withdrawal.
 *
 * Cookies set on the parent domain need the same domain to clear, so both the exact host
 * and the dot-prefixed registrable domain are attempted. Anything HttpOnly is out of
 * reach from script — Consent Mode stopping further collection is what actually matters.
 */
function clearAnalyticsCookies(): void {
  const host = window.location.hostname;
  const parent = host.split(".").slice(-2).join(".");
  const domains = [host, `.${host}`, parent, `.${parent}`];

  for (const cookie of document.cookie.split(";")) {
    const name = cookie.split("=")[0]?.trim();
    if (!name) continue;
    if (!/^(_ga|_gid|_gat|_clck|_clsk|CLID|MUID)/.test(name)) continue;

    for (const domain of domains) {
      document.cookie = `${name}=; Max-Age=0; path=/; domain=${domain}`;
    }
    document.cookie = `${name}=; Max-Age=0; path=/`;
  }
}

/** Whether analytics may run now — mirrored from the stored consent. */
let analyticsGranted = false;

/** Whether analytics was granted, for code that sends something of its own. */
export function analyticsAllowed(): boolean {
  return analyticsGranted;
}

export function applyAnalyticsConsent(granted: boolean): void {
  analyticsGranted = granted;

  if (granted) {
    enableGoogleAnalytics();
    enableClarity();
    return;
  }

  // Withdrawal. Consent Mode stops GA collecting; Clarity has its own switch. Scripts
  // already in the page stay put — removing a tag does not unload it, and both respect
  // the denial.
  window.gtag?.("consent", "update", { analytics_storage: "denied" });
  window.clarity?.("consent", false);
  clearAnalyticsCookies();
}

/** True when at least one analytics tool is configured, so the UI can stay honest. */
export const ANALYTICS_CONFIGURED = Boolean(GA_ID || CLARITY_ID);
