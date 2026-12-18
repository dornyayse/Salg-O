import { createFileRoute } from "@tanstack/react-router";
import { useState } from "react";
import { FormattedMessage } from "react-intl";

import { useEvents } from "@/api/events";
import { useOrgProfile } from "@/api/orgs";
import { VisibilityBadge } from "@/components/EventRoles";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTablePager,
  DataTableRow,
  DataTableRowLink,
} from "@/components/DataTable";

export const Route = createFileRoute("/organisations/$org/competitions")({
  component: OrgCompetitionsPage,
});

const PER_PAGE = 20;

/**
 * The competitions the organisation holds a grant on, newest day first — the events list's own
 * question (`orgs`), asked for this one organisation, with a way to the full calendar.
 */
function OrgCompetitionsPage() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  const [page, setPage] = useState(1);
  const events = useEvents("online", { orgs: [profile.id], sort: "date", page, perPage: PER_PAGE }).data;
  return (
    <section className="grid gap-4">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Competitions" description="Heading of an organisation's competitions page" />
        </h2>
      </div>
      {events.items.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="No competitions yet. A competition belongs here once its owner grants the organisation access to it."
            description="An organisation with no competitions"
          />
        </p>
      ) : (
        <>
          <DataTable>
            <DataTableHead>
              <DataTableHeader className="w-28">
                <FormattedMessage defaultMessage="Day" description="Column: the day a competition is run" />
              </DataTableHeader>
              <DataTableHeader>
                <FormattedMessage defaultMessage="Competition" description="Column: a competition's name" />
              </DataTableHeader>
              <DataTableHeader className="w-28">
                <FormattedMessage defaultMessage="Visibility" description="Column: public or private" />
              </DataTableHeader>
            </DataTableHead>
            <DataTableBody>
              {events.items.map((event) => (
                <DataTableRow key={event.id}>
                  <DataTableCell className="tabular-nums text-muted-foreground">{event.days?.first ?? event.date ?? ""}</DataTableCell>
                  <DataTableCell>
                    <DataTableRowLink to="/events/$eventId" params={{ eventId: event.slug || event.id }}>
                      {event.name}
                    </DataTableRowLink>
                  </DataTableCell>
                  <DataTableCell>
                    <VisibilityBadge visibility={event.visibility} />
                  </DataTableCell>
                </DataTableRow>
              ))}
            </DataTableBody>
          </DataTable>
          <DataTablePager page={page} pageSize={PER_PAGE} shown={events.items.length} total={events.total} onPage={setPage} />
        </>
      )}
    </section>
  );
}
