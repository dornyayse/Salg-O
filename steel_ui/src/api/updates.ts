import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { can, environment, insideTauri } from "@/lib/environment";

import { rememberWhereIAm } from "@/lib/resumeAfterUpdate";

import { apis } from "./client";
import { type AppDownload, useAppDownloads } from "./downloads";

/**
 * Getting a newer copy of steel onto the thing somebody is looking at.
 *
 * There are two mechanisms here and they are not two implementations of one idea — they
 * are what each platform actually permits, and the difference is worth stating because it
 * decides what the interface may promise.
 *
 * **The desktop window replaces itself.** `tauri-plugin-updater` fetches a signed
 * installer, verifies it against the public key compiled into this build, runs it and
 * restarts. Nobody visits a download page and nobody hunts through a Downloads folder for
 * a file called `steel_0.3.11_x64-setup(2).exe`. The signature is the whole safety story:
 * the manifest and the installer are served from a public blob with no authentication in
 * front of them, so anybody who can write to that container could otherwise hand every
 * venue laptop in the country a program. A minisign key kept off that container is what
 * makes the container's contents merely *available* rather than *trusted*.
 *
 * **The Android app is updated by Google Play**, and offers nothing here: a Play app may not
 * replace itself any other way, nor point at a download that would (`docs/GOOGLE_PLAY.md`).
 *
 * **A venue browser is told, and handed a link**: it is looking at a machine it cannot
 * install software onto, so what it can usefully say is that the machine is behind.
 *
 * Both halves answer the same question — *is what I am running the current version* — and
 * they answer it from different places, which is why the version comparison lives here
 * once rather than inside each component.
 *
 * See `docs/AUTO_UPDATE.md` for how a release gets to the blob, and for the one ordering
 * that silently breaks all of this (signing the installer *after* signing the manifest).
 */

/** What the desktop updater found, flattened out of the plugin's own handle. */
export interface AvailableUpdate {
  version: string;
  /** Older than what runs: moving a testing machine back to production's version. */
  older?: boolean;
  /** Release notes, when the manifest carried any. */
  notes?: string;
  /** RFC3339, when the manifest carried one. */
  date?: string;
}

/**
 * Why there is nothing to say, when there is nothing to say.
 *
 * `unconfigured` is the interesting one and the reason this is not a boolean. A build made
 * by `tauri build` on somebody's laptop has no update endpoint — `tauri.updater.conf.json`
 * is merged in by the release workflow only — and the plugin reports that as a failure. A
 * developer's copy telling them every two hours that it could not check for updates is
 * noise that teaches people to ignore the banner that matters, so it is reported as a
 * distinct state and drawn as nothing at all.
 */
export type UpdateCheck =
  | { state: "unsupported" }
  | { state: "unconfigured" }
  | { state: "current"; channel: UpdateChannel }
  | { state: "available"; channel: UpdateChannel; update: AvailableUpdate }
  | { state: "failed"; error: string; channel?: UpdateChannel };

/**
 * The release line this machine follows: `stable`, what production runs, or `alpha` —
 * "testing" on the screen — every push to main. Chosen on the machine
 * (`steel_app::update_channel`); a build's own line is only the default.
 */
export type UpdateChannel = "stable" | "alpha";

/** Whether the plugin's complaint is "no endpoint" rather than "the endpoint said no". */
function readsAsUnconfigured(message: string): boolean {
  const lowered = message.toLowerCase();
  return (
    lowered.includes("updater is not configured") ||
    lowered.includes("no endpoint") ||
    lowered.includes("empty endpoints") ||
    // The permission is granted by `capabilities/desktop.json`, which is not applied on
    // Android — so a phone that somehow reached this path is told it is unsupported
    // rather than shown a failure it can do nothing about.
    lowered.includes("not allowed") ||
    lowered.includes("nowhere to update from") ||
    // A command this build does not have — not a channel with nothing published on it,
    // which is a failed check worth saying (`steel_app::update_channel`).
    (lowered.includes("not found") && lowered.includes("command"))
  );
}

/**
 * Ask the update endpoint whether this installation is behind.
 *
 * Imported dynamically so the module never enters a bundle that cannot use it. The
 * capability gate above is what makes that safe to rely on — see `can.updateItself`.
 */
export async function checkForUpdate(channel?: UpdateChannel): Promise<UpdateCheck> {
  if (!can.updateItself()) return { state: "unsupported" };
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    // The machine's own command, which knows which line it follows and may offer an older
    // build when that line is stable (`steel_app::update_channel`). Naming a channel stores it.
    const found = await invoke<{
      channel: UpdateChannel;
      current: string;
      available: { version: string; notes?: string | null; date?: string | null; older: boolean } | null;
      problem?: string | null;
    }>("update_channel_check", channel ? { channel } : {});
    if (found.problem) return { state: "failed", error: found.problem, channel: found.channel };
    if (!found.available) return { state: "current", channel: found.channel };
    return {
      state: "available",
      channel: found.channel,
      update: {
        version: found.available.version,
        notes: found.available.notes ?? undefined,
        date: found.available.date ?? undefined,
        older: found.available.older,
      },
    };
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    return readsAsUnconfigured(message)
      ? { state: "unconfigured" }
      : { state: "failed", error: message };
  }
}

/**
 * Moves this machine to another release line, and says what that line offers — the newest
 * build of it, older or not when the line is stable. Installing is still a separate press.
 */
export function useSetUpdateChannel() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (channel: UpdateChannel) => checkForUpdate(channel),
    onSuccess: (result) => queryClient.setQueryData(["app-update"], result),
  });
}

/**
 * The check, on a timer slow enough to be forgettable.
 *
 * Six hours, and not on window focus. A race lasts a morning, and an application that
 * re-checks every time somebody alt-tabs back to it would put a "restart to update" notice
 * on the screen of the person operating the finish, repeatedly, on the day. The point of
 * this feature is that a machine is current *before* race day, not that it nags during
 * one.
 */
export function useUpdateCheck() {
  return useQuery({
    queryKey: ["app-update"],
    enabled: can.updateItself(),
    queryFn: () => checkForUpdate(),
    staleTime: 6 * 60 * 60 * 1000,
    refetchInterval: 6 * 60 * 60 * 1000,
    refetchOnWindowFocus: false,
    retry: false,
  });
}

/**
 * Which races this machine is the master of, right now.
 *
 * The gate on installing. An update restarts the process, and restarting the process at a
 * race is not a neutral act: the lease itself survives (it has a TTL, and the machine
 * re-claims it on the way back up), but the serial port to the station is dropped, the
 * queue it was applying stops being applied, and whoever is typing into the window loses
 * the window. So the install is never automatic and the confirmation names what is
 * running. See `steel_event::master_http::races_running_here`.
 */
export function useRacesRunningHere() {
  return useQuery({
    queryKey: ["machine-races"],
    enabled: can.updateItself() || can.updateFromPlay(),
    queryFn: async () => {
      const { data } = await apis.local.get<{
        total: number;
        races: { id: string; name: string; slug: string }[];
      }>("/api/machine/races");
      // A machine on an older build has no such route and answers with the SPA's own
      // HTML. Treating that as "nothing running" would drop the guard silently on exactly
      // the machines most likely to be updated, so it is read as unknown and the caller
      // asks for confirmation anyway.
      return typeof data === "object" && data !== null && typeof data.total === "number"
        ? data
        : { total: 1, races: [] };
    },
    staleTime: 30 * 1000,
    retry: false,
  });
}

/**
 * Download the update, install it, and restart into it.
 *
 * There is no progress reporting and that is deliberate for now: the installer runs in
 * `passive` mode and puts its own progress bar on the screen, so a second one here would
 * be two bars disagreeing about the same download.
 *
 * Nothing runs after the install: the machine restarts into the new build
 * (`steel_app::update_channel`), so the promise does not resolve and the component is gone
 * before it could.
 */
export function useInstallUpdate() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      rememberWhereIAm();
      // Downloads what the chosen line offers, installs it and restarts into it.
      await invoke("update_channel_install");
    },
    onError: () => queryClient.invalidateQueries({ queryKey: ["app-update"] }),
  });
}

/**
 * The version this copy of the frontend is running inside.
 *
 * Three different questions wearing one name, which is why it is a function rather than a
 * constant:
 *
 * - **On a machine** (the window, a browser pointed at it, or the Android app over its own
 *   server) the answer is that machine's `/api/version` — the program that would be
 *   replaced. On the phone that server is the APK, so it answers for itself.
 * - **In the Android app before its server has answered** `/api` is the cloud, whose
 *   version is somebody else's, so the APK's own version comes from Tauri instead. That is
 *   what the bridge check below is for; see `lib/environment.ts` on why the phone reads as
 *   ONLINE until it has been served.
 * - **In a browser on the deployment** there is nothing installed to be out of date, so
 *   there is no answer and nothing is shown.
 */
async function installedVersion(): Promise<string | null> {
  if (environment() !== "ONLINE") {
    const { data } = await apis.local.get<{ version?: string }>("/api/version");
    return typeof data?.version === "string" ? data.version : null;
  }
  if (insideTauri()) {
    const { getVersion } = await import("@tauri-apps/api/app");
    return await getVersion();
  }
  return null;
}

/** Whether `offered` is a strictly newer release than `installed`. */
export function isNewer(offered: string, installed: string): boolean {
  const parts = (v: string) =>
    v
      .split("+")[0]
      .split("-")[0]
      .split(".")
      .map((n) => Number.parseInt(n, 10) || 0);
  const [a, b] = [parts(offered), parts(installed)];
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) {
    const left = a[i] ?? 0;
    const right = b[i] ?? 0;
    if (left !== right) return left > right;
  }
  // Equal releases: a prerelease is older than the release it came from, so an alpha
  // running against a stable of the same number is behind and should be told so.
  const prerelease = (v: string) => v.split("+")[0].includes("-");
  return prerelease(installed) && !prerelease(offered);
}

/** A build worth telling somebody about, or `null`. */
export interface NewerBuild {
  download: AppDownload;
  installed: string;
}

/**
 * The download-and-tap path: is the build this deployment offers newer than the one this
 * device is running?
 *
 * Used where there is no updater: a helper's browser on the venue network. It costs nothing
 * extra: `/api/app/downloads` is already asked for by the download page and already carries
 * the version on offer.
 *
 * Deliberately silent where it cannot be right, and there are now three such cases: a
 * deployment that offers no build, a page with nothing installed behind it, and — the one
 * worth knowing about — **a deployment pointed at a rolling channel**.
 *
 * That last one is the ordinary configuration today. `.../alpha/steel.apk` is whatever the
 * last push produced, so the server does not report a version for it (see
 * `steel_event::downloads`) and there is nothing here to compare against. The banner then
 * does not appear: a phone is not told it is behind, and it is not told it is current
 * either. Saying "an update is available" every time somebody opens the app, because the
 * comparison could not be made, would be the worse failure — it is the shape of notice
 * people learn to dismiss without reading.
 *
 * The fix, when it is wanted, is for the server to learn which build is behind a channel —
 * a small fetch of that channel's manifest — rather than for this function to guess.
 */
export function useNewerBuildOnOffer(platform: string): NewerBuild | null {
  const downloads = useAppDownloads("online");
  const installed = useQuery({
    queryKey: ["installed-version", environment()],
    queryFn: installedVersion,
    staleTime: Infinity,
    retry: false,
  });

  const offered = downloads.data?.find((d) => d.platform === platform);
  if (!offered?.version || !installed.data) return null;
  if (!isNewer(offered.version, installed.data)) return null;
  return { download: offered, installed: installed.data };
}

/** What Google Play says about this phone's copy — mirrors `tauri_plugin_play_update::Check`. */
export interface PlayCheck {
  state: "not_from_play" | "current" | "available" | "downloading" | "downloaded";
  version_code?: number;
  downloaded_bytes?: number;
  total_bytes?: number;
}

/**
 * Has Google Play a newer version for this phone's user? Play decides, track included, so an
 * internal tester is offered the internal build. Asked every six hours, and every three
 * seconds while a download is under way so its progress and its end are seen.
 */
export function usePlayUpdateCheck() {
  return useQuery({
    queryKey: ["play-update"],
    enabled: can.updateFromPlay(),
    queryFn: async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<PlayCheck>("play_update_check");
    },
    staleTime: 6 * 60 * 60 * 1000,
    refetchInterval: (query) =>
      query.state.data?.state === "downloading" ? 3000 : 6 * 60 * 60 * 1000,
    refetchOnWindowFocus: true,
    retry: false,
  });
}

/** Play's own sheet, then the download in the background. */
export function useStartPlayUpdate() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<boolean>("play_update_start");
    },
    onSettled: () => void queryClient.invalidateQueries({ queryKey: ["play-update"] }),
  });
}

/** Install what was downloaded. Android restarts the app, so on success this never resolves. */
export function useCompletePlayUpdate() {
  return useMutation({
    mutationFn: async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      rememberWhereIAm();
      await invoke("play_update_complete");
    },
  });
}
