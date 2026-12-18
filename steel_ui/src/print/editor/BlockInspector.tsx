/**
 * One block's properties, and nothing else's.
 *
 * The middle of the three panes described in `docs/PRINT_TEMPLATES.md`. Everything it edits
 * is a field of the document, so there is nothing here that the two compilers do not both
 * understand — which is what stops the editor being able to draw a slip that cannot print.
 */

import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  FIELDS,
  SPLIT_FIELDS,
  QR_MM,
  qrLayout,
  align,
  grow,
  size,
  weight,
  type Align,
  type Block,
  type Inline,
  type Size,
  type SplitColumn,
  type TextBlock,
} from "@/print/doc";

/** A small labelled control, which is most of this pane. */
function Field({ label, children }: { label: React.ReactNode; children: React.ReactNode }) {
  return (
    <label className="grid gap-1 text-xs">
      <span className="text-muted-foreground">{label}</span>
      {children}
    </label>
  );
}

/**
 * The one control this pane picks anything with.
 *
 * The application's own, never the browser's `<select>`. A platform widget is painted by
 * the platform: it ignores the theme, so a field picker came out as a white box in the
 * middle of a dark inspector, and it looks different on every browser besides. Same reason
 * `DataGrid/ValuePicker` is not a `<datalist>`.
 */
function Picker<T extends string>({
  value,
  onChange,
  options,
  className,
  label,
}: {
  value: T;
  onChange: (value: T) => void;
  options: { value: T; label: React.ReactNode }[];
  className?: string;
  label?: string;
}) {
  return (
    <Select value={value} onValueChange={(v) => onChange(v as T)}>
      <SelectTrigger aria-label={label} className={className ?? "h-8 text-xs"}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {options.map((o) => (
          <SelectItem key={o.value} value={o.value} className="text-xs">
            {o.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function useSizes(): { value: Size; label: string }[] {
  const intl = useIntl();
  return [
    { value: "small", label: intl.formatMessage({ defaultMessage: "Small", description: "Text size on a printed slip" }) },
    { value: "normal", label: intl.formatMessage({ defaultMessage: "Normal", description: "Text size on a printed slip" }) },
    { value: "medium", label: intl.formatMessage({ defaultMessage: "Medium", description: "Text size on a printed slip" }) },
    { value: "large", label: intl.formatMessage({ defaultMessage: "Large", description: "Text size on a printed slip" }) },
    { value: "huge", label: intl.formatMessage({ defaultMessage: "Huge", description: "Text size on a printed slip — the only one a receipt printer sets double" }) },
  ];
}

function useAligns(): { value: Align; label: string }[] {
  const intl = useIntl();
  return [
    { value: "left", label: intl.formatMessage({ defaultMessage: "Left", description: "Text alignment on a printed slip" }) },
    { value: "centre", label: intl.formatMessage({ defaultMessage: "Centre", description: "Text alignment on a printed slip" }) },
    { value: "right", label: intl.formatMessage({ defaultMessage: "Right", description: "Text alignment on a printed slip" }) },
  ];
}

/**
 * A line of text, as the pieces it is made of.
 *
 * Typed text and fields side by side, because that is what the document holds — no
 * `{{placeholder}}` to learn and no way to write one wrong. A field is picked from the list
 * of what a card read carries, so an editor cannot name something that will never arrive.
 */
function PartsEditor({
  parts,
  onChange,
}: {
  parts: Inline[];
  onChange: (parts: Inline[]) => void;
}) {
  const intl = useIntl();
  const replace = (i: number, part: Inline) =>
    onChange(parts.map((p, at) => (at === i ? part : p)));
  const remove = (i: number) => onChange(parts.filter((_p, at) => at !== i));

  return (
    <div className="flex flex-wrap items-center gap-1">
      {parts.map((part, i) => (
        <span key={i} className="flex items-center gap-0.5 rounded border bg-background pr-0.5">
          {"text" in part ? (
            <input
              value={part.text}
              onChange={(e) => replace(i, { text: e.currentTarget.value })}
              size={Math.max(4, part.text.length)}
              className="bg-transparent px-1.5 py-0.5 text-xs outline-none"
              aria-label={intl.formatMessage({
                defaultMessage: "Typed text",
                description: "A piece of a slip line that is words rather than a value",
              })}
            />
          ) : (
            <Picker
              value={part.field}
              onChange={(field) => replace(i, { field })}
              options={FIELDS.map((f) => ({ value: f, label: f }))}
              // Borderless, because the chip around it is the border. Everything else is
              // the ordinary trigger, so it is the same control as the pickers below.
              className="h-6 gap-1 border-0 px-1.5 py-0 font-mono text-[11px] shadow-none"
              label={intl.formatMessage({
                defaultMessage: "Which value",
                description: "Picks which field off the card read a slip line shows",
              })}
            />
          )}
          <button
            type="button"
            onClick={() => remove(i)}
            className="cursor-pointer px-1 text-xs text-muted-foreground hover:text-destructive"
            aria-label={intl.formatMessage({
              defaultMessage: "Remove this piece",
              description: "Removes one piece of a slip line",
            })}
          >
            ×
          </button>
        </span>
      ))}
      <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" onClick={() => onChange([...parts, { text: "" }])}>
        <FormattedMessage defaultMessage="+ text" description="Adds typed words to a slip line" />
      </Button>
      <Button size="sm" variant="ghost" className="h-6 px-1.5 text-xs" onClick={() => onChange([...parts, { field: "competitor.name" }])}>
        <FormattedMessage defaultMessage="+ value" description="Adds a value off the card read to a slip line" />
      </Button>
    </div>
  );
}

/** Parts, size, weight and alignment — everything a line of text is. */
function TextProps({
  block,
  onChange,
}: {
  block: TextBlock;
  onChange: (block: TextBlock) => void;
}) {
  const sizes = useSizes();
  const aligns = useAligns();
  return (
    <div className="grid gap-2">
      <PartsEditor parts={block.parts} onChange={(parts) => onChange({ ...block, parts })} />
      <div className="grid grid-cols-3 gap-2">
        <Field label={<FormattedMessage defaultMessage="Size" description="Label of the text size picker" />}>
          <Picker value={size(block)} onChange={(v) => onChange({ ...block, size: v })} options={sizes} />
        </Field>
        <Field label={<FormattedMessage defaultMessage="Alignment" description="Label of the text alignment picker" />}>
          <Picker value={align(block)} onChange={(v) => onChange({ ...block, align: v })} options={aligns} />
        </Field>
        <label className="flex items-end gap-1.5 pb-1.5 text-xs">
          <input
            type="checkbox"
            checked={weight(block) === "bold"}
            onChange={(e) => onChange({ ...block, weight: e.currentTarget.checked ? "bold" : "normal" })}
          />
          <FormattedMessage defaultMessage="Bold" description="Makes a line of a printed slip bold" />
        </label>
      </div>
    </div>
  );
}

export function BlockInspector({
  block,
  onChange,
}: {
  block: Block;
  onChange: (block: Block) => void;
}) {
  const intl = useIntl();
  const sizes = useSizes();
  const aligns = useAligns();

  switch (block.t) {
    case "text":
      return <TextProps block={block} onChange={onChange} />;

    case "row":
      return (
        <div className="grid gap-2">
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Each cell takes what it needs, and the last one sits against the edge of the paper."
              description="Explains how a row of a printed slip divides the line"
            />
          </p>
          {block.cells.map((cell, i) => (
            <div key={i} className="grid gap-2 rounded-md border p-2">
              <div className="flex items-center gap-2">
                <Button
                  size="sm"
                  variant="ghost"
                  className="ml-auto text-destructive"
                  onClick={() =>
                    onChange({ ...block, cells: block.cells.filter((_c, at) => at !== i) })
                  }
                >
                  <FormattedMessage defaultMessage="Remove cell" description="Removes one cell from a row" />
                </Button>
              </div>
              <TextProps
                block={cell.block}
                onChange={(b) =>
                  onChange({
                    ...block,
                    cells: block.cells.map((c, at) => (at === i ? { ...c, block: b } : c)),
                  })
                }
              />
            </div>
          ))}
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              onChange({
                ...block,
                cells: [...block.cells, { block: { t: "text", parts: [{ text: "" }] } }],
              })
            }
          >
            <FormattedMessage defaultMessage="Add a cell" description="Adds a cell to a row" />
          </Button>
        </div>
      );

    case "splits":
      return (
        <div className="grid gap-2">
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="These columns keep their shares, because they have to line up down the roll."
              description="Explains why the splits grid divides its line differently from a row"
            />
          </p>
          <div className="flex items-center gap-3">
            <label className="flex items-center gap-1.5 text-xs">
              <input
                type="checkbox"
                checked={block.header !== false}
                onChange={(e) => onChange({ ...block, header: e.currentTarget.checked })}
              />
              <FormattedMessage defaultMessage="Column headings" description="Whether the splits grid prints a heading row" />
            </label>
            <Field label={<FormattedMessage defaultMessage="Size" description="Label of the text size picker" />}>
              <Picker value={size(block)} onChange={(v) => onChange({ ...block, size: v })} options={sizes} />
            </Field>
          </div>
          {block.columns.map((column, i) => {
            const set = (patch: Partial<SplitColumn>) =>
              onChange({
                ...block,
                columns: block.columns.map((c, at) => (at === i ? { ...c, ...patch } : c)),
              });
            return (
              <div key={i} className="flex flex-wrap items-end gap-2 rounded-md border p-2">
                <Field label={<FormattedMessage defaultMessage="Value" description="Which part of a punch a splits column shows" />}>
                  <Picker
                    value={column.field}
                    onChange={(v) => set({ field: v })}
                    options={SPLIT_FIELDS.map((f) => ({ value: f, label: f }))}
                  />
                </Field>
                <Field label={<FormattedMessage defaultMessage="Heading" description="The word at the top of a splits column" />}>
                  <Input
                    value={column.label ?? ""}
                    onChange={(e) => set({ label: e.currentTarget.value })}
                    className="h-8 w-28 text-xs"
                  />
                </Field>
                <Field label={<FormattedMessage defaultMessage="Weight" description="How much of the line one cell takes" />}>
                  <Input
                    type="number"
                    min={0}
                    value={grow(column)}
                    onChange={(e) => set({ grow: Number(e.currentTarget.value) })}
                    className="h-8 w-20 text-xs"
                  />
                </Field>
                <Field label={<FormattedMessage defaultMessage="Alignment" description="Label of the text alignment picker" />}>
                  <Picker value={align(column)} onChange={(v) => set({ align: v })} options={aligns} />
                </Field>
                <Button
                  size="sm"
                  variant="ghost"
                  className="text-destructive"
                  onClick={() =>
                    onChange({ ...block, columns: block.columns.filter((_c, at) => at !== i) })
                  }
                >
                  <FormattedMessage defaultMessage="Remove" description="Removes a splits column" />
                </Button>
              </div>
            );
          })}
          <Button
            size="sm"
            variant="outline"
            onClick={() => onChange({ ...block, columns: [...block.columns, { field: "control" }] })}
          >
            <FormattedMessage defaultMessage="Add a column" description="Adds a column to the splits grid" />
          </Button>
        </div>
      );

    case "space":
      return (
        <Field label={<FormattedMessage defaultMessage="Millimetres" description="How much blank paper a spacer leaves" />}>
          <Input
            type="number"
            min={0}
            step={1}
            value={block.mm}
            onChange={(e) => onChange({ ...block, mm: Number(e.currentTarget.value) })}
            className="h-8 w-24 text-xs"
          />
        </Field>
      );

    case "qr":
      return (
        <div className="grid gap-2">
          <div className="flex flex-wrap items-end gap-2">
            <Field label={<FormattedMessage defaultMessage="Size (mm)" description="The QR code's side on a printed slip, in millimetres" />}>
              <Input
                type="number"
                min={QR_MM.min}
                max={QR_MM.max}
                step={1}
                // Empty is the paper's own size; a number is clamped where it is used.
                value={block.size ?? ""}
                placeholder={intl.formatMessage({ defaultMessage: "auto", description: "Placeholder: the QR code takes the paper's default size" })}
                onChange={(e) => {
                  const typed = e.currentTarget.value;
                  onChange({ ...block, size: typed === "" ? undefined : Number(typed) });
                }}
                className="h-8 w-20 text-xs"
              />
            </Field>
            <Field label={<FormattedMessage defaultMessage="Words" description="Where the QR block's text goes relative to the code" />}>
              <Picker
                value={qrLayout(block)}
                onChange={(v) => onChange({ ...block, layout: v })}
                options={[
                  {
                    value: "below",
                    label: <FormattedMessage defaultMessage="Under the code" description="QR block layout: text under the code" />,
                  },
                  {
                    value: "beside",
                    label: <FormattedMessage defaultMessage="Beside the code, on the right" description="QR block layout: text to the right of the code" />,
                  },
                ]}
              />
            </Field>
          </div>
          <Field label={<FormattedMessage defaultMessage="Text" description="Words of the template's own printed with the QR code" />}>
            <textarea
              value={block.text ?? ""}
              onChange={(e) => onChange({ ...block, text: e.currentTarget.value })}
              rows={2}
              className="w-full rounded-md border bg-transparent p-2 text-xs"
              placeholder={intl.formatMessage({
                defaultMessage: "e.g. Your results:",
                description: "Placeholder of the QR block's text box",
              })}
            />
          </Field>
          <label className="flex items-center gap-1.5 text-xs">
            <input
              type="checkbox"
              checked={block.caption !== false}
              onChange={(e) => onChange({ ...block, caption: e.currentTarget.checked })}
            />
            <FormattedMessage
              defaultMessage="Print the address with the code"
              description="Whether the QR block prints its link as text as well"
            />
          </label>
        </div>
      );

    case "html":
      return (
        <div className="grid gap-2">
          <Label className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Written out as it stands, and left out of the thermal slip — 32 characters have no way to be markup."
              description="Warns what the raw HTML block does and does not do"
            />
          </Label>
          <textarea
            value={block.html}
            onChange={(e) => onChange({ ...block, html: e.currentTarget.value })}
            spellCheck={false}
            className="h-40 w-full rounded-md border bg-transparent p-2 font-mono text-xs"
            aria-label={intl.formatMessage({
              defaultMessage: "The block's HTML",
              description: "Label of the raw HTML block's text box",
            })}
          />
        </div>
      );

    default:
      return (
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Nothing to set."
            description="Shown for a slip block that has no properties, like a dividing line"
          />
        </p>
      );
  }
}
