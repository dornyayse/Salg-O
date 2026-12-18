/**
 * **Counting a second run of one person as a run of its own** — "Kiss Anna #2".
 *
 * A round computes one result per entry, so two reads given to one entry are two reads of one
 * run, and the desk chooses between them. Where both should count — a fun race where a child
 * goes round again, a training run — the second read goes to an entry of its own: the same
 * person, in the same class, numbered after the ones already there. Each has its own result,
 * and the results list shows them as two lines.
 *
 * Used by the assign dialog and by a read's row menu, so both number the same way.
 */

/** An entry as the desk sees it: the fields any format's competitors may carry. */
export interface PersonEntry {
  id: string;
  name?: string;
  first_name?: string;
  last_name?: string;
  category_id?: string;
  register_id?: string;
  birth_year?: string | number;
  [field: string]: unknown;
}

/**
 * What a new entry made from an old one does not take from it: it is a new entry. Nor its team:
 * a team is made up by hand on the Teams page, and another run is not a second member of it.
 */
export const NOT_COPIED = new Set([
  "id",
  "bib",
  "entry_id",
  "vacant",
  "hire_card",
  "hire_returned",
  "category_id",
  "team_id",
]);

/** A name without the run number this module put on it: "Anna #2" is Anna. */
function bare(value: unknown): string {
  return String(value ?? "")
    .replace(/\s*#\d+\s*$/, "")
    .trim()
    .toLowerCase();
}

/**
 * Two entries of one person: the same name, and no register id or birth year saying otherwise.
 * Never an id alone — imported entries carry placeholders (`person_id: "NINCS"`) that many
 * different people share. A run number is not part of the name.
 */
export function samePerson(a: PersonEntry, b: PersonEntry): boolean {
  const norm = (v: unknown) => String(v ?? "").trim().toLowerCase();
  const name = (e: PersonEntry) =>
    [bare(e.last_name), bare(e.first_name)].filter(Boolean).join(" ") || bare(e.name);
  if (!name(a) || name(a) !== name(b)) return false;
  const differ = (x: unknown, y: unknown) => norm(x) !== "" && norm(y) !== "" && norm(x) !== norm(y);
  return !differ(a.register_id, b.register_id) && !differ(a.birth_year, b.birth_year);
}

/** The number the next run of `entry`'s person in its class gets: 2 for the second, and on. */
export function nextRunNumber(entry: PersonEntry, entries: PersonEntry[]): number {
  const runs = entries.filter(
    (e) => e.category_id === entry.category_id && samePerson(e, entry),
  );
  return Math.max(2, runs.length + 1);
}

/**
 * The entry another run of `entry` goes to: a copy of the person — no number, no start, no
 * hire, no team, and **no card**, so the next read of that card still goes to their first entry
 * and the desk is asked again rather than guessed for — in the same class, with " #N" after the
 * part of the name shown last.
 */
export function anotherRunEntry(
  entry: PersonEntry,
  entries: PersonEntry[],
): Record<string, unknown> {
  const doc: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(entry))
    if (!NOT_COPIED.has(key) && !key.startsWith("start") && key !== "si_card") doc[key] = value;
  doc.category_id = entry.category_id ?? "";
  const number = nextRunNumber(entry, entries);
  // Lists show "last first", so the number goes on the first name where there are two halves.
  const field = entry.first_name ? "first_name" : entry.last_name ? "last_name" : "name";
  const base = String(entry[field] ?? "").replace(/\s*#\d+\s*$/, "").trim();
  doc[field] = `${base} #${number}`;
  return doc;
}

/** What to call that entry before it exists, for a button saying what it will make. */
export function anotherRunName(entry: PersonEntry, entries: PersonEntry[]): string {
  const doc = anotherRunEntry(entry, entries);
  return (
    [doc.last_name, doc.first_name].filter(Boolean).join(" ").trim() || String(doc.name ?? "")
  );
}
