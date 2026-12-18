import { useStateFrom } from "@/lib/useStateFrom";
import { PlusIcon, Trash2Icon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { ENCODINGS } from "@/print/escpos";
import type { PrinterProfile } from "@/print/printerProfileMatch";

/**
 * A level's registered printers — the deployment's, an organisation's or a user's — edited
 * as rows and saved whole. A row names a printer by a part of its name, by its Bluetooth
 * address, or both; the address wins wherever it matches (`printerProfileMatch.ts`).
 */
export function PrinterListEditor({
  value,
  onSave,
  saving,
  error,
  readOnly = false,
}: {
  value: PrinterProfile[] | undefined;
  onSave: (printers: PrinterProfile[]) => void;
  saving: boolean;
  error?: unknown;
  /** A member who may print with the list but not change it. */
  readOnly?: boolean;
}) {
  const intl = useIntl();
  // What is stored, once it arrives; a save that came back replaces the draft with what the
  // server kept.
  const [rows, setRows] = useStateFrom<PrinterProfile[] | null>(value ?? null);
  const list = rows ?? [];
  const change = (index: number, patch: Partial<PrinterProfile>) =>
    setRows(list.map((row, i) => (i === index ? { ...row, ...patch } : row)));
  const dirty = JSON.stringify(list) !== JSON.stringify(value ?? []);

  return (
    <div className="grid gap-3">
      {list.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="No printers registered here." description="Empty printer list at one level" />
        </p>
      ) : null}
      {list.map((row, index) => (
        <div key={index} className="flex flex-wrap items-center gap-2 rounded-md border p-2">
          <Input
            className="w-40"
            value={row.name}
            disabled={readOnly}
            placeholder="PT-210"
            aria-label={intl.formatMessage({ defaultMessage: "Printer name", description: "Printer list: the name to match" })}
            onChange={(e) => change(index, { name: e.target.value })}
          />
          <Input
            className="w-44 font-mono"
            value={row.mac ?? ""}
            disabled={readOnly}
            placeholder="AA:BB:CC:DD:EE:FF"
            aria-label={intl.formatMessage({ defaultMessage: "Bluetooth address", description: "Printer list: a printer's MAC address" })}
            onChange={(e) => change(index, { mac: e.target.value || null })}
          />
          <Select value={row.encoding} disabled={readOnly} onValueChange={(encoding) => change(index, { encoding })}>
            <SelectTrigger
              className="w-48"
              aria-label={intl.formatMessage({ defaultMessage: "Encoding", description: "Printer list: the encoding column" })}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {ENCODINGS.map((e) => (
                <SelectItem key={e.id} value={e.id}>
                  {e.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {row.encoding !== "utf8" ? (
            <Input
              className="w-20"
              type="number"
              min={0}
              max={255}
              disabled={readOnly}
              value={row.code_page ?? ""}
              placeholder="18"
              aria-label={intl.formatMessage({ defaultMessage: "Code page", description: "Printer list: the ESC t number" })}
              onChange={(e) => change(index, { code_page: e.target.value === "" ? null : Number(e.target.value) })}
            />
          ) : null}
          <label className="flex items-center gap-1.5 text-sm">
            <Switch
              checked={row.cutter !== false}
              disabled={readOnly}
              onCheckedChange={(on) => change(index, { cutter: on ? null : false })}
            />
            <FormattedMessage defaultMessage="Cutter" description="Printer list: whether the printer has a paper cutter" />
          </label>
          <Input
            className="min-w-32 flex-1"
            value={row.note ?? ""}
            disabled={readOnly}
            aria-label={intl.formatMessage({ defaultMessage: "Note", description: "Printer list: a free note" })}
            placeholder={intl.formatMessage({ defaultMessage: "Note", description: "Printer list: a free note" })}
            onChange={(e) => change(index, { note: e.target.value })}
          />
          {readOnly ? null : (
            <Button
              size="icon"
              variant="ghost"
              aria-label={intl.formatMessage({ defaultMessage: "Remove", description: "Printer list: remove a row" })}
              onClick={() => setRows(list.filter((_, i) => i !== index))}
            >
              <Trash2Icon className="size-4" aria-hidden />
            </Button>
          )}
        </div>
      ))}
      {readOnly ? null : (
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="outline"
            onClick={() => setRows([...list, { name: "", mac: null, encoding: "utf8", code_page: null, cutter: null, note: "" }])}
          >
            <PlusIcon className="size-4" aria-hidden />
            <FormattedMessage defaultMessage="Add a printer" description="Button adding a row to the printer list" />
          </Button>
          <Button size="sm" disabled={!dirty || saving} loading={saving} onClick={() => onSave(list)}>
            <FormattedMessage defaultMessage="Save" description="Button saving the printer list" />
          </Button>
          {dirty ? (
            <Button size="sm" variant="ghost" onClick={() => setRows(value ?? [])}>
              <FormattedMessage defaultMessage="Undo changes" description="Button discarding the printer list's edits" />
            </Button>
          ) : null}
        </div>
      )}
      {error ? <RequestError error={error} /> : null}
    </div>
  );
}
