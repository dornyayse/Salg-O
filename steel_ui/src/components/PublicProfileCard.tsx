import { useStateFrom } from "@/lib/useStateFrom";
import { Link } from "@tanstack/react-router";
import { ExternalLinkIcon } from "lucide-react";
import { FormattedMessage, useIntl } from "react-intl";

import { BIO_LIMIT, useMyPublicProfile, useSaveMyPublicProfile } from "@/api/publicProfile";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { can } from "@/lib/environment";

/**
 * The owner's switch for their public profile (`steel_event::public_profile`): off by
 * default, a few words of their own, and a link to see the page as it is.
 */
export function PublicProfileCard() {
  const intl = useIntl();
  const held = useMyPublicProfile();
  const save = useSaveMyPublicProfile();
  // The form follows what is stored whenever that arrives or changes.
  const [enabled, setEnabled] = useStateFrom(held.data?.enabled ?? false, held.data);
  const [bio, setBio] = useStateFrom(held.data?.bio ?? "", held.data);
  if (!can.keepAPublicProfile() || !held.data) return null;
  const dirty = enabled !== held.data.enabled || bio.trim() !== held.data.bio;
  const handle = save.data?.handle || held.data.handle;

  return (
    <section className="grid gap-3">
      <h2 className="text-lg font-semibold">
        <FormattedMessage defaultMessage="Public profile" description="Heading of the public-profile settings on the profile page" />
      </h2>
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="A page with your name, your picture, a few words of your own, your public organisations and the public competitions you organise. Off unless you switch it on; when it is on, anybody can see it, search engines too. Your email address is never on it."
          description="What a public profile is, on the profile page"
        />
      </p>
      <div className="flex items-center gap-3">
        <Switch id="public-profile" checked={enabled} onCheckedChange={setEnabled} />
        <Label htmlFor="public-profile">
          <FormattedMessage defaultMessage="Show my profile to everybody" description="Switch turning the public profile on" />
        </Label>
      </div>
      <div className="grid gap-1">
        <Label htmlFor="public-profile-bio">
          <FormattedMessage defaultMessage="About you" description="Label of the public profile's own words" />
        </Label>
        <textarea
          id="public-profile-bio"
          value={bio}
          maxLength={BIO_LIMIT}
          rows={3}
          onChange={(e) => setBio(e.target.value)}
          placeholder={intl.formatMessage({
            defaultMessage: "Orienteer and organiser at …",
            description: "Placeholder of the public profile's own words",
          })}
          className="rounded-md border bg-background px-3 py-2 text-sm"
        />
        <span className="text-xs text-muted-foreground tabular-nums">
          {bio.length}/{BIO_LIMIT}
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <Button type="button" disabled={!dirty || save.isPending} onClick={() => save.mutate({ enabled, bio })}>
          <FormattedMessage defaultMessage="Save" description="Saves the public profile settings" />
        </Button>
        {handle ? (
          <Link to="/users/$handle" params={{ handle }} className="inline-flex items-center gap-1 text-sm underline underline-offset-4">
            {held.data.enabled ? (
              <FormattedMessage defaultMessage="Open my public profile" description="Link to one's own public profile" />
            ) : (
              <FormattedMessage defaultMessage="Preview my profile" description="Link to one's own profile while it is off" />
            )}
            <ExternalLinkIcon className="size-3.5" aria-hidden />
          </Link>
        ) : null}
      </div>
      {save.isError ? <RequestError error={save.error} /> : null}
    </section>
  );
}
