import { useStateFrom } from "@/lib/useStateFrom";
import { createFileRoute } from "@tanstack/react-router";
import { FormattedMessage } from "react-intl";

import { canManageMembers, checkedShortName, useOrg, useOrgProfile, useUpdateOrgDetails } from "@/api/orgs";
import { useMe } from "@/api/me";
import { useOrgFiles, useOrgTesters, useSetOrgTesters, useSetUploadsAllowed } from "@/api/orgFiles";
import { useAuthUser } from "@/auth/useAuth";
import { SuperAdminZone } from "@/components/SuperAdmin";
import { Switch } from "@/components/ui/switch";
import { OrgSettingsActions } from "@/components/org/orgParts";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { OrgLogoCard } from "@/components/OrgLogo";
import { ShortNameField, shortNameTaken } from "@/components/ShortNameField";

export const Route = createFileRoute("/organisations/$org/settings")({
  component: OrgSettingsPage,
});

/** The organisation's profile as it shows, and the organisation as a whole: rename, publish, delete, leave. */
function OrgSettingsPage() {
  const { org: handle } = Route.useParams();
  const profile = useOrgProfile(handle).data;
  const org = useOrg(profile.id).data;
  const { user } = useAuthUser();
  const manage = canManageMembers(org.role);
  const superAdmin = Boolean(useMe("online", true).data?.super_admin);
  return (
    <section className="grid gap-4">
      <h2 className="text-xl font-semibold">
        <FormattedMessage defaultMessage="Settings" description="Heading of an organisation's settings page" />
      </h2>
      {manage ? <OrgLogoCard orgId={org.id} /> : null}
      {manage ? (
        <DetailsCard id={org.id} shortName={org.short_name ?? ""} description={org.description ?? ""} website={org.website ?? ""} />
      ) : null}
      {superAdmin ? (
        <SuperAdminZone>
          <HostingCard handle={handle} id={org.id} />
          <TestersCard id={org.id} />
        </SuperAdminZone>
      ) : null}
      <Card>
        <CardHeader>
          <CardTitle>
            <FormattedMessage defaultMessage="The organisation" description="Card: rename, visibility, delete, leave" />
          </CardTitle>
        </CardHeader>
        <CardContent>{user ? <OrgSettingsActions id={org.id} currentUid={user.uid} /> : null}</CardContent>
      </Card>
    </section>
  );
}

function DetailsCard({ id, shortName, description, website }: { id: string; shortName: string; description: string; website: string }) {
  const update = useUpdateOrgDetails();
  const [draft, setDraft] = useStateFrom({ shortName, description, website }, `${shortName}\u0000${description}\u0000${website}`);
  const dirty = draft.shortName !== shortName || draft.description !== description || draft.website !== website;
  const short = checkedShortName(draft.shortName);
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Profile" description="Card: an organisation's description and website" />
        </CardTitle>
      </CardHeader>
      <CardContent>
        <form
          className="grid gap-3"
          onSubmit={(e) => {
            e.preventDefault();
            if (!short) return;
            update.mutate({
              id,
              description: draft.description.trim(),
              website: draft.website.trim(),
              ...(short !== shortName ? { short_name: short } : {}),
            });
          }}
        >
          <ShortNameField
            id="org-short-name"
            value={draft.shortName}
            onChange={(v) => {
              setDraft((d) => ({ ...d, shortName: v }));
              if (update.isError) update.reset();
            }}
            taken={shortNameTaken(update.error)}
          />
          <div className="grid gap-1.5">
            <Label htmlFor="org-description">
              <FormattedMessage defaultMessage="Description" description="Label of an organisation's description" />
            </Label>
            <textarea
              id="org-description"
              rows={4}
              className="min-h-24 w-full rounded-md border border-input bg-transparent px-3 py-2 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50"
              maxLength={4000}
              value={draft.description}
              onChange={(e) => setDraft((d) => ({ ...d, description: e.target.value }))}
            />
          </div>
          <div className="grid gap-1.5">
            <Label htmlFor="org-website">
              <FormattedMessage defaultMessage="Website" description="Label of an organisation's website" />
            </Label>
            <Input
              id="org-website"
              type="url"
              placeholder="https://"
              value={draft.website}
              onChange={(e) => setDraft((d) => ({ ...d, website: e.target.value }))}
            />
          </div>
          <div>
            <Button type="submit" size="sm" disabled={!dirty || !short || update.isPending} loading={update.isPending}>
              <FormattedMessage defaultMessage="Save" description="Button saving an organisation's profile" />
            </Button>
          </div>
          {update.isError && !shortNameTaken(update.error) ? <RequestError error={update.error} /> : null}
        </form>
      </CardContent>
    </Card>
  );
}

/** Whether the organisation is testers — a global administrator's decision, shown to no one else. */
function TestersCard({ id }: { id: string }) {
  const testers = useOrgTesters(id, true);
  const set = useSetOrgTesters(id);
  return (
    <div className="grid gap-2">
      <label className="flex items-center gap-3">
        <Switch checked={Boolean(testers.data)} disabled={testers.data === undefined || set.isPending} onCheckedChange={(on) => set.mutate(on)} />
        <span className="grid">
          <span className="font-medium">
            <FormattedMessage defaultMessage="Testers" description="Super-admin switch: the organisation is a group of testers" />
          </span>
          <span className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Competitions its members own, and those it organises, are listed for its members only: not in the public list, on public pages or in search engines. A competition's own visibility and its link work as before. The organisation is not in the public list either, and its members are not told. Competitions made from now on are moved to the bin seven days after their last change. Do not add anybody who also runs real competitions."
              description="What marking an organisation as testers means"
            />
          </span>
        </span>
      </label>
      {set.isError ? <RequestError error={set.error} /> : null}
    </div>
  );
}

/** Whether the organisation may host files for others — a global administrator's decision. */
function HostingCard({ handle, id }: { handle: string; id: string }) {
  const files = useOrgFiles(handle);
  const set = useSetUploadsAllowed(handle);
  const allowed = Boolean(files.data?.uploads_allowed);
  return (
    <div className="grid gap-2">
      <label className="flex items-center gap-3">
        <Switch checked={allowed} disabled={!files.data || set.isPending} onCheckedChange={(on) => set.mutate({ id, allowed: on })} />
        <span className="grid">
          <span className="font-medium">
            <FormattedMessage defaultMessage="May host files" description="Super-admin switch: the organisation may upload files for others" />
          </span>
          <span className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Its administrators may upload drivers and documents that others download from steel. Files are not scanned: allow only organisations you trust."
              description="What letting an organisation host files means"
            />
          </span>
        </span>
      </label>
      {files.data && !files.data.configured ? (
        <p className="text-xs text-muted-foreground">
          <FormattedMessage defaultMessage="This server has nowhere to keep files yet." description="File storage not configured on the server" />
        </p>
      ) : null}
      {set.isError ? <RequestError error={set.error} /> : null}
    </div>
  );
}

