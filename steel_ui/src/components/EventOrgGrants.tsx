import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canAdminister,
  type EventSummary,
  type Role,
  useRemoveOrgGrant,
  useSetOrgGrant,
} from "@/api/events";
import { ORG_ROLES, type OrgRole, useOrgs } from "@/api/orgs";
import { RoleSelect } from "@/components/EventRoles";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { OrgRoleName } from "@/components/orgs";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

/**
 * Access granted through an organisation rather than to individuals.
 *
 * Only owners see the controls, matching the server. The organisation picker lists
 * only orgs the signed-in user belongs to — the server refuses grants from anywhere
 * else, so offering more would only produce errors.
 */
export function EventOrgGrants({ event }: { event: EventSummary }) {
  const orgs = useOrgs();
  const setGrant = useSetOrgGrant();
  const removeGrant = useRemoveOrgGrant();
  const confirm = useConfirm();
  const intl = useIntl();

  const [orgId, setOrgId] = useState("");
  const [minOrgRole, setMinOrgRole] = useState<OrgRole>("staff");
  const [eventRole, setEventRole] = useState<Role>("timekeeper");

  const admin = canAdminister(event.role);
  const grants = event.org_grants ?? [];
  // An organisation the viewer is not in has no name in their list; its id is no name either.
  const nameFor = (id: string) =>
    orgs.data?.find((o) => o.id === id)?.name ??
    intl.formatMessage({ defaultMessage: "an organisation you are not in", description: "Stands for an organisation's name the viewer cannot see, in an event's access list" });

  if (!admin && grants.length === 0) {
    return null;
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage
            defaultMessage="Access via organisations"
            description="Heading of the org grant list on an event"
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Hand a whole club access at once, instead of listing its members here one by one."
            description="Explanation of organisation grants on an event"
          />
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-4">
        {grants.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="No organisation has access to this event."
              description="Empty state of the org grant list"
            />
          </p>
        ) : (
          <ul className="grid grid-cols-[minmax(0,1fr)] gap-2">
            {grants.map((grant) => (
              <li
                key={grant.org_id}
                className="flex flex-wrap items-center gap-2 rounded-md border px-3 py-2"
              >
                {/* Wrapping, never `truncate`: no-wrap text sets the list's minimum width, and
                    one long organisation name laid the whole page out wider than a phone. */}
                <span className="min-w-0 flex-1 basis-56 text-sm [overflow-wrap:anywhere]">
                  {/* The roles go through `select` rather than being interpolated
                      raw: they are enum values on the wire, and printing them as-is
                      leaks "staff"/"manager" into a Hungarian sentence. Explicit id
                      because the transform and the extractor hash ICU arguments
                      differently — see `check-message-ids`. */}
                  <FormattedMessage
                    id="event.org.grant"
                    defaultMessage="{org}: {orgRole, select, owner {owners} admin {admins} staff {staff} other {members}} and above act as {eventRole, select, owner {owner} manager {manager} timekeeper {timekeeper} other {viewer}}"
                    description="One organisation grant on an event"
                    values={{
                      org: <span className="font-medium">{nameFor(grant.org_id)}</span>,
                      orgRole: grant.min_org_role,
                      eventRole: grant.event_role,
                    }}
                  />
                </span>
                {admin ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={async () => {
                      const ok = await confirm({
                        title: intl.formatMessage({
                          defaultMessage: "Withdraw this organisation's access?",
                          description: "Title of the remove-org-grant confirmation",
                        }),
                        description: intl.formatMessage({
                          defaultMessage:
                            "Everyone who reached this event through that organisation loses access, unless they also have a role here directly.",
                          description: "Body of the remove-org-grant confirmation",
                        }),
                        confirmLabel: intl.formatMessage({
                          defaultMessage: "Remove",
                          description: "Button removing a member",
                        }),
                        destructive: true,
                      });
                      if (ok) removeGrant.mutate({ id: event.id, orgId: grant.org_id });
                    }}
                  >
                    <FormattedMessage
                      defaultMessage="Remove"
                      description="Button removing an organisation grant"
                    />
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        )}

        {admin && orgs.data && orgs.data.length > 0 ? (
          <form
            className="flex flex-wrap items-end gap-2 border-t pt-4"
            onSubmit={(submit) => {
              submit.preventDefault();
              setGrant.mutate({ id: event.id, orgId, minOrgRole, eventRole });
            }}
          >
            <Select value={orgId} onValueChange={setOrgId}>
              <SelectTrigger size="sm" className="w-44 max-w-full">
                <SelectValue
                  placeholder={intl.formatMessage({
                    defaultMessage: "Organisation",
                    description: "Placeholder of the organisation picker on an event",
                  })}
                />
              </SelectTrigger>
              <SelectContent>
                {orgs.data.map((org) => (
                  <SelectItem key={org.id} value={org.id}>
                    {org.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>

            <Select value={minOrgRole} onValueChange={(v) => setMinOrgRole(v as OrgRole)}>
              <SelectTrigger size="sm" className="w-32">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {ORG_ROLES.map((role) => (
                  <SelectItem key={role} value={role}>
                    <OrgRoleName role={role} />
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>

            <RoleSelect value={eventRole} onChange={setEventRole} />

            <Button type="submit" size="sm" disabled={setGrant.isPending || !orgId} loading={setGrant.isPending}>
              <FormattedMessage
                defaultMessage="Grant"
                description="Button adding an organisation grant"
              />
            </Button>
          </form>
        ) : null}

        {setGrant.isError ? <RequestError error={setGrant.error} /> : null}
        {removeGrant.isError ? <RequestError error={removeGrant.error} /> : null}
      </CardContent>
    </Card>
  );
}
