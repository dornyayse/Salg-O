import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { apis } from "@/api/client";

import type { ChangeIntent, IntentOp } from "@/api/master";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useFormatTranslators } from "@/formats/catalog";
import { correctableFields } from "@/formats";

/**
 * *Edit and send again* for a refused change, in the fields its format declares for that
 * collection (`FormatDefinition.correctable`).
 *
 * Filled with what was sent; what is sent back is the same change with the corrections laid
 * over it, under its original base so whatever moved meanwhile is merged rather than
 * overwritten. Renders nothing for a change its format offers no fields for — that one is sent
 * again as it was, or put away. `docs/BORROWING_MASTER.md`, *Rejection and retry*.
 */
export function CorrectChange({
  eventId,
  intent,
  busy,
  onSend,
}: {
  eventId: string;
  intent: ChangeIntent;
  busy: boolean;
  onSend: (op: IntentOp) => void;
}) {
  const t = useFormatTranslators();
  const [open, setOpen] = useState(false);
  const op = intent.op;
  const editable = op.kind === "plugin_create" || op.kind === "plugin_update";
  const fields = editable ? correctableFields(op.plugin_id, op.collection) : null;
  const sent = (editable ? op.doc : {}) as Record<string, unknown>;
  const [draft, setDraft] = useState<Record<string, string>>({});
  if (!editable || !fields) return null;

  const start = () => {
    setDraft(Object.fromEntries(fields.map((f) => [f.field, sent[f.field] == null ? "" : String(sent[f.field])])));
    setOpen(true);
  };
  const send = () => {
    const corrected: Record<string, unknown> = { ...sent };
    for (const spec of fields) {
      const value = (draft[spec.field] ?? "").trim();
      corrected[spec.field] = spec.numeric ? (value === "" ? null : Number(value)) : value;
    }
    onSend({ ...op, doc: corrected });
    setOpen(false);
  };

  return (
    <>
      <Button size="sm" variant="outline" disabled={busy} loading={busy} onClick={start}>
        <FormattedMessage
          defaultMessage="Edit and send again"
          description="Reopen a refused change in its fields, to correct and resend it"
        />
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              <FormattedMessage
                defaultMessage="Correct and send again"
                description="Title of the dialog correcting a refused change"
              />
            </DialogTitle>
          </DialogHeader>
          {intent.error ? <p className="text-sm text-destructive">{intent.error}</p> : null}
          <div className="grid gap-3 sm:grid-cols-2">
            {fields.map((spec, index) => (
              <div key={spec.field} className="grid gap-1">
                <Label className="text-xs" htmlFor={`correct-${spec.field}`}>
                  {t(op.plugin_id, spec.label)}
                </Label>
                {spec.pick ? (
                  <Choice
                    id={`correct-${spec.field}`}
                    eventId={eventId}
                    pluginId={op.plugin_id}
                    collection={spec.pick}
                    value={draft[spec.field] ?? ""}
                    onChange={(value) => setDraft({ ...draft, [spec.field]: value })}
                  />
                ) : (
                  <Input
                    id={`correct-${spec.field}`}
                    className="h-9"
                    autoFocus={index === 0}
                    inputMode={spec.numeric ? "numeric" : undefined}
                    value={draft[spec.field] ?? ""}
                    onChange={(e) => setDraft({ ...draft, [spec.field]: e.currentTarget.value })}
                    onKeyDown={(e) => e.key === "Enter" && send()}
                  />
                )}
              </div>
            ))}
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setOpen(false)}>
              <FormattedMessage defaultMessage="Cancel" description="Close the correction dialog without sending" />
            </Button>
            <Button onClick={send}>
              <FormattedMessage defaultMessage="Send" description="Send the corrected change" />
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** One of a collection's documents, by name — a field declared with `pick`. */
function Choice({
  id,
  eventId,
  pluginId,
  collection,
  value,
  onChange,
}: {
  id: string;
  eventId: string;
  pluginId: string;
  collection: string;
  value: string;
  onChange: (value: string) => void;
}) {
  const docs = useQuery({
    queryKey: ["correct-choices", eventId, pluginId, collection],
    queryFn: async () =>
      (await apis.online.get<{ id?: string; name?: string }[]>(
        `/api/events/${eventId}/plugins/${pluginId}/data/${collection}`,
      )).data,
  });
  const options = (docs.data ?? []).filter((d) => d.id);
  return (
    <select
      id={id}
      className="h-9 rounded-md border bg-background px-2 text-sm"
      value={value}
      onChange={(e) => onChange(e.currentTarget.value)}
    >
      {options.some((d) => d.id === value) ? null : <option value={value}>{value || "—"}</option>}
      {options.map((d) => (
        <option key={d.id} value={d.id}>
          {d.name ?? d.id}
        </option>
      ))}
    </select>
  );
}
