/**
 * The application's name as people see it — the wordmark, window and tab titles. Not its
 * identity: the app id, storage keys, crate and package names, domains and the legal pages stay
 * "steel". Messages carry the name in their own text, since a translation inflects it.
 */
export const APP_NAME = "Salg-O";

/**
 * How the name is drawn where a page draws it (`components/AppName.tsx`): the last letter a
 * little larger than the rest and set so its centre sits on the hyphen's. Plain-text places —
 * window and tab titles, the tray, the phone's notification, the name under the app icon, and
 * messages a page uses as a string (a notice, a tooltip) — cannot do this, and show `APP_NAME`.
 */
export const APP_NAME_O = {
  /** The last letter's size against the rest of the name. */
  scale: 1.12,
  /**
   * How far its centre sits above the hyphen's, in em of the name's font size. A round letter
   * centred exactly looks low; a touch above reads as centred.
   */
  lift: 0.03,
  /**
   * Where the two centres are in Plus Jakarta Sans, in em above the baseline — measured in the
   * browser from the glyphs' ink, at 400 and 600 weight.
   */
  letterCentre: 0.37,
  hyphenCentre: 0.27,
} as const;
