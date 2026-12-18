import { createFileRoute, useParams } from "@tanstack/react-router";

import { useEvent } from "@/api/events";
import { useAuthUser } from "@/auth/useAuth";
import { EventMembers } from "@/components/EventMembers";
import { EventOrgGrants } from "@/components/EventOrgGrants";

export const Route = createFileRoute("/events/$eventId/settings/access")({
  component: EventAccessPage,
});

/**
 * Who may act on this event: person by person, and club by club.
 *
 * Together because they combine — the server takes the more capable of the two — and
 * reading them apart is how somebody talks themselves into believing a race is theirs alone
 * while a club grant says otherwise.
 *
 * **Whether the event is public is not here.** It reads like the same question and is a
 * different one: this page is about who can *run* the race, and publishing is about who can
 * *read* it. It lives with the other settings of the event.
 */
function EventAccessPage() {
  const { eventId } = useParams({ from: "/events/$eventId/settings/access" });
  const { data: event } = useEvent(eventId);
  const { user } = useAuthUser();

  return (
    <div className="grid gap-4">
      <EventMembers event={event} currentUid={user?.uid ?? ""} />
      <EventOrgGrants event={event} />
    </div>
  );
}
