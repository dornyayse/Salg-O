import { createFileRoute } from "@tanstack/react-router";
import { useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  type TemplateSummary,
  usePrintTemplates,
  useResetPrintTemplate,
  useSavePrintTemplate,
} from "@/api/printTemplates";
import { Boundary } from "@/components/Boundary";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { slipDocWords } from "@/print/labels";
import { SlipTemplateEditor } from "@/print/editor/SlipTemplateEditor";
import { slipOf } from "@/print/template";

export const Route = createFileRoute("/super-admin/print-templates")({
  head: () => ({ meta: [{ title: "Print templates · steel" }] }),
  component: PrintTemplatesPage,
});

// The sign-in and administrator check, and the way back, both live in the `/super-admin`
// layout now — this page is inside its rail rather than off to one side of it.
function PrintTemplatesPage() {
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage
            defaultMessage="Print templates"
            description="Heading of the print template editor"
          />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="The slip a finish prints when a card is read, one per event type and shared by every race on this server. Edited here because it is the club's paper rather than one race's."
            description="Subheading of the print template editor"
          />
        </p>
      </div>

      <Boundary>
        <Templates />
      </Boundary>
    </section>
  );
}

function Templates() {
  const templates = usePrintTemplates();

  return (
    <div className="grid gap-4">
      {templates.data.map((template) => (
        <TemplateEditor key={template.schema_id} template={template} />
      ))}
    </div>
  );
}

function TemplateEditor({ template }: { template: TemplateSummary }) {
  const save = useSavePrintTemplate();
  const reset = useResetPrintTemplate();
  const [open, setOpen] = useState(false);
  const intl = useIntl();
  const words = useMemo(() => slipDocWords(intl), [intl]);
  const stored = useMemo(() => slipOf(template, words), [template, words]);

  return (
    <Card>
      <CardContent className="grid gap-3 py-4">
        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1">
            <p className="truncate font-medium">{template.schema_name}</p>
            <p className="font-mono text-xs text-muted-foreground">
              {template.format_name} · {template.schema_id}
            </p>
          </div>
          {template.customised ? (
            <Badge variant="secondary">
              <FormattedMessage
                defaultMessage="Edited"
                description="Badge on a print template somebody has saved"
              />
            </Badge>
          ) : (
            <Badge variant="outline">
              <FormattedMessage
                defaultMessage="Default"
                description="Badge on a print template still on the built-in default"
              />
            </Badge>
          )}
          {stored.kind === "html" ? (
            <Badge variant="outline">
              <FormattedMessage
                defaultMessage="Hand-written HTML"
                description="Badge on a print template written as HTML before slips were documents"
              />
            </Badge>
          ) : null}
          <Button size="sm" variant="outline" onClick={() => setOpen((was) => !was)}>
            {open ? (
              <FormattedMessage
                defaultMessage="Close"
                description="Button collapsing a print template editor"
              />
            ) : (
              <FormattedMessage
                defaultMessage="Edit"
                description="Button opening a print template editor"
              />
            )}
          </Button>
        </div>

        {open ? (
          <SlipTemplateEditor
            stored={template}
            saving={save.isPending}
            error={save.error ?? reset.error}
            onSave={(slip) => save.mutate({ schemaId: template.schema_id, ...slip })}
            actions={
              template.customised ? (
                <Button
                  size="sm"
                  variant="ghost"
                  className="text-destructive"
                  disabled={reset.isPending}
                  loading={reset.isPending}
                  onClick={() => reset.mutate(template.schema_id)}
                >
                  <FormattedMessage
                    defaultMessage="Back to the default"
                    description="Resets a print template to the built-in one"
                  />
                </Button>
              ) : null
            }
          />
        ) : null}
      </CardContent>
    </Card>
  );
}
