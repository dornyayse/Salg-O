import { ArrowUpCircleIcon, XIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  useCompletePlayUpdate,
  useInstallUpdate,
  useNewerBuildOnOffer,
  usePlayUpdateCheck,
  useRacesRunningHere,
  useStartPlayUpdate,
  useUpdateCheck,
} from "@/api/updates";
import { useConfirmInstall } from "@/components/AppUpdateCard";
import { Button } from "@/components/ui/button";
import { can, environment } from "@/lib/environment";

/**
 * Says that a newer build exists, where the application cannot fetch one itself — which is
 * now one surface: **a browser on the venue network.** It is looking at a machine it cannot
 * install anything onto, so it cannot offer a button — but the person holding the phone is
 * often standing next to the laptop, and "that machine is two versions behind" is worth
 * knowing before the race rather than after it.
 *
 * The desktop window installs its own, from the banner further down. The Android app asks
 * Google Play, the one way a Play app may update (`PlayUpdateBanner`, `docs/GOOGLE_PLAY.md`).
 * A browser on the deployment gets nothing, having nothing installed to be out of date.
 *
 * Version comparison only — it never says a build is *required*. The deployment's answer
 * comes from `STEEL_APP_DOWNLOAD_VERSION`, which an operator sets, so being wrong about
 * it should cost a dismissible line and not a blocked screen.
 */
export function UpdateBanner() {
  if (can.updateItself()) return <DesktopUpdateBanner />;
  if (can.updateFromPlay()) return <PlayUpdateBanner />;
  return <VenueBrowserBanner />;
}

function VenueBrowserBanner() {
  const show = environment() === "APP_HTTP";
  const newer = useNewerBuildOnOffer("windows");
  if (!show || !newer) return null;

  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-primary/10 px-4 py-2 text-sm lg:px-6">
      <ArrowUpCircleIcon className="size-4 shrink-0" aria-hidden />
      <span className="font-medium">
        <FormattedMessage
          defaultMessage="This machine is running <app>Salg-O</app> {installed}; {version} is available."
          description="Banner telling a venue browser that the machine it is pointed at is behind"
          values={{ version: newer.download.version, installed: newer.installed }}
        />
      </span>
      {/* No button. The installer would land on the phone, which cannot run it, and the
          machine that needs it is the one across the room — so what is useful here is the
          fact, not a download. */}
      <span className="text-muted-foreground">
        <FormattedMessage
          defaultMessage="Update it from the application on that machine, under Local network."
          description="Where to actually perform the update a venue browser is reporting"
        />
      </span>
    </div>
  );
}

/** The version somebody said "later" to — that one is not offered again; the next one is. */
const LATER_KEY = "steel.update.later";

function laterFor(): string | null {
  try {
    return localStorage.getItem(LATER_KEY);
  } catch {
    return null;
  }
}

/**
 * A newer desktop build, installed from the bar on any screen — the same updater as the card
 * on the local-network page (`AppUpdateCard`), which only somebody setting a venue up passes.
 *
 * Drawn whenever a newer build is found, with the reason in place of the
 * button while this machine runs a race. **Not hidden when that is unknown** — the question
 * needs somebody signed in, and hiding then kept the banner from a machine nobody could sign in
 * on; the install asks first anyway, naming the risk. "Later" puts that version away; a newer
 * one is offered again.
 */
function DesktopUpdateBanner() {
  const intl = useIntl();
  const check = useUpdateCheck();
  const running = useRacesRunningHere();
  const install = useInstallUpdate();
  const confirmInstall = useConfirmInstall();
  const [later, setLater] = useState(laterFor);

  const found = check.data?.state === "available" ? check.data.update : null;
  if (!found || later === found.version) return null;
  const busy = running.data?.total ?? 0;
  const names = running.data?.races.map((race) => race.name).join(", ") ?? "";

  const putAway = () => {
    try {
      localStorage.setItem(LATER_KEY, found.version);
    } catch {
      // Remembered for this window only, then.
    }
    setLater(found.version);
  };

  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-primary/10 px-4 py-2 text-sm lg:px-6">
      <ArrowUpCircleIcon className="size-4 shrink-0" aria-hidden />
      <span className="font-medium">
        <FormattedMessage
          defaultMessage="<app>Salg-O</app> {version} is available."
          description="Banner telling the desktop app a newer build is ready to install"
          values={{ version: found.version }}
        />
      </span>
      {busy > 0 ? (
        <span className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="Install it after the race: this machine is running {names}."
            description="Why the desktop app will not update while it is the master of a race"
            values={{ names: names || busy }}
          />
        </span>
      ) : (
        <Button
          size="sm"
          variant="outline"
          loading={install.isPending}
          onClick={async () => {
            if (await confirmInstall(found.version)) install.mutate();
          }}
        >
          {install.isPending ? (
            <FormattedMessage defaultMessage="Installing…" description="Update button while the installer is downloading and running" />
          ) : (
            <FormattedMessage defaultMessage="Install and restart" description="Button that installs an application update" />
          )}
        </Button>
      )}
      {install.error ? (
        <span className="text-destructive">
          <FormattedMessage
            defaultMessage="Not installed: {error}"
            description="Why the desktop update did not install"
            values={{ error: install.error instanceof Error ? install.error.message : String(install.error) }}
          />
        </span>
      ) : null}
      <button
        type="button"
        className="ml-auto cursor-pointer text-muted-foreground hover:text-foreground"
        aria-label={intl.formatMessage({ defaultMessage: "Later", description: "Puts the desktop update banner away until the next version" })}
        title={intl.formatMessage({ defaultMessage: "Later", description: "Puts the desktop update banner away until the next version" })}
        onClick={putAway}
      >
        <XIcon className="size-4" aria-hidden />
      </button>
    </div>
  );
}

/** The Play version somebody said "later" to; a newer one is offered again. */
const PLAY_LATER_KEY = "steel.play-update.later";

/**
 * A newer version on Google Play, for this phone's user (an internal tester is offered the
 * internal build). Downloaded in the background on one press, through Play's own sheet, then
 * installed on a second — which restarts the app, so it waits while this phone runs a race,
 * like the desktop's. Silent on a copy not installed from Play.
 */
function PlayUpdateBanner() {
  const intl = useIntl();
  const check = usePlayUpdateCheck();
  const running = useRacesRunningHere();
  const start = useStartPlayUpdate();
  const complete = useCompletePlayUpdate();
  const [later, setLater] = useState<string | null>(() => {
    try {
      return localStorage.getItem(PLAY_LATER_KEY);
    } catch {
      return null;
    }
  });

  const found = check.data;
  if (!found || found.state === "current" || found.state === "not_from_play") return null;
  const code = String(found.version_code ?? "");
  if (found.state === "available" && later === code) return null;
  const busy = running.data?.total ?? 0;
  const names = running.data?.races.map((race) => race.name).join(", ") ?? "";
  const error = start.error ?? complete.error;
  const percent =
    found.state === "downloading" && found.total_bytes
      ? Math.round(((found.downloaded_bytes ?? 0) / found.total_bytes) * 100)
      : null;

  const putAway = () => {
    try {
      localStorage.setItem(PLAY_LATER_KEY, code);
    } catch {
      // Remembered for this session only, then.
    }
    setLater(code);
  };

  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b bg-primary/10 px-4 py-2 text-sm lg:px-6">
      <ArrowUpCircleIcon className="size-4 shrink-0" aria-hidden />
      <span className="font-medium">
        {found.state === "available" ? (
          <FormattedMessage
            defaultMessage="A newer <app>Salg-O</app> is on Google Play."
            description="Banner telling the Android app that Google Play has a newer version"
          />
        ) : found.state === "downloading" ? (
          <FormattedMessage
            defaultMessage="Downloading the update{percent}…"
            description="Banner while Google Play downloads the Android update"
            values={{ percent: percent === null ? "" : ` (${percent}%)` }}
          />
        ) : (
          <FormattedMessage
            defaultMessage="The update is downloaded."
            description="Banner when the Android update is ready to install"
          />
        )}
      </span>
      {found.state === "available" ? (
        <Button size="sm" variant="outline" loading={start.isPending} onClick={() => start.mutate()}>
          <FormattedMessage defaultMessage="Update" description="Button that starts downloading the Android update from Google Play" />
        </Button>
      ) : found.state === "downloaded" ? (
        busy > 0 ? (
          <span className="text-muted-foreground">
            <FormattedMessage
              defaultMessage="Install it after the race: this phone is running {names}."
              description="Why the Android app will not install its update while it is the master of a race"
              values={{ names: names || busy }}
            />
          </span>
        ) : (
          <Button size="sm" variant="outline" loading={complete.isPending} onClick={() => complete.mutate()}>
            <FormattedMessage defaultMessage="Install and restart" description="Button that installs an application update" />
          </Button>
        )
      ) : null}
      {error ? (
        <span className="text-destructive [overflow-wrap:anywhere]">
          <FormattedMessage
            defaultMessage="Not updated: {error}"
            description="Why the Android update did not go ahead"
            values={{ error: error instanceof Error ? error.message : String(error) }}
          />
        </span>
      ) : null}
      {found.state === "available" ? (
        <button
          type="button"
          className="ml-auto cursor-pointer text-muted-foreground hover:text-foreground"
          aria-label={intl.formatMessage({ defaultMessage: "Later", description: "Puts the desktop update banner away until the next version" })}
          title={intl.formatMessage({ defaultMessage: "Later", description: "Puts the desktop update banner away until the next version" })}
          onClick={putAway}
        >
          <XIcon className="size-4" aria-hidden />
        </button>
      ) : null}
    </div>
  );
}
