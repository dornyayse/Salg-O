import { ChevronDownIcon, ChevronUpIcon, EyeIcon, PencilOffIcon, RotateCcwIcon, SigmaIcon, EyeOffIcon, GripVerticalIcon, LockIcon, XIcon } from "lucide-react";
import { useState } from "react";
import { useIntl } from "react-intl";

import type { ConfigField, GridColumns } from "@/api/events";
import { stableJson } from "@/api/presets";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";

type State = "shown" | "hidden" | "off";
/** `{collection: {field: state, "@order": [field…]}}` — `steel_formats::ColumnState`, `ORDER_KEY`. */
type Answer = Record<string, Record<string, unknown>>;

const ORDER_KEY = "@order";
const STATES: State[] = ["shown", "hidden", "off"];
const ICONS = { shown: EyeIcon, hidden: EyeOffIcon, off: XIcon } as const;

function parse(value: string): Answer {
  try {
    const parsed: unknown = value ? JSON.parse(value) : {};
    return parsed && typeof parsed === "object" ? (parsed as Answer) : {};
  } catch {
    return {};
  }
}

/** A grid's columns in the answer's order: the ones it names first, the rest as the format has them. */
function ordered(grid: GridColumns, answer: Answer) {
  const order = answer[grid.collection]?.[ORDER_KEY];
  const names = Array.isArray(order) ? (order as string[]) : [];
  const rank = (field: string) => {
    const i = names.indexOf(field);
    return i === -1 ? Number.MAX_SAFE_INTEGER : i;
  };
  return grid.columns
    .map((column, i) => ({ column, i }))
    .sort((a, b) => rank(a.column.field) - rank(b.column.field) || a.i - b.i)
    .map(({ column }) => column);
}

function stateOf(answer: Answer | undefined, grid: string, column: GridColumns["columns"][number]): State {
  const own: State = column.default_hidden ? "hidden" : "shown";
  const said = answer?.[grid]?.[column.field];
  return said === "shown" || said === "hidden" || said === "off" ? said : own;
}

/**
 * A `columns` setting: per grid, its columns as compact tiles in their order, each shown, hidden
 * until somebody shows it, or not there at all, and movable. Only what differs from the format's
 * own is kept. Where a `base` (the preset's answer) is given, what differs from it is marked.
 */
export function ColumnsEditor({
  field,
  value,
  onChange,
  t,
  base,
  saved,
}: {
  field: ConfigField;
  value: string;
  onChange: (value: string) => void;
  t: (message: string) => string;
  base?: string;
  /** What is saved, where the page edits a draft: a column changed from it is marked orange. */
  saved?: string;
}) {
  const intl = useIntl();
  const answer = parse(value);
  const baseAnswer = base === undefined ? undefined : parse(base);
  const savedAnswer = saved === undefined ? undefined : parse(saved);
  const [dragging, setDragging] = useState<{ grid: string; field: string } | null>(null);
  const names: Record<State, string> = {
    shown: intl.formatMessage({ defaultMessage: "Shown", description: "A grid column that is shown" }),
    hidden: intl.formatMessage({ defaultMessage: "Hidden", description: "A grid column that exists but starts hidden" }),
    off: intl.formatMessage({ defaultMessage: "None", description: "A grid column that does not exist at all" }),
  };

  const write = (grid: string, change: (own: Record<string, unknown>) => void) => {
    const next: Answer = { ...answer, [grid]: { ...answer[grid] } };
    change(next[grid]);
    onChange(stableJson(next));
  };
  const setState = (grid: GridColumns, column: GridColumns["columns"][number], state: State) =>
    write(grid.collection, (own) => {
      if (state === (column.default_hidden ? "hidden" : "shown")) delete own[column.field];
      else own[column.field] = state;
    });
  /** Puts `field` at `to` in the grid's order; the format's own order is kept as no order at all. */
  const moveTo = (grid: GridColumns, field: string, to: number) =>
    write(grid.collection, (own) => {
      const fields = ordered(grid, answer).map((c) => c.field);
      const from = fields.indexOf(field);
      if (from === -1 || to < 0 || to >= fields.length || from === to) return;
      fields.splice(to, 0, ...fields.splice(from, 1));
      if (fields.every((f, i) => f === grid.columns[i]?.field)) delete own[ORDER_KEY];
      else own[ORDER_KEY] = fields;
    });

  /** What a reset goes back to: the preset where there is one, else the format's own. */
  const reference: Answer = baseAnswer ?? {};
  const resetOrder = (grid: GridColumns) =>
    write(grid.collection, (own) => {
      const order = reference[grid.collection]?.[ORDER_KEY];
      if (Array.isArray(order)) own[ORDER_KEY] = order;
      else delete own[ORDER_KEY];
    });
  /** The grid exactly as the reference has it: states and order. */
  const resetAll = (grid: GridColumns) =>
    write(grid.collection, (own) => {
      for (const key of Object.keys(own)) delete own[key];
      Object.assign(own, reference[grid.collection] ?? {});
    });

  // Anything in any grid not as the reference has it: what the block's own reset undoes.
  const anyOff = (field.grids ?? []).some(
    (grid) =>
      grid.columns.some((c) => stateOf(answer, grid.collection, c) !== stateOf(reference, grid.collection, c)) ||
      ordered(grid, answer).some((c, i) => c.field !== ordered(grid, reference)[i]?.field),
  );
  const anyDiffers =
    baseAnswer !== undefined &&
    (field.grids ?? []).some(
      (grid) =>
        grid.columns.some((c) => stateOf(answer, grid.collection, c) !== stateOf(baseAnswer, grid.collection, c)) ||
        ordered(grid, answer).some((c, i) => c.field !== ordered(grid, baseAnswer)[i]?.field),
    );

  return (
    <details className="min-w-0 rounded-md border p-3 sm:col-span-2">
      {/* Not a flex summary: that drops the disclosure triangle "Advanced settings" has. */}
      <summary className="cursor-pointer text-sm font-medium">
        <span className="inline-flex w-[calc(100%-1.25rem)] flex-wrap items-center gap-2 align-middle">
        {t(field.label)}
        {anyDiffers ? (
          <span className="rounded bg-sky-100 px-1.5 text-xs font-normal text-sky-900 dark:bg-sky-900/40 dark:text-sky-200">
            {intl.formatMessage({
              defaultMessage: "differs from the preset",
              description: "Legend of the ring marking a grid column that differs from the preset",
            })}
          </span>
        ) : null}
        {anyOff ? (
          <button
            type="button"
            onClick={(event) => {
              // A button in a summary would also open or close the block.
              event.preventDefault();
              onChange(stableJson(reference));
            }}
            className="ml-auto inline-flex cursor-pointer items-center gap-1 rounded border px-1.5 py-0.5 text-xs font-normal text-muted-foreground hover:bg-muted"
          >
            <RotateCcwIcon className="size-3" aria-hidden />
            {intl.formatMessage({
              defaultMessage: "Reset all",
              description: "Resets a grid's columns to the preset: shown/hidden/none and order",
            })}
          </button>
        ) : null}
        </span>
      </summary>
      <div className="mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
      {(field.grids ?? []).map((grid) => {
        const columns = ordered(grid, answer);
        const baseOrder = baseAnswer ? ordered(grid, baseAnswer).map((c) => c.field) : undefined;
        const savedOrder = savedAnswer ? ordered(grid, savedAnswer).map((c) => c.field) : undefined;
        const orderDiffers = baseOrder !== undefined && columns.some((c, i) => c.field !== baseOrder[i]);
        const differing = baseAnswer
          ? grid.columns.filter((c) => stateOf(answer, grid.collection, c) !== stateOf(baseAnswer, grid.collection, c)).length
          : 0;
        const changedFromFormat = Object.keys(answer[grid.collection] ?? {}).filter((k) => k !== ORDER_KEY).length;
        const statesOff = grid.columns.some(
          (c) => stateOf(answer, grid.collection, c) !== stateOf(reference, grid.collection, c),
        );
        const referenceOrder = ordered(grid, reference).map((c) => c.field);
        const orderOff = columns.some((c, i) => c.field !== referenceOrder[i]);
        return (
          <section key={grid.collection} className="min-w-0 rounded-lg border bg-card">
            <header className="flex flex-wrap items-center gap-x-2 gap-y-1 border-b px-3 py-2 text-sm">
              <span className="font-medium">{t(grid.label)}</span>
              {changedFromFormat > 0 ? (
                <span className="text-xs text-muted-foreground">
                  {intl.formatMessage(
                    {
                      id: "columns.changed",
                      defaultMessage: "{count, plural, one {# column changed} other {# columns changed}}",
                      description: "How many of a grid's columns differ from the format's own",
                    },
                    { count: changedFromFormat },
                  )}
                </span>
              ) : null}
              {differing > 0 ? (
                <span className="rounded bg-sky-100 px-1.5 text-xs text-sky-900 dark:bg-sky-900/40 dark:text-sky-200">
                  {intl.formatMessage(
                    {
                      id: "columns.differ",
                      defaultMessage: "{count, plural, one {# differs} other {# differ}} from the preset",
                      description: "How many of a grid's columns differ from the event's preset",
                    },
                    { count: differing },
                  )}
                </span>
              ) : null}
              {orderDiffers ? (
                <span className="rounded bg-sky-100 px-1.5 text-xs text-sky-900 dark:bg-sky-900/40 dark:text-sky-200">
                  {intl.formatMessage({
                    defaultMessage: "order differs from the preset",
                    description: "A grid whose column order is not its preset's",
                  })}
                </span>
              ) : null}
              {statesOff || orderOff ? (
                <span className="ml-auto flex flex-wrap gap-1">
                  {/* Always, when anything differs: states and order both go back. */}
                  {statesOff || orderOff ? (
                    <button
                      type="button"
                      onClick={() => resetAll(grid)}
                      className="inline-flex cursor-pointer items-center gap-1 rounded border px-1.5 py-0.5 text-xs text-muted-foreground hover:bg-muted"
                    >
                      <RotateCcwIcon className="size-3" aria-hidden />
                      {intl.formatMessage({
                        defaultMessage: "Reset all",
                        description: "Resets a grid's columns to the preset: shown/hidden/none and order",
                      })}
                    </button>
                  ) : null}
                  {orderOff ? (
                    <button
                      type="button"
                      onClick={() => resetOrder(grid)}
                      className="inline-flex cursor-pointer items-center gap-1 rounded border px-1.5 py-0.5 text-xs text-muted-foreground hover:bg-muted"
                    >
                      <RotateCcwIcon className="size-3" aria-hidden />
                      {intl.formatMessage({
                        defaultMessage: "Reset order",
                        description: "Puts a grid's columns back in the preset's order",
                      })}
                    </button>
                  ) : null}
                </span>
              ) : null}
            </header>
            <ol className="grid gap-1 p-2">
              {columns.map((column, index) => {
                const now = stateOf(answer, grid.collection, column);
                const was = stateOf(baseAnswer, grid.collection, column);
                const differs = baseAnswer !== undefined && now !== was;
                // Where the preset has it, when that is somewhere else.
                const basePlace = baseOrder ? baseOrder.indexOf(column.field) : -1;
                const moved = basePlace !== -1 && basePlace !== index;
                // Not saved yet: its state or its place is not what is stored.
                const unsaved =
                  savedAnswer !== undefined &&
                  (now !== stateOf(savedAnswer, grid.collection, column) || savedOrder?.[index] !== column.field);
                const label = t(column.label);
                const over = dragging && dragging.grid === grid.collection && dragging.field !== column.field;
                return (
                  <li
                    key={column.field}
                    draggable
                    onDragStart={(event) => {
                      event.dataTransfer.effectAllowed = "move";
                      setDragging({ grid: grid.collection, field: column.field });
                    }}
                    onDragEnd={() => setDragging(null)}
                    onDragOver={(event) => {
                      if (over) event.preventDefault();
                    }}
                    onDrop={(event) => {
                      event.preventDefault();
                      if (over && dragging) moveTo(grid, dragging.field, index);
                      setDragging(null);
                    }}
                    className={cn(
                      "flex min-w-0 items-center gap-1 rounded-md border bg-card py-1 pl-1 pr-1 text-sm",
                      now === "hidden" && "border-dashed",
                      now === "off" && "border-dashed bg-muted/50 text-muted-foreground",
                      unsaved
                        ? "border-amber-300 bg-amber-50 dark:border-amber-700 dark:bg-amber-950/40"
                        : differs && "border-sky-300 bg-sky-50/60 dark:border-sky-800 dark:bg-sky-950/30",
                      dragging?.field === column.field && "opacity-40",
                    )}
                  >
                    <GripVerticalIcon className="size-4 shrink-0 cursor-grab text-muted-foreground" aria-hidden />
                    <span
                      className={cn(
                        "w-5 shrink-0 text-right text-xs tabular-nums",
                        moved ? "font-semibold text-sky-700 dark:text-sky-400" : "text-muted-foreground",
                      )}
                    >
                      {index + 1}.
                    </span>
                    <span className={cn("min-w-0 flex-1 truncate", now === "off" && "line-through")}>{label}</span>
                    {column.computed || column.readonly ? (
                      <Tooltip
                        content={
                          column.about
                            ? t(column.about)
                            : column.computed
                              ? intl.formatMessage({
                                  defaultMessage: "Worked out by Salg-O; nobody types in it.",
                                  description: "Tooltip of a computed grid column that says nothing more about itself",
                                })
                              : intl.formatMessage({
                                  defaultMessage: "Read-only: filled in by an import, a reader or Salg-O, not typed in the grid.",
                                  description: "Tooltip of a grid column nobody edits by hand",
                                })
                        }
                      >
                        <span
                          tabIndex={0}
                          className="flex shrink-0 cursor-help rounded text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                          aria-label={
                            column.computed
                              ? intl.formatMessage({ defaultMessage: "Computed", description: "A grid column steel works out" })
                              : intl.formatMessage({ defaultMessage: "Read-only", description: "A grid column nobody edits by hand" })
                          }
                        >
                          {column.computed ? (
                            <SigmaIcon className="size-3.5" aria-hidden />
                          ) : (
                            <PencilOffIcon className="size-3.5" aria-hidden />
                          )}
                        </span>
                      </Tooltip>
                    ) : null}
                    {moved ? (
                      <Tooltip
                        content={intl.formatMessage(
                          { defaultMessage: "{place}. in the preset", description: "Where the preset puts a grid column, when it is elsewhere now" },
                          { place: basePlace + 1 },
                        )}
                      >
                        <span
                          tabIndex={0}
                          className="shrink-0 cursor-help rounded bg-sky-100 px-1 text-[10px] tabular-nums text-sky-900 dark:bg-sky-900/40 dark:text-sky-200"
                        >
                          {intl.formatMessage(
                            { defaultMessage: "was {place}.", description: "Short: the preset's place for a grid column that has moved" },
                            { place: basePlace + 1 },
                          )}
                        </span>
                      </Tooltip>
                    ) : null}
                    <TileButton
                      label={intl.formatMessage({ defaultMessage: "Move up", description: "Moves a grid column one place earlier" })}
                      disabled={index === 0}
                      onClick={() => moveTo(grid, column.field, index - 1)}
                    >
                      <ChevronUpIcon className="size-3.5" />
                    </TileButton>
                    <TileButton
                      label={intl.formatMessage({ defaultMessage: "Move down", description: "Moves a grid column one place later" })}
                      disabled={index === columns.length - 1}
                      onClick={() => moveTo(grid, column.field, index + 1)}
                    >
                      <ChevronDownIcon className="size-3.5" />
                    </TileButton>
                    {!column.locked && now !== stateOf(reference, grid.collection, column) ? (
                      <TileButton
                        label={intl.formatMessage({
                          defaultMessage: "Reset",
                          description: "Resets one grid column to the preset's shown/hidden/none, keeping its place",
                        })}
                        disabled={false}
                        onClick={() => setState(grid, column, stateOf(reference, grid.collection, column))}
                      >
                        <RotateCcwIcon className="size-3.5" />
                      </TileButton>
                    ) : null}
                    {column.locked ? (
                      <Tooltip
                        content={intl.formatMessage({
                          defaultMessage: "always shown",
                          description: "A grid column that cannot be hidden or removed",
                        })}
                      >
                        <span
                          tabIndex={0}
                          className="flex size-6 cursor-help items-center justify-center rounded text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                        >
                          <LockIcon className="size-3.5" aria-hidden />
                        </span>
                      </Tooltip>
                    ) : (
                      <span role="radiogroup" aria-label={label} className="flex rounded border">
                        {STATES.map((state) => {
                          const Icon = ICONS[state];
                          return (
                            <Tooltip
                              key={state}
                              content={
                                differs && was === state
                                  ? `${names[state]} — ${intl.formatMessage({ defaultMessage: "the preset's", description: "Marks the state a grid column has in the preset" })}`
                                  : names[state]
                              }
                            >
                            <button
                              type="button"
                              role="radio"
                              aria-checked={now === state}
                              aria-label={names[state]}
                              onClick={() => setState(grid, column, state)}
                              className={cn(
                                "flex size-6 cursor-pointer items-center justify-center first:rounded-l last:rounded-r disabled:cursor-not-allowed",
                                now === state
                                  ? state === "off"
                                    ? "bg-destructive text-white"
                                    : "bg-primary text-primary-foreground"
                                  : "text-muted-foreground hover:bg-muted",
                                // The preset's state, where it is not the one chosen: a soft blue outline.
                                differs && was === state && "text-sky-700 ring-1 ring-inset ring-sky-400 dark:text-sky-300",
                              )}
                            >
                              <Icon className="size-3.5" aria-hidden />
                            </button>
                            </Tooltip>
                          );
                        })}
                      </span>
                    )}
                  </li>
                );
              })}
            </ol>
          </section>
        );
      })}
      </div>
      <p className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
        {STATES.map((state) => {
          const Icon = ICONS[state];
          return (
            <span key={state} className="inline-flex items-center gap-1">
              <Icon className="size-3" aria-hidden />
              {names[state]}
            </span>
          );
        })}
        <span className="inline-flex items-center gap-1">
          <SigmaIcon className="size-3" aria-hidden />
          {intl.formatMessage({ defaultMessage: "Computed", description: "A grid column steel works out" })}
        </span>
        <span className="inline-flex items-center gap-1">
          <PencilOffIcon className="size-3" aria-hidden />
          {intl.formatMessage({ defaultMessage: "Read-only", description: "A grid column nobody edits by hand" })}
        </span>
        <span className="inline-flex items-center gap-1">
          <GripVerticalIcon className="size-3" aria-hidden />
          {intl.formatMessage({
            defaultMessage: "drag, or ↑ ↓, to reorder",
            description: "Legend of the grid column tiles: how to change the order",
          })}
        </span>
        {baseAnswer !== undefined ? (
          <span className="inline-flex items-center gap-1">
            <span className="inline-block size-3 rounded-sm border border-sky-300 bg-sky-50" aria-hidden />
            {intl.formatMessage({
              defaultMessage: "differs from the preset",
              description: "Legend of the ring marking a grid column that differs from the preset",
            })}
          </span>
        ) : null}
        {baseAnswer !== undefined ? (
          <span className="inline-flex items-center gap-1">
            <span className="inline-block size-3 rounded-sm ring-1 ring-inset ring-sky-400" aria-hidden />
            {intl.formatMessage({
              defaultMessage: "the preset's state",
              description: "Legend: the blue-outlined button is the state a grid column has in the preset",
            })}
          </span>
        ) : null}
        {baseAnswer !== undefined ? (
          <span className="inline-flex items-center gap-1">
            <span className="rounded bg-sky-100 px-1 text-[10px] text-sky-900 dark:bg-sky-900/40 dark:text-sky-200">
              {intl.formatMessage(
                { defaultMessage: "was {place}.", description: "Short: the preset's place for a grid column that has moved" },
                { place: "N" },
              )}
            </span>
            {intl.formatMessage({
              defaultMessage: "the preset's place",
              description: "Legend: the badge giving where the preset puts a moved grid column",
            })}
          </span>
        ) : null}
      </p>
      {field.help ? <p className="mt-1 text-xs text-muted-foreground">{t(field.help)}</p> : null}
    </details>
  );
}

function TileButton({
  label,
  disabled,
  onClick,
  children,
}: {
  label: string;
  disabled: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  const button = (
    <button
      type="button"
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className="flex size-6 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-muted disabled:cursor-default disabled:opacity-30"
    >
      {children}
    </button>
  );
  // A disabled button gives a tooltip nothing to hang on; it says nothing worth hearing either.
  return disabled ? button : <Tooltip content={label}>{button}</Tooltip>;
}
