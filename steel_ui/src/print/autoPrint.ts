import * as React from "react";

/**
 * Whether this machine prints a slip for every card it reads.
 *
 * **Per machine, not per event and not per person.** It is a property of the desk: this
 * laptop has the printer with the till roll in it and that one does not, and the same
 * organiser signing in on both wants different answers. So it lives in local storage
 * beside the column layouts and the refresh interval, which are settings of the same kind.
 *
 * **On by default**: a desk that chose a printer chose it to print, and with none chosen
 * nothing prints whatever this says. It was off while a browser's only printer was its print
 * dialog, one per card; that dialog is no longer offered (`PrinterCard`). Switched off, it is
 * remembered as off (`"0"`); nothing stored, and the older `"1"`, are on.
 *
 * It only ever applies to reads **this page stored**, which is the same rule the assign
 * prompt follows (`api/readoutArrivals.ts`): the machine that read the card is the machine
 * with the paper in it.
 *
 * The switch is in the event bar, beside the printer itself (`components/PrinterPill`), and
 * the listener that acts on it is mounted there too. It used to be a tick box on the
 * mikrosprint's round page, which made automatic printing a feature of one format by
 * accident: every other kind of race had the setting, the printer and no way to reach either.
 */

const KEY = "steel.autoprint";

function read(): boolean {
  if (typeof window === "undefined") return true;
  try {
    return window.localStorage.getItem(KEY) !== "0";
  } catch {
    // Private browsing, or storage turned off: as if nothing was said.
    return true;
  }
}

const listeners = new Set<() => void>();

export function setAutoPrint(on: boolean) {
  try {
    if (on) window.localStorage.removeItem(KEY);
    else window.localStorage.setItem(KEY, "0");
  } catch {
    // As above: the switch simply does not stick, which is visible and harmless.
  }
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  // The desktop app opens a window per race, and this is a property of the *machine* — so
  // turning it on in one window has to show in the other, rather than the second window
  // claiming it is off until somebody reloads it. `storage` fires in every document of the
  // origin except the one that made the change, which has already been told directly.
  const fromAnotherWindow = (event: StorageEvent) => {
    if (event.key === null || event.key === KEY) listener();
  };
  window.addEventListener("storage", fromAnotherWindow);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", fromAnotherWindow);
  };
}

export function useAutoPrint(): boolean {
  return React.useSyncExternalStore(subscribe, read, () => true);
}
