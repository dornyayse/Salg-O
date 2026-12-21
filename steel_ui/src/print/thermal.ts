/**
 * The thermal printer this device prints slips on, if it has one.
 *
 * # Why per race and per browser
 *
 * A slip printer belongs to *one* phone or laptop — paired over Bluetooth on a phone,
 * installed as a queue on a computer — so the choice lives in this browser's own storage and
 * nothing about it syncs: two helpers with two phones at two ends of a finish each choose
 * their own. It is also kept **per race**, so a demo printer picked for a practice race does
 * not follow somebody into the real one, and a race opened for the first time here prints
 * through the browser until a printer is chosen for it (`raceKey`).
 *
 * # Why the address and not the name
 *
 * Every one of these printers is called "BlueTooth Printer". The address is what distinguishes
 * two of them, and it is also stable across re-pairing, which the name is not.
 */

import { disconnectPagePrinter, PAGE_PRINTERS, pagePrinterKind, printOnPagePrinter } from "./pagePrinter";
import { notePaper } from "./lastPrint";
import * as React from "react";

import { can } from "@/lib/environment";

import { docToEscPos } from "./docToEscPos";
import { slipToEscPos, type SlipLabels } from "./escpos";
import { DEMO_PRINTER, isDemoMirrored, printOnScreen } from "./demoPrinter";
import { raceKey } from "./raceScope";
import { PRINTER_ADDRESS_KEY, PRINTER_NAME_KEY } from "./printerProfileMatch";
import type { SlipData } from "./render";
import type { Slip } from "./template";

/** Where the chosen printer is remembered, under the race's key — see the header. */
const REMEMBERED = PRINTER_ADDRESS_KEY;

export interface ThermalPrinter {
  address: string;
  name: string;
  /** It names itself a SPORTident printer; listed first. */
  sportident?: boolean;
}

/**
 * Whether this surface can reach a Bluetooth printer at all.
 *
 * **The phone.** This used to ask `can.writeToACard()` — "there is a bridge and a machine" —
 * which is one surface too wide: the thing that answers is `tauri-plugin-bt-print`, and that
 * is Android's alone. On the desktop its `printers()` returns `NotThisPlatform`, so the
 * picker asked, was refused, and showed an empty list under advice about Bluetooth settings
 * that had nothing to do with the machine it was on.
 *
 * Named through `can` rather than tested here so a new surface has to say what it means —
 * see `lib/environment.ts`, where the four answers are, and `scripts/check-environments.mjs`,
 * which refuses a capability that does not say what it is everywhere.
 */
export function canPrintThermally(): boolean {
  return can.printThermally();
}

/**
 * The choice, cached and watchable.
 *
 * Cached because it is read on the path a card takes — every slip asks — and watchable
 * because the pill in the bar has to change the moment somebody picks a printer in the
 * dialog behind it. Keyed by the race it was read for, so moving to another race reads again.
 */
let cached: { key: string; value: string | null } | undefined;
const listeners = new Set<() => void>();

/**
 * The choice "the browser's print dialog", stored like a printer so it can be told apart from
 * no choice at all — which is **no printing**: a desk that prints is set up to, and one that
 * never asked for paper is not interrupted by a dialog per card. Not an address any platform
 * could name (a Bluetooth address or a Windows queue never has a colon-prefixed scheme).
 */
export const BROWSER_PRINTER = "browser:dialog";
/**
 * A BLE thermal printer connected by this page over Web Bluetooth (`print/webBlePrinter.ts`).
 * The choice is remembered; the connection is not — the browser forgets the device on reload.
 */
export const BLUETOOTH_PRINTER = PAGE_PRINTERS.bluetooth;
/** A printer on a serial port — a paired Bluetooth Classic one, a COM port — over Web Serial. */
export const SERIAL_PRINTER = PAGE_PRINTERS.serial;
/** A printer on a cable, over WebUSB. */
export const USB_PRINTER = PAGE_PRINTERS.usb;

/** The printer this browser was told to use for this race, or nothing. */
export function rememberedPrinter(): string | null {
  const key = raceKey(REMEMBERED);
  // Off a race nothing prints, and nothing has been chosen.
  if (!key) return null;
  if (cached?.key === key) return cached.value;
  let value: string | null = null;
  try {
    value = localStorage.getItem(key);
  } catch {
    // Private browsing, or storage turned off: no choice, which is no printing.
  }
  cached = { key, value };
  return value;
}

/** Where the chosen printer's name is kept, beside its address — for the event bar to say. */
const REMEMBERED_NAME = PRINTER_NAME_KEY;

/**
 * The chosen printer's name as it was when chosen, for showing — never for finding it, which
 * is the address's job (see the header). `null` when none was recorded: a choice made before
 * names were kept, or none at all.
 */
export function rememberedPrinterName(): string | null {
  const key = raceKey(REMEMBERED_NAME);
  if (!key) return null;
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Choose one for this race ([`BROWSER_PRINTER`] for the browser's dialog), or `null` for none. */
export function rememberPrinter(address: string | null, name?: string | null) {
  const key = raceKey(REMEMBERED);
  const nameKey = raceKey(REMEMBERED_NAME);
  if (!key || !nameKey) return;
  // A printer the page was driving another way is let go: the three share one state, and a
  // port left open would be shown as the new choice's connection.
  const was = pagePrinterKind(rememberedPrinter());
  if (was && was !== pagePrinterKind(address)) void disconnectPagePrinter(was);
  cached = { key, value: address };
  try {
    if (address && name) localStorage.setItem(nameKey, name);
    else localStorage.removeItem(nameKey);
    if (address) localStorage.setItem(key, address);
    else localStorage.removeItem(key);
  } catch {
    // Not being able to remember it is not a reason to refuse to use it: the choice holds
    // for as long as this page is open, which is the afternoon.
  }
  for (const listener of listeners) listener();
}

/** The chosen printer, for a component that draws whether there is one. */
export function useChosenPrinter(): string | null {
  return React.useSyncExternalStore(
    (onChange) => {
      listeners.add(onChange);
      // A second window of the desktop app on the same race is the same browser, so a
      // choice made in one has to appear in the other. The cache above is what would
      // otherwise keep it stale for as long as that window stayed open.
      const fromAnotherWindow = (event: StorageEvent) => {
        if (event.key !== null && !event.key.startsWith(REMEMBERED)) return;
        cached = undefined;
        onChange();
      };
      window.addEventListener("storage", fromAnotherWindow);
      return () => {
        listeners.delete(onChange);
        window.removeEventListener("storage", fromAnotherWindow);
      };
    },
    rememberedPrinter,
    // The server does not know what this device is paired with, and saying "none" is what
    // every surface without a bridge answers anyway.
    () => null,
  );
}

/** Printers this device can reach, from the platform: pairings on a phone, queues on Windows. */
export async function pairedPrinters(): Promise<ThermalPrinter[]> {
  if (!canPrintThermally()) return [];
  const { invoke } = await import("@tauri-apps/api/core");
  return await invoke<ThermalPrinter[]>("list_printers");
}

/**
 * Print a slip on the remembered printer.
 *
 * Returns whether it went — `false` means there is nothing set up here, which is the caller's
 * cue to fall back to the browser. A printer that is set up and *fails* throws instead: the
 * whole reason this exists is that the browser's own printing failed silently, and repeating
 * that would be a poor lesson to have learnt.
 */
export async function printSlipThermally(
  data: SlipData,
  labels?: SlipLabels,
  slip?: Slip,
): Promise<boolean> {
  const address = rememberedPrinter();
  // The screen is a printer every surface has, so it is asked about first.
  if (address === DEMO_PRINTER) {
    printOnScreen(data, labels, slip);
    return true;
  }
  // Both, when asked: the screen's copy first, so it is there even if the real printer
  // then fails — and whichever way the real one goes, its own bytes or the browser's dialog
  // when this returns false.
  if (isDemoMirrored()) printOnScreen(data, labels, slip);
  // A printer this page drives itself: the same bytes, through the browser's radio or a port.
  const own = pagePrinterKind(address);
  if (own) {
    const bytes = slip?.kind === "doc" ? docToEscPos(slip.doc, data) : slipToEscPos(data, labels);
    await printOnPagePrinter(own, bytes, rememberedPrinterName());
    return true;
  }
  if (!canPrintThermally()) return false;
  if (!address || address === BROWSER_PRINTER) return false;

  const { invoke } = await import("@tauri-apps/api/core");
  // A document draws its own bytes; without one — the printer card's test slip, or a
  // template somebody wrote as HTML, which has no meaning in 32 characters — the built-in
  // thermal layout stands in, as it did before there were documents.
  const bytes =
    slip?.kind === "doc" ? docToEscPos(slip.doc, data) : slipToEscPos(data, labels);
  // Out of paper or offline is refused by the app before anything is sent, and arrives here as
  // the thrown reason; what comes back is the paper's state after the slip.
  const paper = await invoke<string | null>("print_bytes", { address, data: Array.from(bytes) });
  notePaper(paper === "ok" || paper === "low" ? paper : "unknown");
  return true;
}

/**
 * Bytes straight to the chosen printer — the code-page test, which is no slip. `false` when
 * the chosen printer is not one steel sends bytes to (the browser's dialog, the screen).
 */
export async function printBytesOnChosenPrinter(bytes: Uint8Array): Promise<boolean> {
  const address = rememberedPrinter();
  if (!address || address === BROWSER_PRINTER || address === DEMO_PRINTER) return false;
  const own = pagePrinterKind(address);
  if (own) {
    await printOnPagePrinter(own, bytes, rememberedPrinterName());
    return true;
  }
  if (!canPrintThermally()) return false;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("print_bytes", { address, data: Array.from(bytes) });
  return true;
}
