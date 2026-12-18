/**
 * The small pieces every organisation screen names things with — a role, a visibility —
 * so the directory, an organisation's page and an event's grants say them the same way.
 */
import { FormattedMessage } from "react-intl";

import { ORG_ROLES, type OrgRole, type Visibility } from "@/api/orgs";
import { Badge } from "@/components/ui/badge";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

export function VisibilitySelect({
  value,
  onChange,
}: {
  value: Visibility;
  onChange: (v: Visibility) => void;
}) {
  return (
    <Select
      value={value}
      onValueChange={(next) => onChange(next as Visibility)}
    >
      <SelectTrigger className="w-36">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value="private">
          <FormattedMessage
            defaultMessage="Private"
            description="Badge for a private organisation"
          />
        </SelectItem>
        <SelectItem value="public">
          <FormattedMessage
            defaultMessage="Public"
            description="Badge for a public organisation"
          />
        </SelectItem>
      </SelectContent>
    </Select>
  );
}

export function OrgRoleSelect({
  value,
  onChange,
  allowOwner,
}: {
  value: OrgRole;
  onChange: (role: OrgRole) => void;
  allowOwner: boolean;
}) {
  return (
    <Select value={value} onValueChange={(next) => onChange(next as OrgRole)}>
      <SelectTrigger size="sm" className="w-32">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {ORG_ROLES.filter((role) => allowOwner || role !== "owner").map(
          (role) => (
            <SelectItem key={role} value={role}>
              <OrgRoleName role={role} />
            </SelectItem>
          ),
        )}
      </SelectContent>
    </Select>
  );
}


export function OrgRoleBadge({ role }: { role: OrgRole }) {
  return (
    <Badge variant={role === "owner" ? "default" : "secondary"}>
      <OrgRoleName role={role} />
    </Badge>
  );
}

/**
 * An organisation role, in words.
 *
 * Exported because the event pages grant *to* organisation roles and have to name them
 * in the same language — a raw `staff` from the wire showing up in a Hungarian sentence
 * is the leak this prevents.
 */
export function OrgRoleName({ role }: { role: OrgRole }) {
  switch (role) {
    case "owner":
      return (
        <FormattedMessage
          defaultMessage="Owner"
          description="Org role name: owner"
        />
      );
    case "admin":
      return (
        <FormattedMessage
          defaultMessage="Admin"
          description="Org role name: admin"
        />
      );
    case "staff":
      return (
        <FormattedMessage
          defaultMessage="Staff"
          description="Org role name: staff"
        />
      );
    case "member":
      return (
        <FormattedMessage
          defaultMessage="Member"
          description="Org role name: member"
        />
      );
  }
}
