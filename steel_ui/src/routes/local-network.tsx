import { createFileRoute, redirect } from "@tanstack/react-router";

/** The page's old address: it is the app's settings now. */
export const Route = createFileRoute("/local-network")({
  beforeLoad: () => {
    throw redirect({ to: "/settings", replace: true });
  },
});
