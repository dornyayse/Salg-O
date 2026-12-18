import { useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type TemplateSummary, usePrintTemplates } from "@/api/printTemplates";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { slipDocWords } from "@/print/labels";
import { SlipTemplateEditor } from "@/print/editor/SlipTemplateEditor";
import type { LevelSlip } from "@/print/printerProfileMatch";
import { slipOf } from "@/print/template";

/**
 * A level's own slips — an organisation's or a user's — one per event type. An event type
 * the level has no slip for prints the next level's; "Make our own" starts from the
 * deployment's slip for it, and removing one goes back to the level below.
 */
export function LevelSlipsEditor({
  templates,
  onSave,
  saving,
  error,
  readOnly = false,
  below,
}: {
  templates: Record<string, LevelSlip> | undefined;
  /** The level's templates after one change, to save whole. */
  onSave: (templates: Record<string, LevelSlip>) => void;
  saving: boolean;
  error?: unknown;
  readOnly?: boolean;
  /** What prints when this level has none: "your own slip, else the server's", say. */
  below: React.ReactNode;
}) {
  const global = usePrintTemplates();
  return (
    <div className="grid gap-3">
      <p className="text-sm text-muted-foreground">{below}</p>
      {global.data.map((summary) => (
        <LevelSlip
          key={summary.schema_id}
          summary={summary}
          own={templates?.[summary.schema_id]}
          readOnly={readOnly}
          saving={saving}
          error={error}
          onSave={(slip) => {
            const next = { ...(templates ?? {}) };
            if (slip) next[summary.schema_id] = slip;
            else delete next[summary.schema_id];
            onSave(next);
          }}
        />
      ))}
    </div>
  );
}

function LevelSlip({
  summary,
  own,
  readOnly,
  saving,
  error,
  onSave,
}: {
  summary: TemplateSummary;
  own: LevelSlip | undefined;
  readOnly: boolean;
  saving: boolean;
  error?: unknown;
  onSave: (slip: LevelSlip | null) => void;
}) {
  const intl = useIntl();
  const [open, setOpen] = useState(false);
  const words = useMemo(() => slipDocWords(intl), [intl]);
  // Our own where we have one, else the deployment's to start from.
  const stored = useMemo(() => (own ? { ...own, customised: true } : summary), [own, summary]);
  const kind = useMemo(() => slipOf(stored, words).kind, [stored, words]);

  return (
    <Card>
      <CardContent className="grid gap-3 py-4">
        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1">
            <p className="truncate font-medium">{summary.schema_name}</p>
            <p className="font-mono text-xs text-muted-foreground">
              {summary.format_name} · {summary.schema_id}
            </p>
          </div>
          {own ? (
            <Badge variant="secondary">
              <FormattedMessage defaultMessage="Own slip" description="Badge: this level has its own slip for the event type" />
            </Badge>
          ) : (
            <Badge variant="outline">
              <FormattedMessage defaultMessage="From the level below" description="Badge: this level prints the next level's slip" />
            </Badge>
          )}
          {kind === "html" ? (
            <Badge variant="outline">
              <FormattedMessage defaultMessage="Hand-written HTML" description="Badge on a print template written as HTML before slips were documents" />
            </Badge>
          ) : null}
          {readOnly && !own ? null : (
            <Button size="sm" variant="outline" onClick={() => setOpen((was) => !was)}>
              {open ? (
                <FormattedMessage defaultMessage="Close" description="Button collapsing a print template editor" />
              ) : own ? (
                readOnly ? (
                  <FormattedMessage defaultMessage="Show" description="Button showing a slip one may not edit" />
                ) : (
                  <FormattedMessage defaultMessage="Edit" description="Button opening a print template editor" />
                )
              ) : (
                <FormattedMessage defaultMessage="Make our own" description="Button starting a level's own slip from the server's" />
              )}
            </Button>
          )}
        </div>
        {open ? (
          <SlipTemplateEditor
            stored={stored}
            saving={saving}
            error={error}
            onSave={(slip) => (readOnly ? undefined : onSave({ html: slip.html, doc: slip.doc }))}
            actions={
              own && !readOnly ? (
                <Button size="sm" variant="ghost" className="text-destructive" disabled={saving} onClick={() => onSave(null)}>
                  <FormattedMessage defaultMessage="Remove our slip" description="Removes a level's own slip so the level below prints" />
                </Button>
              ) : null
            }
          />
        ) : null}
      </CardContent>
    </Card>
  );
}
