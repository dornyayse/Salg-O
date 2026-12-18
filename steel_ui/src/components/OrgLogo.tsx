import { Building2Icon, Trash2Icon, UploadIcon } from "lucide-react";
import { useRef, useState } from "react";
import { FormattedMessage } from "react-intl";
import { useQuery } from "@tanstack/react-query";

import { useOrgLogoUrl, useSetOrgLogo } from "@/api/person";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";

/** An organisation's logo (`steel_event::avatars`), or a building where it has none. */
export function OrgLogo({ orgId, className }: { orgId: string; className?: string }) {
  // Bumped by an upload, so the new logo shows without waiting for the cache.
  const version = useQuery({ queryKey: ["org-logo", orgId], queryFn: () => null as string | null, staleTime: Infinity }).data;
  const src = useOrgLogoUrl(orgId, version);
  const [failed, setFailed] = useState<string | null>(null);
  const shared = cn("size-10 shrink-0 rounded-lg object-cover", className);
  if (src && failed !== src) {
    return <img src={src} alt="" className={shared} onError={() => setFailed(src)} />;
  }
  return (
    <span aria-hidden className={cn(shared, "flex items-center justify-center bg-muted text-muted-foreground")}>
      <Building2Icon className="size-1/2" />
    </span>
  );
}

/** Uploading or removing the logo — the organisation's admins. */
export function OrgLogoCard({ orgId }: { orgId: string }) {
  const set = useSetOrgLogo(orgId);
  const input = useRef<HTMLInputElement>(null);
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Logo" description="Organisation settings: heading of the logo card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Shown on the organisation's pages and beside its name."
            description="Organisation settings: what the logo is for"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-4">
        <OrgLogo orgId={orgId} className="size-16" />
        <input
          ref={input}
          type="file"
          accept="image/jpeg,image/png,image/webp"
          className="hidden"
          onChange={(e) => {
            const file = e.currentTarget.files?.[0];
            if (file) set.mutate(file);
            e.currentTarget.value = "";
          }}
        />
        <Button type="button" variant="outline" disabled={set.isPending} onClick={() => input.current?.click()}>
          <UploadIcon aria-hidden />
          <FormattedMessage defaultMessage="Upload a logo" description="Organisation settings: choose a logo to upload" />
        </Button>
        <Button type="button" variant="ghost" disabled={set.isPending} onClick={() => set.mutate(null)}>
          <Trash2Icon aria-hidden />
          <FormattedMessage defaultMessage="Remove" description="Profile: remove the uploaded picture" />
        </Button>
        {set.isError ? <RequestError error={set.error} /> : null}
      </CardContent>
    </Card>
  );
}
