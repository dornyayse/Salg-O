import { createFileRoute, useParams, useSearch } from "@tanstack/react-router";

import { EventInfoView } from "@/components/EventInfoView";

/**
 * A competition's own page, for anybody who may read it: what it is, when, who runs it, and
 * where else it is listed — and, for somebody holding a role on it, the way into the organiser
 * view.
 *
 * Outside the event layout (`events_`) for the reason the results page is: the shell is where
 * a race is *run*. A private competition answers only those with a role on it; to everybody
 * else it is "not found", as the server says, so a visitor who is not signed in is offered
 * signing in rather than told it exists.
 */
export const Route = createFileRoute("/events_/$eventId/info")({
  validateSearch: (search: Record<string, unknown>): { key?: string } => {
    const key = search.key;
    return typeof key === "string" && key.length > 0 && key.length <= 100 ? { key } : {};
  },
  head: () => ({ meta: [{ title: "Competition · steel" }] }),
  component: EventInfoPage,
});

function EventInfoPage() {
  const { eventId } = useParams({ from: "/events_/$eventId/info" });
  const search = useSearch({ from: "/events_/$eventId/info" });
  return (
    // The home page's green behind its top, fading to the page (`routes/index.tsx`).
    <div className="bg-gradient-to-b from-primary/8 via-accent/5 to-transparent bg-[length:100%_28rem] bg-no-repeat">
      <div className="mx-auto w-full max-w-6xl px-4 py-6 lg:px-6 xl:max-w-7xl">
        <EventInfoView eventId={eventId} linkKey={search.key} />
      </div>
    </div>
  );
}

