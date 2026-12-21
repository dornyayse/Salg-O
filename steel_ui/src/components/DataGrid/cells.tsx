import { useStateFrom } from "@/lib/useStateFrom";
import * as React from "react";
import { ArrowDownIcon, ArrowUpIcon, GripVerticalIcon, XIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import type { ColumnSpec } from "@/api/grid";
import {
  type PickerOption,
  ValuePicker,
} from "@/components/DataGrid/ValuePicker";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useTimeFormat } from "@/lib/timeFormat";

/**
 * Showing and editing one cell, by the column's declared kind.
 *
 * The kinds are a closed set on purpose (`steel_event::plugin_manifest::ColumnKind`): a
 * manifest picks an editor the host already knows how to draw rather than describing one,
 * so a bundle cannot ask for a control that does not exist and the host cannot be asked
 * to interpret arbitrary markup from a plugin.
 */

/** Seconds as `m:ss` — a race time, a split. Never subject to the reader's clock. */
function asDuration(seconds: number): string {
  const sign = seconds < 0 ? "-" : "";
  const total = Math.abs(Math.round(seconds));
  return `${sign}${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}

/** Parses `m:ss`, `mm:ss` or a plain number of seconds back. */
function parseDuration(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  const parts = trimmed.split(":");
  if (parts.length === 1) {
    const n = Number(parts[0]);
    return Number.isFinite(n) ? n : null;
  }
  const [m, s] = parts.map(Number);
  return Number.isFinite(m) && Number.isFinite(s) ? m * 60 + s : null;
}

/**
 * A course as it is written down: codes in order, separated by spaces.
 *
 * Space rather than comma because that is how a course is read out and written on a control
 * description — and because it keeps a long course narrow enough to still fit a cell.
 */
function asList(value: unknown): string {
  return Array.isArray(value)
    ? value.map((item) => String(item)).join(" ")
    : String(value);
}

/**
 * A set of references as the names it points at, comma-separated.
 *
 * Comma rather than the space a course uses: these are words, and "F12B F14B N20B" reads as
 * one odd name where "F12B, F14B, N20B" reads as three. An id whose document has gone —
 * a class deleted after it was ticked — reads as the grid's labels say, "[deleted
 * category]"; the bare id only while those are still loading.
 */
function asReferences(value: unknown, labels?: Map<string, string>): string {
  if (!Array.isArray(value))
    return value === null || value === undefined ? "" : String(value);
  return value.map((id) => labels?.get(String(id)) ?? String(id)).join(", ");
}

/**
 * Parses a typed course back into the ordered array that is stored.
 *
 * Commas, spaces and newlines all separate, because all three are how people actually type
 * one — pasted from a spreadsheet, read off a map, or copied from an email. Empty entries
 * are dropped rather than kept as blanks, so a trailing comma is not a control.
 *
 * Nothing is coerced to a number: a control code is an identifier that happens to look like
 * one, and `031` is not `31` to the box that reads it.
 */
function parseList(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

/**
 * A cell's value as plain text.
 *
 * Every column in the table is the same width, so any cell can be truncated — a class, a
 * club, a runner's name, the verdict on a card. The row hangs this off `title`, so the full
 * value is one hover away rather than gone. `CellValue` renders it, which is what keeps the
 * tooltip and the cell from ever saying different things.
 *
 * `clock` is the exception it does not cover: a time of day depends on the reader's 12/24
 * hour choice and so has to be formatted inside a component. It is also the one kind that
 * never truncates, being four characters wide.
 */

/** What an option whose value is the empty string is carried as inside a select. */
const EMPTY_OPTION = "\u0000empty";

export function cellText(
  column: ColumnSpec,
  value: unknown,
  labels?: Map<string, string>,
): string | undefined {
  if (value === null || value === undefined || value === "") return undefined;
  switch (column.kind) {
    case "boolean":
      return undefined;
    case "duration":
      return typeof value === "number" ? asDuration(value) : String(value);
    case "clock":
      return undefined;
    case "select":
      return (
        column.options?.find((o) => o.value === String(value))?.label ??
        String(value)
      );
    case "reference":
      return labels?.get(String(value)) ?? String(value);
    case "references":
      return asReferences(value, labels);
    case "list":
      return asList(value);
    default:
      return String(value);
  }
}

/** What a cell shows when it is not being edited. */
export function CellValue({
  column,
  value,
  labels,
  original,
}: {
  column: ColumnSpec;
  value: unknown;
  /** Ids to names, for a `reference` column. */
  labels?: Map<string, string>;
  /** What the source said, when this cell was corrected by hand (`originalOf`). */
  original?: unknown;
}) {
  if (original !== undefined) {
    return (
      <span className="inline-flex min-w-0 items-baseline gap-1.5">
        <CellValue column={column} value={value} labels={labels} />
        <EditedMark original={cellText(column, original, labels) ?? "—"} />
      </span>
    );
  }
  // Empty that means something — "every round" — said in muted words rather than blank.
  if (column.empty_label && (value == null || value === "" || (Array.isArray(value) && value.length === 0))) {
    return <span className="text-muted-foreground">{column.empty_label}</span>;
  }
  return <PlainCellValue column={column} value={value} labels={labels} />;
}

/** "Edited", and what it was: beside a cell whose source value somebody corrected. */
function EditedMark({ original }: { original: string }) {
  const intl = useIntl();
  return (
    <span className="shrink-0 text-xs text-muted-foreground">
      <span className="rounded bg-amber-100 px-1 text-amber-900 dark:bg-amber-900/40 dark:text-amber-100">
        {intl.formatMessage({
          defaultMessage: "edited",
          description: "Badge on a grid cell whose value from an import was corrected by hand",
        })}
      </span>{" "}
      {intl.formatMessage(
        {
          defaultMessage: "originally {value}",
          description: "Beside a corrected grid cell: the value its source gave",
        },
        { value: original },
      )}
    </span>
  );
}

function PlainCellValue({
  column,
  value,
  labels,
}: {
  column: ColumnSpec;
  value: unknown;
  labels?: Map<string, string>;
}) {
  const { clockSeconds } = useTimeFormat();

  // An empty *array* is the same statement as an empty cell, and has to be said the same
  // way: an entry list imports classes with `[]` for their courses, so most classes start
  // here and a bare `[]` rendered as nothing at all looked like a broken column.
  const empty = value === null || value === undefined || value === "";
  if (
    empty ||
    (column.kind === "list" && Array.isArray(value) && value.length === 0)
  ) {
    // An em dash rather than an empty cell: a blank looks like the column failed to
    // render, while a dash says plainly that there is nothing there yet.
    // Faint: a column of dashes is a column of nothing, and should read as one.
    return <span className="text-muted-foreground/35">—</span>;
  }

  switch (column.kind) {
    case "boolean":
      return <span>{value ? "✓" : "—"}</span>;
    case "duration":
      return (
        <span className="tabular-nums">
          {typeof value === "number" ? asDuration(value) : String(value)}
        </span>
      );
    case "clock":
      return (
        <span className="tabular-nums">
          {typeof value === "number" ? clockSeconds(value) : String(value)}
        </span>
      );
    case "number":
      return <span className="tabular-nums">{String(value)}</span>;
    case "select":
      return <span>{cellText(column, value, labels)}</span>;
    case "reference":
      // The id itself while the names are still loading, so the row does not jump when
      // they arrive — and so a reference to something deleted still shows *something*.
      return <span>{cellText(column, value, labels)}</span>;
    case "references":
      // Names, not ids, and wrapping rather than truncated: the set is the point of the
      // cell — "which classes run this course" is unreadable as three of eight.
      return (
        <span className="break-words">{cellText(column, value, labels)}</span>
      );
    case "list":
      // `tabular-nums` because a course is read as a column of codes down a screen of
      // classes, and proportional digits make two courses of the same length look
      // different lengths.
      return <span className="tabular-nums break-words">{asList(value)}</span>;
    default:
      return <span className="break-words">{String(value)}</span>;
  }
}

/**
 * The editor for one cell.
 *
 * `onCommit` fires on blur or Enter rather than on every keystroke: a request per
 * character would be a request per character, and Escape has to be able to mean "forget
 * it" — which it cannot if every letter was already saved.
 */
export function CellEditor({
  column,
  value,
  options,
  suggestions,
  onCreateReference,
  autoFocus,
  onCommit,
  onCancel,
  id,
}: {
  column: ColumnSpec;
  value: unknown;
  /** For a `reference` column: the documents it may point at. For a numbered one: the free numbers. */
  options?: PickerOption[];
  /** For a `suggest` column: what has already been typed into it. */
  suggestions?: string[];
  /**
   * For a `reference` column: making the thing being pointed at.
   *
   * A class typed at the registration desk that does not exist yet is the case — the
   * alternative is leaving the entry, going to the classes screen, adding it, and coming
   * back. Absent where the reader may not write that collection, which the server checks
   * again anyway.
   */
  onCreateReference?: (name: string) => Promise<string | null>;
  autoFocus?: boolean;
  onCommit: (next: unknown) => void;
  onCancel?: () => void;
  /** The control's id, for the `<label htmlFor>` naming it in a form. */
  id?: string;
}) {
  const intl = useIntl();
  const asText = React.useCallback(
    (v: unknown) => {
      if (v === null || v === undefined) return "";
      if (column.kind === "duration" && typeof v === "number")
        return asDuration(v);
      if (column.kind === "list") return asList(v);
      return String(v);
    },
    [column.kind],
  );
  // Follows the value when it changes underneath — a refresh landing while a cell is open
  // should show what was saved, not what this editor happened to be holding.
  const [text, setText] = useStateFrom(asText(value), value);

  const commit = () => {
    switch (column.kind) {
      case "number": {
        const trimmed = text.trim();
        if (!trimmed) return onCommit(null);
        const n = Number(trimmed);
        return onCommit(Number.isFinite(n) ? n : null);
      }
      case "duration":
      case "clock":
        return onCommit(parseDuration(text));
      // An empty course commits `[]` rather than `null`, unlike every other kind. The
      // field is a list either way, and the readiness check that asks whether a class has
      // a course reads the two identically (`is_blank`) — but a cleared cell that turned
      // the field into `null` would differ from the `[]` an entry-list import writes, for
      // no reason anybody could see.
      case "list":
        return onCommit(parseList(text));
      default:
        return onCommit(text.trim() === "" ? null : text);
    }
  };

  if (column.kind === "boolean") {
    return (
      <input
        id={id}
        type="checkbox"
        className="size-4 accent-primary"
        checked={Boolean(value)}
        autoFocus={autoFocus}
        onChange={(e) => onCommit(e.currentTarget.checked)}
      />
    );
  }

  if (column.kind === "references") {
    return (
      <ReferenceTicks
        value={value}
        options={options ?? []}
        ordered={column.reference?.ordered ?? false}
        autoFocus={autoFocus}
        onCommit={onCommit}
        onCancel={onCancel}
      />
    );
  }

  if (column.kind === "reference") {
    return (
      <ValuePicker
        id={id}
        value={value === null || value === undefined ? null : String(value)}
        options={options ?? []}
        autoFocus={autoFocus}
        onSelect={(next) => onCommit(next)}
        createLabel={
          onCreateReference
            ? (typed) =>
                intl.formatMessage(
                  {
                    defaultMessage: "Add “{name}”",
                    description:
                      "Picker row creating the record being pointed at",
                  },
                  { name: typed },
                )
            : undefined
        }
        onCreate={
          onCreateReference
            ? async (typed) => {
                const id = await onCreateReference(typed);
                if (id) onCommit(id);
              }
            : undefined
        }
      />
    );
  }

  if (column.numbered_within) {
    return (
      <ValuePicker
        id={id}
        value={value === null || value === undefined ? null : String(value)}
        options={options ?? []}
        autoFocus={autoFocus}
        onSelect={(next) => onCommit(next === null ? null : Number(next))}
      />
    );
  }

  if (column.suggest) {
    // The value *is* the text, so the options are their own ids — a club is not a record
    // somewhere else, it is what was written in this column last time.
    return (
      <ValuePicker
        id={id}
        value={value === null || value === undefined ? null : String(value)}
        options={(suggestions ?? []).map((s) => ({ value: s, label: s }))}
        autoFocus={autoFocus}
        onSelect={(next) => onCommit(next)}
        createLabel={(typed) =>
          intl.formatMessage(
            {
              defaultMessage: "Use “{name}”",
              description:
                "Picker row taking a value that is not in the list yet",
            },
            { name: typed },
          )
        }
        onCreate={(typed) => onCommit(typed)}
      />
    );
  }

  if (column.kind === "select") {
    // An option may *be* the empty value — a status of "" is "Running" — and the select reads
    // "" as nothing chosen, so the field showed blank while its list ticked "Running". Such
    // an option travels under a stand-in, and an unset value is that option when there is one.
    const choices = (column.options ?? []).map((o) => ({
      value: o.value === "" ? EMPTY_OPTION : o.value,
      label: o.label,
    }));
    const hasEmpty = choices.some((c) => c.value === EMPTY_OPTION);
    const current = value === null || value === undefined ? "" : String(value);
    return (
      <Select
        value={current === "" && hasEmpty ? EMPTY_OPTION : current}
        onValueChange={(next) => onCommit(next === EMPTY_OPTION ? "" : next)}
      >
        <SelectTrigger id={id} size="sm" className="h-8 w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {choices.map((choice) => (
            <SelectItem key={choice.value} value={choice.value}>
              {choice.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  }

  return (
    <Input
      id={id}
      className="h-8"
      // The browser's own date picker, which writes `2026-11-22` whatever the reader's locale.
      type={column.kind === "date" ? "date" : undefined}
      // `inputMode` rather than `type="number"`: a number input on a phone brings up the
      // right keypad, but it also silently discards what it cannot parse as somebody
      // types, and a duration is typed as `4:10`.
      //
      // A list gets the ordinary keyboard despite being all digits: the decimal keypad has
      // no space and no comma, which are the two characters that make a course a course.
      inputMode={
        column.kind === "text" || column.kind === "list" || column.kind === "date"
          ? undefined
          : "decimal"
      }
      value={text}
      autoFocus={autoFocus}
      onChange={(e) => setText(e.currentTarget.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        }
        if (e.key === "Escape") {
          e.preventDefault();
          setText(asText(value));
          onCancel?.();
        }
      }}
    />
  );
}

/** Whether this reader may change this column, given their role on the event. */
/**
 * Why setting `column` to `value` on `row` needs a second thought, or `null` when it does not.
 * A screen's own knowledge — the grid only marks the choice and asks before saving it.
 */
export type ChangeWarning = (
  column: ColumnSpec,
  row: Record<string, unknown>,
  value: unknown,
) => string | null;

/** What a screen draws beside one choice of a reference column, for one row. */
export type OptionBadge = (
  column: ColumnSpec,
  row: Record<string, unknown>,
  value: string,
) => React.ReactNode;

/** A reference column's choices for one row, each carrying its warning and badge if it has one. */
export function warnedOptions(
  options: PickerOption[] | undefined,
  column: ColumnSpec,
  row: Record<string, unknown>,
  warn: ChangeWarning | undefined,
  badge?: OptionBadge,
): PickerOption[] | undefined {
  if (!options || (!warn && !badge)) return options;
  return options.map((option) => {
    const warning = warn?.(column, row, option.value);
    const drawn = badge?.(column, row, option.value);
    return warning || drawn ? { ...option, warning: warning || undefined, badge: drawn } : option;
  });
}

export function canEdit(
  column: ColumnSpec,
  can: { manage: boolean; record: boolean; administer: boolean },
): boolean {
  switch (column.edit) {
    case "read":
      return true;
    case "record":
      return can.record;
    case "manage":
      return can.manage;
    case "administer":
      return can.administer;
    // No `edit` at all is a computed column; `public` is refused by the manifest
    // validator and cannot appear here.
    default:
      return false;
  }
}

/**
 * The editor for a set of references: every candidate, with a tick against the ones held.
 *
 * A tick-list rather than the one-row-at-a-time picker a single reference uses, because the
 * two are different acts. Choosing *the* class an entry is in is a lookup — you know the
 * answer and want to type three letters at it. Saying which classes run a course is a
 * **review**: the question is as much about the ones left unticked, and a list that shows
 * one row at a time cannot be read for that.
 *
 * **With a search box over it**, because a review of forty classes is still a review and
 * scrolling to find `H21B` is not one. Typing narrows the list and never hides what is
 * already ticked — the whole point is to see what you have chosen while choosing — so the
 * held ones stay visible and the search only takes away candidates.
 *
 * **Committed as it is ticked**, not on blur. There is no half-typed state to protect here
 * and nothing for Escape to undo — every tick is already a whole answer — so waiting would
 * only mean a set somebody could close and lose.
 */
export function ReferenceTicks({
  value,
  options,
  ordered,
  autoFocus,
  onCommit,
  onCancel,
}: {
  value: unknown;
  options: PickerOption[];
  ordered: boolean;
  autoFocus?: boolean;
  onCommit: (next: unknown) => void;
  onCancel?: () => void;
}) {
  const stored = React.useMemo(
    () => (Array.isArray(value) ? value.map((id) => String(id)) : []),
    [value],
  );
  // An ordered set stays open across commits, so it answers from what it last wrote rather
  // than waiting for the row to come back: two quick moves must not both start from the
  // order before the first.
  const [written, setWritten] = useStateFrom<string[] | null>(null, stored);
  const held = written ?? stored;
  const commit = (next: string[]) => {
    if (ordered) setWritten(next);
    onCommit(next);
  };

  const intl = useIntl();
  const [query, setQuery] = React.useState("");
  const needle = query.trim().toLowerCase();
  // Held first, then whatever matches. A class already on the course does not vanish because
  // somebody typed the name of a different one.
  const shown = React.useMemo(
    () =>
      options.filter(
        (option) =>
          held.includes(option.value) ||
          needle === "" ||
          option.label.toLowerCase().includes(needle),
      ),
    [options, held, needle],
  );

  const toggle = (id: string) => {
    const next = held.includes(id)
      ? held.filter((one) => one !== id)
      : [...held, id];
    // An ordered set keeps its own order, a new one going last. Otherwise kept in the target
    // collection's own order rather than the order they were ticked, so two courses carrying
    // the same classes read identically instead of recording the order somebody happened to
    // click in.
    commit(
      ordered
        ? next
        : options.map((o) => o.value).filter((one) => next.includes(one)),
    );
  };

  return (
    <div
      className="min-w-56 rounded-md border bg-background outline-none"
      // Focusable, so a click on its padding is not a click elsewhere.
      tabIndex={-1}
      onKeyDown={(event) => {
        if (ordered && event.key === "Escape") onCancel?.();
      }}
      onBlur={(event) => {
        if (ordered && !event.currentTarget.contains(event.relatedTarget as Node | null)) onCancel?.();
      }}
    >
      {options.length > 8 ? (
        <input
          value={query}
          autoFocus={autoFocus}
          onChange={(event) => setQuery(event.currentTarget.value)}
          placeholder={intl.formatMessage({
            defaultMessage: "Search",
            description:
              "Placeholder of the search box over a multi-reference tick list",
          })}
          className="w-full border-b bg-transparent px-2 py-1.5 text-sm outline-none"
        />
      ) : null}
      {ordered && held.length > 0 ? (
        <OrderedHeld held={held} options={options} onCommit={commit} />
      ) : null}
      <div className="max-h-56 overflow-y-auto p-1">
        {options.length === 0 ? (
          <p className="px-1.5 py-1 text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Nothing to choose from yet."
              description="A multi-reference cell whose target collection is empty"
            />
          </p>
        ) : (
          shown.map((option, index) => (
            <label
              key={option.value}
              className="flex cursor-pointer items-center gap-2 rounded-sm px-1.5 py-1 text-sm hover:bg-accent hover:text-accent-foreground"
            >
              <input
                type="checkbox"
                className="size-4 shrink-0 accent-primary"
                autoFocus={autoFocus && options.length <= 8 && index === 0}
                checked={held.includes(option.value)}
                onChange={() => toggle(option.value)}
              />
              {option.badge}
              <span className="min-w-0 flex-1 truncate">{option.label}</span>
            </label>
          ))
        )}
      </div>
      {held.length > 0 ? (
        <p className="border-t px-2 py-1 text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="{count} chosen"
            description="How many rows of a multi-reference tick list are ticked"
            values={{ count: held.length }}
          />
        </p>
      ) : null}
    </div>
  );
}

/**
 * The held references of an ordered set, in their order, to be arranged: dragged by the grip,
 * or moved a place with the arrows — which is also how it is done on a phone, where a drag
 * scrolls the page instead.
 */
function OrderedHeld({
  held,
  options,
  onCommit,
}: {
  held: string[];
  options: PickerOption[];
  onCommit: (next: string[]) => void;
}) {
  const intl = useIntl();
  const [dragged, setDragged] = React.useState<number | null>(null);
  // The order while a drag is under way, written once on the drop rather than at every row
  // the pointer passes.
  const [draft, setDraft] = React.useState<string[] | null>(null);
  const shown = draft ?? held;
  const byValue = React.useMemo(
    () => new Map(options.map((o) => [o.value, o])),
    [options],
  );

  const move = (from: number, to: number) => {
    if (from === to || to < 0 || to >= held.length) return;
    const next = [...held];
    const [one] = next.splice(from, 1);
    next.splice(to, 0, one);
    onCommit(next);
  };

  return (
    <ol
      className="max-h-56 overflow-y-auto border-b p-1"
      aria-label={intl.formatMessage({
        defaultMessage: "Order",
        description: "Accessible name of the list arranging the chosen rows of an ordered multi-reference cell",
      })}
    >
      {shown.map((id, index) => (
        <li
          key={id}
          draggable
          onDragStart={(event) => {
            setDragged(index);
            setDraft(held);
            event.dataTransfer.effectAllowed = "move";
          }}
          onDragOver={(event) => {
            if (dragged === null || !draft) return;
            event.preventDefault();
            if (dragged !== index) {
              const next = [...draft];
              const [one] = next.splice(dragged, 1);
              next.splice(index, 0, one);
              setDraft(next);
              setDragged(index);
            }
          }}
          onDrop={(event) => event.preventDefault()}
          onDragEnd={() => {
            if (draft && draft.join("\u0000") !== held.join("\u0000")) onCommit(draft);
            setDragged(null);
            setDraft(null);
          }}
          className={
            "flex items-center gap-1 rounded-sm px-1 py-0.5 text-sm" +
            (dragged === index ? " bg-accent" : "")
          }
        >
          <GripVerticalIcon className="size-4 shrink-0 cursor-grab text-muted-foreground" aria-hidden />
          <span className="w-5 shrink-0 text-right text-xs tabular-nums text-muted-foreground">
            {index + 1}.
          </span>
          {byValue.get(id)?.badge}
          <span className="min-w-0 flex-1 truncate">{byValue.get(id)?.label ?? id}</span>
          <button
            type="button"
            className="rounded p-0.5 hover:bg-accent disabled:opacity-30"
            disabled={index === 0}
            onClick={() => move(index, index - 1)}
            aria-label={intl.formatMessage({
              defaultMessage: "Move up",
              description: "Button moving a chosen row one place earlier in an ordered multi-reference cell",
            })}
          >
            <ArrowUpIcon className="size-3.5" aria-hidden />
          </button>
          <button
            type="button"
            className="rounded p-0.5 hover:bg-accent disabled:opacity-30"
            disabled={index === held.length - 1}
            onClick={() => move(index, index + 1)}
            aria-label={intl.formatMessage({
              defaultMessage: "Move down",
              description: "Button moving a chosen row one place later in an ordered multi-reference cell",
            })}
          >
            <ArrowDownIcon className="size-3.5" aria-hidden />
          </button>
          <button
            type="button"
            className="rounded p-0.5 hover:bg-accent"
            onClick={() => onCommit(held.filter((one) => one !== id))}
            aria-label={intl.formatMessage({
              defaultMessage: "Remove",
              description: "Button taking a chosen row out of an ordered multi-reference cell",
            })}
          >
            <XIcon className="size-3.5" aria-hidden />
          </button>
        </li>
      ))}
    </ol>
  );
}
