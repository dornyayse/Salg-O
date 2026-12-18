import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { type EventSummary, useRenameEvent } from "@/api/events";
import { RequestError } from "@/components/RequestError";
import { changedHighlight, useDraftSection } from "@/components/DraftSave";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

/**
 * The race's name, at the top of its page editor: the first thing its public page says. Saved with
 * the rest of the page (`DraftScope`). The address keeps its original handle, so a rename
 * breaks no link (`steel_event::event_handle`).
 */
export function EventNameCard({ event }: { event: EventSummary }) {
  const [draft, setDraft] = useState<string | null>(null);
  const rename = useRenameEvent();
  const name = draft ?? event.name;
  const changed = name.trim() !== "" && name.trim() !== event.name;
  const id = `event-name-${event.id}`;
  useDraftSection("name", {
    dirty: changed,
    save: async () => {
      await rename.mutateAsync({ id: event.id, name: name.trim() });
      setDraft(null);
    },
    discard: () => setDraft(null),
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <label htmlFor={id}>
            <FormattedMessage defaultMessage="Event name" description="Label of the event name field" />
          </label>
        </CardTitle>
      </CardHeader>
      <CardContent className="grid gap-3">
        <div className={cn("-mx-2 grid gap-2 rounded-md p-2", changedHighlight(changed))}>
          <Input id={id} value={name} required onChange={(change) => setDraft(change.currentTarget.value)} />
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="The handle in the address bar keeps its original form, so renaming does not break links."
              description="Explanation that renaming does not change the slug"
            />
          </p>
        </div>
        {rename.isError ? <RequestError error={rename.error} /> : null}
      </CardContent>
    </Card>
  );
}
