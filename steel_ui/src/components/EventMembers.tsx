import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canAdminister,
  type EventSummary,
  type InvitationCreated,
  type Role,
  useInviteToEvent,
  useRemoveMember,
  useRevokeEventInvitation,
  useSetMember,
} from "@/api/events";
import { useUserNames } from "@/api/users";
import { RoleBadge, RoleSelect } from "@/components/EventRoles";
import { useConfirm } from "@/components/Confirm";
import { RequestError } from "@/components/RequestError";
import { UserLabel } from "@/components/UserLabel";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/**
 * Who has a role on this event, directly.
 *
 * Only owners get the editing controls, matching the server — everyone else sees the
 * roster, which is what makes "who can already do this" answerable without asking an
 * owner.
 */
export function EventMembers({ event, currentUid }: { event: EventSummary; currentUid: string }) {
  const intl = useIntl();
  const [email, setEmail] = useState("");
  const [invited, setInvited] = useState<InvitationCreated | null>(null);
  const [role, setRole] = useState<Role>("viewer");

  const setMember = useSetMember();
  const removeMember = useRemoveMember();
  const invite = useInviteToEvent();
  const revoke = useRevokeEventInvitation();
  const admin = canAdminister(event.role);
  // Only an administrator is sent these at all, so this is empty for everybody else.
  const pending = event.invitations ?? [];
  const confirm = useConfirm();

  const removeAccess = async (uid: string, label: string) => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Remove {who} from this event?",
          description: "Title of the remove-event-member confirmation",
        },
        { who: label },
      ),
      description: intl.formatMessage({
        defaultMessage: "They lose access to the event immediately.",
        description: "Body of the remove-member confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Remove",
        description: "Button removing a member",
      }),
      destructive: true,
    });
    if (ok) removeMember.mutate({ id: event.id, uid });
  };
  const { nameFor } = useUserNames(event.members.map((m) => m.uid));

  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage
            defaultMessage="Members ({count})"
            description="Heading of the member list"
            values={{ count: event.members.length }}
          />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="People with a role on this event. Only owners can change them."
            description="Explanation of the member list"
          />
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-4">
        <ul className="grid grid-cols-[minmax(0,1fr)] gap-2">
          {event.members.map((member) => (
            <li
              key={member.uid}
              className="flex flex-wrap items-center gap-2 rounded-md border px-3 py-2"
            >
              {/* A line of its own on a phone, with the role and the button under it: beside
                  them the name was down to its first four letters. */}
              <div className="flex min-w-0 basis-full sm:flex-1 sm:basis-auto">
                <UserLabel
                  uid={member.uid}
                  name={nameFor(member.uid)}
                  isYou={member.uid === currentUid}
                  youLabel={
                    <FormattedMessage
                      defaultMessage="(you)"
                      description="Marks the signed-in user in the member list"
                    />
                  }
                />
              </div>

              {admin ? (
                <>
                  <RoleSelect
                    value={member.role}
                    onChange={(next) =>
                      setMember.mutate({ id: event.id, uid: member.uid, role: next })
                    }
                  />
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => removeAccess(member.uid, nameFor(member.uid) ?? member.uid)}
                  >
                    <FormattedMessage
                      defaultMessage="Remove"
                      description="Button removing a member"
                    />
                  </Button>
                </>
              ) : (
                <RoleBadge role={member.role} />
              )}
            </li>
          ))}
        </ul>

        {admin ? (
          <>
            {pending.length > 0 ? (
              <div className="grid gap-2 border-t pt-4">
                <p className="text-xs font-medium text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Invited, waiting to be claimed"
                    description="Heading of the pending event invitations"
                  />
                </p>
                <ul className="grid gap-1">
                  {pending.map((invitation) => (
                    <li key={invitation.email} className="flex flex-wrap items-center gap-2">
                      <span className="min-w-0 flex-1 truncate text-sm">{invitation.email}</span>
                      <RoleBadge role={invitation.role} />
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={revoke.isPending}
                        loading={revoke.isPending}
                        onClick={() => revoke.mutate({ id: event.id, email: invitation.email })}
                      >
                        <FormattedMessage
                          defaultMessage="Withdraw"
                          description="Button withdrawing a pending invitation"
                        />
                      </Button>
                    </li>
                  ))}
                </ul>
              </div>
            ) : null}

            <form
              className="flex flex-wrap items-end gap-2 border-t pt-4"
              onSubmit={(submit) => {
                submit.preventDefault();
                invite.mutate(
                  { id: event.id, email: email.trim(), role },
                  {
                    onSuccess: (result) => {
                      setInvited(result);
                      setEmail("");
                    },
                  },
                );
              }}
            >
              <div className="grid min-w-48 flex-1 gap-2">
                <Label htmlFor={`invite-${event.id}`}>
                  <FormattedMessage
                    defaultMessage="Invite by email"
                    description="Label of the invite field"
                  />
                </Label>
                <Input
                  id={`invite-${event.id}`}
                  type="email"
                  value={email}
                  autoComplete="off"
                  placeholder={intl.formatMessage({
                    defaultMessage: "anna@club.hu",
                    description: "Placeholder of the invite field",
                  })}
                  onChange={(change) => setEmail(change.currentTarget.value)}
                />
              </div>
              <RoleSelect value={role} onChange={setRole} />
              <Button type="submit" size="sm" disabled={invite.isPending || !email.trim()} loading={invite.isPending}>
                <FormattedMessage
                  defaultMessage="Invite"
                  description="Button inviting somebody to an event"
                />
              </Button>
            </form>

            {/* What happened, in the terms the organiser is thinking in: whether the
                person is somebody steel has seen before. Both cases keep the invitation,
                so neither is an error — see `steel_event::EventStore::claim_invitation`. */}
            {invited ? (
              <p className="text-sm text-muted-foreground">
                {invited.account_exists && invited.email_verified ? (
                  <FormattedMessage
                    defaultMessage="Invited {who}. They have an account, so the role is theirs the next time they open <app>Salg-O</app>."
                    description="Feedback after inviting somebody steel already knows"
                    values={{ who: invited.existing_user ?? invited.event.name }}
                  />
                ) : invited.account_exists ? (
                  <FormattedMessage
                    defaultMessage="Invited. That account exists but its address has not been verified, so the invitation waits until it is — an unverified address cannot claim a role."
                    description="Feedback after inviting an account with an unverified address"
                  />
                ) : (
                  <FormattedMessage
                    defaultMessage="Invited. Nobody has signed in with that address yet, so the invitation waits — they get the role the first time they sign in with it."
                    description="Feedback after inviting an address with no account"
                  />
                )}
              </p>
            ) : null}
          </>
        ) : null}

        {invite.isError ? <RequestError error={invite.error} /> : null}
        {revoke.isError ? <RequestError error={revoke.error} /> : null}
        {setMember.isError ? <RequestError error={setMember.error} /> : null}
        {removeMember.isError ? <RequestError error={removeMember.error} /> : null}
      </CardContent>
    </Card>
  );
}
