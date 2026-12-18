import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  canAdministerOrg,
  canManageMembers,
  type OrgRole,
  type OrgSummary,
  type PublicOrgSummary,
  useAcceptInvitation,
  useApproveJoin,
  useDeclineInvitation,
  useDeleteOrg,
  useInvite,
  useOrg,
  useRejectJoin,
  useRemoveOrgMember,
  useRenameOrg,
  useRequestJoin,
  useRevokeInvitation,
  useSetOrgMember,
  useSetVisibility,
} from "@/api/orgs";
import { useUserNames } from "@/api/users";
import { useMe } from "@/api/me";
import { useAdminUsers } from "@/api/superAdmin";
import { ValuePicker } from "@/components/DataGrid/ValuePicker";
import { SuperAdminZone } from "@/components/SuperAdmin";
import { Boundary } from "@/components/Boundary";
import { useConfirm } from "@/components/Confirm";
import { DelayedFallback } from "@/components/DelayedFallback";
import { OrgRoleBadge, OrgRoleSelect } from "@/components/orgs";
import { RequestError } from "@/components/RequestError";
import { UserLabel } from "@/components/UserLabel";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/**
 * The parts of an organisation's section (`routes/organisations.$org*.tsx`): answering an
 * invitation or asking to join, the roll and what a role may do to it, and the organisation's
 * own settings. What each offers follows from the caller's role; the server decides each.
 */

/** Somebody who is not a member: an invitation to answer, or a request to make. */
export function VisitorView({ profile }: { profile: PublicOrgSummary }) {
  const request = useRequestJoin();
  const accept = useAcceptInvitation();
  const decline = useDeclineInvitation();
  const sent = profile.requested || request.isSuccess;

  if (profile.invited) {
    return (
      <div className="mt-8 grid max-w-xl gap-3 rounded-md border border-primary p-4">
        <p>
          <FormattedMessage
            defaultMessage="You have been invited to join."
            description="An organisation's page, seen by somebody holding an invitation to it"
          />
        </p>
        <div className="flex gap-2">
          <Button disabled={accept.isPending} loading={accept.isPending} onClick={() => accept.mutate(profile.id)}>
            <FormattedMessage defaultMessage="Accept" description="Accept an invitation" />
          </Button>
          <Button
            variant="ghost"
            disabled={decline.isPending}
            loading={decline.isPending}
            onClick={() => decline.mutate(profile.id)}
          >
            <FormattedMessage defaultMessage="Decline" description="Decline an invitation" />
          </Button>
        </div>
        {accept.isError ? <RequestError error={accept.error} /> : null}
        {decline.isError ? <RequestError error={decline.error} /> : null}
      </div>
    );
  }

  return (
    <div className="mt-8 grid max-w-xl gap-3 rounded-md border p-4">
      <p className="text-sm text-muted-foreground">
        {sent ? (
          <FormattedMessage
            defaultMessage="Your request is with the organisation's admins. You will appear in it once one of them approves."
            description="An organisation's page after asking to join"
          />
        ) : (
          <FormattedMessage
            defaultMessage="Members see who else belongs, and can be given roles on the organisation's events. Its admins decide who joins."
            description="An organisation's page, seen by somebody who is not a member"
          />
        )}
      </p>
      <div>
        <Button
          variant={sent ? "ghost" : "default"}
          disabled={sent || request.isPending}
          loading={request.isPending}
          onClick={() => request.mutate(profile.id)}
        >
          {sent ? (
            <FormattedMessage defaultMessage="Requested" description="Button state after asking to join" />
          ) : (
            <FormattedMessage
              defaultMessage="Ask to join"
              description="Button requesting to join a public organisation"
            />
          )}
        </Button>
      </div>
      {request.isError ? <RequestError error={request.error} /> : null}
    </div>
  );
}

/** The roll, and whatever the caller's role lets them do to it. */
export function MembersSection({ id, currentUid }: { id: string; currentUid: string }) {
  const org = useOrg(id);
  const me = useMe("online", true);
  const manage = canManageMembers(org.data.role);
  const admin = canAdministerOrg(org.data.role);
  const superAdmin = Boolean(me.data?.super_admin);
  // **Here only as an administrator**: not on the roll, so everything this page lets them do
  // is an administrator's power, and is framed as one (`SuperAdmin.tsx`).
  const viaAdmin = superAdmin && !org.data.members.some((m) => m.uid === currentUid);

  return (
    <div className="grid gap-6">
      <SuperAdminZone active={viaAdmin} className="grid gap-6">
        {manage ? <PendingPanels org={org.data} /> : null}
        <OrgMembers org={org.data} currentUid={currentUid} manage={manage} admin={admin} />
      </SuperAdminZone>
      {superAdmin ? (
        <SuperAdminZone>
          <AddPersonPanel org={org.data} />
        </SuperAdminZone>
      ) : null}
    </div>
  );
}

/** Renaming, publishing, deleting and leaving — the organisation as a whole. */
export function OrgSettingsActions({ id, currentUid }: { id: string; currentUid: string }) {
  const org = useOrg(id);
  return (
    <OrgActions
      org={org.data}
      currentUid={currentUid}
      manage={canManageMembers(org.data.role)}
      admin={canAdministerOrg(org.data.role)}
    />
  );
}

/**
 * **Somebody added straight away**, by an administrator: an account that already exists, in
 * the role chosen, with no invitation to accept — for the person who cannot be reached to
 * accept one, or the test account somebody needs in a club now. Owners invite instead.
 */
function AddPersonPanel({ org }: { org: OrgSummary }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 className="text-sm font-medium">
            <FormattedMessage defaultMessage="Add a person" description="Administrator panel adding an account to an organisation" />
          </h3>
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Adds an existing account directly, in the role chosen — no invitation to accept."
              description="Explains the administrator's add-a-person panel"
            />
          </p>
        </div>
        {!open ? (
          <Button type="button" size="sm" variant="outline" onClick={() => setOpen(true)}>
            <FormattedMessage defaultMessage="Choose an account" description="Opens the administrator's account picker" />
          </Button>
        ) : null}
      </div>
      {open ? (
        <Boundary fallback={<DelayedFallback className="py-4" />}>
          <AddPersonForm org={org} />
        </Boundary>
      ) : null}
    </div>
  );
}

function AddPersonForm({ org }: { org: OrgSummary }) {
  const intl = useIntl();
  const users = useAdminUsers();
  const setMember = useSetOrgMember();
  const [uid, setUid] = useState<string | null>(null);
  const [role, setRole] = useState<OrgRole>("member");
  const onRoll = new Set(org.members.map((m) => m.uid));
  const options = users.data
    .filter((u) => !onRoll.has(u.uid))
    .map((u) => ({ value: u.uid, label: u.name || u.email || u.uid, hint: u.name ? (u.email ?? undefined) : undefined }))
    .sort((a, b) => a.label.localeCompare(b.label));
  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap items-end gap-2">
        <div className="min-w-64 flex-1">
          <ValuePicker
            value={uid}
            options={options}
            clearable={false}
            placeholder={intl.formatMessage({ defaultMessage: "Search by name or email…", description: "Placeholder of the administrator's account picker" })}
            onSelect={setUid}
          />
        </div>
        <OrgRoleSelect value={role} allowOwner onChange={setRole} />
        <Button
          type="button"
          size="sm"
          disabled={!uid || setMember.isPending}
          loading={setMember.isPending}
          onClick={() => uid && setMember.mutate({ id: org.id, uid, role }, { onSuccess: () => setUid(null) })}
        >
          <FormattedMessage defaultMessage="Add" description="Adds the chosen account to the organisation" />
        </Button>
      </div>
      {setMember.isError ? <RequestError error={setMember.error} /> : null}
    </div>
  );
}

function OrgActions({
  org,
  currentUid,
  manage,
  admin,
}: {
  org: OrgSummary;
  currentUid: string;
  manage: boolean;
  admin: boolean;
}) {
  const intl = useIntl();
  const navigate = useNavigate();
  const setVisibility = useSetVisibility();
  const remove = useDeleteOrg();
  const leave = useRemoveOrgMember();
  const confirm = useConfirm();
  const [renaming, setRenaming] = useState(false);

  // Visibility is confirmed both ways: publishing exposes the organisation to everyone,
  // and unpublishing takes it out of the directory people may be mid-request against.
  const toggleVisibility = async () => {
    const goingPublic = org.visibility !== "public";
    const ok = await confirm({
      title: goingPublic
        ? intl.formatMessage(
            { defaultMessage: "List “{name}” publicly?", description: "Title of make-org-public" },
            { name: org.name },
          )
        : intl.formatMessage(
            { defaultMessage: "Make “{name}” private?", description: "Title of make-org-private" },
            { name: org.name },
          ),
      description: goingPublic
        ? intl.formatMessage({
            defaultMessage:
              "Anyone signed in will see it in the directory and be able to ask to join.",
            description: "Body of make-org-public",
          })
        : intl.formatMessage({
            defaultMessage:
              "It disappears from the directory and stops accepting join requests.",
            description: "Body of make-org-private",
          }),
      confirmLabel: goingPublic
        ? intl.formatMessage({
            defaultMessage: "Make public",
            description: "Button listing an organisation in the directory",
          })
        : intl.formatMessage({
            defaultMessage: "Make private",
            description: "Button hiding an organisation from the directory",
          }),
    });
    if (ok) {
      setVisibility.mutate({ id: org.id, visibility: goingPublic ? "public" : "private" });
    }
  };

  // Both of these end with the page addressing something the caller can no longer see,
  // so both go back to the directory rather than staying on a 404.
  const deleteOrg = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Delete “{name}”?",
          description: "Title of the delete-organisation confirmation",
        },
        { name: org.name },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "Members lose it, and any event that granted access through it loses that access. This cannot be undone from here.",
        description: "Body of the delete-organisation confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Delete",
        description: "Button deleting an organisation",
      }),
      destructive: true,
    });
    if (ok) {
      remove.mutate(org.id, { onSuccess: () => void navigate({ to: "/organisations" }) });
    }
  };

  const leaveOrg = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        {
          defaultMessage: "Leave “{name}”?",
          description: "Title of the leave-organisation confirmation",
        },
        { name: org.name },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "You lose access to it, and to any event you reached through it. Rejoining needs an invitation, or approval if it is public.",
        description: "Body of the leave-organisation confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Leave",
        description: "Button leaving an organisation",
      }),
      destructive: true,
    });
    if (ok) {
      leave.mutate(
        { id: org.id, uid: currentUid },
        { onSuccess: () => void navigate({ to: "/organisations" }) },
      );
    }
  };

  // A global administrator acts as an owner without being on the roll, and has nothing
  // to leave.
  const onTheRoll = org.members.some((m) => m.uid === currentUid);

  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap gap-2">
        {manage ? (
          <Button size="sm" variant="outline" onClick={() => setRenaming(true)}>
            <FormattedMessage defaultMessage="Rename" description="Button renaming an organisation" />
          </Button>
        ) : null}
        {admin ? (
          <>
            <Button
              size="sm"
              variant="outline"
              disabled={setVisibility.isPending}
              loading={setVisibility.isPending}
              onClick={toggleVisibility}
            >
              {org.visibility === "public" ? (
                <FormattedMessage
                  defaultMessage="Make private"
                  description="Button hiding an organisation from the directory"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="Make public"
                  description="Button listing an organisation in the directory"
                />
              )}
            </Button>
            <Button size="sm" variant="outline" disabled={remove.isPending} loading={remove.isPending} onClick={deleteOrg}>
              <FormattedMessage defaultMessage="Delete" description="Button deleting an organisation" />
            </Button>
          </>
        ) : null}
        {onTheRoll ? (
          <Button size="sm" variant="ghost" disabled={leave.isPending} loading={leave.isPending} onClick={leaveOrg}>
            <FormattedMessage defaultMessage="Leave" description="Button leaving an organisation" />
          </Button>
        ) : null}
      </div>
      {leave.isError ? <RequestError error={leave.error} /> : null}
      {setVisibility.isError ? <RequestError error={setVisibility.error} /> : null}
      {remove.isError ? <RequestError error={remove.error} /> : null}
      <RenameDialog org={org} open={renaming} onOpenChange={setRenaming} />
    </div>
  );
}

function RenameDialog({
  org,
  open,
  onOpenChange,
}: {
  org: OrgSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <RenameForm org={org} onOpenChange={onOpenChange} />
      </DialogContent>
    </Dialog>
  );
}

/**
 * The form inside it, in the dialog's content so each opening starts from the name as it is
 * now and a fresh request — not from an abandoned edit. The content is unmounted on close.
 */
function RenameForm({ org, onOpenChange }: { org: OrgSummary; onOpenChange: (open: boolean) => void }) {
  const [name, setName] = useState(org.name);
  const rename = useRenameOrg();

  return (
    <>
        <DialogHeader>
          <DialogTitle>
            <FormattedMessage
              defaultMessage="Rename the organisation"
              description="Title of the rename-organisation dialog"
            />
          </DialogTitle>
        </DialogHeader>
        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            rename.mutate(
              { id: org.id, name: name.trim() },
              { onSuccess: () => onOpenChange(false) },
            );
          }}
        >
          <div className="grid gap-2">
            <Label htmlFor="org-rename">
              <FormattedMessage
                defaultMessage="Organisation name"
                description="Label of the organisation name field"
              />
            </Label>
            <Input
              id="org-rename"
              value={name}
              required
              autoFocus
              onChange={(event) => setName(event.currentTarget.value)}
            />
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="The address of this page stays the same, so links to it keep working."
                description="Explains that renaming does not change the slug"
              />
            </p>
          </div>
          {rename.isError ? <RequestError error={rename.error} /> : null}
          <DialogFooter>
            <Button type="button" variant="ghost" onClick={() => onOpenChange(false)}>
              <FormattedMessage defaultMessage="Cancel" description="Generic cancel button" />
            </Button>
            <Button
              type="submit"
              disabled={rename.isPending || !name.trim() || name.trim() === org.name}
              loading={rename.isPending}
            >
              <FormattedMessage defaultMessage="Rename" description="Button renaming an organisation" />
            </Button>
          </DialogFooter>
        </form>
    </>
  );
}

function OrgMembers({
  org,
  currentUid,
  manage,
  admin,
}: {
  org: OrgSummary;
  currentUid: string;
  manage: boolean;
  admin: boolean;
}) {
  const setMember = useSetOrgMember();
  const removeMember = useRemoveOrgMember();
  const confirm = useConfirm();
  const intl = useIntl();
  const { nameFor } = useUserNames(org.members.map((m) => m.uid));

  return (
    <div className="grid gap-3 rounded-md border p-3">
      <h3 className="text-sm font-medium">
        <FormattedMessage
          defaultMessage="Members ({count})"
          description="Heading of the organisation member list"
          values={{ count: org.members.length }}
        />
      </h3>
      <ul className="grid gap-2">
        {org.members.map((member) => (
          // Wraps on a phone: an address as a name, a role and a button do not fit one line.
          <li key={member.uid} className="flex flex-wrap items-center gap-2">
            <UserLabel
              uid={member.uid}
              name={nameFor(member.uid)}
              isYou={member.uid === currentUid}
              youLabel={
                <FormattedMessage
                  defaultMessage="(you)"
                  description="Marks the signed-in user in a member list"
                />
              }
            />
            {manage ? (
              <>
                <OrgRoleSelect
                  value={member.role}
                  // Only an owner may hand out ownership; the server enforces this too.
                  allowOwner={admin}
                  onChange={(role) =>
                    setMember.mutate({ id: org.id, uid: member.uid, role })
                  }
                />
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={async () => {
                    const ok = await confirm({
                      title: intl.formatMessage(
                        {
                          defaultMessage:
                            "Remove {who} from this organisation?",
                          description:
                            "Title of the remove-org-member confirmation",
                        },
                        { who: nameFor(member.uid) ?? member.uid },
                      ),
                      description: intl.formatMessage({
                        defaultMessage:
                          "They lose the organisation, and any event they reached through it.",
                        description:
                          "Body of the remove-org-member confirmation",
                      }),
                      confirmLabel: intl.formatMessage({
                        defaultMessage: "Remove",
                        description: "Button removing a member",
                      }),
                      destructive: true,
                    });
                    if (ok)
                      removeMember.mutate({ id: org.id, uid: member.uid });
                  }}
                >
                  <FormattedMessage
                    defaultMessage="Remove"
                    description="Button removing a member"
                  />
                </Button>
              </>
            ) : (
              <OrgRoleBadge role={member.role} />
            )}
          </li>
        ))}
      </ul>
      {setMember.isError ? <RequestError error={setMember.error} /> : null}
      {removeMember.isError ? (
        <RequestError error={removeMember.error} />
      ) : null}
      {manage ? <InviteForm orgId={org.id} allowOwner={admin} /> : null}
    </div>
  );
}

function InviteForm({
  orgId,
  allowOwner,
}: {
  orgId: string;
  allowOwner: boolean;
}) {
  const intl = useIntl();
  const [email, setEmail] = useState("");
  const [role, setRole] = useState<OrgRole>("member");
  const invite = useInvite();

  return (
    <>
      <form
        className="flex flex-wrap items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          invite.mutate(
            { id: orgId, email: email.trim(), role },
            {
              onSuccess: () => setEmail(""),
            },
          );
        }}
      >
        <div className="grid min-w-40 flex-1 gap-2">
          <Label htmlFor={`invite-${orgId}`}>
            <FormattedMessage
              defaultMessage="Invite by email"
              description="Label of the invite field"
            />
          </Label>
          <Input
            id={`invite-${orgId}`}
            type="email"
            value={email}
            placeholder={intl.formatMessage({
              defaultMessage: "them@example.com",
              description: "Placeholder of the invite field",
            })}
            onChange={(event) => setEmail(event.currentTarget.value)}
          />
        </div>
        <OrgRoleSelect
          value={role}
          allowOwner={allowOwner}
          onChange={setRole}
        />
        <Button
          type="submit"
          size="sm"
          disabled={invite.isPending || !email.trim()}
          loading={invite.isPending}
        >
          <FormattedMessage
            defaultMessage="Invite"
            description="Button sending an invitation"
          />
        </Button>
      </form>
      {invite.isError ? <RequestError error={invite.error} /> : null}
    </>
  );
}

/** Pending invitations and join requests, shown only to members who can act on them. */
function PendingPanels({ org }: { org: OrgSummary }) {
  const revoke = useRevokeInvitation();
  const approve = useApproveJoin();
  const reject = useRejectJoin();
  const confirm = useConfirm();
  const intl = useIntl();
  const [role, setRole] = useState<OrgRole>("member");

  if (org.invitations.length === 0 && org.join_requests.length === 0) {
    return null;
  }

  return (
    <div className="grid gap-4 rounded-md border p-3">
      {org.invitations.length > 0 ? (
        <div className="grid gap-2">
          <h3 className="text-sm font-medium">
            <FormattedMessage
              defaultMessage="Pending invitations"
              description="Heading of the pending invitations list"
            />
          </h3>
          {org.invitations.map((invitation) => (
            <div key={invitation.email} className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate text-xs">
                {invitation.email}
              </span>
              <OrgRoleBadge role={invitation.role} />
              <Button
                size="sm"
                variant="ghost"
                onClick={async () => {
                  const ok = await confirm({
                    title: intl.formatMessage(
                      {
                        defaultMessage: "Withdraw the invitation to {email}?",
                        description:
                          "Title of the revoke-invitation confirmation",
                      },
                      { email: invitation.email },
                    ),
                    description: intl.formatMessage({
                      defaultMessage:
                        "The link stops working. You can invite them again later.",
                      description: "Body of the revoke-invitation confirmation",
                    }),
                    confirmLabel: intl.formatMessage({
                      defaultMessage: "Revoke",
                      description: "Button withdrawing an invitation",
                    }),
                    destructive: true,
                  });
                  if (ok)
                    revoke.mutate({ id: org.id, email: invitation.email });
                }}
              >
                <FormattedMessage
                  defaultMessage="Revoke"
                  description="Button withdrawing an invitation"
                />
              </Button>
            </div>
          ))}
        </div>
      ) : null}

      {org.join_requests.length > 0 ? (
        <div className="grid gap-2">
          <h3 className="text-sm font-medium">
            <FormattedMessage
              defaultMessage="Requests to join"
              description="Heading of the join request list"
            />
          </h3>
          {org.join_requests.map((request) => (
            <div key={request.uid} className="flex items-center gap-2">
              <span className="min-w-0 flex-1 truncate text-xs">
                {request.email ?? request.uid}
              </span>
              <OrgRoleSelect
                value={role}
                allowOwner={false}
                onChange={setRole}
              />
              <Button
                size="sm"
                onClick={() =>
                  approve.mutate({ id: org.id, uid: request.uid, role })
                }
              >
                <FormattedMessage
                  defaultMessage="Approve"
                  description="Button approving a join request"
                />
              </Button>
              <Button
                size="sm"
                variant="ghost"
                onClick={async () => {
                  const ok = await confirm({
                    title: intl.formatMessage({
                      defaultMessage: "Reject this request to join?",
                      description: "Title of the reject-join confirmation",
                    }),
                    description: intl.formatMessage({
                      defaultMessage: "They are not told, and can ask again.",
                      description: "Body of the reject-join confirmation",
                    }),
                    confirmLabel: intl.formatMessage({
                      defaultMessage: "Reject",
                      description: "Button rejecting a join request",
                    }),
                    destructive: true,
                  });
                  if (ok) reject.mutate({ id: org.id, uid: request.uid });
                }}
              >
                <FormattedMessage
                  defaultMessage="Reject"
                  description="Button rejecting a join request"
                />
              </Button>
            </div>
          ))}
        </div>
      ) : null}
      {approve.isError ? <RequestError error={approve.error} /> : null}
    </div>
  );
}
