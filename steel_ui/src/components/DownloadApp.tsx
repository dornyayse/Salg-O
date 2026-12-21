import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";
import { Link } from "@tanstack/react-router";

import { can } from "@/lib/environment";
import { type AppDownload, downloadHref, useAppDownloads } from "@/api/downloads";
import { buttonVariants } from "@/components/ui/button";
import { AndroidLogo, AppleLogo, LinuxLogo, WindowsLogo } from "@/components/PlatformLogos";
import { cn } from "@/lib/utils";

/** What each platform is called and drawn as; a platform this build does not know gets the server's label. */
export const PLATFORMS: Record<string, { name: string; logo: (className: string) => ReactNode }> = {
  windows: { name: "Windows", logo: (className) => <WindowsLogo className={className} /> },
  android: { name: "Android", logo: (className) => <AndroidLogo className={className} /> },
  macos: { name: "macOS", logo: (className) => <AppleLogo className={className} /> },
  ios: { name: "iPhone, iPad", logo: (className) => <AppleLogo className={className} /> },
  linux: { name: "Linux", logo: (className) => <LinuxLogo className={className} /> },
};

/** The shops, by the name each goes by — which is not translated. */
export const STORES: Record<string, string> = {
  google_play: "Google Play",
  microsoft_store: "Microsoft Store",
  app_store: "App Store",
  mac_app_store: "Mac App Store",
};

/**
 * Which build the button hands over: an exact version, or the channel it follows.
 *
 * Never a version the server had to guess at. A rolling address serves whatever the last
 * push produced, so "latest alpha" is the true statement and a version number is one that
 * stops being true without anything changing on this page. See `steel_event::downloads`.
 */
export function BuildWhich({ build }: { build: AppDownload }) {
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

/** The app's page in a shop: the platform's mark, the shop's name, and what it is for. */
export function StoreLink({ build, className }: { build: AppDownload; className?: string }) {
  const known = PLATFORMS[build.platform];
  return (
    <a
      className={cn(buttonVariants({ variant: "outline" }), "h-auto justify-start gap-3 px-4 py-2.5 text-left", className)}
      href={build.url}
      target="_blank"
      rel="noreferrer"
    >
      {known ? known.logo("size-7 shrink-0") : null}
      <span className="grid leading-tight">
        <span className="font-medium">{(build.store && STORES[build.store]) ?? build.label}</span>
        <span className="text-xs font-normal text-muted-foreground">{known?.name ?? build.platform}</span>
      </span>
    </a>
  );
}

/**
 * What the front page's card offers, always and in this order: the four shops and the Linux
 * AppImage, which no shop carries. `store` names a shop's entry, `platform` a file's.
 */
const OFFERED: { key: string; store?: string; platform: string; name: string }[] = [
  { key: "google_play", store: "google_play", platform: "android", name: STORES.google_play },
  { key: "microsoft_store", store: "microsoft_store", platform: "windows", name: STORES.microsoft_store },
  { key: "app_store", store: "app_store", platform: "ios", name: STORES.app_store },
  { key: "mac_app_store", store: "mac_app_store", platform: "macos", name: STORES.mac_app_store },
  { key: "linux", platform: "linux", name: "Linux AppImage" },
];

/**
 * One of the card's five: a link where the deployment has it, and otherwise the same place
 * greyed and marked as coming — so the card says where the app is going to be, and which of
 * those it already is.
 */
function Offered({ slot, build }: { slot: (typeof OFFERED)[number]; build?: AppDownload }) {
  const known = PLATFORMS[slot.platform];
  const body = (
    <>
      {known ? known.logo("size-7 shrink-0") : null}
      <span className="grid min-w-0 leading-tight">
        <span className="truncate font-medium">{slot.name}</span>
        {/* One or the other: both do not fit beside a shop's name in a card this wide. */}
        <span className="truncate text-xs font-normal text-muted-foreground">
          {build ? (
            (known?.name ?? slot.platform)
          ) : (
            <FormattedMessage defaultMessage="soon" description="App download card: marks a shop or a build the app is not available from yet" />
          )}
        </span>
      </span>
    </>
  );
  const shape = "h-auto justify-start gap-3 px-4 py-2.5 text-left";
  if (!build) {
    return (
      <div aria-disabled="true" className={cn(buttonVariants({ variant: "outline" }), shape, "pointer-events-none opacity-50 grayscale")}>
        {body}
      </div>
    );
  }
  return build.store ? (
    <a className={cn(buttonVariants({ variant: "outline" }), shape)} href={build.url} target="_blank" rel="noreferrer">
      {body}
    </a>
  ) : (
    // Not a SPA navigation: this is a file, and letting the router try to route it would
    // replace the page with nothing.
    <a className={cn(buttonVariants({ variant: "outline" }), shape)} href={downloadHref(build)} download>
      {body}
    </a>
  );
}

/**
 * The app, as the front page offers it: **the four shops and the Linux AppImage**, always
 * all five ([`OFFERED`]) — a link where the deployment has one, greyed and marked as coming
 * where it does not yet. A shop installs the app and keeps it up to date, which is what most
 * people want. Under them a link to `/download`, which lists everything there is today,
 * every installer included.
 *
 * Nothing when the server lists nothing at all (`steel_event::downloads`): a deployment that
 * hands out no app does not promise one. And nothing inside an application, which *is* the
 * download — offering somebody the installer for the program they are looking at is noise at
 * best (see `can.offerTheApp`).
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
  const downloads = useAppDownloads();
  const builds = Array.isArray(downloads.data) ? downloads.data : [];

  if (!can.offerTheApp() || builds.length === 0) return null;

  const files = builds.filter((build) => !build.store);
  const under = "text-sm text-muted-foreground underline underline-offset-4 hover:text-foreground";
  const tiles = (
    <div className={cn("grid gap-3", centered && "justify-items-center", !heading && className)}>
      <div className="grid w-full gap-2 sm:grid-cols-2">
        {OFFERED.map((slot) => (
          <Offered
            key={slot.key}
            slot={slot}
            build={builds.find((build) => (slot.store ? build.store === slot.store : !build.store && build.platform === slot.platform))}
          />
        ))}
      </div>
      <p className="flex flex-wrap justify-center gap-x-4 gap-y-1">
        <Link to="/download" className={under}>
          {files.length > 0 ? (
            <FormattedMessage defaultMessage="Installers and other downloads" description="Link from the app download card to the page listing every download, where the card shows shops and files exist too" />
          ) : (
            <FormattedMessage defaultMessage="All downloads" description="Link from the app download card to the page listing every download" />
          )}
        </Link>
        <Link to="/compatibility" className={under}>
          <FormattedMessage defaultMessage="What works where" description="Title of the compatibility page" />
        </Link>
      </p>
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
