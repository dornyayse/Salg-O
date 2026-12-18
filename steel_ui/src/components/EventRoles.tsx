import { AstroidIcon, GlobeIcon, LockIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { type Role, ROLES } from "@/api/events";
import { Badge } from "@/components/ui/badge";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

/**
 * How a role is named, picked and shown.
 *
 * One module because the three have to agree: a badge that says "Timekeeper" and a
 * picker that offers "timekeeper" would be the same fact spelled two ways, and the
 * event pages show both side by side in the member list.
 */

/** Role names are translated rather than shown as the raw wire value. */
export function RoleName({ role }: { role: Role }) {
  switch (role) {
    case "owner":
      return <FormattedMessage defaultMessage="Owner" description="Role name: owner" />;
    case "manager":
      return <FormattedMessage defaultMessage="Manager" description="Role name: manager" />;
    case "timekeeper":
      return <FormattedMessage defaultMessage="Timekeeper" description="Role name: timekeeper" />;
    case "viewer":
      return <FormattedMessage defaultMessage="Viewer" description="Role name: viewer" />;
  }
}

export function RoleBadge({ role }: { role: Role }) {
  return (
    <Badge variant={role === "owner" ? "default" : "secondary"}>
      <RoleName role={role} />
    </Badge>
  );
}

export function RoleSelect({
  value,
  onChange,
  className = "w-36",
}: {
  value: Role;
  onChange: (role: Role) => void;
  className?: string;
}) {
  return (
    <Select value={value} onValueChange={(next) => onChange(next as Role)}>
      <SelectTrigger size="sm" className={className}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {ROLES.map((role) => (
          <SelectItem key={role} value={role}>
            <RoleName role={role} />
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

/** Whether an event is readable by any signed-in user. */
export function VisibilityBadge({ visibility }: { visibility: "private" | "public" }) {
  return (
    <Badge variant={visibility === "public" ? "secondary" : "outline"}>
      {visibility === "public" ? (
        <FormattedMessage defaultMessage="Public" description="Badge for a public organisation" />
      ) : (
        <FormattedMessage defaultMessage="Private" description="Badge for a private organisation" />
      )}
    </Badge>
  );
}

/**
 * Public or private as one small mark, for a bar with no room for a word: a globe or a lock,
 * with the word as its tooltip and for a screen reader.
 */
export function VisibilityIcon({ visibility }: { visibility: "private" | "public" }) {
  const intl = useIntl();
  const label =
    visibility === "public"
      ? intl.formatMessage({ defaultMessage: "Public", description: "Badge for a public organisation" })
      : intl.formatMessage({ defaultMessage: "Private", description: "Badge for a private organisation" });
  const Icon = visibility === "public" ? GlobeIcon : LockIcon;
  return (
    <span title={label} className="inline-flex shrink-0 text-muted-foreground">
      <Icon className="size-4" aria-hidden />
      <span className="sr-only">{label}</span>
    </span>
  );
}

/**
 * Marks an event as one to practise on.
 *
 * Worth its own badge rather than a line of prose: a demo event holds invented
 * competitors and invented card reads, and the one thing that must never happen is
 * somebody reading its results as a race's. It is shown wherever the event is named.
 */
/**
 * Marks an event that never leaves the machine it was made on.
 *
 * Worth a badge of its own rather than an absence: "private" and "on this machine only"
 * look the same in a list and mean very different things, and somebody who expects a
 * colleague to see their event needs to find out here rather than on the morning.
 */
export function LocalOnlyBadge({ localOnly }: { localOnly?: boolean }) {
  if (!localOnly) return null;
  return (
    <Badge variant="outline">
      <FormattedMessage
        defaultMessage="This machine only"
        description="Badge marking an event that is never synced to the cloud"
      />
    </Badge>
  );
}

/**
 * Where a race is, on the app's list. Nothing on steel_online, which has one answer.
 *
 * In a browser pointed at a deployment every race in the list is in that deployment, so a
 * badge saying so would be a column of the same word. On the app the list is two sources
 * merged — the machine's own database and the cloud's — and which one a row came from
 * decides what it can do: a race that is only here has never left this laptop, and one
 * this machine is master of is one whose writes are authoritative rather than queued.
 *
 * `local` deliberately has no badge of its own where `LocalOnlyBadge` already speaks: an
 * event created to stay here says "This machine only", and saying "Local" beside it would
 * be the same fact twice. This marks the *other* local case — a race that could sync and
 * has not.
 */
export function WhereBadge({
  where,
  localOnly,
}: {
  where?: "local" | "online" | "online_master";
  localOnly?: boolean;
}) {
  if (!where) return null;
  if (where === "local") {
    if (localOnly) return null;
    return (
      <Badge variant="outline">
        <FormattedMessage
          defaultMessage="Not in the cloud"
          description="Badge on an event the app holds that the cloud has not got"
        />
      </Badge>
    );
  }
  if (where === "online_master") {
    return (
      <Badge>
        <FormattedMessage
          defaultMessage="Running here"
          description="Badge on an event this machine is the master of"
        />
      </Badge>
    );
  }
  return (
    <Badge variant="secondary">
      <FormattedMessage
        defaultMessage="In the cloud"
        description="Badge on an event that lives in the deployment"
      />
    </Badge>
  );
}

export function DemoBadge({ demo, className }: { demo: boolean; className?: string }) {
  if (!demo) return null;
  return (
    <Badge variant="demo" className={className}>
      <AstroidIcon aria-hidden />
      <FormattedMessage defaultMessage="Demo" description="Badge marking a practice event" />
    </Badge>
  );
}
