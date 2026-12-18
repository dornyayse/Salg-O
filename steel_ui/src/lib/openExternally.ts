import { insideTauri } from "@/lib/environment";

/**
 * Opens a URL somewhere that is **not this page**.
 *
 * In a browser that is an ordinary new tab. Inside either of the app's webviews it is the
 * system browser, through Tauri's opener plugin, and the difference matters more than it
 * looks:
 *
 * * A plain link inside the app would navigate *the app*. On the pairing screen the page
 *   being replaced is the one waiting for the pairing to complete, so following the link
 *   would abandon the thing the link exists to finish.
 * * `target="_blank"` does not save it. The desktop build refuses every new window except
 *   the sign-in handoff (`on_new_window` in steel_app), and the Android build has no
 *   second window to give at all.
 * * On Android it is the whole point. Google will not sign anybody in from inside a
 *   webview whatever the origin, so the browser has to be a real one — see
 *   `auth/surface.ts` for why that is Google's decision and not something this code can
 *   route around.
 *
 * # Inside the app there is no fallback, on purpose
 *
 * There used to be: if the plugin failed, this called `window.open`. That reads as harmless
 * and is the opposite. Android's webview has no second window, so `window.open` **navigates
 * the app itself** — and the page it replaces is the one waiting for the thing the link
 * exists to finish. It cost a whole Google sign-in: the plugin refused (its URL scope was
 * never granted, only the command), the fallback ran, and the app's own page turned into
 * Google's, with the Android status bar over the top of it and no way back. The sign-in it
 * was waiting to complete was gone.
 *
 * So inside the app a failure is raised. The caller can say what happened; it cannot say
 * anything once its page has been replaced.
 */
export async function openExternally(url: string): Promise<void> {
  if (insideTauri()) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    // Deliberately unguarded. A rejection here means the capability's scope does not cover
    // this URL, which is a configuration mistake in `capabilities/default.json` and wants
    // fixing rather than papering over.
    await openUrl(url);
    return;
  }
  // A browser, where a new tab is exactly right and nothing is at risk of being replaced.
  window.open(url, "_blank", "noopener,noreferrer");
}
