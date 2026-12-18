import { createFileRoute, redirect } from "@tanstack/react-router";

/** Where access used to be: it is a part of the settings now. Kept so old links still land. */
export const Route = createFileRoute("/events/$eventId/access")({
  beforeLoad: ({ params }) => {
    throw redirect({ to: "/events/$eventId/settings/access", params, replace: true });
  },
});
