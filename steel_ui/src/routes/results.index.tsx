import { createFileRoute, redirect } from "@tanstack/react-router";

/**
 * The old directory of published races. The events list is that now — signed out it shows the
 * published races, searched and by date — so the address leads there, for the links and
 * bookmarks that still point here.
 */
export const Route = createFileRoute("/results/")({
  beforeLoad: () => {
    throw redirect({ to: "/events", replace: true });
  },
});
