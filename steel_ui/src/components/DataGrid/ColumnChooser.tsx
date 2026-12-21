import { ChevronDownIcon, ChevronUpIcon, Columns3Icon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import type { ColumnSpec } from "@/api/grid";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/lib/utils";

/** What the chooser needs of a column: a grid's `ColumnSpec`, or a printed sheet's. */
export interface ChooserColumn {
  field: string;
  label: string;
}

/**
 * Which columns this reader wants, and in what order.
 *
 * The plugin's declaration is the *default*, not the law: a registration desk wants the
 * name, the class and the card and nothing else, while somebody reconciling the finish
 * wants the times — and both are looking at the same collection on the same afternoon. So
 * the set and the order are the reader's, kept per device, with the plugin's own order one
 * press away.
 *
 * What it cannot do is invent a column. The choices are exactly what the server sent, which
 * is what the manifest declared — so this arranges what is already permitted rather than
 * asking for anything new.
 */
export function ColumnChooser({
  columns,
  order,
  hidden,
  changed,
  onChange,
  onReset,
  bare = false,
}: {
  /** Every column the server sent, in the plugin's own order. */
  columns: ChooserColumn[];
  /** The reader's order, as fields. Fields not named here follow in declared order. */
  order: string[];
  hidden: string[];
  /** Whether the reader has arranged anything, which is what "Reset" undoes. */
  changed: boolean;
  onChange: (next: { order: string[]; hidden: string[] }) => void;
  onReset: () => void;
  /** The list alone, with no button and popover of its own. */
  bare?: boolean;
}) {
  const intl = useIntl();
  // Every column in the reader's order, **including the ones they have unticked**: a column
  // is hidden from the table, not moved. Unticking used to send it to the bottom of this
  // list, so turning it off and on again shuffled the table — and the row somebody had just
  // clicked jumped out from under the pointer.
  const listed = arrangeColumns(columns, order, []);

  const move = (field: string, by: number) => {
    const fields = listed.map((c) => c.field);
    const from = fields.indexOf(field);
    const to = from + by;
    if (from < 0 || to < 0 || to >= fields.length) return;
    fields.splice(to, 0, ...fields.splice(from, 1));
    onChange({ order: fields, hidden });
  };

  const toggle = (field: string) => {
    onChange({
      // The order is pinned as it stands the first time anything is hidden, so the
      // arrangement somebody is looking at is the one that gets remembered.
      order: order.length > 0 ? order : listed.map((c) => c.field),
      hidden: hidden.includes(field)
        ? hidden.filter((f) => f !== field)
        : [...hidden, field],
    });
  };

  const panel = (
      <>
        <div className="flex items-center justify-between gap-2 border-b pb-1.5">
          <span className="text-sm font-medium">
            <FormattedMessage
              defaultMessage="Columns"
              description="Heading of the column chooser"
            />
          </span>
          {changed ? (
            <button
              type="button"
              className="text-xs text-muted-foreground underline"
              onClick={onReset}
            >
              <FormattedMessage
                defaultMessage="Reset"
                description="Puts the columns back the way the plugin declared them"
              />
            </button>
          ) : null}
        </div>

        <div className="mt-1 max-h-72 overflow-y-auto">
          {listed.map((column, index) => {
            const isHidden = hidden.includes(column.field);
            return (
              <div
                key={column.field}
                className="flex items-center gap-1 rounded-sm px-1 py-1 text-sm hover:bg-accent hover:text-accent-foreground"
              >
                <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2">
                  <input
                    type="checkbox"
                    className="size-4 shrink-0 accent-primary"
                    checked={!isHidden}
                    onChange={() => toggle(column.field)}
                  />
                  <span
                    className={cn(
                      "min-w-0 flex-1 truncate",
                      isHidden && "text-muted-foreground",
                    )}
                  >
                    {column.label}
                  </span>
                </label>
                {/* Arrows rather than dragging: this is used on a phone at a registration
                    desk, and a drag inside a scrolling popover on a touch screen is a
                    gesture that fights the scroll. */}
                <button
                  type="button"
                  className="rounded p-0.5 text-muted-foreground hover:text-foreground disabled:opacity-30"
                  disabled={index === 0}
                  onClick={() => move(column.field, -1)}
                  aria-label={intl.formatMessage(
                    {
                      defaultMessage: "Move {column} earlier",
                      description: "Label of the column chooser's up arrow",
                    },
                    { column: column.label },
                  )}
                >
                  <ChevronUpIcon className="size-3.5" aria-hidden />
                </button>
                <button
                  type="button"
                  className="rounded p-0.5 text-muted-foreground hover:text-foreground disabled:opacity-30"
                  disabled={index === listed.length - 1}
                  onClick={() => move(column.field, 1)}
                  aria-label={intl.formatMessage(
                    {
                      defaultMessage: "Move {column} later",
                      description: "Label of the column chooser's down arrow",
                    },
                    { column: column.label },
                  )}
                >
                  <ChevronDownIcon className="size-3.5" aria-hidden />
                </button>
              </div>
            );
          })}
        </div>
      </>
  );
  // In a menu of the grid's own (its "View"): the list alone.
  if (bare) return panel;
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          size="sm"
          variant="outline"
          className={cn("h-8", changed && "border-primary/50 text-primary")}
          aria-label={intl.formatMessage({
            defaultMessage: "Choose columns",
            description: "Label of the column chooser button",
          })}
        >
          <Columns3Icon className="size-4" aria-hidden />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-72 p-2">
        {panel}
      </PopoverContent>
    </Popover>
  );
}

/**
 * The columns to draw: the reader's order, without the ones they hid.
 *
 * A column the reader has never seen — one the plugin gained in an update — appears in its
 * declared place rather than being dropped for not being in a list written before it
 * existed.
 */
export function arrangeColumns<C extends ChooserColumn>(
  columns: C[],
  order: string[],
  hidden: string[],
): C[] {
  const known = new Set(order);
  const byField = new Map(columns.map((c) => [c.field, c]));
  const arranged: C[] = [];
  for (const field of order) {
    const column = byField.get(field);
    if (column) arranged.push(column);
  }
  for (const [index, column] of columns.entries()) {
    if (known.has(column.field)) continue;
    // Where the plugin put it, as closely as the reader's order allows.
    arranged.splice(Math.min(index, arranged.length), 0, column);
  }
  return arranged.filter((c) => !hidden.includes(c.field));
}

/**
 * What is hidden before the reader has said anything.
 *
 * The plugin's `default_hidden` columns. Once the reader has touched the chooser their list
 * is the whole answer — including turning one of these back on — and "Reset" comes back
 * here rather than to everything-visible, because everything-visible was never the default.
 */
export function defaultHidden(columns: ColumnSpec[]): string[] {
  return columns.filter((c) => c.default_hidden).map((c) => c.field);
}

/** Where one grid's arrangement is kept. Per device, like the other display choices. */
export function columnPreferenceKey(source: {
  kind: string;
  eventId: string;
  pluginId?: string;
  collection?: string;
  /** Which administrators' list, for the three that share a kind. */
  list?: string;
}): string {
  return [
    "steel.grid.columns",
    source.kind,
    source.eventId,
    source.pluginId ?? "",
    source.collection ?? source.list ?? "",
  ].join(":");
}
