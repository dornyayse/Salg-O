import * as React from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type ColumnSpec, originalOf } from "@/api/grid";
import {
  type ChangeWarning,
  type OptionBadge,
  CellEditor,
  CellValue,
  canEdit,
  warnedOptions,
} from "@/components/DataGrid/cells";
import { refusedField, requestErrorText } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

/**
 * How a screen arranges its records' dialog, beyond what the columns say.
 *
 * The columns come from the server and are the grid's; what belongs together in a form —
 * the class first and whether it is a vacant place under it, no club for a place nobody
 * holds — is the screen's to say.
 */
export interface DialogLayout {
  /** Fields drawn first, in this order; the rest follow in the grid's order. */
  first?: string[];
  /** Kept for the next record after an add, like a sticky column. */
  sticky?: string[];
  /** Left out of the form, and out of what is saved, for this draft. */
  hidden?: (field: string, draft: Record<string, unknown>) => boolean;
  /** Said under a field, given the draft — the maps left in the class chosen. */
  note?: (field: string, draft: Record<string, unknown>) => React.ReactNode;
  /**
   * Drawn above the fields, with a way to fill several at once — a search in the register
   * that writes a person's name, club and card in. `fields` is what the form holds.
   */
  lead?: (
    draft: Record<string, unknown>,
    patch: (fields: Record<string, unknown>) => void,
    fields: ReadonlySet<string>,
  ) => React.ReactNode;
}

/**
 * One record, whole, in a dialog — and the same dialog is how a new one is added.
 *
 * One form for both because the fields are the same and two would drift apart, which is
 * exactly what happened in the bundles this replaces: each had an add form and an edit
 * form built from the same list of inputs, and they had already diverged.
 *
 * # Sticky columns
 *
 * A registration desk enters a queue of people in one class: the class stays put while
 * the name and the card are typed again. That is what `sticky` means on a column, and it
 * is why adding is a dialog that *reopens* with something already in it rather than a
 * blank one. Which field it is differs by format — a relay keeps the club — so it is
 * declared in the manifest rather than hard-coded here.
 */
export function RowDialog({
  open,
  onOpenChange,
  columns,
  row,
  blank,
  can,
  referenceOptions,
  numberOptions,
  suggestions,
  warnChange,
  optionBadge,
  onCreateReference,
  createsFor,
  saving,
  error,
  onSave,
  onDelete,
  layout,
  translate,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  columns: ColumnSpec[];
  /** The record being edited, or `null` to add one. */
  row: Record<string, unknown> | null;
  /** What a new record starts with, under whatever is sticky — or how to work it out from the
   * record just saved. */
  blank?: import("./DataGrid").NewRow;
  can: { manage: boolean; record: boolean; administer: boolean };
  referenceOptions: Record<string, { value: string; label: string }[]>;
  /** For a `numbered_within` column: the numbers this row may take, the next one last. */
  numberOptions?: (
    column: ColumnSpec,
    row: Record<string, unknown>,
  ) => { value: string; label: string }[];
  suggestions?: Record<string, string[]>;
  /** Marks the choices that need a second thought; the grid asks before saving one. */
  warnChange?: ChangeWarning;
  /** Drawn beside each choice of a reference column — see `OptionBadge`. */
  optionBadge?: OptionBadge;
  onCreateReference?: (name: string) => Promise<string | null>;
  /** The one column `onCreateReference` makes records for; every other reference only picks. */
  createsFor?: string;
  saving?: boolean;
  error?: unknown;
  onSave: (doc: Record<string, unknown>) => Promise<unknown>;
  onDelete?: () => void;
  layout?: DialogLayout;
  /**
   * The format's translator. A refusal from the format's own `validate` is one of its
   * sentences — "a competitor needs a name" — and reads in the reader's language only
   * through the format's catalogue.
   */
  translate?: (message: string) => string;
}) {
  const intl = useIntl();
  const adding = row === null;
  const [draft, setDraft] = React.useState<Record<string, unknown>>({});

  const blankFor = (saved?: Record<string, unknown>) =>
    typeof blank === "function" ? blank(saved) : { ...blank };

  // **Rebuilt whenever the dialog opens on a different record**, during render rather than in
  // an effect, so the first frame of the dialog already holds it. Keyed on the id rather than
  // the object, because the row is refetched on every poll and a new object identity for the
  // same record would wipe what somebody had half-typed.
  const rowId = typeof row?.id === "string" ? row.id : null;
  const openedOn = open ? `open:${rowId ?? ""}` : null;
  const [loadedFor, setLoadedFor] = React.useState<string | null>(null);
  // A refusal somebody has started fixing, by the error object: editing the field takes the red
  // away, and so does opening the dialog again over an old one.
  const [dismissed, setDismissed] = React.useState<unknown>(null);
  if (openedOn !== loadedFor) {
    setLoadedFor(openedOn);
    if (open) {
      setDraft(row ? { ...row } : blankFor());
      setDismissed(error);
    }
  }

  const [another, setAnother] = useAddAnother();

  const errorText = (() => {
    const text = requestErrorText(error, intl) ?? "";
    return translate ? translate(text) : text;
  })();

  const editable = (column: ColumnSpec) => canEdit(column, can);

  // The screen's order first, then the grid's. Adding leaves out what nobody types — a
  // computed name, a start worked out from the draw — since a new record has none yet.
  const first = layout?.first ?? [];
  const shown = [
    ...first.flatMap((field) => columns.filter((c) => c.field === field)),
    ...columns.filter((c) => !first.includes(c.field)),
  ].filter(
    (column) =>
      !(adding && !column.edit) && !layout?.hidden?.(column.field, draft),
  );

  // **A refusal about one field is said at that field**: its label and box go red, the
  // sentence sits under it, and it takes the focus, so the fix is where the eye already is.
  // Editing the field clears the red; a refusal with no field, or one at a field this form
  // does not show, is said under the form as before.
  const refusedAt = refusedField(error);
  const atField = refusedAt && shown.some((c) => c.field === refusedAt) ? refusedAt : null;
  const invalid = atField && dismissed !== error ? atField : null;
  React.useEffect(() => {
    if (atField) requestAnimationFrame(() => document.getElementById(`row-field-${atField}`)?.focus());
    // eslint-disable-next-line react-hooks/exhaustive-deps -- a new refusal, not a re-render
  }, [error]);
  const commit = (field: string, value: unknown) => {
    if (field === invalid) setDismissed(error);
    setDraft((d) => ({ ...d, [field]: value }));
  };

  const save = async () => {
    // What the form is not showing is not saved either: a name half-typed before the
    // record was made a vacant place would otherwise make it somebody after all.
    const doc = { ...draft };
    for (const column of columns) {
      if (layout?.hidden?.(column.field, draft)) delete doc[column.field];
    }
    // `false` is somebody saying no to the grid's question; the dialog stays as it was.
    // A refusal is shown from `error`, at its field or under the form; nothing to rethrow.
    try {
      if ((await onSave(doc)) === false) return;
    } catch {
      return;
    }
    if (adding && another) {
      // Keep what was declared sticky and clear the rest, so the next entry starts with
      // the class already chosen. The dialog stays open while "Add another" is ticked, as it
      // is unless somebody unticks it: a queue of people is entered one after another, and
      // closing it after each would be a press per person.
      const kept: Record<string, unknown> = blankFor(doc);
      for (const column of columns) {
        const sticky = column.sticky || layout?.sticky?.includes(column.field);
        if (sticky && draft[column.field] !== undefined) {
          kept[column.field] = draft[column.field];
        }
      }
      setDraft(kept);
    } else {
      onOpenChange(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[85svh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            {adding ? (
              <FormattedMessage
                defaultMessage="Add"
                description="Title of the data grid dialog when adding a record"
              />
            ) : (
              <FormattedMessage
                defaultMessage="Edit"
                description="Title of the data grid dialog when editing a record"
              />
            )}
          </DialogTitle>
        </DialogHeader>

        {layout?.lead?.(
          draft,
          (fields) => setDraft((d) => ({ ...d, ...fields })),
          new Set(columns.map((c) => c.field)),
        )}

        <div className="grid gap-3">
          {shown.map((column) => {
            const id = `row-field-${column.field}`;
            const note = layout?.note?.(column.field, draft);
            // A yes-or-no is a switch with its label beside it, not a lone tick box under
            // one: it reads as a choice about the whole record, which is what it is.
            if (column.kind === "boolean" && editable(column)) {
              const on = Boolean(draft[column.field]);
              return (
                <div key={column.field} className="grid gap-1.5">
                  <button
                    id={id}
                    type="button"
                    role="switch"
                    aria-checked={on}
                    aria-invalid={invalid === column.field || undefined}
                    onClick={() => commit(column.field, !on)}
                    className={cn(
                      "flex items-center justify-between gap-3 rounded-md border px-3 py-2 text-left text-sm font-medium transition-colors outline-none",
                      "focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50",
                      on
                        ? "border-primary bg-primary/10"
                        : "bg-card hover:bg-accent",
                      invalid === column.field && "border-destructive",
                    )}
                  >
                    {column.label}
                    <span
                      aria-hidden
                      className={cn(
                        "relative h-5 w-9 shrink-0 rounded-full transition-colors",
                        on ? "bg-primary" : "bg-input",
                      )}
                    >
                      <span
                        className={cn(
                          "absolute top-0.5 left-0.5 size-4 rounded-full bg-background shadow transition-transform",
                          on && "translate-x-4",
                        )}
                      />
                    </span>
                  </button>
                  {invalid === column.field ? <FieldError text={errorText} /> : null}
                  {note}
                </div>
              );
            }
            return (
              <div
                key={column.field}
                className={cn(
                  "grid gap-1.5",
                  // Whatever the editor is drawn with — a box, a text area, a picker.
                  // Important: the focus border would otherwise win, and the field has the focus.
                  invalid === column.field &&
                    "[&_[role=combobox]]:border-destructive! [&_button]:border-destructive! [&_input]:border-destructive! [&_textarea]:border-destructive!",
                )}
                // Typing clears it, not only the commit: a box commits when it is left.
                onInput={() => {
                  if (invalid === column.field) setDismissed(error);
                }}
              >
                <Label htmlFor={id} className={cn(invalid === column.field && "text-destructive")}>
                  {column.label}
                </Label>
                {editable(column) ? (
                  <CellEditor
                    id={id}
                    column={column}
                    value={
                      draft[column.field] ??
                      // A new record shows the number it will be given if left alone.
                      (adding && column.numbered_within
                        ? (numberOptions?.(column, draft).at(-1)?.value ?? null)
                        : null)
                    }
                    options={
                      column.numbered_within
                        ? numberOptions?.(column, draft)
                        : warnedOptions(
                            referenceOptions[column.field],
                            column,
                            row ?? draft,
                            warnChange,
                            optionBadge,
                          )
                    }
                    suggestions={suggestions?.[column.field]}
                    onCreateReference={column.field === createsFor ? onCreateReference : undefined}
                    onCommit={(next) => commit(column.field, next)}
                  />
                ) : (
                  // Shown rather than hidden: "you may not change this" is useful, and a
                  // field that vanishes by role makes two people describing the same
                  // screen disagree about what is on it.
                  <div className="rounded-md border bg-muted/40 px-3 py-1.5 text-sm">
                    <CellValue column={column} value={draft[column.field]} original={originalOf(column, draft)} />
                  </div>
                )}
                {invalid === column.field ? <FieldError text={errorText} /> : null}
                {note}
              </div>
            );
          })}
        </div>

        {error && !atField ? (
          <p role="alert" className="text-sm text-destructive">
            {errorText}
          </p>
        ) : null}

        <div className="mt-2 flex items-center gap-2">
          <Button type="button" onClick={save} disabled={saving} loading={saving}>
            {adding ? (
              <FormattedMessage
                defaultMessage="Add"
                description="Button adding a record from the grid dialog"
              />
            ) : (
              <FormattedMessage
                defaultMessage="Save"
                description="Button saving a record from the grid dialog"
              />
            )}
          </Button>
          <Button
            type="button"
            variant="ghost"
            onClick={() => onOpenChange(false)}
          >
            <FormattedMessage
              defaultMessage="Close"
              description="Button closing the grid dialog"
            />
          </Button>
          {adding ? (
            <label className="ml-auto flex cursor-pointer items-center gap-2 text-sm select-none">
              <input
                type="checkbox"
                className="size-4 cursor-pointer accent-primary"
                checked={another}
                onChange={(e) => setAnother(e.target.checked)}
              />
              <FormattedMessage
                defaultMessage="Add another"
                description="Tick box in the grid's add dialog: after adding, keep the dialog open for the next record"
              />
            </label>
          ) : null}
          {!adding && onDelete ? (
            <Button
              type="button"
              variant="ghost"
              className="ml-auto text-destructive"
              onClick={onDelete}
              aria-label={intl.formatMessage({
                defaultMessage: "Delete this record",
                description: "Label of the delete button in the grid dialog",
              })}
            >
              <FormattedMessage
                defaultMessage="Delete"
                description="Button deleting a record from the grid dialog"
              />
            </Button>
          ) : null}
        </div>
      </DialogContent>
    </Dialog>
  );
}

const ADD_ANOTHER_KEY = "steel.addAnother";

/** Whether adding keeps the dialog open for the next one: yes unless this device said no. */
function useAddAnother(): [boolean, (on: boolean) => void] {
  const [on, setOn] = React.useState(() => {
    try {
      return window.localStorage?.getItem(ADD_ANOTHER_KEY) !== "0";
    } catch {
      return true;
    }
  });
  const set = (next: boolean) => {
    setOn(next);
    try {
      window.localStorage?.setItem(ADD_ANOTHER_KEY, next ? "1" : "0");
    } catch {
      // Private browsing: for this visit only.
    }
  };
  return [on, set];
}

/** A refusal said under the field it is about. */
function FieldError({ text }: { text: string }) {
  return (
    <p role="alert" className="text-sm text-destructive">
      {text}
    </p>
  );
}
