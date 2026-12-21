import { ClientOnly, createFileRoute, Link } from "@tanstack/react-router";
import type { ReactNode } from "react";
import { FormattedMessage } from "react-intl";

import { type AppDownload, downloadHref, humanSize, useAppDownloads } from "@/api/downloads";
import { AppName } from "@/components/AppName";
import { BuildWhich, PLATFORMS, StoreLink } from "@/components/DownloadApp";
import { buttonVariants } from "@/components/ui/button";
import { CONTACT_EMAIL } from "@/lib/sourceCode";
import { cn } from "@/lib/utils";

/**
 * **Every way to get the app**: the shops it is in, and the files for somebody who wants the
 * installer itself — a machine with no shop on it, a club laptop nobody may sign in to a shop
 * on, a copy to carry to a venue on a stick. The front page's card leads here.
 *
 * What is listed is what the deployment offers (`steel_event::downloads`); a platform with
 * nothing configured is not mentioned at all.
 */
export const Route = createFileRoute("/download")({
  head: () => ({
    meta: [
      { title: "Letöltés · Download · Salg-O" },
      { name: "description", content: "Download the Salg-O app: from Google Play, the Microsoft Store or the App Store, or as an installer for Windows, Android, macOS and Linux." },
    ],
  }),
  component: DownloadPage,
});

const link = "underline underline-offset-4 hover:text-foreground";

/** What kind of file each platform's is, and what to do with it once it is down. */
const FILES: Record<string, { kind: ReactNode; how: ReactNode }> = {
  windows: {
    kind: <FormattedMessage defaultMessage="Installer (.exe)" description="Download page: what the Windows file is" />,
    how: (
      <FormattedMessage
        defaultMessage="Run it; no administrator is needed. It then keeps itself up to date."
        description="Download page: what to do with the Windows installer"
      />
    ),
  },
  android: {
    kind: <FormattedMessage defaultMessage="Package (.apk)" description="Download page: what the Android file is" />,
    how: (
      <FormattedMessage
        defaultMessage="Open it on the phone and allow the browser to install apps when asked. It does not update itself: install the newer one over it."
        description="Download page: what to do with the Android package"
      />
    ),
  },
  macos: {
    kind: <FormattedMessage defaultMessage="Disk image (.dmg)" description="Download page: what the macOS file is" />,
    how: (
      <FormattedMessage
        defaultMessage="Open it and drag the app to Applications. For Apple silicon and Intel alike."
        description="Download page: what to do with the macOS disk image"
      />
    ),
  },
  linux: {
    kind: <FormattedMessage defaultMessage="AppImage" description="Download page: what the Linux file is" />,
    how: (
      <FormattedMessage
        defaultMessage="Make it executable (chmod +x) and run it. Nothing is installed; delete the file to remove it."
        description="Download page: what to do with the Linux AppImage"
      />
    ),
  },
};

function DownloadPage() {
  return (
    <div className="page-width grid gap-8 py-10">
      <header className="grid max-w-prose gap-3">
        <h1 className="text-2xl font-bold tracking-tight">
          <FormattedMessage defaultMessage="Download the app" description="Heading of the front page's app download card" />
        </h1>
        <p className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="The website shows a race; the app runs one — on a laptop or a phone at the finish, with the station plugged in, with or without the internet. Signing in is the same account everywhere."
            description="Download page: what the app is for"
          />
        </p>
      </header>
      {/* Asked of the server, so drawn in the browser: the builds change with every release. */}
      <ClientOnly fallback={null}>
        <Downloads />
      </ClientOnly>
      <p className="max-w-prose text-sm text-muted-foreground">
        <Link className={link} to="/compatibility">
          <FormattedMessage defaultMessage="What works where" description="Title of the compatibility page" />
        </Link>
      </p>
    </div>
  );
}

function Downloads() {
  const downloads = useAppDownloads();
  const builds = Array.isArray(downloads.data) ? downloads.data : [];
  const stores = builds.filter((build) => build.store);
  const files = builds.filter((build) => !build.store);
  if (downloads.isPending) return null;
  if (builds.length === 0) {
    return (
      <p className="max-w-prose rounded-md border border-border p-4">
        <FormattedMessage
          defaultMessage="<app>Salg-O</app> offers no downloads from here at the moment. Write to {mail} and we will send you one."
          description="Download page: shown where the deployment lists no builds"
          values={{
            app: () => <AppName />,
            mail: (
              <a className={link} href={`mailto:${CONTACT_EMAIL}`}>
                {CONTACT_EMAIL}
              </a>
            ),
          }}
        />
      </p>
    );
  }
  return (
    <>
      {stores.length > 0 ? (
        <Part
          title={<FormattedMessage defaultMessage="From a shop" description="Download page: heading over the app stores" />}
          note={
            <FormattedMessage
              defaultMessage="The simplest way: the shop installs it and keeps it up to date."
              description="Download page: why to prefer an app store"
            />
          }
        >
          <div className="grid max-w-2xl gap-2 sm:grid-cols-2">
            {stores.map((build) => (
              <StoreLink key={build.store} build={build} />
            ))}
          </div>
        </Part>
      ) : null}
      {files.length > 0 ? (
        <Part
          title={<FormattedMessage defaultMessage="The installer itself" description="Download page: heading over the direct downloads" />}
          note={
            <FormattedMessage
              defaultMessage="For a machine with no shop on it, or a copy to carry to the venue."
              description="Download page: when to take a direct download"
            />
          }
        >
          <ul className="grid max-w-2xl gap-3">
            {files.map((build) => (
              <FileRow key={build.platform} build={build} />
            ))}
          </ul>
        </Part>
      ) : null}
    </>
  );
}

function FileRow({ build }: { build: AppDownload }) {
  const known = PLATFORMS[build.platform];
  const file = FILES[build.platform];
  const size = humanSize(build);
  return (
    <li className="grid gap-3 rounded-xl border bg-card p-4 shadow-sm sm:grid-cols-[auto_1fr_auto] sm:items-center">
      <span className="hidden sm:block">{known ? known.logo("size-10") : null}</span>
      <div className="grid gap-1">
        <p className="font-medium">
          {known?.name ?? build.label}
          <span className="ml-2 text-sm font-normal text-muted-foreground">{file?.kind ?? build.label}</span>
        </p>
        <p className="text-sm text-muted-foreground tabular-nums">
          <BuildWhich build={build} />
          {size ? <> · {size}</> : null}
        </p>
        {file ? <p className="text-sm text-muted-foreground">{file.how}</p> : null}
        {build.sha256 ? (
          <p className="text-xs break-all text-muted-foreground">
            SHA-256: <code>{build.sha256}</code>
          </p>
        ) : null}
      </div>
      <a
        className={cn(buttonVariants({ variant: "default" }), "justify-self-start sm:justify-self-end")}
        href={downloadHref(build)}
        // A file, not a page: the router must not try to route it.
        download
      >
        <FormattedMessage defaultMessage="Download" description="Download page: the button that downloads one file" />
      </a>
    </li>
  );
}

function Part({ title, note, children }: { title: ReactNode; note: ReactNode; children: ReactNode }) {
  return (
    <section className="grid gap-3">
      <div>
        <h2 className="text-lg font-semibold tracking-tight">{title}</h2>
        <p className="text-sm text-muted-foreground">{note}</p>
      </div>
      {children}
    </section>
  );
}
