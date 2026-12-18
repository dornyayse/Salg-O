import { FormattedMessage } from "react-intl";

import { SHORT_NAME_LEN, checkedShortName } from "@/api/orgs";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

/**
 * An organisation's short name — three to five letters, upper case, unique
 * (`steel_event::org::checked_short_name`). Required when creating one and in its settings.
 */
export function ShortNameField({
  id,
  value,
  onChange,
  taken,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  /** The server said another organisation has it. */
  taken?: boolean;
}) {
  const invalid = value.trim() !== "" && checkedShortName(value) === null;
  return (
    <div className="grid gap-1.5">
      <Label htmlFor={id}>
        <FormattedMessage defaultMessage="Short name" description="Label of an organisation's short name (3–5 letters)" />
      </Label>
      <Input
        id={id}
        value={value}
        required
        maxLength={SHORT_NAME_LEN[1]}
        className="w-32 font-mono uppercase"
        aria-invalid={invalid || taken || undefined}
        onChange={(e) => onChange(e.currentTarget.value.replace(/[^\p{L}\p{N}]/gu, "").toUpperCase())}
      />
      <p className={cn("text-xs", invalid || taken ? "text-destructive" : "text-muted-foreground")}>
        {taken ? (
          <FormattedMessage
            defaultMessage="Another organisation already has this short name."
            description="An organisation's short name is taken"
          />
        ) : (
          <FormattedMessage
            defaultMessage="3 to 5 letters, shown where the full name does not fit — beside a member's name, in a race's history."
            description="What an organisation's short name is and where it shows"
          />
        )}
      </p>
    </div>
  );
}

/** Whether a failed request was the server refusing a short name another organisation has. */
export function shortNameTaken(error: unknown): boolean {
  const data = (error as { response?: { data?: { short_name_taken?: boolean } } } | null)?.response?.data;
  return Boolean(data?.short_name_taken);
}
