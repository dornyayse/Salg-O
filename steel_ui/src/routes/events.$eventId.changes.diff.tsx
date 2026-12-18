import { createFileRoute, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { DiffView } from "@/components/EventHistory";

/** The windows offered, in hours. Anything else in the address falls back to the first. */
// Exported only for the router's code splitting, which shares it between the search check and
// the component and asks for it by name in development.
export const WINDOWS = [1, 4, 12];

export const Route = createFileRoute("/events/$eventId/changes/diff")({
  validateSearch: (search: Record<string, unknown>): { hours?: number } => {
    const hours = Number(search.hours);
    return WINDOWS.includes(hours) && hours !== WINDOWS[0] ? { hours } : {};
  },
  component: WhatChangedPage,
});

/** What is different now from how it was, over a window kept in the address. */
function WhatChangedPage() {
  const { eventId } = useParams({ from: "/events/$eventId/changes/diff" });
  const { hours } = useSearch({ from: "/events/$eventId/changes/diff" });
  const navigate = useNavigate({ from: "/events/$eventId/changes/diff" });
  return (
    <div className="grid gap-4">
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="What is different now from how it was, one line per competitor or document rather than one per edit."
          description="Subheading of the diff view"
        />
      </p>
      <DiffView
        eventId={eventId}
        hours={hours ?? WINDOWS[0]}
        onHours={(next) =>
          void navigate({ search: next === WINDOWS[0] ? {} : { hours: next }, replace: true })
        }
      />
    </div>
  );
}
