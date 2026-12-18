import type { Bluetooth } from "@/api/readerBtWeb";
import { can } from "@/lib/environment";

/**
 * Whether this page could reach a SPORTident Reader BT, and why not — on its own, so a screen can
 * ask without loading the Bluetooth client (`api/readerBtWeb`) and its WebAssembly, which are
 * imported only where a reader can actually be used.
 */
export function bluetooth(): Bluetooth | undefined {
  return (navigator as unknown as { bluetooth?: Bluetooth }).bluetooth;
}

/** Why this page cannot reach a Reader BT, or null when it can. */
export function readerBtUnavailable(): "insecure" | "unsupported" | "app" | null {
  if (typeof window === "undefined") return "unsupported";
  if (!can.useWebBluetooth()) return "app";
  if (!window.isSecureContext) return "insecure";
  return bluetooth() ? null : "unsupported";
}
