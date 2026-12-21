import * as React from "react";
import { useIntl } from "react-intl";
import { FormattedMessage } from "react-intl";

import { type ColumnSpec, MODIFIED_AT, originalOf } from "@/api/grid";
import {
  type ChangeWarning,
  type OptionBadge,
  CellEditor,
  CellValue,
  canEdit,
  cellText,
  warnedOptions,
} from "@/components/DataGrid/cells";
import { RelativeTime } from "@/components/RelativeTime";
import { Button } from "@/components/ui/button";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/menu";
import { cn } from "@/lib/utils";
import type { Flash } from "./flash";

/**
 * One record, wide as a row and narrow as a card.
 *
 * Its own component for one reason: **`React.memo`**. Rendered inline, every keystroke that
 * committed a cell re-rendered all fifty rows and their editors, and on a phone at a
 * registration desk that is the difference between a list that answers and one that thinks
 * about it. Here, a row re-renders when *that row* changes — which is why every prop is a
 * primitive or a stable callback, and why the editing state arrives as this row's field
 * rather than as the grid's `{ id, field }`.
 */
/**
 * The width of the "when was this touched" cell on a recent list.
 *
 * Fixed, and exported, because it is the one cell whose *content* decides its width —
 * "now" and "in 3 months" are the same column — and a column that resizes per row is a
 * column that pushes every cell to its left to a different place on every row. The header
 * carries a spacer of exactly this width for the same reason: it is not a heading, it is
 * the promise that the columns above and below line up.
 */
export const MODIFIED_WIDTH = "w-28";

/**
 * One thing that can be done to one row.
 *
 * Offered by the screen that drew the grid rather than by the grid, because what can be
 * done to a record is the screen's knowledge: the grid knows how to show a card read and
 * nothing at all about whose run it was.
 */
export interface RowAction {
  key: string;
  label: React.ReactNode;
  run: (row: Record<string, unknown>) => void | Promise<void>;
  /** Shown but not pressable, with the reason on hover. */
  disabled?: boolean;
  disabledReason?: string;
  /** Removes or detaches something. Coloured, and put below a rule. */
  destructive?: boolean;
}

export interface GridRowProps {
  row: Record<string, unknown>;
  id: string;
  columns: ColumnSpec[];
  /** The heading column on a narrow card. */
  heading?: ColumnSpec;
  /** What could go under it, in order; the card shows the first few with a value. */
  onCard: ColumnSpec[];
  can: { manage: boolean; record: boolean; administer: boolean };
  selectable: boolean;
  selected: boolean;
  /** The field being edited **in this row**, or null. */
  editingField: string | null;
  /**
   * Ids to names, **per column**, and the choices each editor offers.
   *
   * Per column rather than one map, because a grid can point at two collections at once —
   * a course belongs to a round and is run by several classes — and one map meant the second
   * column showed ids.
   */
  labels?: Record<string, Map<string, string>>;
  referenceOptions: Record<string, { value: string; label: string }[]>;
  /** For a `numbered_within` column: the numbers this row may take, the next one last. */
  numberOptions?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => { value: string; label: string }[];
  /** For a `suggest` column: what has already been typed into it here. */
  suggestions: Record<string, string[]>;
  /** Marks the choices that need a second thought. */
  warnChange?: ChangeWarning;
  /** Drawn beside each choice of a reference column — see `OptionBadge`. */
  optionBadge?: OptionBadge;
  /** For a `reference` column the reader may edit: making the record pointed at. */
  onCreateReference?: (name: string) => Promise<string | null>;
  /** The one column `onCreateReference` makes records for; every other reference only picks. */
  createsFor?: string;
  /** A recent row carries when it changed; an arranged one does not. */
  showModified: boolean;
  /** What this row offers, in its menu and under the right mouse button. */
  rowActions: RowAction[];
  /** Lets the screen draw one cell itself; `undefined` means "as usual". */
  renderCell?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => React.ReactNode | undefined;
  /** Draws a cell's value only, the cell staying the grid's own to edit; `undefined` means "as usual". */
  renderValue?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => React.ReactNode | undefined;
  /** The screen's own control for this row, just before its menu — see `DataGrid`. */
  extra?: React.ReactNode;
  /** Lit because it just changed — see `flash.ts`. */
  flash?: Flash;
  onToggle: (id: string) => void;
  /** Narrow: several are being ticked, so a press on a card ticks it and does not open it. */
  picking?: boolean;
  /** A finger held on the row: ticks it, which on a card starts the ticking of several. */
  onLongPress?: (id: string) => void;
  onOpen: (row: Record<string, unknown>) => void;
  onEdit: (id: string, field: string) => void;
  onCommit: (id: string, column: ColumnSpec, value: unknown) => void;
  onCancelEdit: () => void;
}

/** How many label/value lines a narrow card shows before "Details". */
const CARD_LINES = 3;

/** Whether a cell has anything to show — `false` is a switch that is off, which says nothing. */
function hasValue(value: unknown): boolean {
  if (value === null || value === undefined || value === false) return false;
  if (typeof value === "string") return value.trim() !== "";
  if (Array.isArray(value)) return value.length > 0;
  return true;
}

function GridRowInner({
  row,
  id,
  columns,
  heading,
  onCard,
  can,
  selectable,
  picking = false,
  onLongPress,
  selected,
  editingField,
  labels,
  referenceOptions,
  numberOptions,
  suggestions,
  warnChange,
  optionBadge,
  onCreateReference,
  createsFor,
  showModified,
  rowActions,
  renderCell,
  renderValue,
  extra,
  flash,
  onToggle,
  onOpen,
  onEdit,
  onCommit,
  onCancelEdit,
}: GridRowProps) {
  const intl = useIntl();
  // Three lines under the heading, from the first columns that have a value on this row;
  // "Details" whenever there is more to the record, empty fields included — they are what
  // somebody opens it to fill in.
  // A cell the screen draws itself counts as saying something even when empty — the
  // Assign button on a read with no runner is exactly that.
  // A person's name in two columns reads as one on a card: "Bodnár Kristóf", not "Bodnár"
  // with the first name three lines down.
  const companion = heading?.field === "last_name" && hasValue(row.first_name) ? "first_name" : null;
  const shown = onCard
    .filter((column) => column.field !== companion)
    .map((column) => ({ column, custom: renderCell?.(column, row) }))
    .filter(({ column, custom }) => custom !== undefined || hasValue(row[column.field]))
    .slice(0, CARD_LINES);
  const headCustom = heading ? renderCell?.(heading, row) : undefined;
  const modified = showModified
    ? (row[MODIFIED_AT] as string | undefined)
    : undefined;

  // One menu, drawn at the end of the wide row and again beside the card's heading. It
  // used to live in the wide layout only, and the ⋯ is where *every* row action is — so
  // on a phone there was no way to reach any of them, on the screens a race is actually
  // operated from. The right button raises the same list, where there is one.
  const menu = (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          className="size-8 shrink-0"
          aria-label={intl.formatMessage({
            defaultMessage: "What can be done with this record",
            description: "Label of a grid row's menu button",
          })}
        >
          ⋯
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent>
        <RowItems
          row={row}
          actions={rowActions}
          onOpen={onOpen}
          Item={DropdownMenuItem}
          Separator={DropdownMenuSeparator}
        />
      </DropdownMenuContent>
    </DropdownMenu>
  );

  // **A finger held on a row ticks it** — what a held finger does to a list everywhere on a
  // phone — and the row's menu stays on its ⋯. A mouse keeps its right button. The context
  // menu's own trigger would open on the same hold, so it is switched off while a finger is
  // what is pointing: from the pointer going down, well before anything is held long enough.
  const holds = Boolean(selectable && onLongPress);
  const [byFinger, setByFinger] = React.useState(false);
  const hold = React.useRef<{ timer: number; x: number; y: number } | null>(null);
  // The press that ends a hold is not a press on the row: it would untick what was ticked.
  const swallow = React.useRef(false);
  const letGo = () => {
    if (hold.current) window.clearTimeout(hold.current.timer);
    hold.current = null;
  };
  const held = () => {
    letGo();
    swallow.current = true;
    // A tick under the finger, where the phone can give one.
    navigator.vibrate?.(12);
    onLongPress?.(id);
  };
  React.useEffect(() => letGo, []);
  const finger: React.HTMLAttributes<HTMLElement> = holds
    ? {
        onPointerDown: (e) => {
          const touch = e.pointerType !== "mouse";
          if (touch !== byFinger) setByFinger(touch);
          swallow.current = false;
          letGo();
          // Holding a field is how its text is selected and its caret moved.
          if (!touch || (e.target as HTMLElement).closest("input, textarea, select, [contenteditable]")) return;
          hold.current = { timer: window.setTimeout(held, HOLD_MS), x: e.clientX, y: e.clientY };
        },
        onPointerMove: (e) => {
          const at = hold.current;
          if (at && Math.hypot(e.clientX - at.x, e.clientY - at.y) > HOLD_SLOP) letGo();
        },
        onPointerUp: letGo,
        onPointerCancel: letGo,
        onPointerLeave: letGo,
        // Android says a hold this way, sooner than the timer where its own is shorter; and
        // what it would raise for one — the page's menu, a selection — is not wanted here.
        onContextMenu: (e) => {
          if (!byFinger) return;
          e.preventDefault();
          if (hold.current) held();
        },
        onClickCapture: (e) => {
          if (!swallow.current) return;
          swallow.current = false;
          e.preventDefault();
          e.stopPropagation();
        },
      }
    : {};

  const body = (
    <li
      className={cn(
        "px-3 py-1.5 hover:bg-muted/40 @2xl:py-1",
        picking && selected && "bg-primary/5",
        // Held, a row's text is not what is being selected.
        holds && byFinger && "select-none [-webkit-touch-callout:none]",
        flash === "direct" && "grid-flash-direct",
        flash === "implicit" && "grid-flash-implicit",
      )}
    >
      {/* Wide: one row of cells. */}
      <div className="hidden items-center gap-3 @2xl:flex">
        {selectable ? (
          <input
            type="checkbox"
            className="size-4 shrink-0 accent-primary"
            checked={selected}
            onChange={() => onToggle(id)}
            aria-label={intl.formatMessage({
              defaultMessage: "Select this record",
              description: "Label of a grid row's tick box",
            })}
          />
        ) : null}
        {columns.map((column) => {
          const isEditing = editingField === column.field;
          const editable = canEdit(column, can);
          return (
            <div key={column.field} className="min-w-0 flex-1 text-sm">
              {isEditing ? (
                <CellEditor
                  column={column}
                  value={row[column.field]}
                  options={
                    column.numbered_within
                      ? numberOptions?.(column, row)
                      : warnedOptions(
                          referenceOptions[column.field],
                          column,
                          row,
                          warnChange,
                          optionBadge,
                        )
                  }
                  suggestions={suggestions[column.field]}
                  onCreateReference={column.field === createsFor ? onCreateReference : undefined}
                  autoFocus
                  onCommit={(value) => onCommit(id, column, value)}
                  onCancel={onCancelEdit}
                />
              ) : (
                (renderCell?.(column, row) ?? (
                  <button
                    type="button"
                    disabled={!editable}
                    // Every column is the same width, so any of these can be cut short —
                    // and the one most worth reading is the verdict on a card nobody claims.
                    title={cellText(
                      column,
                      row[column.field],
                      labels?.[column.field],
                    )}
                    className={cn(
                      "block w-full truncate text-left",
                      editable &&
                        "rounded px-1 -mx-1 hover:bg-background hover:ring-1 hover:ring-border",
                    )}
                    onClick={() => editable && onEdit(id, column.field)}
                  >
                    {renderValue?.(column, row) ?? (
                      <CellValue
                        column={column}
                        value={row[column.field]}
                        labels={labels?.[column.field]}
                        original={originalOf(column, row)}
                      />
                    )}
                  </button>
                ))
              )}
            </div>
          );
        })}
        {showModified ? (
          <span
            className={cn(
              MODIFIED_WIDTH,
              "shrink-0 truncate text-right text-xs text-muted-foreground",
            )}
          >
            <RelativeTime at={modified} />
          </span>
        ) : null}
        {extra}
        {menu}
      </div>

      {/* Narrow: a card, for looking somebody up and opening them. The heading, and under it
          on one line what the first columns say — no labels, the values are their own: a
          class, a club, a card number. A press anywhere on it opens the record, where the
          rest is; ticking several is a table's work, and there is no tick box here. */}
      <div className="grid gap-0.5 @2xl:hidden">
        <div className="flex items-center gap-2">
          {picking && selectable ? (
            <input
              type="checkbox"
              className="size-5 shrink-0 accent-primary"
              checked={selected}
              onChange={() => onToggle(id)}
              aria-label={intl.formatMessage({
                defaultMessage: "Select this record",
                description: "Label of a grid row's tick box",
              })}
            />
          ) : null}
          {headCustom !== undefined ? (
            // The screen's own cell where the heading would be — an Assign on a read nobody
            // holds — is pressed for itself.
            <div className="min-w-0 flex-1">{headCustom}</div>
          ) : (
            <button
              type="button"
              className="min-w-0 flex-1 truncate text-left font-medium"
              onClick={() => (picking && selectable ? onToggle(id) : onOpen(row))}
            >
              {heading ? (
                <>
                  <CellValue
                    column={heading}
                    value={row[heading.field]}
                    labels={labels?.[heading.field]}
                  />
                  {companion ? <> {String(row[companion])}</> : null}
                </>
              ) : null}
            </button>
          )}
          {extra}
          {menu}
        </div>
        {shown.length > 0 || showModified ? (
          <div
            className={cn("flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5 text-xs text-muted-foreground", picking && selectable && "pl-7")}
            onClick={() => (picking && selectable ? onToggle(id) : onOpen(row))}
          >
            {shown.map(({ column, custom }, at) => (
              <React.Fragment key={column.field}>
                {at > 0 ? <span aria-hidden>·</span> : null}
                {custom !== undefined ? (
                  // The screen's own cell — the class order's arrows, a read's Assign — is
                  // pressed for itself, not for the record.
                  <span onClick={(e) => e.stopPropagation()}>{custom}</span>
                ) : (
                  <span className="max-w-full truncate" title={column.label}>
                    {renderValue?.(column, row) ?? (
                      <CellValue
                        column={column}
                        value={row[column.field]}
                        labels={labels?.[column.field]}
                        original={originalOf(column, row)}
                      />
                    )}
                  </span>
                )}
              </React.Fragment>
            ))}
            {showModified ? (
              <>
                {shown.length > 0 ? <span aria-hidden>·</span> : null}
                <RelativeTime at={modified} />
              </>
            ) : null}
          </div>
        ) : null}
      </div>
    </li>
  );

  // Right-click gives the same list as the button at the end of the row. Not a second set
  // of actions and not a shortcut to one of them: the same menu, so learning it one way is
  // learning it both. On a phone there is no right button and the ⋯ is the whole answer.
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild disabled={holds && byFinger} {...finger}>
        {body}
      </ContextMenuTrigger>
      <ContextMenuContent>
        <RowItems
          row={row}
          actions={rowActions}
          onOpen={onOpen}
          Item={ContextMenuItem}
          Separator={ContextMenuSeparator}
        />
      </ContextMenuContent>
    </ContextMenu>
  );
}

/**
 * The items themselves, drawn into whichever menu asked for them.
 *
 * One list for both, because two lists is how a menu ends up offering different things
 * depending on how it was opened. `Item` and `Separator` are passed in rather than the
 * whole menu, so this stays about *what* is on offer.
 */
function RowItems({
  row,
  actions,
  onOpen,
  Item,
  Separator,
}: {
  row: Record<string, unknown>;
  actions: RowAction[];
  onOpen: (row: Record<string, unknown>) => void;
  Item: React.ComponentType<{
    children: React.ReactNode;
    disabled?: boolean;
    destructive?: boolean;
    title?: string;
    onSelect?: (event: Event) => void;
  }>;
  Separator: React.ComponentType;
}) {
  const ordinary = actions.filter((action) => !action.destructive);
  const destructive = actions.filter((action) => action.destructive);

  return (
    <>
      {/* Always first, and always there: opening the record is what the ⋯ did before any
          of this, and a menu that moved it would cost everybody the thing they knew. */}
      <Item onSelect={() => onOpen(row)}>
        <FormattedMessage
          defaultMessage="Open"
          description="Menu item opening a grid row in a dialog"
        />
      </Item>
      {ordinary.length > 0 ? <Separator /> : null}
      {ordinary.map((action) => (
        <Item
          key={action.key}
          disabled={action.disabled}
          title={action.disabled ? action.disabledReason : undefined}
          onSelect={() => void action.run(row)}
        >
          {action.label}
        </Item>
      ))}
      {destructive.length > 0 ? <Separator /> : null}
      {destructive.map((action) => (
        <Item
          key={action.key}
          destructive
          disabled={action.disabled}
          title={action.disabled ? action.disabledReason : undefined}
          onSelect={() => void action.run(row)}
        >
          {action.label}
        </Item>
      ))}
    </>
  );
}

/** How long a finger rests on a row before it counts as held, and how far it may wander. */
const HOLD_MS = 480;
const HOLD_SLOP = 10;

export const GridRow = React.memo(GridRowInner);
