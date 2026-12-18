import * as React from "react";

import { useNavigate, useSearch } from "@tanstack/react-router";

import type { Direction } from "@/api/grid";

/**
 * A grid's state, in the address bar.
 *
 * What a grid is showing — the search, the sort, the class ticked in a filter, the page —
 * used to live in React state, which meant it lived exactly as long as the component. Every
 * one of these is something somebody wants to keep or hand over:
 *
 * * **The back button.** Opening a row, correcting it and coming back put you at the top of
 *   an unsorted, unfiltered first page, which on a list of three and a half thousand entries
 *   is the whole afternoon's work of finding your place again.
 * * **A reload.** A venue's wifi drops, the tab is refreshed, and the screen forgets what it
 *   was looking at.
 * * **Sending it to somebody.** "Look at the mispunches in M21" is a link now, rather than
 *   four instructions over a radio.
 *
 * # What is here and what is not
 *
 * The *query* is here: search, sort, grouping, filters, page, page size. Those describe
 * which rows somebody is looking at, and that is the thing worth sharing and restoring.
 *
 * Which **columns** are shown and in what order stays in local storage, deliberately. That
 * is a property of the reader and their screen — somebody on a laptop at the desk and
 * somebody on a phone in the finish tent want different columns from the same link — and
 * putting it in the URL would mean handing your column layout to everybody you send a link
 * to.
 *
 * # More than one grid on a page
 *
 * The keys a grid writes can be prefixed — `entries.q`, `entries.sort` — so a screen showing
 * two lists gives each of them a name and neither undoes the other. The page's main grid
 * takes the bare keys, because `?q=anna` is what a link should look like when there is only
 * one thing it could mean.
 *
 * The prefix is the grid's, not the collection's: a screen decides what its two lists are
 * called, the same way it decides what their headings say.
 */

/** The search parameters a grid reads and writes, before any prefix. */
export const GRID_QUERY_KEYS = [
  "q",
  "sort",
  "group",
  "page",
  "size",
  "filter",
] as const;

export type GridKey = (typeof GRID_QUERY_KEYS)[number];

/** One grid's parameters, keyed by the bare names whatever prefix they were read under. */
export type GridSearch = Partial<Record<GridKey, string>>;

/**
 * The same parameters on the way *out*, where the two numeric ones stay numbers.
 *
 * The router preserves the type of what it is given, so writing `"2"` produces `page=%222%22`
 * — a quoted string in an address somebody is meant to read and send. Written as `2` it says
 * `page=2`.
 */
export type GridWrite = Omit<GridSearch, "page" | "size"> & {
  page?: number;
  size?: number;
};

/** What a prefix may be made of, so it cannot smuggle a `.` or a separator into a key. */
const PREFIX_SHAPE = /^[A-Za-z0-9_-]{1,32}$/;

/** The parameter one grid writes for `key`. */
export function gridParam(prefix: string | undefined, key: GridKey): string {
  return prefix ? `${prefix}.${key}` : key;
}

/**
 * One parameter as text, or `undefined` if it is not usable.
 *
 * `page=2` does not arrive as `"2"`. The router parses search parameters rather than
 * handing them over as written, so a value that looks like a number becomes one — and a
 * check for `typeof value === "string"` silently drops exactly the two parameters that are
 * always numeric. Which is how most of this worked and the paging did not.
 */
function asParam(value: unknown): string | undefined {
  if (typeof value === "string") return value.length > 0 ? value : undefined;
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  return undefined;
}

/** This grid's parameters, pulled out of the whole address by its prefix. */
export function gridSearchOf(
  search: Record<string, unknown>,
  prefix: string | undefined,
): GridSearch {
  const out: GridSearch = {};
  for (const key of GRID_QUERY_KEYS) {
    const value = asParam(search[gridParam(prefix, key)]);
    if (value !== undefined) out[key] = value;
  }
  return out;
}

/** How many rows a page may be asked for, whatever the address says. */
const MAX_SIZE = 500;

/**
 * "No grouping" in the address, for a grid whose screen groups by default. Leaving `group`
 * out means the default, so a flat list chosen over a grouped one needs a word of its own —
 * without it, picking "No grouping" wrote nothing and the grid grouped again.
 */
const NO_GROUP = "none";
/** As long as a search box's contents are allowed to be. */
const MAX_TEXT = 200;

export interface GridState {
  /** Zero-based, as the API counts. The address counts from one, as people do. */
  page: number;
  /** Always resolved: the address's value when it named one, the screen's default when not. */
  size: number;
  sort: { field: string; dir: Direction } | null;
  group?: string;
  q: string;
  /** Field to the values ticked on it. */
  ticked: Record<string, string[]>;
}

/**
 * Escapes one piece of a compound parameter.
 *
 * `filter` packs several fields and their values into one parameter, so the separators have
 * to mean separators. A club name with a comma in it is not a hypothetical — and neither is
 * somebody pasting a link and getting a different filter than the one that was sent.
 * Ordinary values (ids, `M21`, a status) come through this unchanged.
 */
function escapePiece(piece: string): string {
  return encodeURIComponent(piece);
}

function unescapePiece(piece: string): string {
  try {
    return decodeURIComponent(piece);
  } catch {
    // A hand-edited address with a stray `%` in it. Better the literal text than a thrown
    // error on a page somebody is trying to read.
    return piece;
  }
}

/** `field:a|b,other:c` */
export function encodeFilters(
  ticked: Record<string, string[]>,
): string | undefined {
  const parts = Object.entries(ticked)
    .filter(([, values]) => values.length > 0)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(
      ([field, values]) =>
        `${escapePiece(field)}:${values.map(escapePiece).join("|")}`,
    );
  return parts.length > 0 ? parts.join(",") : undefined;
}

export function decodeFilters(
  raw: string | undefined,
): Record<string, string[]> {
  if (!raw) return {};
  const ticked: Record<string, string[]> = {};
  for (const part of raw.split(",")) {
    const at = part.indexOf(":");
    if (at <= 0) continue;
    const field = unescapePiece(part.slice(0, at));
    const values = part
      .slice(at + 1)
      .split("|")
      .map(unescapePiece)
      .filter((v) => v.length > 0);
    if (values.length > 0) ticked[field] = values;
  }
  return ticked;
}

/** Reads a grid's state out of the address, falling back to the screen's defaults. */
export function decodeGridState(
  search: GridSearch,
  defaults: {
    sort?: { field: string; dir: Direction };
    group?: string;
    size: number;
  },
): GridState {
  const page = Number(search.page);
  const size = Number(search.size);
  const [sortField, sortDir] = (search.sort ?? "").split(":");

  return {
    // One-based in the address because that is what the pager shows; a link to "page 0"
    // would be a link to something nobody said.
    page: Number.isFinite(page) && page >= 1 ? Math.floor(page) - 1 : 0,
    size:
      Number.isFinite(size) && size >= 1
        ? Math.min(Math.floor(size), MAX_SIZE)
        : defaults.size,
    sort: sortField
      ? {
          field: sortField.slice(0, MAX_TEXT),
          dir: sortDir === "desc" ? "desc" : "asc",
        }
      : (defaults.sort ?? null),
    group:
      search.group === NO_GROUP
        ? undefined
        : typeof search.group === "string" && search.group
          ? search.group
          : defaults.group,
    q: typeof search.q === "string" ? search.q.slice(0, MAX_TEXT) : "",
    ticked: decodeFilters(search.filter),
  };
}

/**
 * The address a state should be written as — the parts that differ from the defaults.
 *
 * Everything at its default is left out, so an untouched grid has a clean URL and "reset"
 * is an address with nothing in it rather than one saying so at length.
 */
export function encodeGridState(
  state: GridState,
  defaults: {
    sort?: { field: string; dir: Direction };
    group?: string;
    size: number;
  },
): GridWrite {
  const sameSort =
    (state.sort?.field ?? null) === (defaults.sort?.field ?? null) &&
    (state.sort?.dir ?? null) === (defaults.sort?.dir ?? null);

  return {
    q: state.q || undefined,
    sort:
      sameSort || !state.sort
        ? undefined
        : `${state.sort.field}:${state.sort.dir}`,
    group:
      state.group === defaults.group
        ? undefined
        : (state.group ?? NO_GROUP),
    page: state.page > 0 ? state.page + 1 : undefined,
    size: state.size !== defaults.size ? state.size : undefined,
    filter: encodeFilters(state.ticked),
  };
}

/**
 * Keeps every grid parameter in an address, bare or prefixed, and nothing else.
 *
 * A route cannot know how many grids its screens will draw or what they will call
 * themselves — a format's screens are the format's — so this admits any prefix of the
 * declared shape rather than a list of names. What it does not admit is a key that is not a
 * grid's, which is the point of validating at all: these arrive from whatever somebody
 * pasted, and a route that kept everything would keep everything for ever.
 */
export function validateGridSearch(
  search: Record<string, unknown>,
): Record<string, string | number> {
  const keys = new Set<string>(GRID_QUERY_KEYS);
  const out: Record<string, string | number> = {};
  for (const [key, raw] of Object.entries(search)) {
    const value = asParam(raw);
    if (value === undefined || value.length > 2000) continue;
    const at = key.lastIndexOf(".");
    const bare = at < 0 ? key : key.slice(at + 1);
    const prefix = at < 0 ? "" : key.slice(0, at);
    if (!keys.has(bare)) continue;
    if (prefix && !PREFIX_SHAPE.test(prefix)) continue;
    // A number stays a number. What comes out of here is what the router puts back in the
    // address, and a string that looks like a number is written quoted — `page="2"` — which
    // is not what anybody would type or want to send.
    out[key] = typeof raw === "number" ? raw : value;
  }
  return out;
}

/**
 * A grid's state, held in the address when the grid owns it and in the component when not.
 *
 * The two halves have the same shape so the grid does not branch on which it got. A grid
 * that does not own the address — the "Recently modified" list under another one — keeps its
 * state where it always was, which is right: nobody sends a link to that.
 */
export function useGridState(
  owns: boolean,
  prefix: string | undefined,
  defaults: {
    sort?: { field: string; dir: Direction };
    group?: string;
    size: number;
  },
): [GridState, (patch: Partial<GridState>) => void] {
  const navigate = useNavigate();
  const search = useSearch({ strict: false }) as Record<string, unknown>;
  const mine = gridSearchOf(search, prefix);

  const [local, setLocal] = React.useState<GridState>(() =>
    decodeGridState({}, defaults),
  );

  const fromUrl = React.useMemo(
    () => decodeGridState(mine, defaults),
    // The parts of the address this reads, rather than the object, which is new on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [
      mine.q,
      mine.sort,
      mine.group,
      mine.page,
      mine.size,
      mine.filter,
      defaults.sort?.field,
      defaults.sort?.dir,
      defaults.group,
      defaults.size,
    ],
  );

  const state = owns ? fromUrl : local;

  const apply = React.useCallback(
    (patch: Partial<GridState>) => {
      const next: GridState = { ...state, ...patch };
      // Anything that changes *which rows* these are starts again at the first page.
      // Staying on page nine of a search that now matches three things shows an empty
      // table and looks broken.
      if (patch.page === undefined && changesTheRows(patch)) next.page = 0;

      if (!owns) {
        setLocal(next);
        return;
      }
      const encoded = encodeGridState(next, defaults);
      // Under this grid's own names, so a second grid on the page is untouched.
      const written: Record<string, string | number | undefined> = {};
      for (const key of GRID_QUERY_KEYS) {
        written[gridParam(prefix, key)] = encoded[key];
      }
      void navigate({
        to: ".",
        // `replace`, so typing six characters into the search box does not put six entries
        // in the history for the back button to walk out of one at a time.
        replace: true,
        search: ((prev: Record<string, unknown>) => ({
          ...prev,
          ...written,
        })) as never,
      });
    },
    [owns, state, defaults, navigate, prefix],
  );

  return [state, apply];
}

/** Whether a change means a different set of rows, rather than a different view of them. */
function changesTheRows(patch: Partial<GridState>): boolean {
  return (
    patch.q !== undefined ||
    patch.sort !== undefined ||
    "group" in patch ||
    patch.size !== undefined ||
    patch.ticked !== undefined
  );
}
