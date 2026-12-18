/**
 * What the chosen printer needs and which slip prints, from the levels that can say so —
 * **the active organisation's, then the user's, then the deployment's** (`steel_event::printing`,
 * `steel_event::printer_profiles`); a competition's own slip beats all three, and is applied
 * where it is known (`useSlipPrinter`). For a printer, a match by Bluetooth address beats a
 * match by name at any level; among names, the longest match within a level.
 *
 * Kept free of the API client so `escpos.ts` — and the node check that imports it — can ask:
 * `api/printing.ts` and `api/printerProfiles.ts` fetch the levels and store them here, and a
 * device offline prints with the copies kept. `docs/PRINTING.md`.
 */

import { raceKey } from "./raceScope.ts";

export interface PrinterProfile {
  /** A part of the printer's name, letters and digits only and case aside. May be empty. */
  name: string;
  /** One printer by Bluetooth address, `AA:BB:CC:DD:EE:FF`. */
  mac?: string | null;
  encoding: string;
  code_page?: number | null;
  /** `false` for a printer with a tear bar only: it is sent no cut. Absent means a cutter. */
  cutter?: boolean | null;
  note?: string;
}

/** A slip as a level keeps it, per event type — `steel_event::event::SlipTemplate`. */
export interface LevelSlip {
  html: string;
  doc?: unknown;
}

/** One level's settings — `steel_event::printing::PrintingSettings`. */
export interface PrintingSettings {
  printers: PrinterProfile[];
  templates: Record<string, LevelSlip>;
  active_org?: string | null;
}

export type PrintingLevel = "org" | "user" | "global";

/** A matched printer entry, and where it came from. */
export type MatchedProfile = PrinterProfile & { level: PrintingLevel; levelName?: string };

/** Where the chosen printer's name and address are kept, per race — `print/thermal.ts` writes them. */
export const PRINTER_NAME_KEY = "steel.thermalPrinter.name";
export const PRINTER_ADDRESS_KEY = "steel.thermalPrinter";
const GLOBAL_KEY = "steel.printerProfiles";
const LEVEL_KEY = (level: "org" | "user") => `steel.printing.${level}`;

/** Before this browser has ever reached the deployment's list: the printers tried so far. */
const BUILT_IN: PrinterProfile[] = [{ name: "PT-210", encoding: "utf8", cutter: false }];

export function normalisePrinterName(name: string): string {
  return name.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
}

/** A Bluetooth address in a printer's address — `ble:AA:BB:…`, a BlueZ `dev_AA_BB_…`, a bare one. */
export function macIn(text: string | null | undefined): string | null {
  const found = text?.match(/(?:[0-9a-f]{2}[:_-]){5}[0-9a-f]{2}/i)?.[0];
  return found ? found.replace(/[_-]/g, ":").toUpperCase() : null;
}

function read<T>(key: string): T | null {
  try {
    const stored = localStorage.getItem(key);
    return stored ? (JSON.parse(stored) as T) : null;
  } catch {
    return null;
  }
}

function write(key: string, value: unknown) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Not kept; the next page load asks again.
  }
}

/** The deployment's list as this browser last received it, or the built-in one. */
export function knownPrinterProfiles(): PrinterProfile[] {
  const stored = read<unknown>(GLOBAL_KEY);
  return Array.isArray(stored) ? (stored as PrinterProfile[]) : BUILT_IN;
}

export function storePrinterProfiles(profiles: PrinterProfile[]) {
  write(GLOBAL_KEY, profiles);
}

/** A level's settings as this browser last received them; the organisation's carries its name. */
export function levelSettings(level: "org" | "user"): (PrintingSettings & { name?: string }) | null {
  return read(LEVEL_KEY(level));
}

/** Keeps a level's settings — `null` forgets them (no active organisation, signed out). */
export function storeLevelSettings(level: "org" | "user", settings: (PrintingSettings & { name?: string }) | null) {
  write(LEVEL_KEY(level), settings);
}

function levels(): { level: PrintingLevel; name?: string; printers: PrinterProfile[] }[] {
  const org = levelSettings("org");
  const user = levelSettings("user");
  return [
    ...(org ? [{ level: "org" as const, name: org.name, printers: org.printers ?? [] }] : []),
    ...(user ? [{ level: "user" as const, printers: user.printers ?? [] }] : []),
    { level: "global", printers: knownPrinterProfiles() },
  ];
}

/** The entry for a printer: by address at any level first, then by name level by level. */
export function profileFor(name: string | null | undefined, address?: string | null): MatchedProfile | null {
  const all = levels();
  const mac = macIn(address);
  if (mac) {
    for (const { level, name: levelName, printers } of all) {
      const hit = printers.find((p) => p.mac && macIn(p.mac) === mac);
      if (hit) return { ...hit, level, levelName };
    }
  }
  if (!name) return null;
  const printer = normalisePrinterName(name);
  for (const { level, name: levelName, printers } of all) {
    let best: PrinterProfile | null = null;
    for (const profile of printers) {
      const part = normalisePrinterName(profile.name ?? "");
      if (part && printer.includes(part) && (!best || part.length > normalisePrinterName(best.name).length)) {
        best = profile;
      }
    }
    if (best) return { ...best, level, levelName };
  }
  return null;
}

/** The entry for the printer chosen for this race, if any level knows it. */
export function profileForChosenPrinter(): MatchedProfile | null {
  const nameKey = raceKey(PRINTER_NAME_KEY);
  const addressKey = raceKey(PRINTER_ADDRESS_KEY);
  if (!nameKey || !addressKey) return null;
  try {
    return profileFor(localStorage.getItem(nameKey), localStorage.getItem(addressKey));
  } catch {
    return null;
  }
}

/**
 * The slip for an event type from the levels below a competition's own: the active
 * organisation's, then the user's. `null` sends the printer on to the deployment's.
 */
export function levelSlipFor(schemaId: string | null | undefined): (LevelSlip & { level: "org" | "user" }) | null {
  if (!schemaId) return null;
  for (const level of ["org", "user"] as const) {
    const slip = levelSettings(level)?.templates?.[schemaId];
    if (slip?.html) return { ...slip, level };
  }
  return null;
}
