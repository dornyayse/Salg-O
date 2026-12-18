import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { useOrgProfile } from "@/api/orgs";
import { useAuthUser } from "@/auth/useAuth";
import { MembersSection } from "@/components/org/orgParts";

export const Route = createFileRoute("/organisations/$org/members")({
  component: OrgMembersPage,
});

function OrgMembersPage() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  const { user } = useAuthUser();
  return (
    <section className="grid gap-4">
      <h2 className="text-xl font-semibold">
        <FormattedMessage defaultMessage="Members" description="Heading of an organisation's member page" />
      </h2>
      {user ? <MembersSection id={profile.id} currentUid={user.uid} /> : null}
    </section>
  );
}
