import type { ReactNode } from "react";
import { FormattedMessage, useIntl } from "react-intl";
import { Link } from "@tanstack/react-router";

import { can } from "@/lib/environment";
import { type AppDownload, downloadHref, humanSize, useAppDownloads } from "@/api/downloads";
import { buttonVariants } from "@/components/ui/button";
import { AndroidLogo, WindowsLogo } from "@/components/PlatformLogos";
import { cn } from "@/lib/utils";

/** What each platform is called and drawn as; a platform this build does not know gets the server's label. */
const PLATFORMS: Record<string, { name: string; logo: (className: string) => ReactNode }> = {
  windows: { name: "Windows", logo: (className) => <WindowsLogo className={className} /> },
  android: { name: "Android", logo: (className) => <AndroidLogo className={className} /> },
};

/**
 * Which build the button hands over: an exact version, or the channel it follows.
 *
 * Never a version the server had to guess at. A rolling address serves whatever the last
 * push produced, so "latest alpha" is the true statement and a version number is one that
 * stops being true without anything changing on this page. See `steel_event::downloads`.
 */
function BuildWhich({ build }: { build: AppDownload }) {
  // An alpha's version carries its run and commit (`0.8.41-alpha.738.38ebc268`): the release
  // it is on the way to is what a tile has room for.
  if (build.version) return <>{build.version.replace(/^(\d+\.\d+\.\d+)-.*$/, "$1")}</>;
  if (build.channel === "alpha") {
    return (
      <FormattedMessage
        defaultMessage="latest alpha"
        description="Marks a download that follows the alpha channel rather than a fixed version"
      />
    );
  }
  if (build.channel) {
    return (
      <FormattedMessage
        defaultMessage="latest {channel}"
        description="Marks a download that follows a named channel rather than a fixed version"
        values={{ channel: build.channel }}
      />
    );
  }
  return null;
}

/**
 * The app's builds this deployment offers, one tile each: the platform's logo, its name and
 * the version under it.
 *
 * Whatever the server lists is what appears: the platforms live in the server's own
 * configuration, so a new one shows up here without this file being touched. Nothing when
 * it lists none, and nothing inside an application, which *is* the download — offering
 * somebody the installer for the program they are looking at is noise at best (see
 * `can.offerTheApp`).
 */
export function DownloadApp({
  className,
  centered = false,
  heading,
}: {
  className?: string;
  centered?: boolean;
  /**
   * Draws the tiles in a card under this heading, dressed as the front page's race board.
   * Part of the component rather than around it, so a page with nothing to offer shows no
   * empty card either.
   */
  heading?: { title: ReactNode; note?: ReactNode };
}) {
  const intl = useIntl();
  const downloads = useAppDownloads();
  const builds = Array.isArray(downloads.data) ? downloads.data : [];

  if (!can.offerTheApp() || builds.length === 0) return null;

  const tiles = (
    <div className={cn("grid gap-3", centered && "justify-items-center", !heading && className)}>
    <div className={cn("flex flex-wrap gap-3", centered && "justify-center")}>
      {builds.map((build) => {
        const known = PLATFORMS[build.platform];
        const name = known?.name ?? build.label;
        const size = humanSize(build);
        return (
          <a
            key={build.platform}
            className={cn(
              buttonVariants({ variant: "outline" }),
              "h-auto w-32 flex-col gap-1.5 px-3 py-4 whitespace-normal",
            )}
            href={downloadHref(build)}
            // Not a SPA navigation: this is a file, and letting the router try to route
            // it would replace the page with nothing.
            download
            aria-label={intl.formatMessage(
              { defaultMessage: "Download for {platform}", description: "Accessible name of an app download tile" },
              { platform: name },
            )}
            title={size ?? undefined}
          >
            {known ? known.logo("size-12") : null}
            <span className="font-medium">{name}</span>
            <span className="text-xs font-normal text-muted-foreground tabular-nums">
              <BuildWhich build={build} />
            </span>
          </a>
        );
      })}
    </div>
      <Link to="/compatibility" className="text-sm text-muted-foreground underline underline-offset-4 hover:text-foreground">
        <FormattedMessage defaultMessage="What works where" description="Title of the compatibility page" />
      </Link>
    </div>
  );
  if (!heading) return tiles;
  return (
    <section className={cn("overflow-hidden rounded-xl border bg-card shadow-sm", className)}>
      <div className="border-b bg-muted/30 px-5 py-4">
        <h2 className="text-lg font-semibold tracking-tight">{heading.title}</h2>
        {heading.note ? <p className="mt-0.5 text-sm text-muted-foreground">{heading.note}</p> : null}
      </div>
      <div className="p-5">{tiles}</div>
    </section>
  );
}
