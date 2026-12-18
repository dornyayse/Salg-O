/**
 * The classes in the organiser's order: `position`, then the name for a class not yet given
 * one, which goes after those that have. The same rule as `ordered_categories` on the server,
 * which orders the results, the start list and the exports — a screen listing them otherwise
 * would disagree with the board about which comes first.
 */
export function orderedCategories<T extends object>(categories: T[]): T[] {
  const place = (c: T) => {
    const position = (c as { position?: unknown }).position;
    return typeof position === "number" ? position : Number.POSITIVE_INFINITY;
  };
  const name = (c: T) => String((c as { name?: unknown }).name ?? "");
  return [...categories].sort(
    (a, b) => place(a) - place(b) || name(a).localeCompare(name(b)),
  );
}
