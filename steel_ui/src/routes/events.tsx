import { createFileRoute, Outlet, useMatch } from "@tanstack/react-router";

import { SignedInOnly } from "@/auth/signedIn";

/**
 * Layout for everything under `/events`.
 *
 * It exists to do the sign-in check once. Every page below is per-user — one event, a
 * plugin's screens — so each was repeating the same redirect; doing it here means a new page
 * under `/events` cannot be added without it. The list itself is the exception: signed out it
 * is the published races.
 *
 * It must render an `<Outlet />`: with file-based routing this file is the parent of
 * `events.$eventId.*`, and a parent that renders only itself swallows its children.
 */
export const Route = createFileRoute("/events")({
  head: () => ({ meta: [{ title: "Events · steel" }] }),
  component: EventsLayout,
});

function EventsLayout() {
  // The list is the one page here anybody may open: signed out it is the published races
  // (`events.index.tsx`). Everything below it — one event and its screens — is per-user.
  const list = useMatch({ from: "/events/", shouldThrow: false });
  if (list) return <Outlet />;
  return (
    <SignedInOnly>
      <Outlet />
    </SignedInOnly>
  );
}
