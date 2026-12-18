import { createFileRoute, Link } from "@tanstack/react-router";
import { FormattedMessage, useIntl } from "react-intl";

import { type ActivityLine, useOrgActivity } from "@/api/orgActivity";
import { useOrgProfile } from "@/api/orgs";
import { useUserNames } from "@/api/users";
import { OrgRoleName } from "@/components/orgs";

export const Route = createFileRoute("/organisations/$org/activity")({
  component: OrgActivity,
});

/**
 * What was done in the organisation's name (`steel_event::org_activity`): every act on a race by
 * somebody acting as it, with their role, and the acts on the organisation itself. Its admins'.
 */
function OrgActivity() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  const activity = useOrgActivity(profile.id);
  const lines = activity.data ?? [];
  const names = useUserNames(lines.map((l) => l.uid));
  const intl = useIntl();
  return (
    <section className="grid gap-4">
      <div>
        <h2 className="text-xl font-semibold">
          <FormattedMessage defaultMessage="Activity" description="Heading of an organisation's activity page" />
        </h2>
        <p className="mt-1 text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="What members did acting as this organisation, with the role they did it in, and changes to the organisation itself. Kept for 90 days."
            description="Subheading of an organisation's activity page"
          />
        </p>
      </div>
      {activity.isPending ? null : lines.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          <FormattedMessage defaultMessage="Nothing yet." description="An organisation's activity page with no lines" />
        </p>
      ) : (
        <ul className="divide-y rounded-lg border">
          {lines.map((line, i) => (
            <li key={`${line.at}-${i}`} className="grid gap-0.5 px-4 py-2.5 text-sm sm:grid-cols-[10rem_minmax(0,1fr)] sm:gap-4">
              <time dateTime={line.at} className="text-xs text-muted-foreground tabular-nums sm:pt-0.5">
                {intl.formatDate(new Date(line.at), { dateStyle: "short", timeStyle: "short" })}
              </time>
              <div className="min-w-0">
                <span className="font-medium">{names.nameFor(line.uid) ?? line.uid}</span>
                {line.role ? (
                  <span className="text-muted-foreground">
                    {" ("}
                    <OrgRoleName role={line.role} />
                    {")"}
                  </span>
                ) : null}{" "}
                <Action line={line} />
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Action({ line }: { line: ActivityLine }) {
  if (line.kind === "race") {
    return (
      <>
        <span className="text-muted-foreground">— {line.action}</span>
        {line.event_id ? (
          <>
            {" · "}
            <Link to="/events/$eventId/info" params={{ eventId: line.event_id }} className="underline underline-offset-4">
              {line.event_name ?? line.event_id.slice(0, 8)}
            </Link>
          </>
        ) : null}
      </>
    );
  }
  return <span className="text-muted-foreground">— <OrgAction action={line.action} /></span>;
}

function OrgAction({ action }: { action: string }) {
  switch (action) {
    case "member_role_changed":
      return <FormattedMessage defaultMessage="changed a member's role" description="Organisation activity: a role changed" />;
    case "member_removed":
      return <FormattedMessage defaultMessage="removed a member" description="Organisation activity: a member removed" />;
    case "invited":
      return <FormattedMessage defaultMessage="invited somebody" description="Organisation activity: an invitation sent" />;
    case "joined_by_invitation":
      return <FormattedMessage defaultMessage="joined by invitation" description="Organisation activity: an invitation accepted" />;
    case "join_approved":
      return <FormattedMessage defaultMessage="approved a request to join" description="Organisation activity: a join request approved" />;
    case "details_changed":
      return <FormattedMessage defaultMessage="changed the organisation's details" description="Organisation activity: name, description or website changed" />;
    case "visibility_changed":
      return <FormattedMessage defaultMessage="changed who can see the organisation" description="Organisation activity: visibility changed" />;
    case "logo_changed":
      return <FormattedMessage defaultMessage="changed the logo" description="Organisation activity: logo uploaded" />;
    case "logo_removed":
      return <FormattedMessage defaultMessage="removed the logo" description="Organisation activity: logo removed" />;
    default:
      return <>{action}</>;
  }
}
