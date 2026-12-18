import { useStateFrom } from "@/lib/useStateFrom";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { PlusIcon, SearchIcon } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canManageMembers,
  ORGS_PER_PAGE,
  type OrgSummary,
  type PublicOrgSummary,
  useAcceptInvitation,
  checkedShortName,
  shortNameFrom,
  useCreateOrg,
  useDeclineInvitation,
  useMyInvitations,
  useOrgs,
  usePublicOrgsPage,
  useRequestJoin,
  type Visibility,
} from "@/api/orgs";
import { useAuthUser } from "@/auth/useAuth";
import { RefreshButton } from "@/components/RefreshButton";
import { Boundary } from "@/components/Boundary";
import { DelayedFallback } from "@/components/DelayedFallback";
import {
  DataTable,
  DataTableBody,
  DataTableCell,
  DataTableHead,
  DataTableHeader,
  DataTablePager,
  DataTableRow,
  DataTableRowLink,
  pageSizeFrom,
  ROW_ACTION,
} from "@/components/DataTable";
import { VisibilityBadge } from "@/components/EventRoles";
import { OrgRoleBadge, VisibilitySelect } from "@/components/orgs";
import { RequestError } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { usePageTitle } from "@/lib/windowTitle";
import { ShortNameField, shortNameTaken } from "@/components/ShortNameField";

/** Where somebody is in the directory. In the address, so a search is a link. */
interface OrganisationsSearch {
  q?: string;
  page?: number;
  /** Rows to a page, one of `PAGE_SIZES`. Absent means `ORGS_PER_PAGE`. */
  perPage?: number;
}

export const Route = createFileRoute("/organisations/")({
  head: () => ({ meta: [{ title: "Organisations · steel" }] }),
  validateSearch: (search: Record<string, unknown>): OrganisationsSearch => {
    const out: OrganisationsSearch = {};
    if (typeof search.q === "string" && search.q.length > 0 && search.q.length <= 100) {
      out.q = search.q;
    }
    const page = Number(search.page);
    if (Number.isInteger(page) && page > 1 && page < 10_000) out.page = page;
    out.perPage = pageSizeFrom(search.perPage);
    return out;
  },
  component: OrganisationsPage,
});

function OrganisationsPage() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Organisations",
      description: "Browser tab title of the organisations list",
    }),
  ]);
  const navigate = useNavigate();
  const { user, loading } = useAuthUser();
  const [creating, setCreating] = useState(false);

  useEffect(() => {
    if (!loading && !user) {
      navigate({ to: "/login" });
    }
  }, [user, loading, navigate]);

  if (loading || !user) {
    return <DelayedFallback className="page-width py-16" />;
  }

  return (
    <div className="page-width py-12">
      <div className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div className="min-w-0">
          <h1 className="text-3xl font-bold tracking-tight">
            <FormattedMessage
              defaultMessage="Organisations"
              description="Organisations page heading"
            />
          </h1>
          <p className="mt-2 text-muted-foreground">
            <FormattedMessage
              defaultMessage="Groups that share people and access. A role here can carry a role on the group's events, so membership is maintained once."
              description="Organisations page subheading"
            />
          </p>
        </div>
        <div className="flex gap-2 self-start sm:shrink-0">
          <RefreshButton />
          <Button onClick={() => setCreating(true)}>
            <PlusIcon aria-hidden />
            <FormattedMessage
              defaultMessage="New organisation"
              description="Button opening the create-organisation dialog"
            />
          </Button>
        </div>
      </div>
      <CreateOrgDialog open={creating} onOpenChange={setCreating} />

      <Boundary>
        <Invitations />
      </Boundary>
      <section className="mt-10 grid gap-3">
        <h2 className="text-xl font-semibold">
          <FormattedMessage
            defaultMessage="Your organisations"
            description="Heading of the list of organisations the user belongs to"
          />
        </h2>
        <Boundary>
          <MyOrgs />
        </Boundary>
      </section>
      <section className="mt-10 grid gap-3">
        <h2 className="text-xl font-semibold">
          <FormattedMessage
            defaultMessage="Public organisations"
            description="Heading of the public organisation directory"
          />
        </h2>
        <PublicDirectory />
      </section>
    </div>
  );
}

/** Pending invitations addressed to the signed-in user's email. */
function Invitations() {
  const invitations = useMyInvitations();
  const accept = useAcceptInvitation();
  const decline = useDeclineInvitation();

  if (!invitations.data || invitations.data.length === 0) {
    return null;
  }

  return (
    <Card className="mt-8 border-primary">
      <CardHeader>
        <CardTitle className="text-lg">
          <FormattedMessage
            defaultMessage="You have been invited"
            description="Heading of the pending invitations panel"
          />
        </CardTitle>
      </CardHeader>
      <CardContent className="grid gap-3">
        {invitations.data.map((org) => (
          <div key={org.id} className="flex flex-wrap items-center gap-2">
            <Link
              to="/organisations/$org"
              params={{ org: org.slug }}
              className="min-w-40 flex-1 truncate hover:underline"
            >
              {org.name}
            </Link>
            <Button
              size="sm"
              disabled={accept.isPending}
              loading={accept.isPending}
              onClick={() => accept.mutate(org.id)}
            >
              <FormattedMessage
                defaultMessage="Accept"
                description="Accept an invitation"
              />
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={decline.isPending}
              loading={decline.isPending}
              onClick={() => decline.mutate(org.id)}
            >
              <FormattedMessage
                defaultMessage="Decline"
                description="Decline an invitation"
              />
            </Button>
          </div>
        ))}
        {accept.isError ? <RequestError error={accept.error} /> : null}
      </CardContent>
    </Card>
  );
}

/**
 * Creating an organisation, behind a button rather than spread across the top of the
 * page: it is something a person does once, and the directory is what they came to read.
 * A new organisation's page is where its first invitations are sent, so that is where
 * creating one lands.
 */
function CreateOrgDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <CreateOrgForm onOpenChange={onOpenChange} />
      </DialogContent>
    </Dialog>
  );
}

/**
 * The form inside it. Its own component so its state lives in the dialog's content, which is
 * unmounted when the dialog closes: every opening starts from an empty form and a fresh
 * request, with nothing to reset.
 */
function CreateOrgForm({ onOpenChange }: { onOpenChange: (open: boolean) => void }) {
  const intl = useIntl();
  const navigate = useNavigate();
  const [name, setName] = useState("");
  // Made from the name as it is typed, until somebody types one of their own.
  const [short, setShort] = useState<string | null>(null);
  const shortName = short ?? (name.trim() ? shortNameFrom(name) : "");
  const [visibility, setVisibility] = useState<Visibility>("private");
  const create = useCreateOrg();


  return (
    <>
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage
              defaultMessage="Create an organisation"
              description="Heading of the create-organisation form"
            />
          </DialogTitle>
          <DialogDescription>
            <FormattedMessage
              defaultMessage="Public organisations are listed in the directory and anyone can ask to join. Private ones are invitation-only and are not listed at all."
              description="Explains the visibility choice in the create-organisation dialog"
            />
          </DialogDescription>
        </DialogHeader>
        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            create.mutate(
              { name: name.trim(), short_name: checkedShortName(shortName) ?? shortName, visibility },
              {
                onSuccess: (org) => {
                  onOpenChange(false);
                  void navigate({ to: "/organisations/$org", params: { org: org.slug } });
                },
              },
            );
          }}
        >
          <div className="grid gap-2">
            <Label htmlFor="org-name">
              <FormattedMessage
                defaultMessage="Organisation name"
                description="Label of the organisation name field"
              />
            </Label>
            <Input
              id="org-name"
              value={name}
              required
              autoFocus
              placeholder={intl.formatMessage({
                defaultMessage: "Northern Orienteering Club",
                description: "Placeholder for the organisation name field",
              })}
              onChange={(event) => setName(event.currentTarget.value)}
            />
          </div>
          <ShortNameField
            id="org-short-name"
            value={shortName}
            onChange={(v) => {
              setShort(v);
              if (create.isError) create.reset();
            }}
            taken={shortNameTaken(create.error)}
          />
          <div className="grid gap-2">
            <Label>
              <FormattedMessage
                defaultMessage="Who can find it"
                description="Label of the visibility choice in the create-organisation dialog"
              />
            </Label>
            <VisibilitySelect value={visibility} onChange={setVisibility} />
          </div>
          {create.isError && !shortNameTaken(create.error) ? <RequestError error={create.error} /> : null}
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
              <FormattedMessage defaultMessage="Cancel" description="Generic cancel button" />
            </Button>
            <Button type="submit" disabled={create.isPending || !name.trim() || checkedShortName(shortName) === null} loading={create.isPending}>
              <FormattedMessage
                defaultMessage="Create"
                description="Submit button of the create-organisation form"
              />
            </Button>
          </DialogFooter>
        </form>
    </>
  );
}

/** The caller's own organisations, one row each, each a way into its page. */
function MyOrgs() {
  const orgs = useOrgs();

  if (orgs.data.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="You do not belong to any organisation yet."
          description="Empty state of the organisations list"
        />
      </p>
    );
  }

  return (
    <DataTable>
      <DataTableHead>
        <NameHeader />
        <MembersHeader />
        <DataTableHeader className="hidden w-32 sm:table-cell">
          <FormattedMessage
            defaultMessage="Visibility"
            description="Column heading of the user's organisations: public or private"
          />
        </DataTableHeader>
        <DataTableHeader className="w-36" align="end">
          <FormattedMessage
            defaultMessage="Your role"
            description="Column heading of an organisation list: the reader's role in it"
          />
        </DataTableHeader>
      </DataTableHead>
      <DataTableBody>
        {orgs.data.map((org) => (
          <MyOrgRow key={org.id} org={org} />
        ))}
      </DataTableBody>
    </DataTable>
  );
}

function NameHeader() {
  return (
    <DataTableHeader>
      <FormattedMessage
        defaultMessage="Name"
        description="Column heading of a list: what the row is called"
      />
    </DataTableHeader>
  );
}

function MembersHeader() {
  return (
    <DataTableHeader className="hidden w-28 sm:table-cell" align="end">
      <FormattedMessage
        defaultMessage="Members"
        description="Column heading of an organisation list: how many belong to it"
      />
    </DataTableHeader>
  );
}

function MemberCount({ count }: { count: number }) {
  return (
    <FormattedMessage
      id="org.member.count"
      defaultMessage="{count, plural, one {# member} other {# members}}"
      description="Member count in the public directory"
      values={{ count }}
    />
  );
}

function MyOrgRow({ org }: { org: OrgSummary }) {
  // Only somebody who can act on them is sent the pending lists, so a count here is
  // always something this reader can do something about.
  const waiting = canManageMembers(org.role) ? org.join_requests.length : 0;

  return (
    <DataTableRow>
      <DataTableCell>
        <div className="flex min-w-0 items-center gap-2">
          <DataTableRowLink to="/organisations/$org" params={{ org: org.slug }}>
            {org.name}
          </DataTableRowLink>
          {waiting > 0 ? (
            <Badge className="shrink-0">
              <FormattedMessage
                id="org.join-requests.count"
                defaultMessage="{count, plural, one {# request} other {# requests}}"
                description="How many requests to join are waiting, on a row of the user's organisations"
                values={{ count: waiting }}
              />
            </Badge>
          ) : null}
        </div>
        <p className="truncate text-xs text-muted-foreground sm:hidden">
          <MemberCount count={org.members.length} />
        </p>
      </DataTableCell>
      <DataTableCell align="end" className="hidden tabular-nums text-muted-foreground sm:table-cell">
        {org.members.length}
      </DataTableCell>
      <DataTableCell className="hidden sm:table-cell">
        <VisibilityBadge visibility={org.visibility} />
      </DataTableCell>
      <DataTableCell align="end">
        <OrgRoleBadge role={org.role} />
      </DataTableCell>
    </DataTableRow>
  );
}

/**
 * Every public organisation, searched and paged by the server, members' own included —
 * marked rather than missing, so the directory is the whole directory.
 */
function PublicDirectory() {
  const intl = useIntl();
  const navigate = useNavigate({ from: Route.fullPath });
  const search = Route.useSearch();
  const page = search.page ?? 1;
  const pageSize = search.perPage ?? ORGS_PER_PAGE;
  const orgs = usePublicOrgsPage({ q: search.q, page, perPage: pageSize });

  const set = useCallback(
    (changed: Partial<OrganisationsSearch>) => {
      // Narrowing always returns to the first page; page four of a shorter list is empty.
      void navigate({ search: (prev) => ({ ...prev, ...changed, page: undefined }), replace: true });
    },
    [navigate],
  );

  // The box keeps up with the typing and the address follows a moment behind, so a word
  // is one request rather than one per letter.
  const [typed, setTyped] = useStateFrom(search.q ?? "");
  useEffect(() => {
    const pending = typed.trim() || undefined;
    if (pending === search.q) return;
    const timer = setTimeout(() => set({ q: pending }), 250);
    return () => clearTimeout(timer);
  }, [typed, search.q, set]);

  const total = orgs.data?.total ?? 0;
  const pages = Math.max(1, Math.ceil(total / pageSize));
  const showing = Math.min(page, pages);
  const items = orgs.data?.items ?? [];

  // Above the table and below it, as on the events list.
  const pager = (
    <DataTablePager
      page={showing}
      pageSize={pageSize}
      shown={items.length}
      total={total}
      onPage={(next) =>
        void navigate({ search: (p) => ({ ...p, page: next > 1 ? next : undefined }) })
      }
      onPageSize={(size) =>
        void navigate({
          search: (p) => ({
            ...p,
            perPage: size === ORGS_PER_PAGE ? undefined : size,
            page: undefined,
          }),
          replace: true,
        })
      }
    />
  );

  return (
    <div className="grid gap-3">
      <div className="relative max-w-md">
        <SearchIcon
          className="pointer-events-none absolute top-1/2 left-2 size-4 -translate-y-1/2 text-muted-foreground"
          aria-hidden
        />
        <Input
          value={typed}
          className="pl-8"
          onChange={(event) => setTyped(event.currentTarget.value)}
          placeholder={intl.formatMessage({
            defaultMessage: "Search organisations",
            description: "Placeholder of the organisation directory search box",
          })}
          aria-label={intl.formatMessage({
            defaultMessage: "Search organisations",
            description: "Placeholder of the organisation directory search box",
          })}
        />
      </div>

      {orgs.isPending ? (
        <DelayedFallback className="py-6" />
      ) : orgs.isError ? (
        <RequestError error={orgs.error} />
      ) : total === 0 ? (
        <p className="text-sm text-muted-foreground">
          {search.q ? (
            <FormattedMessage
              defaultMessage="No public organisation matches “{q}”."
              description="Empty state of a searched public directory"
              values={{ q: search.q }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="No public organisations yet."
              description="Empty state of the public directory"
            />
          )}
        </p>
      ) : (
        <>
          {pager}
          <DataTable busy={orgs.isPlaceholderData}>
            <DataTableHead>
              <NameHeader />
              <MembersHeader />
              <DataTableHeader className="w-52" align="end">
                <span className="sr-only">
                  <FormattedMessage
                    defaultMessage="Membership"
                    description="Column heading of the public directory: your role, or a way to ask to join; read out only"
                  />
                </span>
              </DataTableHeader>
            </DataTableHead>
            <DataTableBody>
              {items.map((org) => (
                <PublicOrgRow key={org.id} org={org} />
              ))}
            </DataTableBody>
          </DataTable>
          {pager}
        </>
      )}
    </div>
  );
}

function PublicOrgRow({ org }: { org: PublicOrgSummary }) {
  const request = useRequestJoin();
  const sent = org.requested || request.isSuccess;

  return (
    <DataTableRow>
      <DataTableCell>
        <DataTableRowLink to="/organisations/$org" params={{ org: org.slug }}>
          {org.name}
        </DataTableRowLink>
        <p className="truncate text-xs text-muted-foreground sm:hidden">
          <MemberCount count={org.member_count} />
        </p>
      </DataTableCell>
      <DataTableCell align="end" className="hidden tabular-nums text-muted-foreground sm:table-cell">
        {org.member_count}
      </DataTableCell>
      <DataTableCell align="end">
        {org.role ? (
          <OrgRoleBadge role={org.role} />
        ) : (
          <Button
            className={ROW_ACTION}
            size="sm"
            variant={sent ? "ghost" : "outline"}
            disabled={sent || request.isPending}
            loading={request.isPending}
            onClick={() => request.mutate(org.id)}
          >
            {sent ? (
              <FormattedMessage
                defaultMessage="Requested"
                description="Button state after asking to join"
              />
            ) : (
              <FormattedMessage
                defaultMessage="Ask to join"
                description="Button requesting to join a public organisation"
              />
            )}
          </Button>
        )}
      </DataTableCell>
    </DataTableRow>
  );
}
