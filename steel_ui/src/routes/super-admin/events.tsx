import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { AdminGrid } from "@/components/AdminGrid";
import { Boundary } from "@/components/Boundary";
import { RelativeTime } from "@/components/RelativeTime";
import { validateGridSearch } from "@/components/DataGrid/urlState";

export const Route = createFileRoute("/super-admin/events")({
  // The grid keeps its state in the address, and TanStack drops parameters a route did not declare.
  validateSearch: validateGridSearch,
  head: () => ({ meta: [{ title: "Events · steel" }] }),
  component: EventsPage,
});

function EventsPage() {
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage
            defaultMessage="All events"
            description="Heading of the admin event list"
          />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Every race on this deployment, including ones you hold no role on."
            description="Subheading of the admin event list"
          />
        </p>
      </div>
      <Boundary>
        <AllEvents />
      </Boundary>
    </section>
  );
}

function AllEvents() {
  return (
    <AdminGrid
      list="events"
      defaultSort={{ field: "touched_at", dir: "desc" }}
      renderValue={(column, row) => {
        if (column.field === "name")
          return (
            <Link to="/super-admin/stats/$id" params={{ id: String(row.id) }} className="font-medium hover:underline">
              {String(row.name ?? "")}
            </Link>
          );
        if (column.field === "touched_at") return <RelativeTime at={row.touched_at as string | undefined} />;
        return undefined;
      }}
    />
  );
}
