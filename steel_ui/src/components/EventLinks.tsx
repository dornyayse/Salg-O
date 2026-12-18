import { useState } from "react";
import { FormattedMessage } from "react-intl";

import {
  EVENT_LINK_KINDS,
  type EventLinkKind,
  type EventSummary,
  useSetEventLinks,
} from "@/api/events";
import { changedHighlight, useDraftSection } from "@/components/DraftSave";
import { RequestError } from "@/components/RequestError";
import { cn } from "@/lib/utils";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/** What each place is called — its own name, which is not translated. */
export const EVENT_LINK_NAMES: Record<EventLinkKind, string> = {
  e_nevezes: "e-nevezés",
  mtfsz_admin: "MTFSZ Admin",
  livelox: "Livelox",
};

const PLACEHOLDERS: Record<EventLinkKind, string> = {
  e_nevezes: "https://e-nevezes.hu/...",
  mtfsz_admin: "https://admin.mtfsz.hu/...",
  livelox: "https://www.livelox.com/Events/Show/...",
};

/**
 * The race's pages elsewhere, set in its settings: each optional, a web address or nothing.
 * The server refuses anything that is not `http(s)://` (`event::clean_links`).
 */
export function EventLinksCard({ event }: { event: EventSummary }) {
  const stored = event.links ?? {};
  const [draft, setDraft] =
    useState<Partial<Record<EventLinkKind, string>>>(stored);
  const save = useSetEventLinks();
  const unchanged = EVENT_LINK_KINDS.every(
    (kind) => (draft[kind] ?? "").trim() === (stored[kind] ?? ""),
  );
  // Saved with the rest of the page it is on (`DraftScope`).
  useDraftSection("links", {
    dirty: !unchanged,
    save: async () => {
      const saved = await save.mutateAsync({ id: event.id, links: draft });
      setDraft(saved.links ?? {});
    },
    discard: () => setDraft(stored),
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage
            defaultMessage="External links"
            description="Title of the event's external links card"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Where this race is found elsewhere. Each is optional."
            description="Explanation of the event's external links"
          />
        </CardDescription>
      </CardHeader>
      <CardContent>
        <div className="grid gap-3">
          {EVENT_LINK_KINDS.map((kind) => (
            <div
              key={kind}
              className={cn(
                "-mx-2 grid gap-1.5 rounded-md p-2",
                changedHighlight((draft[kind] ?? "").trim() !== (stored[kind] ?? "")),
              )}
            >
              <Label htmlFor={`link-${kind}-${event.id}`}>{EVENT_LINK_NAMES[kind]}</Label>
              <Input
                id={`link-${kind}-${event.id}`}
                type="url"
                inputMode="url"
                placeholder={PLACEHOLDERS[kind]}
                value={draft[kind] ?? ""}
                onChange={(change) => {
                  const value = change.currentTarget.value;
                  setDraft((current) => ({ ...current, [kind]: value }));
                }}
              />
            </div>
          ))}
        </div>
        {save.isError ? <RequestError error={save.error} /> : null}
      </CardContent>
    </Card>
  );
}
