import { useLatest } from "@/lib/useLatest";
import * as React from "react";

/**
 * A row lights up when what it holds changes under somebody's eyes: **green, and longer,
 * for the row they changed themselves; yellow, and shorter, for one that changed because of
 * it** — the classes renumbered when one was moved, or a write from another desk arriving on
 * the next refresh. A changed value in a list of forty is otherwise found by reading all
 * forty again.
 */
export type Flash = "direct" | "implicit";

/** How long each lasts, matching the animations in `index.css`. */
const LASTS: Record<Flash, number> = { direct: 3200, implicit: 1800 };

/** How long after a write its row still counts as the one somebody changed. */
const FRESH_MS = 10_000;

/** When each record was last changed here, and in which of the edits counted below. */
const edited = new Map<string, { at: number; edit: number }>();
/** Edits made here so far: the order they came in, which a clock may not tell apart. */
let edits = 0;

/**
 * Says this record was changed on purpose, here, a moment ago — so its row flashes green
 * rather than yellow when the grid next sees it change. The grid calls it for an edited
 * cell and a saved dialog; a screen that writes through its own controls (moving a class)
 * calls it for the record it moved.
 */
export function markEdited(id: string) {
  if (id) edited.set(id, { at: Date.now(), edit: ++edits });
}

function wasEdited(id: string): boolean {
  const held = edited.get(id);
  if (held === undefined) return false;
  if (Date.now() - held.at > FRESH_MS) {
    edited.delete(id);
    return false;
  }
  return true;
}

/**
 * Which rows are flashing now. Rows are compared with how they were the last time this
 * same view was drawn; a different page, sort or filter (`view`) starts afresh rather than
 * lighting up every row it brings in. A row that appears is lit only when it was just
 * added here.
 *
 * **A row already lit is not started again, but it is queued** when the change is a new
 * edit — made after its flash began: the class moved down a second time while still green
 * flashes again once the first has finished. A change with no new edit behind it is the
 * server confirming what is already on the screen, and is not shown twice.
 */
export function useRowFlashes(
  rows: Record<string, unknown>[],
  idOf: (row: Record<string, unknown>) => string,
  view: string,
): Map<string, Flash> {
  const [lit, setLit] = React.useState<Map<string, Flash>>(() => new Map());
  const seen = React.useRef<{ view: string; rows: Map<string, string> } | null>(null);
  const litRef = useLatest(lit);
  /** For each lit row, the edits made so far when it lit, and the flash waiting behind it. */
  const since = React.useRef(new Map<string, { edits: number; next?: Flash }>());

  // Named, so the flash queued behind it can light itself again.
  const light = React.useCallback(function light(id: string, kind: Flash) {
    since.current.set(id, { edits });
    setLit((current) => new Map(current).set(id, kind));
    window.setTimeout(() => {
      const queued = since.current.get(id)?.next;
      since.current.delete(id);
      setLit((current) => {
        if (!current.has(id)) return current;
        const next = new Map(current);
        next.delete(id);
        return next;
      });
      // A frame without the class, so the animation starts over rather than carrying on.
      if (queued) window.setTimeout(() => light(id, queued), 50);
    }, LASTS[kind]);
  }, []);

  React.useEffect(() => {
    const now = new Map(rows.map((row) => [idOf(row), JSON.stringify(row)]));
    const before = seen.current;
    seen.current = { view, rows: now };
    if (!before || before.view !== view) return;

    for (const [id, text] of now) {
      if (!id) continue;
      const was = before.rows.get(id);
      if (was === text) continue;
      if (was === undefined && !wasEdited(id)) continue;
      const kind: Flash = wasEdited(id) ? "direct" : "implicit";
      const running = since.current.get(id);
      if (litRef.current.has(id) || running) {
        // Only a change somebody made after this flash began; green wins over yellow.
        if (running && edits > running.edits && running.next !== "direct") running.next = kind;
        continue;
      }
      light(id, kind);
    }
    // `idOf` is the grid's own and reads one field; the rows and the view are what change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rows, view]);

  return lit;
}
