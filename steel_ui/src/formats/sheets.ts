/**
 * One sheet a format hands out on paper, and where it lives.
 *
 * Two places offer them: the **Printable** menu on the results screens, and the picker on
 * the printable page itself, which is how somebody moves from a round to its splits without
 * going back to the event and starting again. Two copies of the list would be two lists, and
 * the second one to gain a sheet would be the one nobody noticed was short.
 *
 * Which sheets exist is one *format's* shape and no other's — a mikrosprint has a
 * qualification and a final, a series has as many rounds as somebody added this morning — so
 * the list lives in the format's folder and reaches the page through `FormatDefinition`. The
 * page itself knows only stage ids.
 */
export interface PrintableSheetLink {
  /** The published stage this sheet is of — what `public_view` is asked for. */
  stage: string;
  /** Whether it is the legs rather than the results. */
  splits?: boolean;
  /**
   * Whether this sheet is of **one round**, and so needs to be told which.
   *
   * A series' day sheet is; its overall is not — the standings are of the whole competition,
   * and a link carrying a round into them says something that is not true of the paper it
   * produces. Absent on every format whose stages name their own round.
   */
  perRound?: boolean;
  /** The sheet's name, in the format's own English — translated where it is drawn. */
  label: string;
}

/**
 * A stable key for one sheet, since a stage appears twice — with and without its legs.
 *
 * Takes the two fields that identify a sheet rather than a whole entry, so the page showing
 * one can ask which it is without inventing a label to ask with.
 */
export const sheetKey = (sheet: { stage: string; splits?: boolean }): string =>
  `${sheet.stage}-${sheet.splits ? "splits" : "results"}`;
