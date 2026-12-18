import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { AdminGrid } from "@/components/AdminGrid";
import { Boundary } from "@/components/Boundary";
import { validateGridSearch } from "@/components/DataGrid/urlState";

export const Route = createFileRoute("/super-admin/organisations")({
  // The grid keeps its state in the address, and TanStack drops parameters a route did not declare.
  validateSearch: validateGridSearch,
  head: () => ({ meta: [{ title: "Organisations · steel" }] }),
  component: OrganisationsPage,
});

function OrganisationsPage() {
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage
            defaultMessage="All organisations"
            description="Heading of the admin organisation list"
          />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Every organisation on this deployment, private ones included."
            description="Subheading of the admin organisation list"
          />
        </p>
      </div>
      <Boundary>
        <AllOrgs />
      </Boundary>
    </section>
  );
}

function AllOrgs() {
  return (
    <AdminGrid
      list="organisations"
      defaultSort={{ field: "name", dir: "asc" }}
      renderValue={(column, row) =>
        column.field === "name" ? (
          <Link to="/organisations/$org" params={{ org: String(row.slug) }} className="font-medium hover:underline">
            {String(row.name ?? "")}
          </Link>
        ) : undefined
      }
    />
  );
}
