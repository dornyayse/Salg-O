/**
 * Extra windows on the desktop app, and the rule that keeps them honest.
 *
 * A race is operated on two screens at once — the start list on one, the download tent's
 * results on the other — and that is what a desktop app can offer that a browser tab
 * cannot: real windows, side by side, without one stealing the other's place.
 *
 * # Several events at once, and what makes that safe
 *
 * This used to refuse a window for a *different* event while any were up, and the reason
 * was a real one: two races side by side look identical — both a list of names against a
 * list of times — and a punch typed into the wrong one is discovered hours later.
 *
 * The refusal is gone, because running two races from one machine is a thing clubs do and
 * refusing it did not stop them; it sent them to two copies of the application, which the
 * database will not allow, or to a second laptop. What replaces it is the thing the
 * refusal was standing in for: **every window says which race it is showing, in its
 * title**, and says which page of it (`lib/windowTitle.ts`). The window bar is where
 * somebody looks when they have two of something, and until now every window of this
 * application was called "steel".
 *
 * That is a weaker guarantee than a refusal and it is worth being honest about: a title
 * is read by somebody who looks up, and the person typing a punch is looking down. If
 * mis-entry between two open races ever shows up in a real event, the answer is to make
 * the *page* carry the race's identity where the typing happens, not to bring back a rule
 * that was routed around.
 *
 * # Where it applies
 *
 * Desktop Tauri only. Android has no second window — a phone moves between sections through
 * the drawer behind the bar's menu instead — and a browser has its own tabs, which are
 * outside this application's control and already carry the event in the address.
 */

import { useHydrated } from "@/lib/useHydrated";
import { useIntl } from "react-intl";
import { can } from "@/lib/environment";
import { APP_NAME } from "@/lib/brand";

/** The label every window of one event shares a prefix with. */
const PREFIX = "event-";

interface TauriWindowApi {
  getAllWebviewWindows(): Promise<{ label: string; setFocus(): Promise<void> }[]>;
  WebviewWindow: new (
    label: string,
    options: Record<string, unknown>,
  ) => { once(event: string, handler: (payload: unknown) => void): Promise<unknown> };
}

/**
 * Whether this build can open a window at all.
 *
 * `can.openWindows()` is APP, which is already the whole condition: the desktop window,
 * with a machine behind it. This used to test the Tauri bridge and then exclude Android by
 * user agent — a second place that knew Android was special, kept in step with the first by
 * hand. The environment resolves Android to ONLINE for its own reasons (no machine, no
 * server, no lease), so the exclusion falls out rather than being restated.
 */
export function canOpenWindows(): boolean {
  return can.openWindows();
}

async function api(): Promise<TauriWindowApi | null> {
  try {
    // Imported at the point of use so a browser build never pulls the Tauri module in.
    return (await import("@tauri-apps/api/webviewWindow")) as unknown as TauriWindowApi;
  } catch {
    return null;
  }
}

/**
 * Opens another window on `eventId`, or says why it will not.
 *
 * Returns the label it opened, or a reason. The caller shows the reason: refusing
 * silently would look like a broken button.
 */
export async function openEventWindow(
  eventId: string,
): Promise<{ ok: true; label: string } | { ok: false; reason: "unavailable" }> {
  const tauri = await api();
  if (!tauri) return { ok: false, reason: "unavailable" };

  const existing = await tauri.getAllWebviewWindows();
  const mine = existing.filter((held) => held.label.startsWith(`${PREFIX}${eventId}-`));
  const label = `${PREFIX}${eventId}-${mine.length + 1}`;

  new tauri.WebviewWindow(label, {
    // The same route this window is on: a second window is another view of one event,
    // not a different application.
    //
    // Absolute, against *this* window's origin, rather than the relative path this used
    // to pass. Tauri resolves a relative one against the frontend the application was
    // configured with — the dev server in a debug build, `tauri.localhost` in a release
    // — and neither is where this window is: it moved itself onto the server the app is
    // running (`auth/appOrigin.ts`). A window on another origin is a different browser
    // as far as the session is concerned, so the copy opened here would come up signed
    // out, without the app's page marker, talking to the wrong API base.
    url: new URL(`/events/${eventId}`, window.location.origin).toString(),
    title: APP_NAME,
    width: 1024,
    height: 768,
  });
  return { ok: true, label };
}

/**
 * Opening a window on an event, and the sentence to show when it is refused.
 *
 * Shared by the button inside an event and the events list's right-click menu, so the two
 * cannot come to disagree about *when* a window is refused or about how that is worded.
 * Each shows the sentence its own way — the button has a line beside it, the list has
 * nowhere to put one — which is why this hands back the text instead of displaying it.
 *
 * `available` is false everywhere but the desktop app, and is settled in an effect rather
 * than during render: it asks what the window object contains, and a server-rendered pass
 * has no window to ask.
 */
export function useEventWindowOpener() {
  const intl = useIntl();
  // Asked of the live page only: the prerendered one has no window to ask.
  const available = useHydrated() && canOpenWindows();

  /** Opens a window, or returns why it did not. */
  const open = async (eventId: string): Promise<string | null> => {
    const result = await openEventWindow(eventId);
    if (result.ok) return null;
    return intl.formatMessage({
      defaultMessage: "This build cannot open another window.",
      description: "Why a second window is unavailable",
    });
  };

  return { available, open };
}
