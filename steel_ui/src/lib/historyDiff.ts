/**
 * **What an act changed, from what to what** — "Sorsolási kulcs: 865630 → 224243" — worked out
 * from the history's own record: every change carries the value before and the value it wrote
 * (`steel_event::ChangeRecord`, `prev_value` / `new_value`). Nothing is asked of the server.
 *
 * A document written whole is compared field by field, nested settings by their path; a block of
 * settings added or reset is spelled out field by field rather than as `{…}`; a list holding the
 * same items in another order says which one moved, and where to. Field names and the words a
 * value may be (`shown`, `true`) are put in the reader's language by the caller (`Vocabulary`),
 * since the history page and the dialog render them through react-intl.
 */

/** The parts of a recorded change this reads — a `ChangeRecord`, without the bookkeeping. */
export interface RecordedChange {
  path?: string | null;
  prev_value?: unknown;
  new_value?: unknown;
  method?: string;
}

/** One field that moved. `from`/`to` are absent where it did not exist on that side. */
export interface FieldChange {
  /** The path, as keys: `["columns", "competitors", "club"]`. */
  path: string[];
  from?: unknown;
  to?: unknown;
  /** The same items in another order: which one moved, and what it now stands before. */
  moved?: { item: unknown; before: unknown };
  secret?: boolean;
}

/** Fields whose values are not shown, only that they changed. */
const SECRET = /password|passphrase|secret|token/i;
/** Fields every document carries and nobody reads as a change. */
const NOISE = new Set(["id", "updated_at", "created_at", "read_at", "@order_version"]);

export function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * A thing with an identity and a name — a preset `{id, name}` — which reads better as its name
 * than as its fields. Both, because a block of column settings has a field called `name` too
 * (the name column, `"shown"`), and that is not what it is called.
 */
function isNamed(value: unknown): value is { id: unknown; name: string } {
  return isObject(value) && typeof value.name === "string" && "id" in value;
}

function sameItems(a: unknown[], b: unknown[]): boolean {
  if (a.length !== b.length) return false;
  const key = (v: unknown) => JSON.stringify(v);
  const left = a.map(key).sort();
  const right = b.map(key).sort();
  return left.every((v, i) => v === right[i]);
}

/** In a list reordered by one move, the item that moved and what it now stands before. */
function oneMove(before: unknown[], after: unknown[]): FieldChange["moved"] | null {
  const key = (v: unknown) => JSON.stringify(v);
  for (const item of before) {
    const without = (list: unknown[]) => list.filter((v) => key(v) !== key(item)).map(key).join("\u0000");
    if (without(before) === without(after)) {
      const at = after.findIndex((v) => key(v) === key(item));
      return { item, before: at + 1 < after.length ? after[at + 1] : null };
    }
  }
  return null;
}

/** The fields that differ between two values, nested objects by their path. */
export function fieldChanges(before: unknown, after: unknown, path: string[] = []): FieldChange[] {
  if (JSON.stringify(before) === JSON.stringify(after)) return [];
  // Absent, null and empty are one thing to a reader: "nothing" becoming "nothing" is no change.
  const nothing = (v: unknown) => v === undefined || v === null || v === "";
  if (nothing(before) && nothing(after)) return [];
  const field = path.at(-1) ?? "";
  if (SECRET.test(field)) return [{ path, from: before, to: after, secret: true }];
  // A block added or reset is compared against nothing, so its fields are listed one by one.
  const objectish = (v: unknown) => isObject(v) || v === undefined || v === null;
  if (
    (isObject(before) || isObject(after)) &&
    objectish(before) &&
    objectish(after) &&
    !(path.length && (isNamed(before) || isNamed(after)))
  ) {
    const left = isObject(before) ? before : {};
    const right = isObject(after) ? after : {};
    const keys = Array.from(new Set([...Object.keys(left), ...Object.keys(right)]));
    return keys.filter((key) => !NOISE.has(key)).flatMap((key) => fieldChanges(left[key], right[key], [...path, key]));
  }
  if (Array.isArray(before) && Array.isArray(after) && sameItems(before, after)) {
    return [{ path, moved: oneMove(before, after) ?? { item: null, before: null } }];
  }
  return [{ path, from: before, to: after }];
}

/** Who or what a document is, for the head of its line: a runner's name, a class's name. */
export function documentName(doc: unknown): string | null {
  if (!isObject(doc)) return null;
  const parts = [doc.last_name, doc.first_name].filter((v) => typeof v === "string" && v.trim());
  if (parts.length) return parts.join(" ");
  for (const key of ["name", "title", "card_number", "number"]) {
    const value = doc[key];
    if (typeof value === "string" && value.trim()) return value;
    if (typeof value === "number") return String(value);
  }
  return null;
}

/**
 * The field changes of one recorded change. A write to a path inside a document (`$.preset`)
 * is named by that path, so the fields read the same whichever way it was written; a settings
 * object written whole (`$.schema.config`) lists its own fields.
 */
export function changesOf(entry: RecordedChange): FieldChange[] {
  const at = (entry.path ?? "").replace(/^\$\.?/, "");
  const before = entry.prev_value ?? undefined;
  const after = entry.new_value ?? undefined;
  const whole = isObject(before) && isObject(after) && !isNamed(before);
  return fieldChanges(before, after, whole || !at ? [] : [at.split(".").at(-1) ?? at]);
}

/** Whether a recorded change made a document, removed one, or changed one. */
export function kindOf(entry: RecordedChange): "created" | "deleted" | "changed" {
  const before = entry.prev_value ?? undefined;
  const after = entry.new_value ?? undefined;
  if (before === undefined && isObject(after) && !entry.path) return "created";
  if (after === undefined && (entry.method === "delete" || isObject(before))) return "deleted";
  return "changed";
}

/** How the reader's language names things — supplied by the caller. */
export interface Vocabulary {
  /** A field's name, or `null` to show the key as it is. */
  field: (key: string) => string | null;
  /** A value that is a word (`shown`, `true`), or `null` to show it as it is. */
  word: (value: string) => string | null;
  /** The name of whatever an id is the id of — a runner, a class — or `null`. */
  id: (value: string) => string | null;
  reordered: string;
  /** A value that was not set at all — for a setting, "the default". */
  unset: string;
  /** A list of things that are not words — "3 items". */
  items: (count: number) => string;
  movedBefore: (item: string, before: string) => string;
  movedToEnd: (item: string) => string;
  /** A moment, in the reader's date and time rather than as stored. */
  moment?: (iso: string) => string;
}

/** A moment as the server writes one: `2026-12-06T15:36:41.367Z`. */
const ISO_MOMENT = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/;

/** An event's fields that are records rather than settings: not set means nothing, not "the default". */
const NOT_SETTINGS = new Set(["demo_keep", "links", "info", "documents", "organisers", "members", "org_grants", "invitations", "days", "active_stage", "name"]);

/** How long a value may be on the line. */
const VALUE_CHARS = 48;

/** A value as the line shows it: short, named, in the reader's words. */
export function shortValue(value: unknown, words: Vocabulary): string {
  let text: string;
  if (value === null || value === undefined || value === "") text = "—";
  else if (typeof value === "boolean") text = words.word(String(value)) ?? String(value);
  else if (typeof value === "number") text = String(value);
  else if (typeof value === "string" && ISO_MOMENT.test(value)) text = words.moment?.(value) ?? value;
  else if (typeof value === "string") text = words.id(value) ?? words.word(value) ?? words.field(value) ?? value;
  else if (Array.isArray(value))
    text = !value.length
      ? "—"
      : value.every((v) => !isObject(v) && !Array.isArray(v)) || value.every(isNamed)
        ? value.map((v) => shortValue(v, words)).join(", ")
        : words.items(value.length);
  else text = isNamed(value) ? value.name : "…";
  return text.length > VALUE_CHARS ? `${text.slice(0, VALUE_CHARS - 1)}…` : text;
}

/**
 * One change as a sentence: "Oszlopok › Indulók › Egyesület: látható → rejtett". `settings` says
 * the change is to an event's own settings, where a value not set means its default; on a
 * runner or a card read it means nothing, "—".
 */
export function sayChange(change: FieldChange, words: Vocabulary, settings = false): string {
  const where = change.path.map((key) => words.field(key) ?? key).join(" › ") || "—";
  if (change.moved) {
    const { item, before } = change.moved;
    if (item === null) return `${where}: ${words.reordered}`;
    const name = shortValue(item, words);
    return `${where}: ${before === null ? words.movedToEnd(name) : words.movedBefore(name, shortValue(before, words))}`;
  }
  if (change.secret) {
    const hidden = (v: unknown) => (v === undefined || v === null || v === "" || (Array.isArray(v) && !v.length) ? "—" : "••••");
    return `${where}: ${hidden(change.from)} → ${hidden(change.to)}`;
  }
  const isSetting = settings && !NOT_SETTINGS.has(change.path[0] ?? "");
  const side = (v: unknown) => (v === undefined && isSetting ? words.unset : shortValue(v, words));
  return `${where}: ${side(change.from)} → ${side(change.to)}`;
}
