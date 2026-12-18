import type { PrintableSheetLink } from "../sheets";

/**
 * The printable sheets an individual competition hands out.
 *
 * **One entry per published stage, not per round.** The rounds are documents, so there is no
 * list of them to write down here; which round a day's sheet is of travels with the link as
 * `stage_id`, put there by whichever screen the sheet was asked for from. See
 * `formats/sheets.ts`.
 */
export const PRINTABLE_SHEETS: PrintableSheetLink[] = [
  // First, because it is the one printed before the race rather than after it, and because
  // it is the sheet that gets pinned to a tree at the start.
  { stage: "start_list", perRound: true, label: "Start list" },
  { stage: "stage_results", perRound: true, label: "Stage times" },
  { stage: "stage_results", splits: true, perRound: true, label: "Stage splits" },
  { stage: "overall", label: "Overall" },
];
