import { useSyncExternalStore } from "react";

/**
 * Whether the Bluetooth printer this page drives is connected — on its own, so the printer
 * pill can colour itself without loading the Web Bluetooth code (`webBlePrinter.ts`), which
 * writes it.
 */
export interface BluetoothPrinterState {
  /** A printer connected on this page since it loaded, connected now or not. */
  name: string | null;
  connected: boolean;
  connecting: boolean;
  error: string | null;
}

let state: BluetoothPrinterState = { name: null, connected: false, connecting: false, error: null };
const listeners = new Set<() => void>();

export function bluetoothPrinterState(): BluetoothPrinterState {
  return state;
}

export function setBluetoothPrinterState(patch: Partial<BluetoothPrinterState>) {
  state = { ...state, ...patch };
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useBluetoothPrinter(): BluetoothPrinterState {
  return useSyncExternalStore(subscribe, bluetoothPrinterState, bluetoothPrinterState);
}
