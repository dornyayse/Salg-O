import * as React from "react";
import { CheckIcon, FilterIcon, SearchIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { type ColumnSpec, type GridSource, useColumnValues } from "@/api/grid";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/lib/utils";

/** One tick box, in the application's shapes rather than the platform's. */
function Tick({
  checked,
  indeterminate,
  onChange,
}: {
  checked: boolean;
  indeterminate?: boolean;
  onChange: () => void;
}) {
  return (
    <span className="relative flex size-4 shrink-0 items-center justify-center">
      {/* The real control is still an input, kept where a screen reader and the keyboard
          expect it — only the paint is ours. */}
      <input
        type="checkbox"
        className="peer absolute inset-0 cursor-pointer opacity-0"
        checked={checked}
        ref={(node) => {
          if (node) node.indeterminate = Boolean(indeterminate && !checked);
        }}
        onChange={onChange}
      />
      <span
        className={cn(
          "flex size-4 items-center justify-center rounded-[4px] border border-input transition-colors peer-focus-visible:ring-[3px] peer-focus-visible:ring-ring/50",
          checked && "border-primary bg-primary text-primary-foreground",
          indeterminate && !checked && "border-primary bg-primary/20",
        )}
        aria-hidden
      >
        {checked ? <CheckIcon className="size-3" /> : null}
        {indeterminate && !checked ? (
          <span className="h-0.5 w-2 rounded bg-primary" />
        ) : null}
      </span>
    </span>
  );
}

/**
 * The tick-box filter on a column heading.
 *
 * Modelled on the one thing every organiser already knows how to use — the filter button
 * in a spreadsheet: the column's own values, with how many rows hold each, a box to search
 * them, and select-all. It is not a query builder, and deliberately so; "these three
 * classes" is the question people actually have, and it is the only one this answers.
 *
 * The values come from the server, which is the only place that knows them: the browser
 * holds one page, so a filter list built from what is on screen would offer the fifty
 * clubs of the first fifty rows and silently miss the rest.
 */
export function ColumnFilter({
  source,
  column,
  selected,
  onChange,
  translate,
  /** For a `reference` column: what to show instead of the ids that are stored. */
  labelFor,
  /**
   * Whether the button carries the column's name.
   *
   * A narrow container has no header row to hang an icon off, so the filters appear as
   * their own chips under the toolbar — same popover, somewhere it can be reached.
   */
  withLabel = false,
}: {
  source: GridSource;
  column: ColumnSpec;
  selected: string[];
  onChange: (values: string[]) => void;
  translate?: (message: string) => string;
  labelFor?: (value: string) => string;
  withLabel?: boolean;
}) {
  const intl = useIntl();
  const [open, setOpen] = React.useState(false);
  const [search, setSearch] = React.useState("");
  // Only asked for while the popover is open: a grid of ten columns would otherwise make
  // ten of these requests on every page load, for lists nobody has looked at.
  const values = useColumnValues(source, open ? column.field : null);

  const label = (value: string) => {
    if (value === "") {
      return intl.formatMessage({
        defaultMessage: "(not set)",
        description: "Filter entry for rows with nothing in the column",
      });
    }
    if (labelFor) return labelFor(value);
    // A switch's two values are words, not the `true` and `false` the server counts them by.
    if (column.kind === "boolean" && (value === "true" || value === "false")) {
      return value === "true"
        ? intl.formatMessage({ defaultMessage: "Yes", description: "Filter entry for a switch that is on" })
        : intl.formatMessage({ defaultMessage: "No", description: "Filter entry for a switch that is off" });
    }
    if (column.kind === "select") {
      const option = column.options?.find((o) => o.value === value);
      if (option) return translate ? translate(option.label) : option.label;
    }
    return value;
  };

  const shown = (values.data ?? []).filter((v) =>
    label(v.value).toLowerCase().includes(search.trim().toLowerCase()),
  );
  const allShownSelected =
    shown.length > 0 && shown.every((v) => selected.includes(v.value));

  const toggle = (value: string) => {
    onChange(
      selected.includes(value)
        ? selected.filter((v) => v !== value)
        : [...selected, value],
    );
  };

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className={cn(
            "shrink-0 rounded hover:bg-muted hover:text-foreground",
            withLabel
              ? "flex items-center gap-1 border px-2 py-1 text-xs"
              : "p-0.5",
            // A filter that is on says so on the heading itself: a list quietly showing a
            // third of the entries, with the reason two clicks away, is how somebody
            // concludes the entries were lost.
            selected.length > 0 && "bg-primary/15 text-primary",
          )}
          aria-label={intl.formatMessage(
            {
              defaultMessage: "Filter by {column}",
              description:
                "Label of the tick-box filter button on a column heading",
            },
            { column: column.label },
          )}
        >
          <FilterIcon className="size-3" aria-hidden />
          {withLabel ? (
            <span className="truncate">
              {column.label}
              {selected.length > 0 ? ` (${selected.length})` : ""}
            </span>
          ) : null}
        </button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        className="w-64 p-2 text-popover-foreground"
      >
        <div className="relative">
          <SearchIcon
            className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground"
            aria-hidden
          />
          <Input
            className="h-8 pl-7"
            value={search}
            onChange={(e) => setSearch(e.currentTarget.value)}
            placeholder={intl.formatMessage({
              defaultMessage: "Search values",
              description:
                "Placeholder of the search box inside a column filter",
            })}
          />
        </div>

        <div className="mt-2 flex items-center justify-between gap-2 border-b pb-1.5 text-xs">
          <label className="flex cursor-pointer items-center gap-2">
            {/* Indeterminate is the honest state when a search is narrowing the list: some
                of what is on screen is ticked and some is not. */}
            <Tick
              checked={allShownSelected}
              indeterminate={shown.some((v) => selected.includes(v.value))}
              onChange={() => {
                const shownValues = shown.map((v) => v.value);
                onChange(
                  allShownSelected
                    ? selected.filter((v) => !shownValues.includes(v))
                    : [...new Set([...selected, ...shownValues])],
                );
              }}
            />
            <FormattedMessage
              defaultMessage="Select all"
              description="Ticks every value in a column filter"
            />
          </label>
          {selected.length > 0 ? (
            <button
              type="button"
              className="text-muted-foreground underline"
              onClick={() => onChange([])}
            >
              <FormattedMessage
                defaultMessage="Clear filter"
                description="Removes a column's filter entirely"
              />
            </button>
          ) : null}
        </div>

        <div className="mt-1 max-h-64 overflow-y-auto">
          {values.isPending ? (
            <p className="py-3 text-center text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Loading…"
                description="While a column's values are being fetched"
              />
            </p>
          ) : shown.length === 0 ? (
            <p className="py-3 text-center text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Nothing matches."
                description="Empty state of the column filter's own search"
              />
            </p>
          ) : (
            shown.map((entry) => (
              <label
                key={entry.value}
                className="flex cursor-pointer items-center gap-2 rounded-sm px-1.5 py-1 text-sm hover:bg-accent hover:text-accent-foreground"
              >
                <Tick
                  checked={selected.includes(entry.value)}
                  onChange={() => toggle(entry.value)}
                />
                <span className="min-w-0 flex-1 truncate">
                  {label(entry.value)}
                </span>
                {/* How many rows this would keep — the number that turns a list of forty
                    clubs into the eight that are actually running. */}
                <span className="shrink-0 tabular-nums text-xs text-muted-foreground">
                  {entry.count}
                </span>
              </label>
            ))
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
