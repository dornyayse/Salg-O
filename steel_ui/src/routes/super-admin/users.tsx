import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";
import { EyeIcon } from "lucide-react";
import { useSnackbar } from "notistack";

import { type AdminUserSummary, useSetAdmin } from "@/api/superAdmin";
import { AdminGrid } from "@/components/AdminGrid";
import type { RowAction } from "@/components/DataGrid/DataGrid";
import { validateGridSearch } from "@/components/DataGrid/urlState";
import { useAuthUser } from "@/auth/useAuth";
import { useConfirm } from "@/components/Confirm";
import { CreateAccountDialog } from "@/components/CreateAccountDialog";
import { Boundary } from "@/components/Boundary";
import { RelativeTime } from "@/components/RelativeTime";
import { requestErrorText } from "@/components/RequestError";
import { Badge } from "@/components/ui/badge";
import { PersonPicture } from "@/components/PersonPicture";

export const Route = createFileRoute("/super-admin/users")({
  // The grid keeps its state in the address, and TanStack drops parameters a route did not declare.
  validateSearch: validateGridSearch,
  head: () => ({ meta: [{ title: "Users · steel" }] }),
  component: UsersPage,
});

function UsersPage() {
  return (
    <section className="grid gap-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="text-xl font-semibold">
            <FormattedMessage defaultMessage="Users" description="Heading of the admin user list" />
          </h2>
          <p className="mt-1 text-sm text-muted-foreground">
            {/* Said on the page, not only in the code. A list of users that silently omits
              some of them is worse than no list: somebody looks for the person they
              invited on Tuesday, does not find them, and concludes the invitation failed. */}
            <FormattedMessage
              defaultMessage="Everybody who has signed in at least once, plus accounts created here. Identity lives in Firebase and <app>Salg-O</app> only remembers what it has seen, so somebody invited but not yet signed in is not here."
              description="Subheading of the admin user list, stating what it can and cannot show"
            />
          </p>
        </div>
        {/* The one thing this page can do to Firebase rather than read from steel's cache
            of it. Offered only where the deployment holds the key; the dialog says so when
            it does not. */}
        <CreateAccountDialog />
      </div>
      <Boundary>
        <UserList />
      </Boundary>
    </section>
  );
}

function UserList() {
  const adminAction = useAdminAction();
  // The grid's rows are the list's summaries, with a few fields flattened for its columns
  // (`super_admin_http::admin_grid_rows`), so the row components take them as they are.
  const asUser = (row: Record<string, unknown>) => row as unknown as AdminUserSummary;
  return (
    <AdminGrid
      list="users"
      defaultSort={{ field: "last_seen", dir: "desc" }}
      renderValue={(column, row) => {
        // Picture and name only: whether they administer, and whether they ever signed in, are
        // columns of their own here, and the uid one the column chooser offers.
        if (column.field === "display_name") {
          const user = asUser(row);
          return (
            <span className="flex min-w-0 items-center gap-2">
              <PersonPicture uid={user.uid} picture={user.picture} name={user.name ?? user.email ?? user.uid} />
              <span className="truncate">{user.name ?? user.email ?? user.uid}</span>
            </span>
          );
        }
        if (column.field === "email") return <Email user={asUser(row)} />;
        if (column.field === "first_seen")
          return asUser(row).never_signed_in ? (
            <FormattedMessage
              defaultMessage="not yet"
              description="Shown instead of a first-seen time for an account nobody has signed in with"
            />
          ) : (
            <RelativeTime at={asUser(row).first_seen} />
          );
        if (column.field === "last_seen") return <RelativeTime at={asUser(row).last_seen} />;
        return undefined;
      }}
      rowExtra={(row) => <ViewAsLink uid={asUser(row).uid} />}
      rowActions={(row) => [adminAction(asUser(row))]}
    />
  );
}

/** To what this person sees (`users_.$uid.tsx`), read-only. */
function ViewAsLink({ uid }: { uid: string }) {
  const intl = useIntl();
  const label = intl.formatMessage({ defaultMessage: "Their view", description: "Button opening what a user sees, from the admin user list" });
  return (
    <Link
      to="/super-admin/users/$uid"
      params={{ uid }}
      title={label}
      aria-label={label}
      className="inline-flex size-8 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
    >
      <EyeIcon className="size-4" />
    </Link>
  );
}

/**
 * The address, and whether it was ever proven.
 *
 * Unverified is marked because it is what decides whether `STEEL_SUPER_ADMIN_EMAILS`
 * would match it — an address somebody merely typed grants nothing, and this is the page
 * where that question is asked.
 */
function Email({ user }: { user: AdminUserSummary }) {
  if (!user.email) {
    return (
      <p className="truncate text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="no email"
          description="Shown where a user's token carried no email address"
        />
      </p>
    );
  }
  return (
    <p className="flex items-center gap-2 text-sm">
      <span className="truncate" title={user.email}>
        {user.email}
      </span>
      {user.email_verified ? null : (
        <Badge variant="outline" className="shrink-0">
          <FormattedMessage
            defaultMessage="unverified"
            description="Badge marking an email address the user has not proven control of"
          />
        </Badge>
      )}
    </p>
  );
}

/**
 * Making somebody an administrator of the whole deployment, or unmaking one.
 *
 * In the row's menu. This is the largest authority steel hands out — every event and every
 * organisation, private ones included — so it is a choice, a confirmation that says what it
 * means, and a server that refuses the three cases where it would be a mistake (see
 * `steel_event::admin_grants`).
 *
 * An administrator who is in the server's **configuration** cannot be changed here. The
 * environment puts them back on the next restart whatever this page did, so the item is shown
 * but not offered, saying where it is decided; the Administrator column says so too.
 */
function useAdminAction(): (user: AdminUserSummary) => RowAction {
  const intl = useIntl();
  const confirm = useConfirm();
  const setAdmin = useSetAdmin();
  const { user: me } = useAuthUser();
  const { enqueueSnackbar } = useSnackbar();

  const ask = async (user: AdminUserSummary) => {
    const who = user.name ?? user.email ?? user.uid;
    const itIsMe = me?.uid === user.uid;
    const ok = user.super_admin
      ? await confirm({
          title: intl.formatMessage(
            {
              defaultMessage: "Remove {who} as an administrator?",
              description: "Title of the demote-administrator confirmation",
            },
            { who },
          ),
          description: itIsMe
            ? intl.formatMessage({
                defaultMessage:
                  "This is you. You lose this page and every event and organisation you are not a member of, and only another administrator can give it back.",
                description: "Body of the demote-administrator confirmation, when it is yourself",
              })
            : intl.formatMessage({
                defaultMessage:
                  "They keep whatever roles they hold on individual events and organisations, and lose everything else.",
                description: "Body of the demote-administrator confirmation",
              }),
          confirmLabel: intl.formatMessage({
            defaultMessage: "Remove",
            description: "Button confirming that an administrator is removed",
          }),
          destructive: true,
        })
      : await confirm({
          title: intl.formatMessage(
            {
              defaultMessage: "Make {who} an administrator?",
              description: "Title of the promote-administrator confirmation",
            },
            { who },
          ),
          description: intl.formatMessage({
            defaultMessage:
              "They will see and act on every event and organisation in this deployment, private ones included, and can make other administrators. This can be undone here.",
            description: "Body of the promote-administrator confirmation",
          }),
          confirmLabel: intl.formatMessage({
            defaultMessage: "Make administrator",
            description: "Button confirming that somebody is made an administrator",
          }),
        });
    if (!ok) return;
    try {
      await setAdmin.mutateAsync({ uid: user.uid, admin: !user.super_admin });
    } catch (error) {
      // The server's refusals are sentences written for this reader — the last administrator,
      // somebody who has never signed in — so they are shown as they are.
      enqueueSnackbar(requestErrorText(error, intl), { variant: "error" });
    }
  };

  return (user) => ({
    key: "admin",
    label: user.super_admin ? (
      <FormattedMessage defaultMessage="Remove admin" description="Button removing somebody's administrator access" />
    ) : (
      <FormattedMessage defaultMessage="Make admin" description="Button making somebody an administrator" />
    ),
    destructive: user.super_admin,
    // The environment puts a configured administrator back on the next restart whatever this
    // page did, so the choice is shown and not offered, with where it is decided.
    disabled: user.admin_source === "configured" || setAdmin.isPending,
    disabledReason:
      user.admin_source === "configured"
        ? intl.formatMessage({
            defaultMessage:
              "Set in this server's configuration (STEEL_SUPER_ADMIN_UIDS / _EMAILS). Change it there and restart.",
            description: "Explains why a configured administrator cannot be changed here",
          })
        : undefined,
    run: () => ask(user),
  });
}
