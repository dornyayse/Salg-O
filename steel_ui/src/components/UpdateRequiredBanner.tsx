import { TriangleAlertIcon } from "lucide-react";
import { FormattedMessage } from "react-intl";

import { Button } from "@/components/ui/button";
import { onAMachine } from "@/lib/environment";
import { useUpdateRequired } from "@/lib/updateRequired";

/**
 * **This build is too old for the server it asked** — not an offer like `UpdateBanner`, a
 * fact: that server answers nothing until the app is updated (`lib/updateRequired`). In an
 * app, the way to a newer one is the update banner's and the Local network page's; in a
 * browser the newer page is one reload away.
 */
export function UpdateRequiredBanner() {
  const needed = useUpdateRequired();
  if (!needed) return null;
  const app = onAMachine();
  return (
    <div role="alert" className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-destructive/40 bg-destructive/10 px-4 py-2 text-sm lg:px-6">
      <TriangleAlertIcon className="size-4 shrink-0 text-destructive" aria-hidden />
      <span className="font-medium">
        {needed.ahead ? (
          <FormattedMessage
            defaultMessage="This version ({client}) is newer than the server ({server}) can answer. Nothing is sent to or read from it."
            description="Banner: this build is a major version ahead of the server"
            values={{ ...needed }}
          />
        ) : app ? (
          <FormattedMessage
            defaultMessage="This app ({client}) is too old for the server ({server}). Update it to {oldest} or newer; until then nothing is sent to or read from the cloud."
            description="Banner: the server refuses this app's version"
            values={{ ...needed }}
          />
        ) : (
          <FormattedMessage
            defaultMessage="This page ({client}) is older than the server ({server}) allows. Reload it to get the current one."
            description="Banner: the server refuses this page's version, in a browser"
            values={{ ...needed }}
          />
        )}
      </span>
      {app || needed.ahead ? null : (
        <Button type="button" size="sm" variant="outline" onClick={() => window.location.reload()}>
          <FormattedMessage defaultMessage="Reload" description="Button reloading the page to get the current version" />
        </Button>
      )}
    </div>
  );
}
