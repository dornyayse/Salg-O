import type { SiCard } from "@/api/station";
import { can } from "@/lib/environment";

/**
 * Writing to an SI card: the one thing this frontend does that is not an HTTP request.
 *
 * Everything else here is a route, deliberately, because the whole point of a venue
 * machine is that the phones and laptops around it get the same screens. This must not be
 * one of those things. It changes **somebody's property** rather than a database — a card
 * is carried away afterwards and used at other people's events — and it exists for
 * rehearsal rather than for a race.
 *
 * So it goes over Tauri's IPC bridge, which only the application's own window can speak.
 * There is no route for a phone on the venue network to find and no port to reach it on;
 * the window is the whole of the access control, and the window is on the machine the
 * cable is plugged into.
 */

/** One punch to write: which control, at what time of day. */
export interface DemoPunch {
  code: number;
  /** Seconds since midnight, as the card stores it. */
  seconds: number;
}

/**
 * Whether this is the desktop application's own window, on a machine with a station.
 *
 * Not `servedByApp()`, which is true for **every** device the machine serves — a phone at
 * the start is on an app-served page and must not be offered this. And not a bare Tauri
 * check either, which was the first version of this: the Android app is also a Tauri
 * webview, `write_demo_punches` is registered for every target, and a phone has no
 * station — so that offered a button that invokes a command with no hardware behind it.
 *
 * `can.writeToACard()` is APP, which is the window *and* a machine behind it. See
 * `docs/FRONTEND_ENVIRONMENTS.md` for why those are two different questions.
 */
export function inThisWindowOnly(): boolean {
  return can.writeToACard();
}

/** Puts a run on the card sitting on this machine's station, and returns what it holds. */
export async function writeDemoPunches(punches: DemoPunch[]): Promise<SiCard> {
  const { invoke } = await import("@tauri-apps/api/core");
  return await invoke<SiCard>("write_demo_punches", { punches });
}
