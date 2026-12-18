import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import { useAuthUser } from "@/auth/useAuth";
import { Boundary } from "@/components/Boundary";
import { DeleteAccount } from "@/components/DeleteAccount";
import { ProfileDetails } from "@/components/ProfileDetails";
import { PublicProfileCard } from "@/components/PublicProfileCard";
import { usePageTitle } from "@/lib/windowTitle";

export const Route = createFileRoute("/profile/")({
  component: Account,
});

/** Which account this is, and deleting it. */
function Account() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({ defaultMessage: "Profile", description: "Browser tab title of the profile page" }),
  ]);
  const { user } = useAuthUser();
  if (!user) return null;
  return (
    <div className="grid gap-8">
      <section className="grid gap-1">
        <h2 className="text-lg font-semibold">
          <FormattedMessage defaultMessage="Account" description="Heading of the account page of the profile" />
        </h2>
        {user.displayName ? <p className="text-sm">{user.displayName}</p> : null}
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="Signed in as {email}."
            description="Says which account the profile page is about"
            values={{ email: <span className="font-mono break-all">{user.email}</span> }}
          />
        </p>
      </section>
      <ProfileDetails />
      <PublicProfileCard />
      <Boundary>
        <DeleteAccount email={user.email} />
      </Boundary>
    </div>
  );
}
