import { useNow } from "@/lib/now";
import { useQuery } from "@tanstack/react-query";
import { Link, useRouterState } from "@tanstack/react-router";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { LocaleToggle } from "@/components/LocaleToggle";
import { ThemeToggle } from "@/components/ThemeToggle";
import { Tooltip } from "@/components/ui/tooltip";
import type { Locale } from "@/i18n";
import { ManageCookiesLink } from "@/components/ConsentDialog";

/**
 * Who made this and which build it is, at the bottom of every page.
 *
 * The version is the practical half. "It does not do that on mine" is the first sentence
 * of most support conversations, and the second is a guess about which build somebody is
 * looking at — a guess, because the alpha replaces itself on every commit. Here it is on
 * screen, and it matches what `/api/version` reports because both come from the same
 * number: `__APP_VERSION__` is package.json's, substituted at build time, and package.json
 * is bumped in lockstep with the workspace `Cargo.toml`.
 *
 * Built in rather than fetched: a footer on every page should not cost a request, and a
 * venue machine with no network still has to be able to say what it is running.
 *
 * The year is read at render, not baked, so it is right in January without anybody
 * remembering. That would be a hydration mismatch across a new year — a shell prerendered
 * in December, served in January — except that the root renders this only after mount, for
 * the same reason it defers the router: see `useHydrated`.
 */
export function SiteFooter({ onLocaleChange }: { onLocaleChange: (next: Locale) => void }) {
  const now = useNow();
  // The club and the note on who we are not are for somebody finding out what this is — the
  // site's own pages — not for somebody working in the events list or on a race.
  const inEvents = useRouterState({ select: (s) => s.location.pathname.startsWith("/events") });
  return (
    <footer className="border-t py-4">
      {/* Whose it is, and whose it is not: the club that makes it, and the two names a
          visitor might take it for — the federation, and the maker of the timing system. */}
      {inEvents ? null : <div className="page-width mb-3 flex flex-col items-center gap-2 text-center sm:flex-row sm:text-left">
        <a href="https://dornyayse.hu" target="_blank" rel="noopener noreferrer" className="shrink-0" title="Salgótarjáni Dornyay SE">
          <img src="/dornyay-se.png" alt="Salgótarjáni Dornyay SE" width={44} height={44} className="size-11" />
        </a>
        <p className="max-w-prose text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Made by Salgótarjáni Dornyay SE. An independent project: not affiliated with the Hungarian Orienteering Federation (MTFSZ) or with SPORTident GmbH. SPORTident is a trademark of SPORTident GmbH."
            description="Footer: who makes the software, and who it is not affiliated with"
          />
        </p>
      </div>}
      {/* The language and the light switch, down here with the credit rather than up in
          the bar.
          It is chosen once, by one person, on the day the laptop is set up — and it was
          taking a place in a bar that has to hold an event's name, the state of the
          station and a way out, on a screen 390px wide. Things chosen once belong where
          things are looked up, not where things are done. */}
      <div className="page-width flex flex-wrap items-center justify-center gap-x-4 gap-y-2">
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="<app>Salg-O</app> {version} · © {year} Salgótarjáni Dornyay SE"
            description="Footer credit at the bottom of every page"
            values={{ version: <BuildVersion />, year: new Date(now).getFullYear() }}
          />
        </p>
        {/* The two legal pages, on every page rather than tucked away.
            Google's OAuth consent screen names both and its reviewer looks for them to be
            reachable from the application itself; and somebody wondering what happens to
            their entry should not have to know a URL to find out. Deliberately not
            translated through the catalogues — the pages carry both languages themselves,
            so one link is right in either. */}
        <Link
          to="/privacy"
          className="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
        >
          Adatkezelés · Privacy
        </Link>
        <Link
          to="/terms"
          className="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
        >
          Feltételek · Terms
        </Link>
        <Link
          to="/rules"
          className="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
        >
          <FormattedMessage defaultMessage="Rules" description="Title of the public page on the rulebooks" />
        </Link>
        <Link
          to="/about"
          className="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
        >
          <FormattedMessage defaultMessage="About" description="Link to the about page" />
        </Link>
        <Link
          to="/support"
          className="text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline"
        >
          <FormattedMessage defaultMessage="Support" description="Footer link to the support page" />
        </Link>
        {/* The consent once given, to change or withdraw — on the website only. */}
        <ManageCookiesLink className="cursor-pointer text-xs text-muted-foreground underline-offset-4 hover:text-foreground hover:underline" />
        <LocaleToggle onChange={onLocaleChange} />
        <ThemeToggle />
      </div>
    </footer>
  );
}

/**
 * The version, and on hover the exact build — `0.8.36-alpha.723 (3437445)` — which tells two
 * alphas of one version apart. The build is what the server answering this page was compiled
 * as (`/api/version`'s `build`): the machine in the app and on the venue network, the cloud on
 * the web. Asked the first time somebody looks, not on every page.
 */
function BuildVersion() {
  const [asked, setAsked] = useState(false);
  const build = useQuery({
    queryKey: ["footer-build"],
    enabled: asked,
    staleTime: Infinity,
    retry: false,
    queryFn: async () => {
      const res = await fetch("/api/version", { cache: "no-store" });
      const data = (await res.json()) as { build?: string };
      return data.build ?? null;
    },
  });
  const full = build.data ? readableBuild(build.data) : build.isFetching ? "…" : __APP_VERSION__;
  return (
    <Tooltip content={full} onOpenChange={(open) => open && setAsked(true)}>
      <button type="button" className="cursor-default underline-offset-4 hover:underline">
        {__APP_VERSION__}
      </button>
    </Tooltip>
  );
}

/** `0.8.36-alpha.723.34374451` → `0.8.36-alpha.723 (3437445)`; a deployment's `0.8.36-alpha.f764de9e` → `0.8.36-alpha (f764de9)`. */
export function readableBuild(build: string): string {
  const match = /^(.*?)\.([0-9a-f]{7,40})$/.exec(build);
  if (!match) return build;
  return `${match[1]} (${match[2].slice(0, 7)})`;
}
