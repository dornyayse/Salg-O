import { environment } from "@/lib/environment";

/**
 * **What this page is running on**, as a short code the server records with every change
 * (`steel_event::audit::DEVICE_HEADER`) and the history shows beside who made it:
 *
 * * `app/windows`, `app/linux`, `app/macos` — the desktop app's own window;
 * * `app/android` — the APK;
 * * `venue/{browser}/{os}` — a browser reaching a machine at the venue (APP_HTTP);
 * * `web/{browser}/{os}` — a browser on the deployment.
 *
 * From the environment, which is known, and the user agent, which is a guess good enough to
 * say "Chrome on Android" and is never used to decide anything.
 */
export function deviceCode(): string {
  const agent = typeof navigator === "undefined" ? "" : navigator.userAgent;
  const os = /Android/i.test(agent)
    ? "android"
    : /iPhone|iPad|iPod/i.test(agent)
      ? "ios"
      : /Windows/i.test(agent)
        ? "windows"
        : /Mac OS X|Macintosh/i.test(agent)
          ? "macos"
          : /Linux|X11/i.test(agent)
            ? "linux"
            : "other";
  const browser = /Edg\//.test(agent)
    ? "edge"
    : /SamsungBrowser/.test(agent)
      ? "samsung"
      : /Firefox|FxiOS/.test(agent)
        ? "firefox"
        : /Chrome|CriOS/.test(agent)
          ? "chrome"
          : /Safari/.test(agent)
            ? "safari"
            : "browser";
  switch (environment()) {
    case "APP":
      return `app/${os}`;
    case "APP_MOBILE":
      return "app/android";
    case "APP_HTTP":
      return `venue/${browser}/${os}`;
    default:
      return `web/${browser}/${os}`;
  }
}
