import { ReportProblemButton } from "@/components/ReportProblemButton";
import { builtFor, can, environment } from "@/lib/environment";
import * as React from "react";

import type { QueryClient } from "@tanstack/react-query";
import { QueryClientProvider } from "@tanstack/react-query";
import {
  HeadContent,
  Link,
  Outlet,
  Scripts,
  createRootRouteWithContext,
  useMatches,
  useRouter,
  useRouterState,
  type LinkProps,
} from "@tanstack/react-router";
import type { User } from "firebase/auth";
import { SnackbarProvider } from "notistack";

import { FormattedMessage, IntlProvider, useIntl } from "react-intl";

import { useMe } from "@/api/me";
import { AUTH_HINT_SCRIPT } from "@/auth/hint";
import { useCloudTokenHandoff } from "@/auth/cloudToken";
import { useForgetAnswersOnIdentityChange } from "@/auth/onIdentityChange";
import { holdVenueSession, useVenueSession, venueHandle } from "@/api/venue";
import { ConfirmProvider, useConfirm } from "@/components/Confirm";
import { useAlreadyRunningNotice } from "@/lib/alreadyRunning";
import { useNativeWindowTitle } from "@/lib/windowTitle";
import { EventBar } from "@/components/EventBar";
import { PullToRefresh } from "@/components/PullToRefresh";
import { useSignedIn } from "@/auth/signedIn";
import { Building2Icon, CalendarDaysIcon, ChevronLeftIcon, HouseIcon, LogInIcon, MenuIcon, SettingsIcon, ShieldIcon } from "lucide-react";
import { SectionNav } from "@/components/SectionShell";
import { Drawer, DrawerContent, DrawerDescription, DrawerHeader, DrawerTitle } from "@/components/ui/drawer";
import { setSectionDrawerOpener, useCurrentSection } from "@/lib/sectionNav";

import { AccountMenu } from "@/components/AccountMenu";
import { CloudKindBadge } from "@/components/CloudKindBadge";
import { ConnectionPill } from "@/components/ConnectionPill";
import { rememberOpened } from "@/lib/recentEvents";
import { useCloudKind } from "@/api/cloudChoice";
import { Logo } from "@/components/Logo";
import { Boundary } from "@/components/Boundary";
import { SiteFooter } from "@/components/SiteFooter";
import { UpdateBanner } from "@/components/UpdateBanner";
import { Banner, BannerSlotProvider, BannerStack } from "@/components/BannerStack";
import { UpdateRequiredBanner } from "@/components/UpdateRequiredBanner";
import { FooterSlotProvider, PlacedFooter } from "@/components/FooterSlot";
import { useBarHeightRef } from "@/lib/barHeight";
import { NetworkThrottleBanner } from "@/components/NetworkThrottle";
import { ensureServedOrigin } from "@/auth/appOrigin";
import { takeResumePath } from "@/lib/resumeAfterUpdate";
import { signOutUser, useAuthUser } from "@/auth/useAuth";
import { Button, buttonVariants } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { DEFAULT_LOCALE, SOURCE_LOCALE, loadCatalog, preferredLocale, useCatalog, useLocale } from "@/i18n";
// Tailwind v4 + the theme tokens. Importing the stylesheet from the root route (rather
// than a client entry) is what lets Start inline it into the SSR response, so the
// server-rendered HTML is styled before any JS runs.
import appCss from "@/index.css?url";
import { RefreshProvider } from "@/lib/autoRefresh";
import { TimeFormatProvider } from "@/lib/timeFormat";
import { EVENT_SHELL_SCRIPT, releaseEventShellHint } from "@/lib/shellHint";
import { useHydrated } from "@/lib/useHydrated";
import { SlowWorkNotice } from "@/components/SlowWorkNotice";
import { isServerRenderedPath } from "@/lib/serverRendered";
import { restoreTheme, THEME_INIT_SCRIPT } from "@/theme/theme";
import { APP_NAME } from "@/lib/brand";
import { AppName } from "@/components/AppName";
import { ConsentBanner } from "@/components/ConsentBanner";
import { DevtoolsButton } from "@/components/DevtoolsButton";
import { ConsentDialog } from "@/components/ConsentDialog";
import { ConsentProvider } from "@/consent/ConsentProvider";
import { useActingOrgId, useForgetOnActingChange, useSettleActingOrg } from "@/api/acting";
import { ActingSwitchOverlay } from "@/components/ActingSwitch";
import { usePreloadPreferences } from "@/api/preferences";

/** schema.org: the application, free, on Windows, Android and the web, made by the club. */
const STRUCTURED_DATA = JSON.stringify({
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "WebSite",
      name: APP_NAME,
      url: "https://salg-o.hu/",
      inLanguage: ["hu", "en"],
    },
    {
      "@type": "SoftwareApplication",
      name: APP_NAME,
      url: "https://salg-o.hu/",
      applicationCategory: "SportsApplication",
      operatingSystem: "Windows, Android, Web",
      description:
        "Tájfutóversenyek rendezése és időmérése: nevezések, rajtlisták, SPORTident-kiolvasás a célban, részidős cetli, eredmények — internettel vagy anélkül.",
      image: "https://salg-o.hu/og-image.png",
      offers: { "@type": "Offer", price: "0", priceCurrency: "HUF" },
      publisher: {
        "@type": "SportsOrganization",
        name: "Salgótarjáni Dornyay SE",
        url: "https://dornyayse.hu/",
        logo: "https://salg-o.hu/dornyay-se.png",
      },
    },
  ],
});

/** The share card's words: the front page's headline and standfirst. */
const SHARE_TITLE = `${APP_NAME} a Salgótarjáni Dornyay SE-től – tájfutóversenyek rendezése és időmérése`;
const SHARE_DESCRIPTION =
  "Egy ingyenes platform azzal a céllal, hogy leegyszerűsítse a versenyrendezést Online, Offline és Hibrid üzemmódok között szabadon váltogatva.";
/** Absolute, as every crawler requires: the Play listing's feature graphic, at twice its size. */
const SHARE_IMAGE = "https://salg-o.hu/og-image.png";
const SHARE_IMAGE_ALT = `${APP_NAME}: tájfutóverseny rendező — egy versenyző részidős kiolvasása`;

export const Route = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  // The default language's words before the first render; this device's own, if it chose
  // another, started at the same time (`i18n.ts`).
  loader: async () => {
    void loadCatalog(preferredLocale());
    await loadCatalog(DEFAULT_LOCALE);
  },
  head: () => ({
    meta: [
      { charSet: "utf-8" },
      // `viewport-fit=cover` is what makes `env(safe-area-inset-*)` report anything but
      // zero. Without it an Android app draws its bar under the status bar and the values
      // that would have said so are all `0`.
      {
        name: "viewport",
        content: "width=device-width, initial-scale=1.0, viewport-fit=cover",
      },
      // In the page's own language (`<html lang="hu">`): this is what a search result and a
      // tab show before the router names the page.
      { title: `${APP_NAME} – Tájfutóversenyek rendezése és időmérése · Dornyay SE` },
      { name: "application-name", content: APP_NAME },
      { name: "apple-mobile-web-app-title", content: APP_NAME },
      { name: "theme-color", content: "#ff7a00" },
      // **What a shared link shows** on Facebook, Messenger, LinkedIn, X, Slack, Discord and
      // the rest. Their crawlers run no JavaScript, and steel_online answers every path with
      // one prerendered shell, so these are the whole site's card rather than one page's.
      // Hungarian, as the front page and the image are. No `og:url`: it would make every
      // shared race link count as the front page.
      { property: "og:type", content: "website" },
      { property: "og:site_name", content: APP_NAME },
      { property: "og:locale", content: "hu_HU" },
      { property: "og:locale:alternate", content: "en_GB" },
      { property: "og:title", content: SHARE_TITLE },
      { property: "og:description", content: SHARE_DESCRIPTION },
      { property: "og:image", content: SHARE_IMAGE },
      { property: "og:image:secure_url", content: SHARE_IMAGE },
      { property: "og:image:type", content: "image/png" },
      { property: "og:image:width", content: "2048" },
      { property: "og:image:height", content: "1000" },
      { property: "og:image:alt", content: SHARE_IMAGE_ALT },
      { name: "twitter:card", content: "summary_large_image" },
      { name: "twitter:title", content: SHARE_TITLE },
      { name: "twitter:description", content: SHARE_DESCRIPTION },
      { name: "twitter:image", content: SHARE_IMAGE },
      { name: "twitter:image:alt", content: SHARE_IMAGE_ALT },
    ],
    links: [
      { rel: "stylesheet", href: appCss },
      // One SVG for every size rather than a pile of PNGs: it is the tab icon, and it is
      // what the browser scales for a bookmark or a pinned tab. Served from `public/`, so
      // the mark has a single definition that both this and `Logo` use.
      { rel: "icon", href: "/logo.svg", type: "image/svg+xml" },
      // For what cannot take an SVG: an old browser's tab, a phone's home screen. The square,
      // full-bleed mark for Apple and for Android's mask (they round it themselves); the app's
      // own rounded tile for everything else. All in `public/`.
      { rel: "icon", href: "/favicon.ico", sizes: "48x48" },
      { rel: "apple-touch-icon", href: "/apple-touch-icon.png", sizes: "180x180" },
      { rel: "manifest", href: "/manifest.webmanifest" },
    ],
  }),
  shellComponent: RootDocument,
  component: RootComponent,
});

/**
 * The document shell. Start hydrates the whole `document`, so the root route — not an
 * index.html — owns `<html>`, `<head>` and `<body>`. `HeadContent` renders the `head`
 * of every matched route; `Scripts` emits the client bundle tags.
 */
function RootDocument({ children }: { children: React.ReactNode }) {
  return (
    // `suppressHydrationWarning` because THEME_INIT_SCRIPT adds `class="dark"` here
    // before React hydrates, which would otherwise be reported as a mismatch against
    // the server's class-less <html>.
    <html lang={DEFAULT_LOCALE} suppressHydrationWarning>
      <head>
        <HeadContent />
        {/* What the site is, for search engines' structured results. */}
        <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: STRUCTURED_DATA }} />
        {/* Must run before first paint, ahead of the deferred bundle, or the page
            flashes light before switching to dark. */}
        <script dangerouslySetInnerHTML={{ __html: THEME_INIT_SCRIPT }} />
        {/* Same reasoning as the theme: decide before paint rather than after the
            session resolves, so the auth links do not appear a beat late. */}
        <script dangerouslySetInnerHTML={{ __html: AUTH_HINT_SCRIPT }} />
        {/* And the same again for which *bar* this page wants. See `shellHint`: the one
            prerendered shell carries the general bar, so an event page has to render that
            too on its first pass or React throws the whole document away — taking the
            pre-paint theme class with it. This hides it for the one frame before the
            event's own bar takes over. */}
        <script dangerouslySetInnerHTML={{ __html: EVENT_SHELL_SCRIPT }} />
      </head>
      <body>
        {children}
        <Scripts />
      </body>
    </html>
  );
}

function RootComponent() {
  const { queryClient } = Route.useRouteContext();
  const [locale, setLocale] = useLocale();
  const messages = useCatalog(locale);
  const hydrated = useHydrated();
  // A race's pages are one screen tall from `lg` up, their two columns scrolling by themselves
  // under the bar (`routes/events.$eventId.tsx`); everywhere else the window scrolls.
  const eventShell = useMatches({ select: (matches) => matches.some((m) => m.routeId === "/events/$eventId") });
  // Whether this route wants the bar and the footer around it. One does not — see
  // `wantsTheShell`.
  const shell = wantsTheShell(useMatches());
  // Whether *this* document was written to disk with its content already in it.
  //
  // Only the cloud build prerenders per route, and only for the handful of public, static
  // pages in `SERVER_RENDERED_PATHS`. For those, the server's HTML and the first client
  // render describe the same tree, so the outlet can be rendered on the first pass — which
  // is the whole point, since the first pass is all a crawler ever sees.
  //
  // `environment()` folds to a constant at build time, so in the two app builds this whole
  // branch compiles away and the gate below is exactly what it always was.
  const path = useRouterState({ select: (state) => state.location.pathname });
  // **Never in the shell** (`router.isShell()`, only while the build renders it): the shell is
  // the document every other address boots from, so its `<main>` has to be as empty as their
  // first pass. Rendered from `/`, it used to carry the front page's content, and every other
  // page then disagreed with it on hydration — React error #418, and the whole document
  // rendered again (docs/HISTORY.md).
  const shellRender = useRouter().isShell();
  // And only in the build that prerenders content — the cloud build. An app bundle that
  // reads as ONLINE (no machine behind it yet: the window's first second) boots from a shell
  // with nothing in `<main>` whatever the address.
  const prerendered =
    !shellRender && builtFor() === "ONLINE" && environment() === "ONLINE" && isServerRenderedPath(path);
  // In the desktop app, keep the sync loop supplied with a signed-in token; a no-op in
  // a browser, where there is no local loop to hand one to.
  useCloudTokenHandoff();
  // And keep the desktop window's own title on whatever page this is, so a row of them
  // in the taskbar can be told apart. A no-op in a browser, which titles its own tabs.
  useNativeWindowTitle();
  // Signing in or out changes who every cached answer was given to, and nothing else
  // notices: it is what left the machine's own cards missing from this page until somebody
  // pressed refresh. Takes the client from the route context because this component is the
  // one that renders the provider.
  useForgetAnswersOnIdentityChange(queryClient);

  // The desktop window has to be running on the server the app is itself hosting (see
  // `ensureServedOrigin`). A no-op everywhere else.
  // Once it is where it stays, back to the page an update was installed from, if it was.
  const router = useRouter();
  React.useEffect(() => {
    void ensureServedOrigin().then((moving) => {
      const resume = moving ? null : takeResumePath();
      if (resume) router.history.replace(resume);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once, at start
  }, []);

  // Put the theme back after React has mounted the tree.
  //
  // The class on `<html>` is set before paint by a script and React knows nothing about
  // it, so any render of `<html>` from scratch drops it — which is what React does when a
  // hydration mismatch forces it to rebuild the document, and why a refresh of an event
  // page came back in light mode. Rebuilding is a remount, so this runs again and puts it
  // back. It costs one class toggle on a normal load, where it changes nothing.
  React.useEffect(() => {
    restoreTheme();
  }, []);

  return (
    // `defaultLocale` is English and stays English whatever the default *shown* language
    // is: it names the language the `defaultMessage` in every component is written in, so
    // an untranslated string falls back to something readable rather than to its generated
    // id. It was `DEFAULT_LOCALE` back when the two happened to be the same value, which
    // is exactly the coincidence that makes a rename like this dangerous.
    <IntlProvider
      locale={locale}
      defaultLocale={SOURCE_LOCALE}
      messages={messages}
      // `<app>…</app>` in any message is the wordmark (`AppName`): a message names the app as
      // `<app>Salg-O</app>`, the tag placing the drawn name and the words inside it what a
      // translator reads, and a translation's ending goes outside it (`<app>Salg-O</app>-t`).
      // Only in a message rendered as elements; one used as a string keeps the name plain.
      defaultRichTextElements={{ app: () => <AppName /> }}
    >
      <QueryClientProvider client={queryClient}>
        {/* Inside `IntlProvider`, whose language every format falls back to when set
            to follow one, and around everything that renders a date. */}
        <TimeFormatProvider>
          {/* Inside the query client, which it refreshes by invalidating, and outside
              everything else — the operating screens and the public results pages are on
              one clock, so a countdown means the same thing wherever it is drawn. */}
          <RefreshProvider>
            {/* Short-lived notices, top right just under the bar, three at most.

                They exist for one thing the grid could not say any other way: a change
                that succeeded and then moved the row out of the view somebody was looking
                at. Under the bar rather than in a bottom corner, because both of those are
                the demo station's and the demo printer's, and a notice about a card is
                read where the eye already is — on the bar's reader and printer. Dismissible,
                because a notice that covers the next thing to press is worse than none.
                The offset is the bar's height (`h-14`) and the status-bar inset it pads by. */}
            <SnackbarProvider
              maxSnack={3}
              autoHideDuration={4000}
              anchorOrigin={{ vertical: "top", horizontal: "right" }}
              classes={{
                containerAnchorOriginTopRight:
                  "!top-[calc(var(--bar-offset)+0.5rem)]",
              }}
              dense
            >
              <ConfirmProvider>
              {/* What the visitor agreed to (`consent/`): analytics and Google's map load only
                  with it. On the website only; it decides nothing anywhere else. */}
              <ConsentProvider>
              {/* Inside the provider rather than up in `RootComponent`, which renders it:
                  the notice is a snackbar, and a hook cannot use a provider its own
                  component puts on the page. */}
              <AlreadyRunningNotice />
              {/* "Still saving…" once a change takes longer than usual, wherever it was made. */}
              {hydrated ? <SlowWorkNotice /> : null}
              <BannerSlotProvider>
              <FooterSlotProvider>
              <div
                className={
                  eventShell
                    ? "flex min-h-svh flex-col bg-background font-sans lg:h-dvh lg:min-h-0 lg:overflow-hidden"
                    : "flex min-h-svh flex-col bg-background font-sans"
                }
              >
                {shell ? <SiteHeader /> : null}
                {/* Every warning under the header shares one place, one shown at a time; a
                    race's own banners join these from its layout (`BannerStack`). */}
                <BannerStack>
                {/* First, because nothing else on the page will work until it is dealt with. */}
                {hydrated ? (
                  <Banner>
                    <UpdateRequiredBanner />
                  </Banner>
                ) : null}
                {/* Whatever the page, an event's too: a machine left slowed down after a test
                    looks like a bad uplink on race day (`lib/throttle`). */}
                {hydrated ? (
                  <Banner>
                    <Boundary fallback={null}>
                      <NetworkThrottleBanner />
                    </Boundary>
                  </Banner>
                ) : null}
                {/* Under the header and above everything, because it is about the program
                    drawing the page rather than about any race in it. Draws nothing in the
                    desktop window, which updates itself, and nothing in a browser on the
                    deployment, where nothing is installed. After hydration like the rest:
                    it asks the machine which version it is running. */}
                {hydrated && shell ? (
                  <Banner>
                    <Boundary fallback={null}>
                      <UpdateBanner />
                    </Boundary>
                  </Banner>
                ) : null}
                </BannerStack>
                {/* The router's output waits one pass.

                    The SPA build prerenders a single document from `spa.maskPath: "/"`, and
                    that document encodes the shape of the route tree *as matched for `/`* —
                    one route level under an empty `<main>`. Every URL then boots from it. A
                    route nested under a layout has two levels, so hydration meets structure
                    the document never described, and React answers by discarding the whole
                    document and rebuilding it — which is what was dropping the pre-paint theme
                    class and turning a refresh light.

                    Rendering nothing here on the first pass makes that first pass identical to
                    the shell for *every* route, however deep. The router takes over on the
                    next one, a frame later. Gating the event layout instead was not enough:
                    by then the router has already produced the structure that does not
                    match. */}
                <main className={eventShell ? "flex-1 lg:flex lg:min-h-0 lg:flex-col" : "flex-1"}>
                  {/* On the APK only; elsewhere it renders the page as it is. */}
                  <PullToRefresh className={eventShell ? "lg:flex lg:min-h-0 lg:flex-1 lg:flex-col" : undefined}>
                    {hydrated || prerendered ? <Outlet /> : null}
                  </PullToRefresh>
                </main>
                {/* After the content, and after mount for the same reason as the router
                    above: the year is read at render, and a shell prerendered in December
                    and served in January would otherwise disagree with the client about
                    it. */}
                {/* In a race's content column when a race is open (`FooterSlot`). */}
                {hydrated && shell ? (
                  <PlacedFooter>
                    <SiteFooter onLocaleChange={setLocale} />
                  </PlacedFooter>
                ) : null}
              </div>
              </FooterSlotProvider>
              </BannerSlotProvider>
              {hydrated ? (
                <>
                  <ConsentBanner />
                  <ConsentDialog />
                  {/* TanStack's devtools behind our own button, bottom left: development
                      builds and the deployment's administrators only. */}
                  <DevtoolsButton />
                  <SettleActingOrg />
                  <ActingSwitchOverlay />
                </>
              ) : null}
              </ConsentProvider>
              </ConfirmProvider>
            </SnackbarProvider>
          </RefreshProvider>
        </TimeFormatProvider>
      </QueryClientProvider>
    </IntlProvider>
  );
}

/**
 * Whether this route wants the application's shell around it.
 *
 * One route does not: the page Google redirects to after a sign-in. It is not somewhere
 * anybody navigated to and there is nothing to do on it — it exists to hand a code over and
 * be closed. A nav bar there offers a person in a *browser tab* the run of an application
 * they are not in: links that would load a second copy of steel outside the app they were
 * signing in to, and an account menu for a session this window does not have.
 *
 * Kept here rather than as a flag on the route because the shell is assembled here, and a
 * route cannot decline something it does not render.
 */
function wantsTheShell(matches: ReturnType<typeof useMatches>): boolean {
  // `/events_/$eventId/print` is the other one, and for a plainer reason: it exists to come
  // out of a printer. A header and a footer on it are two bands of somebody's paper spent
  // on a nav they cannot click, and hiding them with a print stylesheet would leave them on
  // screen above a sheet that is meant to look like the page it will become.
  return !matches.some(
    (match) =>
      match.routeId === "/auth/callback" ||
      // The desktop app's sign-in, both halves: a browser tab, not the application.
      match.routeId === "/auth/desktop-callback" ||
      match.routeId === "/desktop-sign-in" ||
      match.routeId === "/events_/$eventId/print" ||
      // A television: every pixel of it is results.
      match.routeId === "/events_/$eventId/results_/tv",
  );
}

/**
 * Which event is open, from the route itself.
 *
 * The bar has to know before anything under it renders, because in an event it *is* the
 * event's bar — see [`EventBar`]. Read from the matched params rather than passed down,
 * so every route under `/events/$eventId` gets it without threading it through.
 */
function useOpenEventId(): string | undefined {
  const matches = useMatches();
  // The public results page and the competition's own page name an event in their URL and
  // are emphatically *not* inside it. Its bar would offer the way out of an event the reader was never in, the station
  // this machine is holding, and a menu of screens they cannot open — on a page whose
  // whole point is that anybody can read it without an account.
  const outside = ["/events_/$eventId/results", "/events_/$eventId/info"];
  if (matches.some((match) => outside.includes(match.routeId))) return undefined;
  for (const match of matches) {
    const params = match.params as { eventId?: string } | undefined;
    if (params?.eventId) return params.eventId;
  }
  return undefined;
}

/**
 * A link in the site's bar that says which page is current only once the page has hydrated.
 *
 * Every address boots from one prerendered document, rendered for `/` — where the logo's link
 * is the current page. A router link works its current-page state out from the address on the
 * first client render, so on `/events` it disagreed with the document (`active`, `aria-current`
 * on another link), and React threw the whole document away and rendered it again: error #418
 * on every page but the front one, in a browser and in the app. Before hydration this is a
 * plain link to the same place, as the document has it; from the next frame, the router's own.
 */
function BarLink({
  className,
  onClick,
  children,
  ...to
}: LinkProps & { className?: string; onClick?: () => void; children?: React.ReactNode }) {
  const hydrated = useHydrated();
  const router = useRouter();
  if (!hydrated) {
    const href = router.buildLocation(to as Parameters<typeof router.buildLocation>[0]).href;
    return (
      <a href={href} className={className} onClick={onClick}>
        {children}
      </a>
    );
  }
  return (
    <Link {...to} className={className} onClick={onClick}>
      {children}
    </Link>
  );
}

function SiteHeader() {
  const barRef = useBarHeightRef();
  const openEvent = useOpenEventId();
  // Remembered on this device, for the events page's "opened lately" (`lib/recentEvents`).
  React.useEffect(() => {
    if (openEvent) rememberOpened(openEvent);
  }, [openEvent]);
  const confirm = useConfirm();
  const intl = useIntl();

  // The prerendered document every route boots from holds the *general* bar, so the first
  // client render has to produce that too — see `useHydrated`. The event's own bar takes
  // over immediately afterwards, and the pre-paint hint hides the general one for that one
  // frame so nobody sees the wrong bar.
  const hydrated = useHydrated();
  React.useEffect(() => {
    if (hydrated) releaseEventShellHint();
  }, [hydrated]);

  // The phone menu. Closed on every navigation, because a menu still covering the page
  // after it has taken you somewhere is a menu you have to dismiss before you can read
  // what you asked for.
  const [open, setOpen] = React.useState(false);
  const close = React.useCallback(() => setOpen(false), []);
  // A drawer on a phone, opening on the section the page is in (super-admin, the profile, an
  // organisation — `SectionShell`) with a way back to the main menu, or on the main menu
  // anywhere else.
  const section = useCurrentSection();
  const [level, setLevel] = React.useState<"section" | "main">("main");
  const openMenu = React.useCallback(
    (at: "section" | "main") => {
      setLevel(at);
      setOpen(true);
    },
    [],
  );
  React.useEffect(() => {
    setSectionDrawerOpener(() => openMenu("section"));
    return () => setSectionDrawerOpener(null);
  }, [openMenu]);

  // Signing out is reversible but disruptive: it is one click next to ordinary
  // navigation, and hitting it by accident loses whatever you were part-way through.
  const signOut = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Sign out?",
        description: "Title of the sign-out confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage: "You will need to sign in again to reach your events.",
        description: "Body of the sign-out confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Sign out",
        description: "Sign-out button",
      }),
    });
    if (ok) signOutUser();
  };

  // `loading` is always true during SSR, so the auth-dependent links render only on the
  // client — otherwise the server would emit the signed-out nav and hydration would
  // disagree with it for a signed-in user.
  const { user, loading } = useAuthUser();
  // A helper signed in with the race's shared phrase, if this browser holds one.
  const venue = useVenueSession();
  // The admin link appears only if the server reports the flag; it is not derived
  // from anything the client knows about itself.
  const me = useMe("online", Boolean(user));

  // Inside an event the bar belongs to that event: no organisations, no status page, no
  // admin surface. They are a different job, and a bar offering to take somebody running
  // a race to the organisation directory is a bar offering to lose their place.
  // Not before the page knows somebody may read the event: the bar fetches it, and for a
  // stranger following a link that fetch is a 401 thrown past the page's own sign-in check.
  const { signedIn } = useSignedIn();
  // A race this person cannot open — as the organisation they act as, say — leaves the
  // ordinary bar up rather than the error taking the whole page: the account menu, where the
  // organisation is changed, is in it.
  // Kept per race and organisation: acting as another, it is asked again.
  const acting = useActingOrgId();
  const asked = `${openEvent}|${acting ?? ""}`;
  const [unreadable, setUnreadable] = React.useState<string | null>(null);
  // **Asked again after a while.** What made it unreadable is as often a moment as a fact — a
  // token that could not be refreshed, a machine still starting — and a bar that gave up for
  // good left a race under the application's bar until the app was restarted.
  React.useEffect(() => {
    if (unreadable === null) return;
    const timer = setTimeout(() => setUnreadable(null), 10_000);
    return () => clearTimeout(timer);
  }, [unreadable]);
  if (openEvent && hydrated && signedIn && unreadable !== asked) {
    return (
      // Nothing passed in any more: the language picker and the light switch both live in
      // the footer, which is on every page including this one.
      <Boundary key={asked} fallback={null} renderError={() => <Unreadable onIt={() => setUnreadable(asked)} />}>
        <EventBar eventId={openEvent} account={user ? { user, onSignOut: () => void signOut() } : null} />
      </Boundary>
    );
  }

  return (
    // Sticky, because the bar is where you leave from. An event's pages are long — a start
    // list, a field of entries, a results table — and scrolling back to the top to get out of
    // one is a scroll somebody does with a phone in one hand at a finish. `z-40` clears the
    // page's own content and stays under the dialogs, which sit above everything.
    <header ref={barRef} className="shell-general-bar safe-top sticky top-0 z-40 border-b bg-card">
      {/* Matches the width of the event pages below it, so the app's nav and its
          content share one edge rather than stepping in and out. */}
      <nav className="page-width flex h-14 items-center gap-2">
        {/* First in the row on a phone, where the race's bar has its menu too — one place to
            reach for, on every page. */}
        <Button
          variant="ghost"
          size="sm"
          className="-ml-2 shrink-0 md:hidden"
          aria-label={intl.formatMessage({
            defaultMessage: "Menu",
            description: "Label of the button that opens the navigation menu on a phone",
          })}
          onClick={() => openMenu(section ? "section" : "main")}
        >
          <MenuIcon className="size-5" />
        </Button>
        <BarLink
          to="/"
          className="mr-auto flex items-center gap-2 text-lg font-semibold tracking-tight"
          onClick={close}
        >
          <Logo />
          <AppName />
        </BarLink>

        {/* On a phone the bar is a name and a way in, nothing else. Six controls across a
            390px screen left every one of them too small to hit and the wordmark squeezed
            into a corner; behind one button they are a drawer with room to tap. */}
        {/* Online or offline, on every page outside a race, a phone's included (the icon
            alone there): the mode the machine is in is not a thing to go looking for. */}
        {/* On every page and every size: a problem is reported from the screen it is on. */}
        <ReportProblemButton />
        <div className="md:hidden">
          <ConnectionPill compact />
        </div>
        <div className="hidden items-center gap-2 md:flex">
          <ConnectionPill />
          <SiteNav superAdmin={me.data?.super_admin} loading={loading} user={user} venue={venue} onSignOut={signOut} />
        </div>
        {/* Who is signed in, on a phone too: the picture on the right and the same menu as on
            a desktop, rather than the account at the foot of the drawer. */}
        {user ? (
          <div className="min-w-0 md:hidden">
            <AccountMenu user={user} onSignOut={signOut} named />
          </div>
        ) : null}
      </nav>

      <Drawer open={open} onOpenChange={setOpen}>
        {/* Not focused on its first control when it opens: by finger that drew the back
            arrow as though it were chosen. */}
        <DrawerContent side="left" onOpenAutoFocus={(e) => e.preventDefault()}>
          {section && level === "section" ? (
            <>
              <DrawerHeader>
                <Button
                  variant="ghost"
                  size="sm"
                  className="-ml-2 w-fit text-muted-foreground"
                  onClick={() => setLevel("main")}
                >
                  <ChevronLeftIcon className="size-4" aria-hidden />
                  <FormattedMessage
                    defaultMessage="Main menu"
                    description="Back arrow in the phone drawer, from a section's pages to the main menu"
                  />
                </Button>
                <DrawerTitle>{section.title}</DrawerTitle>
                <DrawerDescription className="sr-only">
                  <FormattedMessage
                    defaultMessage="The pages of this section"
                    description="Accessible description of the section's pages in the phone drawer"
                  />
                </DrawerDescription>
              </DrawerHeader>
              <div className="-mx-2 min-h-0 flex-1 overflow-y-auto px-2">
                <SectionNav groups={section.groups} layout="list" onNavigate={close} />
              </div>
            </>
          ) : (
            <>
              <DrawerHeader>
                <DrawerTitle className="flex items-center gap-2">
                  <Logo />
                  <AppName />
                </DrawerTitle>
                <DrawerDescription className="sr-only">
                  <FormattedMessage
                    defaultMessage="Where to go"
                    description="Accessible description of the main menu in the phone drawer"
                  />
                </DrawerDescription>
              </DrawerHeader>
              {/* Stacked and full width: a menu on a phone is a list of targets, and a target
                  worth tapping is the width of the screen. */}
              <div id="site-menu" className="-mx-2 grid min-h-0 flex-1 content-start gap-1 overflow-y-auto px-2">
                {/* Home first: on a desktop the logo is the way there, which a phone's menu
                    does not show as one. */}
                <BarLink
                  to="/"
                  onClick={close}
                  className={cn(buttonVariants({ variant: "ghost", size: "default" }), "w-full justify-start gap-2.5")}
                >
                  <HouseIcon className="size-4 text-muted-foreground" aria-hidden />
                  <FormattedMessage defaultMessage="Home" description="Phone menu link to the start page" />
                </BarLink>
                <SiteNav
                  superAdmin={me.data?.super_admin}
                  loading={loading}
                  user={user}
                  venue={venue}
                  onSignOut={signOut}
                  stacked
                  onNavigate={close}
                />
              </div>
            </>
          )}
        </DrawerContent>
      </Drawer>
    </header>
  );
}

/**
 * The destinations, in whichever shape the bar is currently wearing.
 *
 * One definition for both: the row across the top on a desktop and the stacked list
 * behind the button on a phone. Written twice, they drift — a link added to one and not
 * the other is a page somebody can reach on a laptop and not on the phone they are
 * holding at the finish.
 */
function SiteNav({
  superAdmin,
  loading,
  user,
  venue,
  onSignOut,
  stacked = false,
  onNavigate,
}: {
  superAdmin?: boolean;
  loading: boolean;
  user: User | null;
  venue: ReturnType<typeof useVenueSession>;
  onSignOut: () => void;
  stacked?: boolean;
  onNavigate?: () => void;
}) {
  // Which deployment is behind this page. One query for the whole bar, cached a minute:
  // the answer changes only when somebody switches this machine over.
  const cloudKind = useCloudKind();
  // Stacked links are list rows, so they fill the width and align left; the row across a
  // desktop bar is a row of buttons.
  const link = stacked
    ? cn(buttonVariants({ variant: "ghost", size: "default" }), "w-full justify-start gap-2.5")
    : buttonVariants({ variant: "ghost", size: "sm" });

  // The races, in **every** branch of this bar: signed in, the reader's own; signed out, the
  // published ones (`routes/events.index.tsx`). The person most likely to want the second is a
  // spectator who has never had an account and never will: handed "the results are on Salg-O"
  // at a finish, with a phone and cold hands. Putting it only in the signed-in menu would hide
  // it from exactly them. (There was a separate results directory for them, `/results`; the
  // list does its job now, and the old address leads here.)
  const results = (
    <BarLink to="/events" className={link} onClick={onNavigate}>
      {stacked ? <CalendarDaysIcon className="size-4 text-muted-foreground" aria-hidden /> : null}
      <FormattedMessage defaultMessage="Events" description="Nav link to the events page" />
    </BarLink>
  );

  // **The app's settings**, only where there is a machine they are the settings of — signed
  // in or not: the offline switch and which cloud are what a machine with no account yet
  // needs first. On the cloud every answer on that page would be about a machine that is
  // not there.
  const machine = can.administerTheMachine() ? (
    <BarLink to="/settings" className={link} onClick={onNavigate}>
      {stacked ? <SettingsIcon className="size-4 text-muted-foreground" aria-hidden /> : null}
      <FormattedMessage defaultMessage="Settings" description="Nav link to the app's settings page" />
    </BarLink>
  ) : null;

  const signedIn = (
    <>
      {/* The deployment's own administration, on the deployment only: a steel_app does
          not serve those routes, so the link would lead to a page of failed requests.
          See `can.administerTheDeployment`. */}
      {superAdmin && can.administerTheDeployment() ? (
        <BarLink to="/super-admin" className={link} onClick={onNavigate}>
          {stacked ? <ShieldIcon className="size-4 text-muted-foreground" aria-hidden /> : null}
      <FormattedMessage
            defaultMessage="Super admin"
            description="Nav link to the global administrator page"
          />
        </BarLink>
      ) : null}
      <BarLink to="/organisations" className={link} onClick={onNavigate}>
        {stacked ? <Building2Icon className="size-4 text-muted-foreground" aria-hidden /> : null}
      <FormattedMessage
          defaultMessage="Organisations"
          description="Nav link to the organisations page"
        />
      </BarLink>
      {results}
      {machine}
      {/* Who is signed in, where a sign-out button used to be. Behind the picture: the
          address, the profile, and signing out. On a phone the bar is already one button
          deep, so the same three are rows rather than a menu inside a menu. */}
      {/* Which system this is, before anything about who is looking at it. Deliberately
          outside the signed-in branch: the sign-in page is exactly where somebody is about
          to type real entries into the test deployment. See `CloudKindBadge`. */}
      <CloudKindBadge kind={cloudKind.data} />
      {/* The drawer leaves the account to the picture in the bar, as the desktop does. */}
      {user && !stacked ? <AccountMenu user={user} onSignOut={onSignOut} onNavigate={onNavigate} /> : null}
    </>
  );

  // Sign in, and nothing else. The bar used to carry a "Get started" call to action
  // beside it, which is a sales button on a tool people arrive at because somebody handed
  // them a laptop. Registering is still reachable — from the sign-in page, and from the
  // landing page's own call to action, which is where somebody deciding actually is.
  const signedOut = (
    <>
      {results}
      {machine}
      <BarLink to="/login" className={link} onClick={onNavigate}>
        {stacked ? <LogInIcon className="size-4 text-muted-foreground" aria-hidden /> : null}
      <FormattedMessage defaultMessage="Sign in" description="Nav link to sign-in" />
      </BarLink>
    </>
  );

  if (loading) {
    // The session is not known yet — on the server it never is. Both sets are rendered
    // and CSS shows whichever the pre-paint hint chose, so the links are on screen
    // immediately and the markup still matches on hydration.
    return (
      <>
        <span className={cn("auth-signed-in", stacked ? "grid gap-1" : "contents")}>
          {signedIn}
        </span>
        <span className={cn("auth-signed-out", stacked ? "grid gap-1" : "contents")}>
          {signedOut}
        </span>
      </>
    );
  }

  if (user) return signedIn;

  if (venue) {
    // Signed in with the race's shared phrase. They have no account and are not going to
    // make one in a field, so offering them "get started" is noise — what they need is
    // their own name, the race, and a way out.
    return (
      <>
        {results}
        <BarLink
          to="/events/$eventId"
          params={{ eventId: venue.eventId }}
          className={link}
          onClick={onNavigate}
        >
          <FormattedMessage
            defaultMessage="The race"
            description="Nav link to the helper's event"
          />
        </BarLink>
        <span className="px-2 font-mono text-sm text-muted-foreground">
          {venueHandle(venue)}
        </span>
        <Button
          variant="outline"
          size={stacked ? "default" : "sm"}
          className={stacked ? "w-full justify-start" : undefined}
          onClick={() => {
            onNavigate?.();
            holdVenueSession(null);
          }}
        >
          <FormattedMessage
            defaultMessage="Sign out"
            description="Nav sign-out for a venue helper"
          />
        </Button>
      </>
    );
  }

  return signedOut;
}

/** The second-launch notice, mounted inside the snackbar provider it needs. */
function AlreadyRunningNotice() {
  useAlreadyRunningNotice();
  return null;
}

/**
 * Settles which organisation a signed-in person acts as (`docs/ACTING_AS.md`, `api/acting`),
 * so every request says it from the first one.
 */
function SettleActingOrg() {
  const { user } = useAuthUser();
  useSettleActingOrg(Boolean(user));
  useForgetOnActingChange();
  usePreloadPreferences();
  return null;
}

/** Says, once mounted, that the open race could not be read — so the bar steps back. */
function Unreadable({ onIt }: { onIt: () => void }) {
  React.useEffect(onIt, [onIt]);
  return null;
}
