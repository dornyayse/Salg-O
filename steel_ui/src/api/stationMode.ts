import * as React from "react";

/**
 * What a card on this device's reader is for: reading a run out at the finish, or ticking a
 * runner off at the start.
 *
 * One reader, two jobs on a race day — the box in the finish tent reads cards out; the same
 * kind of box at the start, earlier in the morning, only has to say "this card is here".
 * Per device, like the choice of reader and printer: the laptop at the start and the one at
 * the finish are doing different things to the same event.
 */
export type StationMode = "readout" | "start";

const REMEMBERED = "steel.station.mode";
let mode: StationMode | undefined;
const listeners = new Set<() => void>();

export function stationMode(): StationMode {
  if (mode !== undefined) return mode;
  try {
    mode = localStorage.getItem(REMEMBERED) === "start" ? "start" : "readout";
  } catch {
    mode = "readout";
  }
  return mode;
}

export function setStationMode(next: StationMode) {
  mode = next;
  try {
    if (next === "start") localStorage.setItem(REMEMBERED, "start");
    else localStorage.removeItem(REMEMBERED);
  } catch {
    // Held for this page if it cannot be remembered.
  }
  for (const listener of listeners) listener();
}

export function useStationMode(): StationMode {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      return () => {
        listeners.delete(onChange);
      };
    },
    stationMode,
    () => "readout",
  );
}
