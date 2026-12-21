import { useMutation, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type Blocker, deleteAccount, deletionCheck } from "@/api/account";
import { appleFlow, revokeApple, usesApple } from "@/auth/apple";
import { requireAuth, signOutUser } from "@/auth/useAuth";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";

/**
 * The profile's last section: deleting the account, startable from inside the application as
 * both stores require. What is deleted and what is kept is on `/delete-account`; this says
 * whether it can happen now, and does it. Asks the cloud wherever the page is, because only
 * the cloud can (`api/account.ts`).
 *
 * Confirmed by typing the account's address, not by a dialog: a dialog is one press away from
 * the press that opened it, and this cannot be undone.
 */
export function DeleteAccount({ email }: { email: string | null }) {
  const intl = useIntl();
  const navigate = useNavigate();
  const [typed, setTyped] = useState("");

  const check = useQuery({ queryKey: ["account-deletion"], queryFn: deletionCheck, retry: false });
  // An account that signs in with Apple has its Apple sign-in revoked first, as Apple requires
  // (`auth/apple.ts`); that needs Apple's popup, which only a browser on the website has.
  const apple = usesApple(requireAuth().currentUser);
  const appleHere = apple && appleFlow().kind === "popup";
  const remove = useMutation({
    mutationFn: async () => {
      const user = requireAuth().currentUser;
      if (user && apple) await revokeApple(user);
      return deleteAccount();
    },
    onSuccess: async () => {
      // The token in hand stays valid for up to an hour; nothing should keep using it.
      await signOutUser().catch(() => undefined);
      await navigate({ to: "/delete-account", search: { done: true } });
    },
  });

  const matches = !!email && typed.trim().toLowerCase() === email.toLowerCase();
  const blockers = check.data?.blockers ?? [];

  return (
    <section id="delete-account" className="mt-12 grid scroll-mt-20 gap-3 border-t pt-8">
      <div>
        <h2 className="text-lg font-semibold">
          <FormattedMessage defaultMessage="Delete account" description="Heading of the account deletion section of the profile" />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Deletes your sign-in, your name and address, your places in races and clubs, and your API keys. Entries and results already recorded stay with their race. <link>What exactly happens</link>"
            description="Explains account deletion on the profile page; the link opens the public page describing it"
            values={{
              link: (chunks) => (
                <Link to="/delete-account" className="underline underline-offset-4">
                  {chunks}
                </Link>
              ),
            }}
          />
        </p>
      </div>

      {check.isPending ? null : check.isError ? (
        <p className="text-sm text-destructive">
          {statusOf(check.error) === 404 ? (
            <FormattedMessage
              id="a1rNom"
              defaultMessage="This server does not delete accounts. Write to {contact} from your account's address, and we will."
              description="Shown on the profile when the server has no account deletion (a deployment without the key)"
              values={{ contact: <span className="font-mono">developer@dornyayse.hu</span> }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="The cloud cannot be reached, and only the cloud can delete an account. Try again with an internet connection."
              description="Shown on the profile when the account deletion check failed"
            />
          )}
        </p>
      ) : blockers.length > 0 ? (
        <div className="grid gap-2 text-sm">
          <p>
            <FormattedMessage
              defaultMessage="Not yet — first:"
              description="Introduces what has to be done before the account can be deleted"
            />
          </p>
          <ul className="list-disc space-y-1 pl-5 text-muted-foreground">
            {blockers.map((b) => (
              <li key={b.kind + ("id" in b ? b.id : "")}>
                <BlockerLine blocker={b} />
              </li>
            ))}
          </ul>
        </div>
      ) : (
        <div className="grid max-w-md gap-2">
          <label htmlFor="delete-account-email" className="text-sm">
            <FormattedMessage
              defaultMessage="Type {email} to confirm. This cannot be undone."
              description="Asks for the account's address before deleting it"
              values={{ email: <span className="font-mono">{email}</span> }}
            />
          </label>
          <Input
            id="delete-account-email"
            type="email"
            autoComplete="off"
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            placeholder={email ?? ""}
          />
          <Button
            variant="destructive"
            className="justify-self-start"
            disabled={!matches || remove.isPending || (apple && !appleHere)}
            onClick={() => remove.mutate()}
          >
            {remove.isPending
              ? intl.formatMessage({ defaultMessage: "Deleting…", description: "Account deletion in progress" })
              : intl.formatMessage({ defaultMessage: "Delete my account", description: "Button that deletes the signed-in account" })}
          </Button>
          {apple ? (
            <p className="text-sm text-muted-foreground">
              {appleHere ? (
                <FormattedMessage
                  defaultMessage="You sign in with Apple: Apple asks you to confirm once more, and your Apple sign-in for Salg-O is ended with the account."
                  description="Account deletion, for an account that signs in with Apple, on the website"
                />
              ) : (
                <FormattedMessage
                  defaultMessage="You sign in with Apple, and Apple asks for its sign-in to be ended with the account — which only a web browser can do. Delete your account at {site}."
                  description="Account deletion, for an account that signs in with Apple, inside an app"
                  values={{ site: <span className="font-mono">salg-o.hu/profile</span> }}
                />
              )}
            </p>
          ) : null}
          {remove.isError ? (
            <p className="text-sm text-destructive">
              <FormattedMessage
                defaultMessage="The account was not deleted: {reason}"
                description="Shown when deleting the account failed"
                values={{ reason: reasonOf(remove.error) }}
              />
            </p>
          ) : null}
        </div>
      )}
    </section>
  );
}

function BlockerLine({ blocker }: { blocker: Blocker }) {
  switch (blocker.kind) {
    case "only_owner_of_event":
      return (
        <FormattedMessage
          defaultMessage="You are the only owner of <link>{name}</link>. Give somebody else the owner role there, or delete the race."
          description="Account deletion blocker: the only owner of a race"
          values={{
            name: blocker.name,
            link: (chunks) => (
              <Link to="/events/$eventId/settings/access" params={{ eventId: blocker.slug }} className="underline underline-offset-4">
                {chunks}
              </Link>
            ),
          }}
        />
      );
    case "only_owner_of_organisation":
      return (
        <FormattedMessage
          defaultMessage="You are the only owner of the club <link>{name}</link>. Give somebody else the owner role there."
          description="Account deletion blocker: the only owner of a club"
          values={{
            name: blocker.name,
            link: (chunks) => (
              <Link to="/organisations/$org" params={{ org: blocker.slug }} className="underline underline-offset-4">
                {chunks}
              </Link>
            ),
          }}
        />
      );
    case "configured_administrator":
      return (
        <FormattedMessage
          defaultMessage="You administer this deployment through its configuration. Ask whoever runs the server to remove you from it."
          description="Account deletion blocker: an administrator set in the server's configuration"
        />
      );
    case "last_administrator":
      return (
        <FormattedMessage
          defaultMessage="You are this deployment's last administrator. Make somebody else an administrator first."
          description="Account deletion blocker: the last administrator"
        />
      );
  }
}

function statusOf(error: unknown): number | undefined {
  return (error as { response?: { status?: number } })?.response?.status;
}

/** The server's sentence when it gave one, else the error's own. */
function reasonOf(error: unknown): string {
  const data = (error as { response?: { data?: unknown } })?.response?.data;
  if (typeof data === "string" && data.length > 0 && data.length < 300) return data;
  return error instanceof Error ? error.message : String(error);
}
