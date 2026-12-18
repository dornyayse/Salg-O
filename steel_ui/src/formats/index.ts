import type { ComponentType } from "react";
import type { LucideIcon } from "lucide-react";


import type { PrintableSheetLink } from "./sheets";

import { MULTIDAY } from "./multiday";

/**
 * The screens of one format, as this build carries them.
 *
 * The mirror of `steel_formats` on the server: that crate is what a format declares and
 * computes, this is what it looks like. They are kept apart on purpose — the server's half
 * runs at a finish tent with no browser anywhere near it — and joined by the format's id,
 * which is also the storage namespace its documents live in.
 */
/** A host page a stage can live at — `stageRoutes`. */
export type StageRoute = "/events/$eventId/settings";

export interface FormatDefinition {
  id: string;
  /**
   * An icon for each stage in the rail, by stage id — usually `STAGE_ICONS`, the shared
   * vocabulary. A stage with none gets a plain dot.
   */
  stageIcons?: Record<string, LucideIcon>;
  /**
   * **A stage at a host address** rather than `stage/{id}`, by stage id — the settings at
   * `/settings`. The rail links there, and the old address redirects. Two stages at one address
   * are one line of the rail, the first's.
   */
  stageRoutes?: Record<string, StageRoute>;
  /**
   * The screen for one stage, or the format's first screen when the URL names none.
   *
   * A function rather than a map so a format can answer for a stage it draws several ways
   * — the mikrosprint's two rounds are one component given a different round — without a
   * wrapper component per entry.
   */
  screen: (stageId: string | null) => ComponentType;
  /**
   * What a spectator sees.
   *
   * A separate entry point rather than the operating screens with the buttons removed. A
   * table with every control greyed out is a screen somebody has been locked out of, and
   * that is not what a race hands out — and the operating screens read collections an
   * anonymous caller may not read at all, so they would be a page of refused requests
   * behind an empty table.
   */
  publicScreen: ComponentType;
  /**
   * Whether this format's demo station can read only runners the start ticked off and whose
   * start has passed (`invent_readout`'s `started_only`) — a format that keeps start checks.
   */
  inventsStartedOnly?: boolean;
  /**
   * Where this format records that a hired card came back: the entries collection and the
   * field. Declared, the finish stops whoever reads a hired card (`HiredCardDialog`) and offers
   * to tick it; a format that hires none out declares nothing and nobody is asked.
   */
  hiredCards?: { collection: string; returnedField: string };
  /** The stages whose counts say how big the race is, in the card about it (`EventInfoCard`). */
  aboutCounts?: string[];
  /** The public stage the results television shows (`routes/events_.$eventId.results_.tv`). */
  tvResults?: string;
  /**
   * The fields the at-the-desk entry form offers, when a card turns up that nobody holds.
   *
   * The commonest unknown card is somebody who was never entered: they turned up, they ran,
   * they are standing at the desk with the stick. `AssignReads` makes the entry there rather
   * than sending them to the entries screen, and *which fields it asks for* is the format's
   * knowledge — a mikrosprint records a birth year, a stage race does not, and a dialog
   * writing `birth_year` into an event with no such column is putting a field nothing reads
   * onto every entry made at a finish.
   *
   * Absent means [`DESK_ENTRY_FIELDS`]: the four every format's competitors have. Declared
   * rather than read off the server's column specs because those arrive with a grid page and
   * this dialog opens where no grid is.
   *
   * `label` is one of the format's own strings, translated against its catalogue.
   */
  entryFields?: EntryField[];
  /**
   * The fields a refused change can be corrected in, by collection — *Edit and send again* in
   * the drawer of a person's own changes.
   *
   * A change refused while a machine had the race (a name the format would not take, a class
   * that is not there) opens again in these fields, filled with what was sent, and goes as a
   * new change naming the refused one. Which fields make a document worth correcting by hand
   * is the format's knowledge, as at the desk. A collection not named here keeps *Send again*
   * as it was, and *Put away*. `docs/BORROWING_MASTER.md`, *Rejection and retry*.
   */
  correctable?: Record<string, EntryField[]>;
  /**
   * What this race hands out on paper.
   *
   * Absent means nothing does — which is a real answer for a format whose board nobody pins
   * to a wall yet, and better than the hard-wired list the print page used to carry: it was
   * the mikrosprint's, so every other format's sheet picker offered the qualification of a
   * race it was not running.
   *
   * See `formats/sheets.ts`.
   */
  printableSheets?: PrintableSheetLink[];
  /**
   * Where the format's results and start lists are on the public results page, as that page's
   * search — the whole race's (no round) or one round's — for the race's information page,
   * which cannot know which of the format's screens shows what (`docs/RACE_PAGE.md`).
   * `startListStage` is the `stage` the start list is published as, so the results page can
   * head itself "Rajtlista" there. Absent: everything links to the results page as a whole.
   */
  publicLinks?: {
    results: (round?: { id: string; slug?: string }) => Record<string, string>;
    startList: (round?: { id: string; slug?: string }) => Record<string, string>;
    startListStage: string;
  };
}

/** One field of the entry made at the finish. */
export interface EntryField {
  /** The document key it writes. */
  field: string;
  /** One of the format's own strings. */
  label: string;
  /**
   * Written as a number, with an empty box written as `null` rather than `""`.
   *
   * The same thing the grid writes when a number cell is cleared, so an entry made at the
   * desk and one made in the list are the same document.
   */
  numeric?: boolean;
  /**
   * A choice from this collection of the same format rather than typed text: the value is a
   * document's id, offered by its `name`. A class, in a correction — the desk asks for the
   * class with its own picker.
   */
  pick?: string;
}

/**
 * What a format asks for at the desk when it says nothing.
 *
 * A name in two halves, a club, and the card — which is the number that was just read, and
 * the whole reason the card was unknown.
 */
export const DESK_ENTRY_FIELDS: EntryField[] = [
  { field: "last_name", label: "Last name" },
  { field: "first_name", label: "First name" },
  { field: "club", label: "Club" },
  { field: "si_card", label: "SI card" },
];

const FORMATS: Record<string, FormatDefinition> = {
  [MULTIDAY.id]: MULTIDAY,
};

/** The format with this id, if this build carries its screens. */
export function nativeFormat(id: string | null | undefined): FormatDefinition | null {
  return (id && FORMATS[id]) || null;
}

/**
 * The sheets this event's format hands out, or none.
 *
 * Here rather than in `sheets.ts` so that module can stay a description of what a sheet is:
 * looking one up needs the registry, and the registry needs every format, and every format
 * needs to say what a sheet is.
 */
/** The fields a refused change to `collection` of this format can be corrected in, if any. */
export function correctableFields(pluginId: string | null | undefined, collection: string): EntryField[] | null {
  return nativeFormat(pluginId)?.correctable?.[collection] ?? null;
}

export function sheetsFor(pluginId: string | null | undefined): PrintableSheetLink[] {
  return nativeFormat(pluginId)?.printableSheets ?? [];
}

/** Whether a format's screens are in this build, rather than fetched as a plugin module. */
export function isNativeFormat(id: string | null | undefined): boolean {
  return nativeFormat(id) !== null;
}
