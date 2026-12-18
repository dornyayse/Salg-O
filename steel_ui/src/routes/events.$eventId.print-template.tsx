import { useQuery } from "@tanstack/react-query";
import { createFileRoute, Link, useParams } from "@tanstack/react-router";
import { ArrowLeftIcon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { canManage, useEvent, useSetEventPrintTemplate } from "@/api/events";
import { usePresets } from "@/api/presets";
import { fetchPrintTemplate } from "@/api/printTemplates";
import { useLeaveGuard } from "@/components/useLeaveGuard";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { eventParams } from "@/lib/eventLinks";
import { SlipTemplateEditor } from "@/print/editor/SlipTemplateEditor";

export const Route = createFileRoute("/events/$eventId/print-template")({
  head: () => ({ meta: [{ title: "Print template · steel" }] }),
  component: EventPrintTemplatePage,
});

/** Whether two slips are the same slip. */
const same = (a?: { html: string; doc?: unknown } | null, b?: { html: string; doc?: unknown } | null) =>
  JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

/**
 * The slip this competition prints: its own, copied from its preset when it was made and
 * edited here since. Kept on the competition because the machine running the race prints
 * from its copy of it. Says whether it is still the preset's, and offers the preset's back.
 */
function EventPrintTemplatePage() {
  const { eventId } = useParams({ from: "/events/$eventId/print-template" });
  const { data: event } = useEvent(eventId);
  const presets = usePresets();
  const set = useSetEventPrintTemplate();
  const [dirty, setDirty] = useState(false);
  useLeaveGuard(dirty);

  const schemaId = event.schema?.schema_id ?? "";
  // The format's own slip: what prints while the competition has none of its own.
  const formats = useQuery({
    queryKey: ["print-template", "online", schemaId],
    queryFn: () => fetchPrintTemplate(schemaId),
    enabled: Boolean(schemaId),
    staleTime: 5 * 60_000,
  });
  const preset = presets.data?.find((p) => p.id === event.preset?.id);
  const presetSlip = preset ? (preset.print_template ?? null) : undefined;
  const own = event.print_template ?? null;
  const stored = own ?? formats.data ?? null;

  return (
    <div className="grid gap-4">
      <div>
        <Link
          to="/events/$eventId/settings"
          params={eventParams(event)}
          className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeftIcon className="size-4" aria-hidden />
          <FormattedMessage defaultMessage="Competition settings" description="Link back to a competition's settings" />
        </Link>
      </div>
      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="Print template" description="Heading of a preset's slip section" />
          </CardTitle>
          <CardDescription>
            {own === null ? (
              <FormattedMessage
                defaultMessage="This competition prints the format's slip, from Print templates. Saving here gives it its own."
                description="A competition with no slip of its own"
              />
            ) : presetSlip !== undefined && same(own, presetSlip) ? (
              <FormattedMessage
                defaultMessage="The slip of the preset {preset}, as this competition's own: editing it here changes only this competition."
                description="A competition whose slip is still its preset's"
                values={{ preset: preset?.name ?? "" }}
              />
            ) : (
              <FormattedMessage
                defaultMessage="This competition's own slip, which differs from its preset's."
                description="A competition whose slip has been edited away from its preset's"
              />
            )}
          </CardDescription>
        </CardHeader>
        <CardContent>
          {!canManage(event.role) ? (
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Only managers and owners can change an event's settings."
                description="Shown to a viewer or timekeeper on the event settings page"
              />
            </p>
          ) : stored ? (
            <SlipTemplateEditor
              stored={stored}
              saving={set.isPending}
              error={set.error}
              onDirtyChange={setDirty}
              onSave={(slip) => set.mutate({ id: event.id, template: slip })}
              actions={
                presetSlip !== undefined && !same(own, presetSlip) ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={set.isPending}
                    loading={set.isPending}
                    onClick={() => set.mutate({ id: event.id, template: presetSlip })}
                  >
                    <FormattedMessage
                      defaultMessage="Use the preset's slip"
                      description="Puts a competition's slip back to its preset's"
                    />
                  </Button>
                ) : null
              }
            />
          ) : null}
        </CardContent>
      </Card>
    </div>
  );
}
